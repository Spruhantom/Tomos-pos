use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use tomos_sumup_bridge::{CheckoutRequest, Money, SumUpClient, SumUpConfig, SumUpError};

use crate::{
    audit::{self, AuditEntityType, AuditEventType},
    auth::{self, AuthContext, AuthState},
    sumup::{self, NewAttempt},
};

#[derive(Debug, Deserialize)]
pub struct CreateSaleRequest {
    pub amount_minor: u64,
    pub currency: String,
}

#[derive(Debug, Serialize)]
pub struct SaleResponse {
    pub id: String,
    pub amount_minor: i64,
    pub currency: String,
    pub status: String,
}

#[derive(FromRow)]
struct SaleRow {
    id: uuid::Uuid,
    amount_minor: i64,
    currency: String,
    status: String,
}

#[derive(Debug, Serialize)]
pub struct SumUpReaderConfigResponse {
    pub enabled: bool,
    pub reader_id: Option<String>,
}

/// Exposes only the configured reader identifier and readiness to authenticated
/// till clients. Provider credentials remain server-side.
pub async fn sumup_reader_config(
    State(_state): State<AuthState>,
    Extension(_context): Extension<AuthContext>,
) -> Json<SumUpReaderConfigResponse> {
    let reader_id = std::env::var("SUMUP_READER_ID")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let enabled = sumup_client().is_ok()
        && std::env::var("SUMUP_PUBLIC_BASE_URL")
            .ok()
            .and_then(|value| url::Url::parse(&value).ok())
            .is_some_and(|url| url.scheme() == "https" && url.host_str().is_some());
    Json(SumUpReaderConfigResponse {
        enabled,
        reader_id: if enabled { reader_id } else { None },
    })
}

#[derive(Debug, Deserialize)]
pub struct StartSumUpPaymentRequest {
    /// Kept explicit so the UI can identify the reader selected by the operator.
    /// It must match the server-configured reader for this initial single-reader
    /// deployment; tenant-managed reader records are a later milestone.
    pub reader_id: String,
}

#[derive(Debug, Serialize)]
pub struct SumUpPaymentStatusResponse {
    pub sale_id: String,
    pub sale_status: String,
    pub payment_attempt_id: String,
    pub payment_status: String,
    pub amount_minor: i64,
    pub currency: String,
}

#[derive(FromRow)]
struct SumUpStatusRow {
    sale_status: String,
    attempt_id: uuid::Uuid,
    payment_status: String,
    amount_minor: i64,
    currency: String,
}

/// Returns the latest persisted attempt state; never infers success from checkout acceptance.
pub async fn get_sumup_payment_status(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(sale_id): Path<uuid::Uuid>,
) -> Result<Json<SumUpPaymentStatusResponse>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let row = sqlx::query_as::<_, SumUpStatusRow>(
        "SELECT s.status AS sale_status, p.id AS attempt_id, p.status AS payment_status, \
         s.amount_minor, s.currency FROM pos_sales s \
         JOIN sumup_payment_attempts p ON p.sale_id = s.id \
         WHERE s.id = $1 ORDER BY p.created_at DESC LIMIT 1",
    )
    .bind(sale_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, sale_id = %sale_id, "SumUp payment status lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(SumUpPaymentStatusResponse {
        sale_id: sale_id.to_string(),
        sale_status: row.sale_status,
        payment_attempt_id: row.attempt_id.to_string(),
        payment_status: row.payment_status,
        amount_minor: row.amount_minor,
        currency: row.currency,
    }))
}

#[derive(Debug, Serialize)]
pub struct ActiveCheckoutLine {
    pub product_id: String,
    pub name: String,
    pub sku: Option<String>,
    pub quantity: u32,
    pub unit_price_minor: i64,
    pub tax_rate_bps: i32,
}

#[derive(Debug, Serialize)]
pub struct ActivePaymentAttempt {
    pub id: String,
    pub status: String,
}

