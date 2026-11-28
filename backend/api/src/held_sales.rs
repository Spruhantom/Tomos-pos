use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::{
    audit::{self, AuditEntityType, AuditEventType},
    auth::{self, AuthContext, AuthState},
    basket::{calculate_amounts, BasketLineRequest},
};

const MAX_LINES: usize = 100;
const MAX_TITLE_CHARS: usize = 120;

#[derive(Debug, Deserialize)]
pub struct SaveHeldSaleRequest {
    #[serde(default)]
    pub title: String,
    pub lines: Vec<BasketLineRequest>,
}

#[derive(Debug, Serialize)]
pub struct HeldSaleLine {
    pub product_id: String,
    pub name: String,
    pub sku: Option<String>,
    pub quantity: u32,
    pub unit_price_minor: i64,
    pub tax_rate_bps: i32,
    pub net_minor: i64,
    pub tax_minor: i64,
    pub gross_minor: i64,
}

#[derive(Debug, Serialize)]
pub struct HeldSale {
    pub id: String,
    pub title: String,
    pub currency: String,
    pub net_minor: i64,
    pub tax_minor: i64,
    pub amount_minor: i64,
    pub line_count: usize,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub lines: Vec<HeldSaleLine>,
}

#[derive(FromRow)]
struct Product {
    id: uuid::Uuid,
    sku: Option<String>,
    name: String,
    unit_price_minor: i64,
    currency: String,
    tax_rate_bps: i32,
    is_active: bool,
}

#[derive(FromRow)]
struct HeldSaleRow {
    id: uuid::Uuid,
    title: String,
    currency: String,
    net_minor: i64,
    tax_minor: i64,
    amount_minor: i64,
    updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(FromRow)]
struct HeldSaleLineRow {
    product_id: uuid::Uuid,
    product_name: String,
    product_sku: Option<String>,
    quantity: i32,
    unit_price_minor: i64,
    tax_rate_bps: i32,
    net_minor: i64,
    tax_minor: i64,
    gross_minor: i64,
}

fn validate_title(title: &str) -> Result<(), StatusCode> {
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(())
}

