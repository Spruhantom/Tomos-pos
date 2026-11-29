use axum::{
    extract::{Extension, Query, State},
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
pub struct ReceiveStockRequest {
    pub location_id: String,
    pub product_id: String,
    pub quantity: String,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TransferStockRequest {
    pub source_location_id: String,
    pub destination_location_id: String,
    pub product_id: String,
    pub quantity: String,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BalanceQuery {
    pub location_id: String,
}

#[derive(Debug, Serialize)]
pub struct MovementResponse {
    pub movement_id: String,
    pub movement_type: String,
    pub quantity_delta: String,
}

#[derive(Debug, Serialize)]
pub struct TransferResponse {
    pub transfer_id: String,
    pub source_movement_id: String,
    pub destination_movement_id: String,
    pub quantity: String,
}

#[derive(Debug, Serialize)]
pub struct StockBalance {
    pub product_id: String,
    pub product_name: String,
    pub sku: Option<String>,
    pub quantity: String,
}

#[derive(FromRow)]
struct BalanceRow {
    product_id: uuid::Uuid,
    product_name: String,
    sku: Option<String>,
    quantity: String,
}

fn valid_positive_quantity(value: &str) -> bool {
    let mut parts = value.split('.');
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next();
    let valid = !whole.is_empty()
        && whole.len() <= 15
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && fraction.is_none_or(|digits| {
            !digits.is_empty()
                && digits.len() <= 3
                && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
        && parts.next().is_none();
    valid && value.parse::<f64>().is_ok_and(|quantity| quantity > 0.0)
}

async fn lock_active_product(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: uuid::Uuid,
    product_id: uuid::Uuid,
) -> Result<(), StatusCode> {
    let product = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT id FROM pos_products WHERE tenant_id = $1 AND id = $2 AND is_active = TRUE FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(product_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "inventory product lock failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    product.map(|_| ()).ok_or(StatusCode::NOT_FOUND)
}

async fn ensure_active_location(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: uuid::Uuid,
    location_id: uuid::Uuid,
) -> Result<(), StatusCode> {
    let location = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT id FROM business_locations WHERE tenant_id = $1 AND id = $2 AND is_active = TRUE",
    )
    .bind(tenant_id)
    .bind(location_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "inventory location lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    location.map(|_| ()).ok_or(StatusCode::NOT_FOUND)
}

pub async fn receive_stock(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<ReceiveStockRequest>,
) -> Result<(StatusCode, Json<MovementResponse>), StatusCode> {
    if !valid_positive_quantity(&request.quantity)
        || request.note.as_ref().is_some_and(|note| note.len() > 500)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let location_id =
        uuid::Uuid::parse_str(&request.location_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let product_id =
        uuid::Uuid::parse_str(&request.product_id).map_err(|_| StatusCode::BAD_REQUEST)?;

    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "stock receipt transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    lock_active_product(&mut tx, context.tenant_id, product_id).await?;
    ensure_active_location(&mut tx, context.tenant_id, location_id).await?;

    let movement_id = sqlx::query_scalar::<_, uuid::Uuid>(
        "INSERT INTO pos_stock_movements          (tenant_id, location_id, product_id, movement_type, quantity_delta, reference_type, note, created_by)          VALUES ($1, $2, $3, 'received', $4::numeric, 'goods_receipt', $5, $6) RETURNING id",
    )
    .bind(context.tenant_id)
    .bind(location_id)
    .bind(product_id)
    .bind(&request.quantity)
    .bind(request.note.as_deref())
    .bind(context.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock receipt movement insert failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::StockMovementRecorded,
        AuditEntityType::StockMovement,
        Some(movement_id),
        serde_json::json!({
            "movement_type": "received",
            "location_id": location_id,
            "product_id": product_id,
            "quantity": request.quantity
        }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock receipt audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "stock receipt commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok((
        StatusCode::CREATED,
        Json(MovementResponse {
            movement_id: movement_id.to_string(),
            movement_type: "received".to_string(),
            quantity_delta: request.quantity,
        }),
    ))
}

pub async fn transfer_stock(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<TransferStockRequest>,
) -> Result<(StatusCode, Json<TransferResponse>), StatusCode> {
    if !valid_positive_quantity(&request.quantity)
        || request.note.as_ref().is_some_and(|note| note.len() > 500)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let source_id =
        uuid::Uuid::parse_str(&request.source_location_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let destination_id = uuid::Uuid::parse_str(&request.destination_location_id)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let product_id =
        uuid::Uuid::parse_str(&request.product_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    if source_id == destination_id {
        return Err(StatusCode::BAD_REQUEST);
    }

    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "stock transfer transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    lock_active_product(&mut tx, context.tenant_id, product_id).await?;
    ensure_active_location(&mut tx, context.tenant_id, source_id).await?;
    ensure_active_location(&mut tx, context.tenant_id, destination_id).await?;

    let sufficient = sqlx::query_scalar::<_, bool>(
        "SELECT COALESCE(SUM(quantity_delta), 0) >= $4::numeric          FROM pos_stock_movements          WHERE tenant_id = $1 AND location_id = $2 AND product_id = $3",
    )
    .bind(context.tenant_id)
    .bind(source_id)
    .bind(product_id)
    .bind(&request.quantity)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock transfer balance check failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if !sufficient {
        return Err(StatusCode::CONFLICT);
    }

    let transfer_id = uuid::Uuid::new_v4();
    let source_movement_id = sqlx::query_scalar::<_, uuid::Uuid>(
        "INSERT INTO pos_stock_movements          (tenant_id, location_id, product_id, movement_type, quantity_delta, reference_type, reference_id, note, created_by)          VALUES ($1, $2, $3, 'transfer_out', -($4::numeric), 'stock_transfer', $5, $6, $7) RETURNING id",
    )
    .bind(context.tenant_id)
    .bind(source_id)
    .bind(product_id)
    .bind(&request.quantity)
    .bind(transfer_id)
    .bind(request.note.as_deref())
    .bind(context.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock transfer source movement insert failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let destination_movement_id = sqlx::query_scalar::<_, uuid::Uuid>(
        "INSERT INTO pos_stock_movements          (tenant_id, location_id, product_id, movement_type, quantity_delta, reference_type, reference_id, note, created_by)          VALUES ($1, $2, $3, 'transfer_in', $4::numeric, 'stock_transfer', $5, $6, $7) RETURNING id",
    )
    .bind(context.tenant_id)
    .bind(destination_id)
    .bind(product_id)
    .bind(&request.quantity)
    .bind(transfer_id)
    .bind(request.note.as_deref())
    .bind(context.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock transfer destination movement insert failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::StockTransferred,
        AuditEntityType::StockMovement,
        Some(transfer_id),
        serde_json::json!({
            "product_id": product_id,
            "source_location_id": source_id,
            "destination_location_id": destination_id,
            "quantity": request.quantity,
            "source_movement_id": source_movement_id,
            "destination_movement_id": destination_movement_id
        }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock transfer audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "stock transfer commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok((
        StatusCode::CREATED,
        Json(TransferResponse {
            transfer_id: transfer_id.to_string(),
            source_movement_id: source_movement_id.to_string(),
            destination_movement_id: destination_movement_id.to_string(),
            quantity: request.quantity,
        }),
    ))
}

pub async fn get_balances(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Query(query): Query<BalanceQuery>,
) -> Result<Json<Vec<StockBalance>>, StatusCode> {
    let location_id =
        uuid::Uuid::parse_str(&query.location_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "stock balance transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    ensure_active_location(&mut tx, context.tenant_id, location_id).await?;

    let rows = sqlx::query_as::<_, BalanceRow>(
        "SELECT p.id AS product_id, p.name AS product_name, p.sku,          COALESCE(SUM(m.quantity_delta), 0)::text AS quantity          FROM pos_products p LEFT JOIN pos_stock_movements m            ON m.tenant_id = p.tenant_id AND m.product_id = p.id AND m.location_id = $2          WHERE p.tenant_id = $1 AND p.is_active = TRUE          GROUP BY p.id, p.name, p.sku ORDER BY lower(p.name), p.id",
    )
    .bind(context.tenant_id)
    .bind(location_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock balance query failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "stock balance commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(Json(
        rows.into_iter()
            .map(|row| StockBalance {
                product_id: row.product_id.to_string(),
                product_name: row.product_name,
                sku: row.sku,
                quantity: row.quantity,
            })
            .collect(),
    ))
}

#[derive(FromRow)]
struct SaleStockLine {
    product_id: uuid::Uuid,
    quantity: i32,
}

/// Deplete stock only after a sale has been successfully settled. The caller
/// must invoke this inside the same transaction as the unpaid -> paid update.
/// A sale without a selected location is a legacy amount-only sale and has no
/// inventory movements to post.
pub(crate) async fn record_sale_movements(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: uuid::Uuid,
    sale_id: uuid::Uuid,
) -> Result<(), sqlx::Error> {
    let location_id = sqlx::query_scalar::<_, Option<uuid::Uuid>>(
        "SELECT location_id FROM pos_sales WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant_id)
    .bind(sale_id)
    .fetch_one(&mut **tx)
    .await?;
    let Some(location_id) = location_id else {
        return Ok(());
    };

    let lines = sqlx::query_as::<_, SaleStockLine>(
        "SELECT product_id, SUM(quantity)::integer AS quantity
         FROM pos_sale_lines
         WHERE tenant_id = $1 AND sale_id = $2
         GROUP BY product_id ORDER BY product_id",
    )
    .bind(tenant_id)
    .bind(sale_id)
    .fetch_all(&mut **tx)
    .await?;

    // Lock products in a stable order so concurrent sales and transfers cannot
    // interleave ledger writes for the same product in inconsistent order.
    let product_ids: Vec<uuid::Uuid> = lines.iter().map(|line| line.product_id).collect();
    if !product_ids.is_empty() {
        let locked: Vec<uuid::Uuid> = sqlx::query_scalar(
            "SELECT id FROM pos_products
             WHERE tenant_id = $1 AND id = ANY($2)
             ORDER BY id FOR UPDATE",
        )
        .bind(tenant_id)
        .bind(&product_ids)
        .fetch_all(&mut **tx)
        .await?;
        if locked.len() != product_ids.len() {
            return Err(sqlx::Error::RowNotFound);
        }
    }

    for line in lines {
        if line.quantity <= 0 {
            return Err(sqlx::Error::Protocol(
                "sale line quantity must be positive".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO pos_stock_movements
             (tenant_id, location_id, product_id, movement_type, quantity_delta,
              reference_type, reference_id, note, created_by)
             SELECT $1, $2, $3, 'sold', -$4::numeric, 'sale', $5,
                    'Stock deducted for completed sale', created_by
             FROM pos_sales WHERE tenant_id = $1 AND id = $5",
        )
        .bind(tenant_id)
        .bind(location_id)
        .bind(line.product_id)
        .bind(line.quantity)
        .bind(sale_id)
        .execute(&mut **tx)
        .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::valid_positive_quantity;

    #[test]
    fn inventory_movement_quantities_must_be_positive_and_have_at_most_three_decimals() {
        assert!(valid_positive_quantity("1"));
        assert!(valid_positive_quantity("12.125"));
        assert!(!valid_positive_quantity("0"));
        assert!(!valid_positive_quantity("0.000"));
        assert!(!valid_positive_quantity("-1"));
        assert!(!valid_positive_quantity("1.1234"));
        assert!(!valid_positive_quantity("1."));
        assert!(!valid_positive_quantity("1.2.3"));
        assert!(!valid_positive_quantity("1234567890123456"));
    }
}
