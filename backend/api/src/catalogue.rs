use axum::{
    extract::{Extension, Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::{
    audit::{self, AuditEntityType, AuditEventType},
    auth::{self, AuthContext, AuthState},
};

#[derive(Debug, Deserialize)]
pub struct CreateProductRequest {
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub unit_price_minor: u64,
    pub currency: String,
    pub tax_rate_bps: u32,
}

#[derive(Debug, Serialize)]
pub struct ProductResponse {
    pub id: String,
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub unit_price_minor: i64,
    pub currency: String,
    pub tax_rate_bps: i32,
    pub is_active: bool,
}

#[derive(FromRow)]
struct ProductRow {
    id: uuid::Uuid,
    sku: Option<String>,
    barcode: Option<String>,
    name: String,
    description: Option<String>,
    unit_price_minor: i64,
    currency: String,
    tax_rate_bps: i32,
    is_active: bool,
}

impl From<ProductRow> for ProductResponse {
    fn from(product: ProductRow) -> Self {
        Self {
            id: product.id.to_string(),
            sku: product.sku,
            barcode: product.barcode,
            name: product.name,
            description: product.description,
            unit_price_minor: product.unit_price_minor,
            currency: product.currency,
            tax_rate_bps: product.tax_rate_bps,
            is_active: product.is_active,
        }
    }
}

fn clean_optional(value: Option<String>, max_len: usize) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| value.chars().take(max_len).collect())
}

#[derive(Debug, Deserialize)]
pub struct ProductSearch {
    pub q: Option<String>,
}

pub async fn list_products(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Query(search): Query<ProductSearch>,
) -> Result<Json<Vec<ProductResponse>>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "product catalogue transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let search_term = search
        .q
        .map(|value| value.trim().chars().take(100).collect::<String>())
        .filter(|value| !value.is_empty());
    let products = sqlx::query_as::<_, ProductRow>(
        "SELECT id, sku, barcode, name, description, unit_price_minor, currency, \
         tax_rate_bps, is_active FROM pos_products WHERE is_active = TRUE \
         AND ($1::text IS NULL OR name ILIKE '%' || $1 || '%' \
              OR COALESCE(sku, '') ILIKE '%' || $1 || '%' OR barcode = $1) \
         ORDER BY lower(name), id LIMIT 200",
    )
    .bind(search_term)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "product catalogue lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "product catalogue transaction commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(Json(products.into_iter().map(Into::into).collect()))
}