#[derive(Debug, Serialize)]
pub struct ActiveCheckoutResponse {
    pub sale_id: String,
    pub amount_minor: i64,
    pub currency: String,
    pub sale_status: String,
    pub location_id: Option<String>,
    pub lines: Vec<ActiveCheckoutLine>,
    pub payment_attempt: Option<ActivePaymentAttempt>,
}

#[derive(FromRow)]
struct ActiveCheckoutRow {
    id: uuid::Uuid,
    amount_minor: i64,
    currency: String,
    status: String,
    location_id: Option<uuid::Uuid>,
}

#[derive(FromRow)]
struct ActiveCheckoutLineRow {
    product_id: uuid::Uuid,
    product_name: String,
    product_sku: Option<String>,
    quantity: i32,
    unit_price_minor: i64,
    tax_rate_bps: i32,
}

#[derive(FromRow)]
struct ActiveAttemptRow {
    id: uuid::Uuid,
    status: String,
}

/// Recover the current user's most recent unpaid sale after a browser refresh.
/// Returns immutable server-side line snapshots and the latest payment attempt;
/// it never creates a new sale or retries a provider request.
pub async fn get_active_checkout(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<Option<ActiveCheckoutResponse>>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "active checkout transaction could not start");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let Some(sale) = sqlx::query_as::<_, ActiveCheckoutRow>(
        "SELECT id, amount_minor, currency, status, location_id FROM pos_sales \
         WHERE created_by = $1 AND status = 'unpaid' \
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(context.user_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "active checkout lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    else {
        tx.commit()
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        return Ok(Json(None));
    };

    let line_rows = sqlx::query_as::<_, ActiveCheckoutLineRow>(
        "SELECT product_id, product_name, product_sku, quantity, unit_price_minor, tax_rate_bps \
         FROM pos_sale_lines WHERE sale_id = $1 ORDER BY created_at, id",
    )
    .bind(sale.id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, sale_id = %sale.id, "active checkout lines lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let attempt = sqlx::query_as::<_, ActiveAttemptRow>(
        "SELECT id, status FROM sumup_payment_attempts \
         WHERE sale_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(sale.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, sale_id = %sale.id, "active checkout payment lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let lines = line_rows
        .into_iter()
        .map(|line| {
            Ok(ActiveCheckoutLine {
                product_id: line.product_id.to_string(),
                name: line.product_name,
                sku: line.product_sku,
                quantity: u32::try_from(line.quantity)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                unit_price_minor: line.unit_price_minor,
                tax_rate_bps: line.tax_rate_bps,
            })
        })
        .collect::<Result<Vec<_>, StatusCode>>()?;

    Ok(Json(Some(ActiveCheckoutResponse {
        sale_id: sale.id.to_string(),
        amount_minor: sale.amount_minor,
        currency: sale.currency,
        sale_status: sale.status,
        location_id: sale.location_id.map(|id| id.to_string()),
        lines,
        payment_attempt: attempt.map(|item| ActivePaymentAttempt {
            id: item.id.to_string(),
            status: item.status,
        }),
    })))
}

#[derive(Debug, Serialize)]
pub struct PaymentStartedResponse {
    pub sale_id: String,
    pub payment_attempt_id: String,
    pub status: &'static str,
    pub provider_message: &'static str,
}

/// Only a definitive client rejection can safely release the till for another attempt.
/// Timeouts, conflicts, too-early and rate-limit responses may follow provider acceptance.
fn is_definitive_checkout_rejection(error: &SumUpError) -> bool {
    matches!(
        error,
        SumUpError::Api {
            status: 400..=499,
            ..
        }
    ) && !matches!(
        error,
        SumUpError::Api {
            status: 408 | 409 | 425 | 429,
            ..
        }
    )
}

fn sumup_currency_minor_unit(currency: &str) -> Option<u8> {
    match currency {
        "CLP" => Some(0),
        "BRL" | "CHF" | "COP" | "CZK" | "DKK" | "EUR" | "GBP" | "HRK" | "HUF" | "NOK" | "PLN"
        | "RON" | "SEK" | "USD" => Some(2),
        _ => None,
    }
}

fn sumup_client() -> Result<(SumUpClient, String, String), StatusCode> {
    let api_key = std::env::var("SUMUP_API_KEY").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let affiliate_key =
        std::env::var("SUMUP_AFFILIATE_KEY").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let merchant_code =
        std::env::var("SUMUP_MERCHANT_CODE").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let reader_id =
        std::env::var("SUMUP_READER_ID").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let config = SumUpConfig::new(api_key, affiliate_key, merchant_code.clone())
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let client = SumUpClient::new(config).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok((client, merchant_code, reader_id))
}

/// Create a basic unpaid sale amount. This is the first payment-domain API;
/// product lines, tax calculation, discounts and inventory are separate work.
pub async fn create_sale(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<CreateSaleRequest>,
) -> Result<(StatusCode, Json<SaleResponse>), StatusCode> {
    if request.amount_minor == 0
        || request.currency.len() != 3
        || !request
            .currency
            .bytes()
            .all(|byte| byte.is_ascii_uppercase())
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let amount_minor = i64::try_from(request.amount_minor).map_err(|_| StatusCode::BAD_REQUEST)?;

    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "sale creation transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let sale = sqlx::query_as::<_, SaleRow>(
        "INSERT INTO pos_sales (tenant_id, amount_minor, currency, created_by) \
         VALUES ($1, $2, $3, $4) \
         RETURNING id, amount_minor, currency, status",
    )
    .bind(context.tenant_id)
    .bind(amount_minor)
    .bind(&request.currency)
    .bind(context.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "sale record could not be created");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::SaleCreated,
        AuditEntityType::Sale,
        Some(sale.id),
        serde_json::json!({
            "amount_minor": sale.amount_minor,
            "currency": sale.currency,
        }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, sale_id = %sale.id, "sale creation audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "sale creation commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok((
        StatusCode::CREATED,
        Json(SaleResponse {
            id: sale.id.to_string(),
            amount_minor: sale.amount_minor,
            currency: sale.currency,
            status: sale.status,
        }),
    ))
}

/// Start a Solo checkout for an existing unpaid sale. The API response means
/// only that SumUp accepted the request; the sale remains unpaid until callback.
pub async fn start_sumup_payment(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(sale_id): Path<uuid::Uuid>,
    Json(request): Json<StartSumUpPaymentRequest>,
) -> Result<(StatusCode, Json<PaymentStartedResponse>), StatusCode> {
    let (client, merchant_code, configured_reader) = sumup_client()?;
    if request.reader_id != configured_reader {
        return Err(StatusCode::BAD_REQUEST);
    }

    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "sale lookup transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let sale = sqlx::query_as::<_, SaleRow>(
        "SELECT id, amount_minor, currency, status FROM pos_sales WHERE id = $1 FOR UPDATE",
    )
    .bind(sale_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "sale lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;

    if sale.status != "unpaid" {
        return Err(StatusCode::CONFLICT);
    }
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "sale lookup transaction commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let minor_unit = sumup_currency_minor_unit(&sale.currency).ok_or(StatusCode::BAD_REQUEST)?;
    let public_base_url =
        std::env::var("SUMUP_PUBLIC_BASE_URL").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let client_transaction_id = uuid::Uuid::new_v4().to_string();
    let attempt = sumup::create_attempt(
        &state.db,
        NewAttempt {
            tenant_id: context.tenant_id,
            actor_user_id: context.user_id,
            sale_id: sale.id,
            reader_id: &configured_reader,
            client_transaction_id: &client_transaction_id,
            merchant_code: &merchant_code,
            amount_minor: sale.amount_minor as u64,
            currency: &sale.currency,
            public_base_url: &public_base_url,
        },
    )
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .is_some_and(|database_error| database_error.is_unique_violation())
        {
            return StatusCode::CONFLICT;
        }
        tracing::error!(%error, sale_id = %sale.id, "SumUp payment attempt could not be stored");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let checkout = CheckoutRequest {
        reader_id: configured_reader,
        client_transaction_id,
        amount: Money {
            currency: sale.currency,
            minor_unit,
            value: sale.amount_minor as u64,
        },
        return_url: attempt.return_url,
    };

    if let Err(error) = client.create_checkout(&checkout).await {
        tracing::error!(%error, sale_id = %sale.id, attempt_id = %attempt.id, "SumUp checkout initiation returned an error");
        // Only a definitive provider rejection is safe to mark failed;
        // HTTP 408/409/425/429 outcomes remain uncertain.
        // A timeout, transport error or provider 5xx may occur after the reader
        // accepted the checkout; leave it pending for reconciliation so a late
        // successful webhook is not discarded and no duplicate charge is started.
        if is_definitive_checkout_rejection(&error) {
            let mut failure_tx = state
                .db
                .begin()
                .await
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
                .bind(context.tenant_id.to_string())
                .execute(&mut *failure_tx)
                .await
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            sqlx::query(
                "UPDATE sumup_payment_attempts SET status = 'failed', \
                 failure_reason = 'SumUp definitively rejected checkout initiation', updated_at = now() \
                 WHERE id = $1 AND status = 'pending'",
            )
            .bind(attempt.id)
            .execute(&mut *failure_tx)
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            failure_tx
                .commit()
                .await
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            return Err(StatusCode::BAD_GATEWAY);
        }

        // The provider may have accepted the request before the connection
        // failed. Return the attempt ID and explicitly tell the client not to
        // retry; an operator must reconcile the provider state before another attempt.
        return Ok((
            StatusCode::ACCEPTED,
            Json(PaymentStartedResponse {
                sale_id: sale.id.to_string(),
                payment_attempt_id: attempt.id.to_string(),
                status: "pending_reconciliation",
                provider_message: "Checkout outcome is uncertain; do not retry until the provider status is reconciled",
            }),
        ));
    }

    Ok((
        StatusCode::ACCEPTED,
        Json(PaymentStartedResponse {
            sale_id: sale.id.to_string(),
            payment_attempt_id: attempt.id.to_string(),
            status: "pending",
            provider_message: "Reader checkout accepted; awaiting final payment result",
        }),
    ))
}

/// Read the current sale state after asynchronous payment processing.
pub async fn get_sale(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(sale_id): Path<uuid::Uuid>,
) -> Result<Json<SaleResponse>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "sale read transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let sale = sqlx::query_as::<_, SaleRow>(
        "SELECT id, amount_minor, currency, status FROM pos_sales WHERE id = $1",
    )
    .bind(sale_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "sale read failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "sale read transaction commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(Json(SaleResponse {
        id: sale.id.to_string(),
        amount_minor: sale.amount_minor,
        currency: sale.currency,
        status: sale.status,
    }))
}