async fn load_lines(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    requests: &[BasketLineRequest],
) -> Result<(String, i64, i64, i64, Vec<HeldSaleLine>), StatusCode> {
    if requests.is_empty() || requests.len() > MAX_LINES {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut currency: Option<String> = None;
    let mut net_total = 0_i64;
    let mut tax_total = 0_i64;
    let mut gross_total = 0_i64;
    let mut lines = Vec::with_capacity(requests.len());

    for requested in requests {
        if requested.quantity == 0 || requested.quantity > 10_000 {
            return Err(StatusCode::BAD_REQUEST);
        }
        let product = sqlx::query_as::<_, Product>(
            "SELECT id, sku, name, unit_price_minor, currency, tax_rate_bps, is_active \
             FROM pos_products WHERE id = $1 FOR SHARE",
        )
        .bind(requested.product_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| {
            tracing::error!(%error, "held sale product lookup failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .ok_or(StatusCode::BAD_REQUEST)?;
        if !product.is_active {
            return Err(StatusCode::CONFLICT);
        }
        if currency
            .as_ref()
            .is_some_and(|value| value != &product.currency)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        currency.get_or_insert_with(|| product.currency.clone());
        let amounts = calculate_amounts(
            product.unit_price_minor,
            requested.quantity,
            product.tax_rate_bps,
        )?;
        net_total = net_total
            .checked_add(amounts.net_minor)
            .ok_or(StatusCode::BAD_REQUEST)?;
        tax_total = tax_total
            .checked_add(amounts.tax_minor)
            .ok_or(StatusCode::BAD_REQUEST)?;
        gross_total = gross_total
            .checked_add(amounts.gross_minor)
            .ok_or(StatusCode::BAD_REQUEST)?;
        lines.push(HeldSaleLine {
            product_id: product.id.to_string(),
            name: product.name,
            sku: product.sku,
            quantity: requested.quantity,
            unit_price_minor: product.unit_price_minor,
            tax_rate_bps: product.tax_rate_bps,
            net_minor: amounts.net_minor,
            tax_minor: amounts.tax_minor,
            gross_minor: amounts.gross_minor,
        });
    }
    if gross_total <= 0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok((
        currency.ok_or(StatusCode::BAD_REQUEST)?,
        net_total,
        tax_total,
        gross_total,
        lines,
    ))
}

async fn insert_lines(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: uuid::Uuid,
    held_sale_id: uuid::Uuid,
    lines: &[HeldSaleLine],
) -> Result<(), StatusCode> {
    for line in lines {
        let product_id = uuid::Uuid::parse_str(&line.product_id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        sqlx::query(
            "INSERT INTO pos_held_sale_lines \
             (tenant_id, held_sale_id, product_id, product_name, product_sku, quantity, \
              unit_price_minor, tax_rate_bps, net_minor, tax_minor, gross_minor) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(tenant_id)
        .bind(held_sale_id)
        .bind(product_id)
        .bind(&line.name)
        .bind(&line.sku)
        .bind(i32::try_from(line.quantity).map_err(|_| StatusCode::BAD_REQUEST)?)
        .bind(line.unit_price_minor)
        .bind(line.tax_rate_bps)
        .bind(line.net_minor)
        .bind(line.tax_minor)
        .bind(line.gross_minor)
        .execute(&mut **tx)
        .await
        .map_err(|error| {
            tracing::error!(%error, held_sale_id = %held_sale_id, "held sale line insert failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    }
    Ok(())
}

async fn read_lines(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: uuid::Uuid,
    held_sale_id: uuid::Uuid,
) -> Result<Vec<HeldSaleLine>, StatusCode> {
    let rows = sqlx::query_as::<_, HeldSaleLineRow>(
        "SELECT product_id, product_name, product_sku, quantity, unit_price_minor, \
         tax_rate_bps, net_minor, tax_minor, gross_minor \
         FROM pos_held_sale_lines WHERE tenant_id = $1 AND held_sale_id = $2 ORDER BY created_at, id",
    )
    .bind(tenant_id)
    .bind(held_sale_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "held sale lines could not be loaded");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    rows.into_iter()
        .map(|row| {
            Ok(HeldSaleLine {
                product_id: row.product_id.to_string(),
                name: row.product_name,
                sku: row.product_sku,
                quantity: u32::try_from(row.quantity)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                unit_price_minor: row.unit_price_minor,
                tax_rate_bps: row.tax_rate_bps,
                net_minor: row.net_minor,
                tax_minor: row.tax_minor,
                gross_minor: row.gross_minor,
            })
        })
        .collect()
}

pub async fn save_held_sale(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<SaveHeldSaleRequest>,
) -> Result<(StatusCode, Json<HeldSale>), StatusCode> {
    validate_title(&request.title)?;
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "held sale transaction could not start");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let (currency, net, tax, gross, lines) = load_lines(&mut tx, &request.lines).await?;
    let id: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO pos_held_sales (tenant_id, title, currency, net_minor, tax_minor, amount_minor, created_by, updated_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $7) RETURNING id",
    )
    .bind(context.tenant_id)
    .bind(request.title.trim())
    .bind(&currency)
    .bind(net)
    .bind(tax)
    .bind(gross)
    .bind(context.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "held sale could not be saved");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    insert_lines(&mut tx, context.tenant_id, id, &lines).await?;
    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::HeldSaleSaved,
        AuditEntityType::HeldSale,
        Some(id),
        serde_json::json!({
            "title": request.title.trim(),
            "amount_minor": gross,
            "currency": currency,
            "line_count": lines.len(),
        }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, held_sale_id = %id, "held sale audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "held sale save commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok((
        StatusCode::CREATED,
        Json(HeldSale {
            id: id.to_string(),
            title: request.title.trim().to_string(),
            currency,
            net_minor: net,
            tax_minor: tax,
            amount_minor: gross,
            line_count: lines.len(),
            updated_at: chrono::Utc::now(),
            lines,
        }),
    ))
}

pub async fn list_held_sales(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<Vec<HeldSale>>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rows = sqlx::query_as::<_, HeldSaleRow>(
        "SELECT id, title, currency, net_minor, tax_minor, amount_minor, updated_at \
         FROM pos_held_sales ORDER BY updated_at DESC LIMIT 100",
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "held sales could not be listed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let mut result = Vec::with_capacity(rows.len());
    for row in rows {
        let lines = read_lines(&mut tx, context.tenant_id, row.id).await?;
        result.push(HeldSale {
            id: row.id.to_string(),
            title: row.title,
            currency: row.currency,
            net_minor: row.net_minor,
            tax_minor: row.tax_minor,
            amount_minor: row.amount_minor,
            line_count: lines.len(),
            updated_at: row.updated_at,
            lines,
        });
    }
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(result))
}

pub async fn update_held_sale(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(held_sale_id): Path<uuid::Uuid>,
    Json(request): Json<SaveHeldSaleRequest>,
) -> Result<Json<HeldSale>, StatusCode> {
    validate_title(&request.title)?;
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "held sale update transaction could not start");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let existing: Option<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM pos_held_sales WHERE id = $1 FOR UPDATE")
            .bind(held_sale_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|error| {
                tracing::error!(%error, "held sale update lookup failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
    let id = existing.ok_or(StatusCode::NOT_FOUND)?;
    let (currency, net, tax, gross, lines) = load_lines(&mut tx, &request.lines).await?;
    sqlx::query(
        "UPDATE pos_held_sales SET title = $2, currency = $3, net_minor = $4, tax_minor = $5, \
         amount_minor = $6, updated_by = $7, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(request.title.trim())
    .bind(&currency)
    .bind(net)
    .bind(tax)
    .bind(gross)
    .bind(context.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, held_sale_id = %id, "held sale header update failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    sqlx::query("DELETE FROM pos_held_sale_lines WHERE held_sale_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            tracing::error!(%error, held_sale_id = %id, "old held sale lines could not be replaced");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    insert_lines(&mut tx, context.tenant_id, id, &lines).await?;
    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::HeldSaleSaved,
        AuditEntityType::HeldSale,
        Some(id),
        serde_json::json!({
            "title": request.title.trim(),
            "amount_minor": gross,
            "currency": currency,
            "line_count": lines.len(),
            "updated": true,
        }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, held_sale_id = %id, "held sale update audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let updated_at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT updated_at FROM pos_held_sales WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(HeldSale {
        id: id.to_string(),
        title: request.title.trim().to_string(),
        currency,
        net_minor: net,
        tax_minor: tax,
        amount_minor: gross,
        line_count: lines.len(),
        updated_at,
        lines,
    }))
}

pub async fn get_held_sale(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(held_sale_id): Path<uuid::Uuid>,
) -> Result<Json<HeldSale>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let row = sqlx::query_as::<_, HeldSaleRow>(
        "SELECT id, title, currency, net_minor, tax_minor, amount_minor, updated_at \
         FROM pos_held_sales WHERE id = $1",
    )
    .bind(held_sale_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "held sale lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;
    let lines = read_lines(&mut tx, context.tenant_id, row.id).await?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(HeldSale {
        id: row.id.to_string(),
        title: row.title,
        currency: row.currency,
        net_minor: row.net_minor,
        tax_minor: row.tax_minor,
        amount_minor: row.amount_minor,
        line_count: lines.len(),
        updated_at: row.updated_at,
        lines,
    }))
}

pub async fn delete_held_sale(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(held_sale_id): Path<uuid::Uuid>,
) -> Result<StatusCode, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let title: String =
        sqlx::query_scalar("SELECT title FROM pos_held_sales WHERE id = $1 FOR UPDATE")
            .bind(held_sale_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|error| {
                tracing::error!(%error, "held sale lookup before deletion failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
            .ok_or(StatusCode::NOT_FOUND)?;
    sqlx::query("DELETE FROM pos_held_sales WHERE id = $1")
        .bind(held_sale_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            tracing::error!(%error, "held sale deletion failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::HeldSaleDeleted,
        AuditEntityType::HeldSale,
        Some(held_sale_id),
        serde_json::json!({ "title": title }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, held_sale_id = %held_sale_id, "held sale deletion audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}
