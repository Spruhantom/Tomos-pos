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
pub struct SupplierInput {
    pub name: String,
    pub contact_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    pub address: Option<serde_json::Value>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Supplier {
    pub id: uuid::Uuid,
    pub name: String,
    pub contact_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    pub address: serde_json::Value,
    pub notes: Option<String>,
    pub is_active: bool,
}

fn valid_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.trim().len() <= max
}
fn valid_optional(value: &Option<String>, max: usize) -> bool {
    value.as_ref().is_none_or(|v| v.len() <= max)
}
fn valid_quantity(value: &str, allow_zero: bool) -> bool {
    let mut parts = value.split('.');
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next();
    !whole.is_empty()
        && whole.len() <= 15
        && whole.bytes().all(|b| b.is_ascii_digit())
        && fraction.is_none_or(|digits| {
            !digits.is_empty() && digits.len() <= 3 && digits.bytes().all(|b| b.is_ascii_digit())
        })
        && parts.next().is_none()
        && value
            .parse::<f64>()
            .is_ok_and(|n| if allow_zero { n >= 0.0 } else { n > 0.0 })
}

pub async fn list_suppliers(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<Vec<Supplier>>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|e| {
            tracing::error!(%e, "supplier list transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let rows = sqlx::query_as::<_, Supplier>(
        "SELECT id, name, contact_name, email, phone, website, address_json AS address, notes, is_active
         FROM pos_suppliers WHERE tenant_id = $1 ORDER BY is_active DESC, lower(name), id"
    ).bind(context.tenant_id).fetch_all(&mut *tx).await.map_err(|e| {
        tracing::error!(%e, "supplier list query failed"); StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(rows))
}

pub async fn create_supplier(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Json(input): Json<SupplierInput>,
) -> Result<(StatusCode, Json<Supplier>), StatusCode> {
    if !valid_text(&input.name, 200)
        || !valid_optional(&input.contact_name, 200)
        || !valid_optional(&input.email, 320)
        || !valid_optional(&input.phone, 80)
        || !valid_optional(&input.website, 500)
        || !valid_optional(&input.notes, 2000)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|e| {
            tracing::error!(%e, "supplier create transaction failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let row = sqlx::query_as::<_, Supplier>(
        "INSERT INTO pos_suppliers (tenant_id, name, contact_name, email, phone, website, address_json, notes, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         RETURNING id, name, contact_name, email, phone, website, address_json AS address, notes, is_active"
    ).bind(context.tenant_id).bind(input.name.trim()).bind(input.contact_name)
     .bind(input.email).bind(input.phone).bind(input.website)
     .bind(input.address.unwrap_or_else(|| serde_json::json!({})))
     .bind(input.notes).bind(context.user_id).fetch_one(&mut *tx).await.map_err(|e| {
        if e.to_string().contains("unique") { StatusCode::CONFLICT } else {
            tracing::error!(%e, "supplier insert failed"); StatusCode::INTERNAL_SERVER_ERROR
        }
    })?;
    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::SupplierCreated,
        AuditEntityType::Supplier,
        Some(row.id),
        serde_json::json!({"name": row.name}),
    )
    .await
    .map_err(|e| {
        tracing::error!(%e, "supplier audit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[derive(Debug, Deserialize)]
pub struct PurchaseOrderLineInput {
    pub product_id: String,
    pub ordered_quantity: String,
    pub unit_cost_minor: i64,
}
#[derive(Debug, Deserialize)]
pub struct CreatePurchaseOrderInput {
    pub supplier_id: String,
    pub location_id: String,
    pub currency_code: Option<String>,
    pub expected_delivery_date: Option<String>,
    pub notes: Option<String>,
    pub lines: Vec<PurchaseOrderLineInput>,
}
#[derive(Debug, Serialize)]
pub struct PurchaseOrderLine {
    pub id: String,
    pub product_id: String,
    pub product_name: String,
    pub ordered_quantity: String,
    pub received_quantity: String,
    pub unit_cost_minor: i64,
}
#[derive(Debug, Serialize)]
pub struct PurchaseOrder {
    pub id: String,
    pub po_number: String,
    pub supplier_id: String,
    pub supplier_name: String,
    pub location_id: String,
    pub status: String,
    pub currency_code: String,
    pub expected_delivery_date: Option<String>,
    pub notes: Option<String>,
    pub lines: Vec<PurchaseOrderLine>,
}
#[derive(FromRow)]
struct OrderRow {
    id: uuid::Uuid,
    po_number: String,
    supplier_id: uuid::Uuid,
    supplier_name: String,
    location_id: uuid::Uuid,
    status: String,
    currency_code: String,
    expected_delivery_date: Option<chrono::NaiveDate>,
    notes: Option<String>,
}
#[derive(FromRow)]
struct OrderLineRow {
    id: uuid::Uuid,
    product_id: uuid::Uuid,
    product_name: String,
    ordered_quantity: String,
    received_quantity: String,
    unit_cost_minor: i64,
}
async fn load_order(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: uuid::Uuid,
    id: uuid::Uuid,
) -> Result<PurchaseOrder, StatusCode> {
    let row = sqlx::query_as::<_, OrderRow>(
        "SELECT o.id, o.po_number, o.supplier_id, s.name AS supplier_name, o.location_id, o.status,
                o.currency_code, o.expected_delivery_date AS expected_delivery_date, o.notes
         FROM pos_purchase_orders o JOIN pos_suppliers s ON s.tenant_id=o.tenant_id AND s.id=o.supplier_id
         WHERE o.tenant_id=$1 AND o.id=$2"
    ).bind(tenant_id).bind(id).fetch_optional(&mut **tx).await.map_err(|e| {
        tracing::error!(%e, "purchase order lookup failed"); StatusCode::INTERNAL_SERVER_ERROR
    })?.ok_or(StatusCode::NOT_FOUND)?;
    let lines = sqlx::query_as::<_, OrderLineRow>(
        "SELECT l.id, l.product_id, p.name AS product_name, l.ordered_quantity::text AS ordered_quantity,
                l.received_quantity::text AS received_quantity, l.unit_cost_minor
         FROM pos_purchase_order_lines l JOIN pos_products p ON p.tenant_id=l.tenant_id AND p.id=l.product_id
         WHERE l.tenant_id=$1 AND l.purchase_order_id=$2 ORDER BY p.name, l.id"
    ).bind(tenant_id).bind(id).fetch_all(&mut **tx).await.map_err(|e| {
        tracing::error!(%e, "purchase order lines lookup failed"); StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(PurchaseOrder {
        id: row.id.to_string(),
        po_number: row.po_number,
        supplier_id: row.supplier_id.to_string(),
        supplier_name: row.supplier_name,
        location_id: row.location_id.to_string(),
        status: row.status,
        currency_code: row.currency_code,
        expected_delivery_date: row.expected_delivery_date.map(|d| d.to_string()),
        notes: row.notes,
        lines: lines
            .into_iter()
            .map(|l| PurchaseOrderLine {
                id: l.id.to_string(),
                product_id: l.product_id.to_string(),
                product_name: l.product_name,
                ordered_quantity: l.ordered_quantity,
                received_quantity: l.received_quantity,
                unit_cost_minor: l.unit_cost_minor,
            })
            .collect(),
    })
}

pub async fn list_purchase_orders(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<Vec<PurchaseOrder>>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let ids = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT id FROM pos_purchase_orders WHERE tenant_id=$1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(context.tenant_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "purchase order list failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let mut orders = Vec::with_capacity(ids.len());
    for id in ids {
        orders.push(load_order(&mut tx, context.tenant_id, id).await?);
    }
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(orders))
}

pub async fn create_purchase_order(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Json(input): Json<CreatePurchaseOrderInput>,
) -> Result<(StatusCode, Json<PurchaseOrder>), StatusCode> {
    if input.lines.is_empty()
        || input.lines.len() > 500
        || input.notes.as_ref().is_some_and(|v| v.len() > 2000)
        || input
            .currency_code
            .as_ref()
            .is_some_and(|v| v.len() != 3 || !v.bytes().all(|b| b.is_ascii_uppercase()))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let supplier_id =
        uuid::Uuid::parse_str(&input.supplier_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let location_id =
        uuid::Uuid::parse_str(&input.location_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut seen = std::collections::HashSet::new();
    let mut lines = Vec::with_capacity(input.lines.len());
    for line in input.lines {
        let product_id =
            uuid::Uuid::parse_str(&line.product_id).map_err(|_| StatusCode::BAD_REQUEST)?;
        if !valid_quantity(&line.ordered_quantity, false)
            || line.unit_cost_minor < 0
            || !seen.insert(product_id)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        lines.push((product_id, line.ordered_quantity, line.unit_cost_minor));
    }
    let delivery_date = input
        .expected_delivery_date
        .map(|v| {
            chrono::NaiveDate::parse_from_str(&v, "%Y-%m-%d").map_err(|_| StatusCode::BAD_REQUEST)
        })
        .transpose()?;
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let supplier_ok = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM pos_suppliers WHERE tenant_id=$1 AND id=$2 AND is_active)",
    )
    .bind(context.tenant_id)
    .bind(supplier_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let location_ok=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM business_locations WHERE tenant_id=$1 AND id=$2 AND is_active)").bind(context.tenant_id).bind(location_id).fetch_one(&mut *tx).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
    if !supplier_ok || !location_ok {
        return Err(StatusCode::NOT_FOUND);
    }
    let id = uuid::Uuid::new_v4();
    let number = format!("PO-{}", &id.simple().to_string()[..10].to_uppercase());
    sqlx::query("INSERT INTO pos_purchase_orders (id,tenant_id,supplier_id,location_id,po_number,currency_code,expected_delivery_date,notes,created_by) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(id).bind(context.tenant_id).bind(supplier_id).bind(location_id).bind(&number)
        .bind(input.currency_code.unwrap_or_else(||"GBP".to_string())).bind(delivery_date).bind(input.notes).bind(context.user_id)
        .execute(&mut *tx).await.map_err(|e|{tracing::error!(%e,"purchase order insert failed");StatusCode::INTERNAL_SERVER_ERROR})?;
    for (product_id, quantity, cost) in lines {
        let active = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM pos_products WHERE tenant_id=$1 AND id=$2 AND is_active)",
        )
        .bind(context.tenant_id)
        .bind(product_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if !active {
            return Err(StatusCode::NOT_FOUND);
        }
        sqlx::query("INSERT INTO pos_purchase_order_lines (tenant_id,purchase_order_id,product_id,ordered_quantity,unit_cost_minor) VALUES ($1,$2,$3,$4::numeric,$5)")
            .bind(context.tenant_id).bind(id).bind(product_id).bind(quantity).bind(cost).execute(&mut *tx).await.map_err(|e|{tracing::error!(%e,"purchase order line insert failed");StatusCode::INTERNAL_SERVER_ERROR})?;
    }
    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::PurchaseOrderCreated,
        AuditEntityType::PurchaseOrder,
        Some(id),
        serde_json::json!({"po_number":number,"supplier_id":supplier_id,"location_id":location_id}),
    )
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let response = load_order(&mut tx, context.tenant_id, id).await?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((StatusCode::CREATED, Json(response)))
}

pub async fn get_purchase_order(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<uuid::Uuid>,
) -> Result<Json<PurchaseOrder>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let order = load_order(&mut tx, context.tenant_id, id).await?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(order))
}

pub async fn issue_purchase_order(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<uuid::Uuid>,
) -> Result<Json<PurchaseOrder>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let result=sqlx::query("UPDATE pos_purchase_orders SET status='ordered',ordered_by=$3,ordered_at=now(),updated_at=now() WHERE tenant_id=$1 AND id=$2 AND status='draft'")
        .bind(context.tenant_id).bind(id).bind(context.user_id).execute(&mut *tx).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
    if result.rows_affected() != 1 {
        return Err(StatusCode::CONFLICT);
    }
    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::PurchaseOrderIssued,
        AuditEntityType::PurchaseOrder,
        Some(id),
        serde_json::json!({}),
    )
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let order = load_order(&mut tx, context.tenant_id, id).await?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(order))
}

#[derive(Debug, Deserialize)]
pub struct ReceiptLineInput {
    pub purchase_order_line_id: String,
    pub quantity: String,
}
#[derive(Debug, Deserialize)]
pub struct ReceiveOrderInput {
    pub lines: Vec<ReceiptLineInput>,
    pub note: Option<String>,
}
#[derive(Debug, Serialize)]
pub struct PurchaseOrderReceipt {
    pub purchase_order: PurchaseOrder,
    pub movements: Vec<String>,
}

pub async fn receive_purchase_order(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(id): Path<uuid::Uuid>,
    Json(input): Json<ReceiveOrderInput>,
) -> Result<Json<PurchaseOrderReceipt>, StatusCode> {
    if input.lines.is_empty()
        || input.lines.len() > 500
        || input.note.as_ref().is_some_and(|v| v.len() > 500)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut parsed = Vec::with_capacity(input.lines.len());
    let mut seen = std::collections::HashSet::new();
    for line in input.lines {
        let line_id = uuid::Uuid::parse_str(&line.purchase_order_line_id)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        if !valid_quantity(&line.quantity, false) || !seen.insert(line_id) {
            return Err(StatusCode::BAD_REQUEST);
        }
        parsed.push((line_id, line.quantity));
    }
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let order=sqlx::query_as::<_,(String,uuid::Uuid,String)>("SELECT status,location_id,po_number FROM pos_purchase_orders WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
        .bind(context.tenant_id).bind(id).fetch_optional(&mut *tx).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?.ok_or(StatusCode::NOT_FOUND)?;
    if order.0 != "ordered" && order.0 != "partially_received" {
        return Err(StatusCode::CONFLICT);
    }
    let mut movement_ids = Vec::new();
    for (line_id, quantity) in parsed {
        let line=sqlx::query_scalar::<_,uuid::Uuid>("SELECT product_id FROM pos_purchase_order_lines WHERE tenant_id=$1 AND purchase_order_id=$2 AND id=$3 FOR UPDATE")
            .bind(context.tenant_id).bind(id).bind(line_id).fetch_optional(&mut *tx).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?.ok_or(StatusCode::NOT_FOUND)?;
        let updated=sqlx::query_scalar::<_,uuid::Uuid>("UPDATE pos_purchase_order_lines SET received_quantity=received_quantity+$4::numeric WHERE tenant_id=$1 AND purchase_order_id=$2 AND id=$3 AND received_quantity+$4::numeric<=ordered_quantity RETURNING product_id")
            .bind(context.tenant_id).bind(id).bind(line_id).bind(&quantity).fetch_optional(&mut *tx).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
        let Some(product_id) = updated else {
            return Err(StatusCode::CONFLICT);
        };
        let movement=sqlx::query_scalar::<_,uuid::Uuid>("INSERT INTO pos_stock_movements (tenant_id,location_id,product_id,movement_type,quantity_delta,reference_type,reference_id,note,created_by) VALUES ($1,$2,$3,'received',$4::numeric,'purchase_order',$5,$6,$7) RETURNING id")
            .bind(context.tenant_id).bind(order.1).bind(product_id).bind(&quantity).bind(id).bind(input.note.as_deref().or(Some(order.2.as_str()))).bind(context.user_id)
            .fetch_one(&mut *tx).await.map_err(|e|{tracing::error!(%e,"purchase order stock movement insert failed");StatusCode::INTERNAL_SERVER_ERROR})?;
        movement_ids.push(movement);
    }
    let remaining:i64=sqlx::query_scalar("SELECT COUNT(*) FROM pos_purchase_order_lines WHERE tenant_id=$1 AND purchase_order_id=$2 AND received_quantity<ordered_quantity")
        .bind(context.tenant_id).bind(id).fetch_one(&mut *tx).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
    let status = if remaining == 0 {
        "received"
    } else {
        "partially_received"
    };
    sqlx::query("UPDATE pos_purchase_orders SET status=$3,received_at=CASE WHEN $3='received' THEN now() ELSE received_at END,updated_at=now() WHERE tenant_id=$1 AND id=$2")
        .bind(context.tenant_id).bind(id).bind(status).execute(&mut *tx).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
    audit::record_event(
        &mut tx,
        &context,
        AuditEventType::PurchaseOrderReceived,
        AuditEntityType::PurchaseOrder,
        Some(id),
        serde_json::json!({"status":status,"movement_ids":movement_ids}),
    )
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let purchase_order = load_order(&mut tx, context.tenant_id, id).await?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(PurchaseOrderReceipt {
        purchase_order,
        movements: movement_ids.iter().map(ToString::to_string).collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::{valid_quantity, valid_text};
    #[test]
    fn supplier_and_order_inputs_are_bounded() {
        assert!(valid_text("Supplier Ltd", 200));
        assert!(!valid_text("  ", 200));
        assert!(!valid_text(&"x".repeat(201), 200));
        assert!(valid_quantity("2.125", false));
        assert!(!valid_quantity("0", false));
        assert!(valid_quantity("0", true));
        assert!(!valid_quantity("1.0001", false));
        assert!(!valid_quantity("-1", false));
    }
}
