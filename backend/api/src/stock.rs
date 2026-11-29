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
};

#[derive(Debug, Deserialize)]
pub struct CreateCountRequest {
    pub location_id: String,
}

#[derive(Debug, Deserialize)]
pub struct CountLineInput {
    pub product_id: String,
    pub counted_quantity: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateCountLinesRequest {
    pub lines: Vec<CountLineInput>,
}

#[derive(Debug, Serialize)]
pub struct StockCountLineResponse {
    pub product_id: String,
    pub product_name: String,
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub expected_quantity: String,
    pub counted_quantity: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StockCountResponse {
    pub id: String,
    pub location_id: String,
    pub status: String,
    pub lines: Vec<StockCountLineResponse>,
}

#[derive(FromRow)]
struct CountRow {
    id: uuid::Uuid,
    location_id: uuid::Uuid,
    status: String,
}

#[derive(FromRow)]
struct CountLineRow {
    product_id: uuid::Uuid,
    product_name: String,
    sku: Option<String>,
    barcode: Option<String>,
    expected_quantity: String,
    counted_quantity: Option<String>,
}

fn valid_quantity(value: &str) -> bool {
    let mut parts = value.split('.');
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next();
    !whole.is_empty()
        && whole.len() <= 15
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && fraction.map_or(true, |digits| {
            !digits.is_empty()
                && digits.len() <= 3
                && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
        && parts.next().is_none()
}

async fn load_count(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: uuid::Uuid,
    count_id: uuid::Uuid,
) -> Result<StockCountResponse, StatusCode> {
    let count = sqlx::query_as::<_, CountRow>(
        "SELECT id, location_id, status FROM pos_stock_counts WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant_id)
    .bind(count_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;

    let lines = sqlx::query_as::<_, CountLineRow>(
        "SELECT l.product_id, p.name AS product_name, p.sku, p.barcode, \
         l.expected_quantity::text AS expected_quantity, l.counted_quantity::text AS counted_quantity \
         FROM pos_stock_count_lines l JOIN pos_products p \
           ON p.tenant_id = l.tenant_id AND p.id = l.product_id \
         WHERE l.tenant_id = $1 AND l.count_id = $2 ORDER BY lower(p.name), p.id",
    )
    .bind(tenant_id)
    .bind(count_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count lines lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(StockCountResponse {
        id: count.id.to_string(),
        location_id: count.location_id.to_string(),
        status: count.status,
        lines: lines
            .into_iter()
            .map(|line| StockCountLineResponse {
                product_id: line.product_id.to_string(),
                product_name: line.product_name,
                sku: line.sku,
                barcode: line.barcode,
                expected_quantity: line.expected_quantity,
                counted_quantity: line.counted_quantity,
            })
            .collect(),
    })
}

pub async fn create_count(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Json(request): Json<CreateCountRequest>,
) -> Result<(StatusCode, Json<StockCountResponse>), StatusCode> {
    let location_id =
        uuid::Uuid::parse_str(&request.location_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "stock count transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let count_id = sqlx::query_scalar::<_, uuid::Uuid>(
        "INSERT INTO pos_stock_counts (tenant_id, location_id, started_by) \
         SELECT $1, id, $3 FROM business_locations WHERE tenant_id = $1 AND id = $2 AND is_active = TRUE \
         RETURNING id",
    )
    .bind(context.tenant_id)
    .bind(location_id)
    .bind(context.user_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count could not be started");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;

    sqlx::query(
        "INSERT INTO pos_stock_count_lines (tenant_id, count_id, product_id, expected_quantity) \
         SELECT p.tenant_id, $2, p.id, COALESCE(SUM(m.quantity_delta), 0) \
         FROM pos_products p LEFT JOIN pos_stock_movements m \
           ON m.tenant_id = p.tenant_id AND m.product_id = p.id AND m.location_id = $3 \
         WHERE p.tenant_id = $1 AND p.is_active = TRUE GROUP BY p.tenant_id, p.id",
    )
    .bind(context.tenant_id)
    .bind(count_id)
    .bind(location_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count snapshot could not be created");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::StockCountStarted,
        AuditEntityType::StockCount,
        Some(count_id),
        serde_json::json!({ "location_id": location_id }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count start audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let response = load_count(&mut tx, context.tenant_id, count_id).await?;
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "stock count start commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok((StatusCode::CREATED, Json(response)))
}

pub async fn get_count(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(count_id): Path<uuid::Uuid>,
) -> Result<Json<StockCountResponse>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "stock count read transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let response = load_count(&mut tx, context.tenant_id, count_id).await?;
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "stock count read commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(response))
}

pub async fn update_count_lines(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(count_id): Path<uuid::Uuid>,
    Json(request): Json<UpdateCountLinesRequest>,
) -> Result<Json<StockCountResponse>, StatusCode> {
    if request.lines.is_empty() || request.lines.len() > 1000 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut seen = std::collections::HashSet::new();
    let mut parsed = Vec::with_capacity(request.lines.len());
    for line in request.lines {
        let product_id =
            uuid::Uuid::parse_str(&line.product_id).map_err(|_| StatusCode::BAD_REQUEST)?;
        if !valid_quantity(&line.counted_quantity) || !seen.insert(product_id) {
            return Err(StatusCode::BAD_REQUEST);
        }
        parsed.push((product_id, line.counted_quantity));
    }

    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "stock count update transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let status = sqlx::query_scalar::<_, String>(
        "SELECT status FROM pos_stock_counts WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(context.tenant_id)
    .bind(count_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count lock failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;
    if status != "open" {
        return Err(StatusCode::CONFLICT);
    }

    for (product_id, quantity) in parsed {
        let result = sqlx::query(
            "UPDATE pos_stock_count_lines SET counted_quantity = $4::numeric, counted_at = now() \
             WHERE tenant_id = $1 AND count_id = $2 AND product_id = $3",
        )
        .bind(context.tenant_id)
        .bind(count_id)
        .bind(product_id)
        .bind(quantity)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            tracing::error!(%error, "stock count line update failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        if result.rows_affected() != 1 {
            return Err(StatusCode::NOT_FOUND);
        }
    }

    let response = load_count(&mut tx, context.tenant_id, count_id).await?;
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "stock count line update commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(response))
}

pub async fn complete_count(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(count_id): Path<uuid::Uuid>,
) -> Result<Json<StockCountResponse>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|error| {
            tracing::error!(%error, "stock count completion transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let count = sqlx::query_as::<_, CountRow>(
        "SELECT id, location_id, status FROM pos_stock_counts \
         WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(context.tenant_id)
    .bind(count_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count completion lock failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;
    if count.status != "open" {
        return Err(StatusCode::CONFLICT);
    }

    let uncounted: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pos_stock_count_lines \
         WHERE tenant_id = $1 AND count_id = $2 AND counted_quantity IS NULL",
    )
    .bind(context.tenant_id)
    .bind(count_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "uncounted stock line lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if uncounted > 0 {
        return Err(StatusCode::CONFLICT);
    }

    sqlx::query(
        "INSERT INTO pos_stock_movements \
         (tenant_id, location_id, product_id, movement_type, quantity_delta, reference_type, reference_id, note, created_by) \
         SELECT tenant_id, $3, product_id, 'count_adjustment', counted_quantity - expected_quantity, \
                'stock_count', $2, 'Stocktake variance', $4 \
         FROM pos_stock_count_lines \
         WHERE tenant_id = $1 AND count_id = $2 AND counted_quantity <> expected_quantity",
    )
    .bind(context.tenant_id)
    .bind(count_id)
    .bind(count.location_id)
    .bind(context.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count adjustments could not be recorded");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    sqlx::query(
        "UPDATE pos_stock_counts SET status = 'completed', completed_by = $3, completed_at = now() \
         WHERE tenant_id = $1 AND id = $2",
    )
    .bind(context.tenant_id)
    .bind(count_id)
    .bind(context.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count could not be completed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::StockCountCompleted,
        AuditEntityType::StockCount,
        Some(count_id),
        serde_json::json!({ "location_id": count.location_id }),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "stock count completion audit event failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let response = load_count(&mut tx, context.tenant_id, count_id).await?;
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "stock count completion commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(response))
}

#[cfg(test)]
mod tests {
    use super::valid_quantity;

    #[test]
    fn stock_count_quantities_are_non_negative_and_limited_to_three_decimals() {
        assert!(valid_quantity("0"));
        assert!(valid_quantity("12"));
        assert!(valid_quantity("12.125"));
        assert!(!valid_quantity("-1"));
        assert!(!valid_quantity("1.1234"));
        assert!(!valid_quantity("1.2.3"));
        assert!(!valid_quantity("1."));
        assert!(!valid_quantity("1234567890123456"));
    }
}