async fn ensure_catalogue_manage(
    state: &AuthState,
    context: &AuthContext,
) -> Result<(), StatusCode> {
    let mut tx = auth::begin_tenant_transaction(state, context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "catalogue permission transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let permitted: bool = sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT 1 FROM membership_roles mr
           JOIN role_permissions rp ON rp.tenant_id = mr.tenant_id AND rp.role_id = mr.role_id
           JOIN permissions p ON p.id = rp.permission_id
           WHERE mr.tenant_id = $1 AND mr.membership_id = $2
             AND p.permission_key = 'catalogue.manage'
         )",
    )
    .bind(context.tenant_id)
    .bind(context.membership_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "catalogue permission lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "catalogue permission transaction commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if !permitted {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

pub async fn create_product(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<CreateProductRequest>,
) -> Result<(StatusCode, Json<ProductResponse>), StatusCode> {
    ensure_catalogue_manage(&state, &context).await?;
    let name = request.name.trim();
    if name.is_empty()
        || name.chars().count() > 160
        || request.currency.len() != 3
        || !request
            .currency
            .bytes()
            .all(|byte| byte.is_ascii_uppercase())
        || request.tax_rate_bps > 10_000
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let unit_price_minor =
        i64::try_from(request.unit_price_minor).map_err(|_| StatusCode::BAD_REQUEST)?;
    let sku = clean_optional(request.sku, 64);
    let barcode = clean_optional(request.barcode, 64);
    let description = clean_optional(request.description, 1000);

    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "product creation transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let product = sqlx::query_as::<_, ProductRow>(
        "INSERT INTO pos_products \
         (tenant_id, sku, barcode, name, description, unit_price_minor, currency, tax_rate_bps, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         RETURNING id, sku, barcode, name, description, unit_price_minor, currency, tax_rate_bps, is_active",
    )
    .bind(context.tenant_id)
    .bind(&sku)
    .bind(&barcode)
    .bind(name)
    .bind(&description)
    .bind(unit_price_minor)
    .bind(&request.currency)
    .bind(request.tax_rate_bps as i32)
    .bind(context.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .is_some_and(|database_error| database_error.is_unique_violation())
        {
            return StatusCode::CONFLICT;
        }
        tracing::error!(%error, "product record could not be created");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::ProductCreated,
        AuditEntityType::Product,
        Some(product.id),
        serde_json::json!({
            "sku": &product.sku,
            "name": &product.name,
            "unit_price_minor": product.unit_price_minor,
            "currency": &product.currency,
        }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "product creation audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "product creation commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok((StatusCode::CREATED, Json(product.into())))
}

#[derive(Debug, Deserialize)]
pub struct UpdateProductRequest {
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub unit_price_minor: u64,
    pub currency: String,
    pub tax_rate_bps: u32,
}

fn validate_product_fields(
    name: &str,
    currency: &str,
    tax_rate_bps: u32,
    unit_price_minor: u64,
) -> Result<i64, StatusCode> {
    if name.trim().is_empty()
        || name.trim().chars().count() > 160
        || currency.len() != 3
        || !currency.bytes().all(|byte| byte.is_ascii_uppercase())
        || tax_rate_bps > 10_000
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    i64::try_from(unit_price_minor).map_err(|_| StatusCode::BAD_REQUEST)
}

pub async fn update_product(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(product_id): Path<uuid::Uuid>,
    Json(request): Json<UpdateProductRequest>,
) -> Result<Json<ProductResponse>, StatusCode> {
    ensure_catalogue_manage(&state, &context).await?;
    let unit_price_minor = validate_product_fields(
        &request.name,
        &request.currency,
        request.tax_rate_bps,
        request.unit_price_minor,
    )?;
    let name = request.name.trim().to_string();
    let sku = clean_optional(request.sku, 64);
    let barcode = clean_optional(request.barcode, 64);
    let description = clean_optional(request.description, 1000);

    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "product update transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let product = sqlx::query_as::<_, ProductRow>(
        r#"UPDATE pos_products
           SET sku = $3, barcode = $4, name = $5, description = $6,
               unit_price_minor = $7, currency = $8, tax_rate_bps = $9, updated_at = now()
           WHERE tenant_id = $1 AND id = $2 AND is_active = TRUE
           RETURNING id, sku, barcode, name, description, unit_price_minor, currency, tax_rate_bps, is_active"#,
    )
    .bind(context.tenant_id)
    .bind(product_id)
    .bind(&sku)
    .bind(&barcode)
    .bind(&name)
    .bind(&description)
    .bind(unit_price_minor)
    .bind(&request.currency)
    .bind(request.tax_rate_bps as i32)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .is_some_and(|database_error| database_error.is_unique_violation())
        {
            return StatusCode::CONFLICT;
        }
        tracing::error!(%error, "product record could not be updated");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;

    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::ProductUpdated,
        AuditEntityType::Product,
        Some(product_id),
        serde_json::json!({
            "sku": &product.sku,
            "barcode": &product.barcode,
            "name": &product.name,
            "unit_price_minor": product.unit_price_minor,
            "currency": &product.currency,
            "tax_rate_bps": product.tax_rate_bps,
        }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "product update audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "product update commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(Json(product.into()))
}

pub async fn archive_product(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(product_id): Path<uuid::Uuid>,
) -> Result<StatusCode, StatusCode> {
    ensure_catalogue_manage(&state, &context).await?;
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "product archive transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let archived = sqlx::query_scalar::<_, uuid::Uuid>(
        r#"UPDATE pos_products
           SET is_active = FALSE, updated_at = now()
           WHERE tenant_id = $1 AND id = $2 AND is_active = TRUE
           RETURNING id"#,
    )
    .bind(context.tenant_id)
    .bind(product_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "product archive failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .is_some();

    if !archived {
        return Err(StatusCode::NOT_FOUND);
    }

    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::ProductArchived,
        AuditEntityType::Product,
        Some(product_id),
        serde_json::json!({ "is_active": false }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "product archive audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "product archive commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::validate_product_fields;
    use axum::http::StatusCode;

    #[test]
    fn product_fields_accept_valid_gbp_values() {
        assert_eq!(
            validate_product_fields("USB cable", "GBP", 2_000, 1299),
            Ok(1299)
        );
    }

    #[test]
    fn product_fields_reject_invalid_name_currency_and_tax() {
        assert_eq!(
            validate_product_fields("   ", "GBP", 0, 100),
            Err(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            validate_product_fields("Product", "gbp", 0, 100),
            Err(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            validate_product_fields("Product", "GBP", 10_001, 100),
            Err(StatusCode::BAD_REQUEST)
        );
    }

    #[test]
    fn product_fields_reject_prices_outside_database_range() {
        assert_eq!(
            validate_product_fields("Product", "GBP", 0, u64::MAX),
            Err(StatusCode::BAD_REQUEST)
        );
    }
}