#[cfg(test)]
mod tests {
    use super::{is_definitive_checkout_rejection, sumup_currency_minor_unit};
    use tomos_sumup_bridge::SumUpError;

    #[test]
    fn ambiguous_provider_responses_must_not_release_checkout_for_retry() {
        for status in [408, 409, 425, 429, 500, 502, 503, 504] {
            let error = SumUpError::Api {
                status,
                body: String::new(),
            };
            assert!(
                !is_definitive_checkout_rejection(&error),
                "HTTP {status} is uncertain"
            );
        }
    }

    #[test]
    fn definitive_provider_rejections_can_fail_checkout_attempt() {
        for status in [400, 401, 403, 404, 422] {
            let error = SumUpError::Api {
                status,
                body: String::new(),
            };
            assert!(
                is_definitive_checkout_rejection(&error),
                "HTTP {status} is definitive"
            );
        }
        assert!(!is_definitive_checkout_rejection(
            &SumUpError::InvalidRequest("invalid".into())
        ));
    }

    #[test]
    fn supported_sumup_currencies_use_their_minor_unit_exponent() {
        assert_eq!(sumup_currency_minor_unit("GBP"), Some(2));
        assert_eq!(sumup_currency_minor_unit("EUR"), Some(2));
        assert_eq!(sumup_currency_minor_unit("CLP"), Some(0));
        assert_eq!(sumup_currency_minor_unit("XYZ"), None);
    }
}
