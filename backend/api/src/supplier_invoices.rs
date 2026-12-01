use crate::{
    audit::{self, AuditEntityType, AuditEventType},
    auth::{self, AuthContext, AuthState},
};
use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use std::collections::HashSet;

#[derive(Debug, Deserialize)]
pub struct InvoiceLineInput {
    pub product_id: String,
    pub quantity: String,
    pub unit_cost_minor: i64,
    pub tax_rate_bps: i32,
    pub match_purchase_order: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateInvoiceInput {
    pub supplier_id: String,
    pub purchase_order_id: Option<String>,
    pub invoice_number: String,
    pub invoice_date: String,
    pub due_date: Option<String>,
    pub currency_code: Option<String>,
    pub supplier_stated_gross_minor: Option<i64>,
    pub notes: Option<String>,
    pub lines: Vec<InvoiceLineInput>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct SupplierInvoice {
    pub id: uuid::Uuid,
    pub supplier_id: uuid::Uuid,
    pub supplier_name: String,
    pub purchase_order_id: Option<uuid::Uuid>,
    pub invoice_number: String,
    pub invoice_date: chrono::NaiveDate,
    pub due_date: Option<chrono::NaiveDate>,
    pub currency_code: String,
    pub status: String,
    pub net_total_minor: i64,
    pub tax_total_minor: i64,
    pub gross_total_minor: i64,
    pub payment_status: String,
    pub paid_total_minor: i64,
    pub outstanding_minor: i64,
    pub supplier_stated_gross_minor: Option<i64>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct InvoiceLine {
    pub id: uuid::Uuid,
    pub product_id: uuid::Uuid,
    pub product_name: String,
    pub quantity_milli: i64,
    pub unit_cost_minor: i64,
    pub tax_rate_bps: i32,
    pub net_amount_minor: i64,
    pub tax_amount_minor: i64,
    pub gross_amount_minor: i64,
    pub unit_cost_variance_minor: Option<i64>,
    pub matched: bool,
}

#[derive(Debug, Serialize)]
pub struct InvoiceDetail {
    #[serde(flatten)]
    pub invoice: SupplierInvoice,
    pub lines: Vec<InvoiceLine>,
}

fn quantity_milli(value: &str) -> Option<i64> {
    let mut parts = value.split('.');
    let whole = parts.next()?;
    let fraction = parts.next().unwrap_or("");
    if whole.is_empty()
        || whole.len() > 12
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 3
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || parts.next().is_some()
    {
        return None;
    }
    let whole: i64 = whole.parse().ok()?;
    let fraction: i64 = if fraction.is_empty() {
        0
    } else {
        format!("{fraction:0<3}").parse().ok()?
    };
    whole
        .checked_mul(1000)?
        .checked_add(fraction)
        .filter(|v| *v > 0)
}

fn round_div(n: i128, d: i128) -> Option<i64> {
    if n < 0 || d <= 0 {
        return None;
    }
    i64::try_from((n + d / 2) / d).ok()
}

async fn load_invoice(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant: uuid::Uuid,
    id: uuid::Uuid,
) -> Result<InvoiceDetail, StatusCode> {
    let invoice = sqlx::query_as::<_, SupplierInvoice>(
        "SELECT i.id,i.supplier_id,s.name AS supplier_name,i.purchase_order_id,i.invoice_number,i.invoice_date,i.due_date,i.currency_code::text AS currency_code,i.status,i.net_total_minor,i.tax_total_minor,i.gross_total_minor,i.payment_status,COALESCE((SELECT sum(pay.amount_minor)::bigint FROM pos_supplier_invoice_payments pay WHERE pay.tenant_id=i.tenant_id AND pay.invoice_id=i.id),0)::bigint AS paid_total_minor,(i.gross_total_minor-COALESCE((SELECT sum(pay.amount_minor)::bigint FROM pos_supplier_invoice_payments pay WHERE pay.tenant_id=i.tenant_id AND pay.invoice_id=i.id),0)::bigint) AS outstanding_minor,i.supplier_stated_gross_minor,i.notes FROM pos_supplier_invoices i JOIN pos_suppliers s ON s.tenant_id=i.tenant_id AND s.id=i.supplier_id WHERE i.tenant_id=$1 AND i.id=$2",
    )
    .bind(tenant)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "invoice lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;

    let lines = sqlx::query_as::<_, InvoiceLine>(
        "SELECT l.id,l.product_id,p.name AS product_name,l.quantity_milli,l.unit_cost_minor,l.tax_rate_bps,l.net_amount_minor,l.tax_amount_minor,l.gross_amount_minor,l.unit_cost_variance_minor,l.matched FROM pos_supplier_invoice_lines l JOIN pos_products p ON p.tenant_id=l.tenant_id AND p.id=l.product_id WHERE l.tenant_id=$1 AND l.invoice_id=$2 ORDER BY l.created_at,l.id",
    )
    .bind(tenant)
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "invoice lines lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(InvoiceDetail { invoice, lines })
}

pub async fn list_invoices(
    State(state): State<AuthState>,
    Extension(ctx): Extension<AuthContext>,
) -> Result<Json<Vec<SupplierInvoice>>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &ctx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rows = sqlx::query_as::<_, SupplierInvoice>(
        "SELECT i.id,i.supplier_id,s.name AS supplier_name,i.purchase_order_id,i.invoice_number,i.invoice_date,i.due_date,i.currency_code::text AS currency_code,i.status,i.net_total_minor,i.tax_total_minor,i.gross_total_minor,i.payment_status,COALESCE((SELECT sum(pay.amount_minor)::bigint FROM pos_supplier_invoice_payments pay WHERE pay.tenant_id=i.tenant_id AND pay.invoice_id=i.id),0)::bigint AS paid_total_minor,(i.gross_total_minor-COALESCE((SELECT sum(pay.amount_minor)::bigint FROM pos_supplier_invoice_payments pay WHERE pay.tenant_id=i.tenant_id AND pay.invoice_id=i.id),0)::bigint) AS outstanding_minor,i.supplier_stated_gross_minor,i.notes FROM pos_supplier_invoices i JOIN pos_suppliers s ON s.tenant_id=i.tenant_id AND s.id=i.supplier_id WHERE i.tenant_id=$1 ORDER BY i.invoice_date DESC,i.created_at DESC LIMIT 300",
    )
    .bind(ctx.tenant_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "invoice list failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(rows))
}

pub async fn get_invoice(
    State(state): State<AuthState>,
    Extension(ctx): Extension<AuthContext>,
    Path(id): Path<uuid::Uuid>,
) -> Result<Json<InvoiceDetail>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &ctx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let row = load_invoice(&mut tx, ctx.tenant_id, id).await?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(row))
}

pub async fn create_invoice(
    State(state): State<AuthState>,
    Extension(ctx): Extension<AuthContext>,
    Json(input): Json<CreateInvoiceInput>,
) -> Result<(StatusCode, Json<InvoiceDetail>), StatusCode> {
    if input.invoice_number.trim().is_empty()
        || input.invoice_number.trim().len() > 120
        || input.notes.as_ref().is_some_and(|v| v.len() > 2000)
        || input
            .supplier_stated_gross_minor
            .is_some_and(|amount| amount < 0)
        || input.lines.is_empty()
        || input.lines.len() > 300
        || input
            .currency_code
            .as_ref()
            .is_some_and(|v| v.len() != 3 || !v.bytes().all(|b| b.is_ascii_uppercase()))
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let supplier =
        uuid::Uuid::parse_str(&input.supplier_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let po_id = input
        .purchase_order_id
        .as_deref()
        .map(uuid::Uuid::parse_str)
        .transpose()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let invoice_date = chrono::NaiveDate::parse_from_str(&input.invoice_date, "%Y-%m-%d")
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let due_date = input
        .due_date
        .as_deref()
        .map(|v| chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d"))
        .transpose()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    if due_date.is_some_and(|d| d < invoice_date) {
        return Err(StatusCode::BAD_REQUEST);
    }

    struct Line {
        product: uuid::Uuid,
        qty: i64,
        cost: i64,
        tax_rate: i32,
        net: i64,
        tax: i64,
        matched: bool,
        variance: Option<i64>,
    }

    let mut lines = Vec::new();
    let mut seen = HashSet::new();
    let mut net_total = 0_i64;
    let mut tax_total = 0_i64;
    for input_line in input.lines {
        let product =
            uuid::Uuid::parse_str(&input_line.product_id).map_err(|_| StatusCode::BAD_REQUEST)?;
        if !seen.insert(product)
            || input_line.unit_cost_minor < 0
            || !(0..=10000).contains(&input_line.tax_rate_bps)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let qty = quantity_milli(&input_line.quantity).ok_or(StatusCode::BAD_REQUEST)?;
        let net = round_div(
            i128::from(qty) * i128::from(input_line.unit_cost_minor),
            1000,
        )
        .ok_or(StatusCode::BAD_REQUEST)?;
        let tax = round_div(i128::from(net) * i128::from(input_line.tax_rate_bps), 10000)
            .ok_or(StatusCode::BAD_REQUEST)?;
        net_total = net_total.checked_add(net).ok_or(StatusCode::BAD_REQUEST)?;
        tax_total = tax_total.checked_add(tax).ok_or(StatusCode::BAD_REQUEST)?;
        lines.push(Line {
            product,
            qty,
            cost: input_line.unit_cost_minor,
            tax_rate: input_line.tax_rate_bps,
            net,
            tax,
            matched: input_line.match_purchase_order,
            variance: None,
        });
    }

    let gross_total = net_total
        .checked_add(tax_total)
        .ok_or(StatusCode::BAD_REQUEST)?;
    if lines.iter().any(|line| line.matched) && po_id.is_none() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let currency = input
        .currency_code
        .clone()
        .unwrap_or_else(|| "GBP".to_string());

    let mut tx = auth::begin_tenant_transaction(&state, &ctx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let supplier_ok = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM pos_suppliers WHERE tenant_id=$1 AND id=$2 AND is_active)",
    )
    .bind(ctx.tenant_id)
    .bind(supplier)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !supplier_ok {
        return Err(StatusCode::NOT_FOUND);
    }

    if let Some(po) = po_id {
        let order = sqlx::query_as::<_, (uuid::Uuid, String, String)>(
            "SELECT supplier_id,status,currency_code::text FROM pos_purchase_orders WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(ctx.tenant_id)
        .bind(po)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
        if order.0 != supplier
            || (order.1 != "partially_received" && order.1 != "received")
            || order.2 != currency
        {
            return Err(StatusCode::CONFLICT);
        }
    }

    let mut any_matched = false;
    let mut all_matched = true;
    for line in &mut lines {
        let active = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM pos_products WHERE tenant_id=$1 AND id=$2 AND is_active)",
        )
        .bind(ctx.tenant_id)
        .bind(line.product)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if !active {
            return Err(StatusCode::NOT_FOUND);
        }

        if line.matched {
            let po = po_id.ok_or(StatusCode::BAD_REQUEST)?;
            let received = sqlx::query_as::<_, (i64, i64)>(
                "SELECT (received_quantity*1000)::bigint,unit_cost_minor FROM pos_purchase_order_lines WHERE tenant_id=$1 AND purchase_order_id=$2 AND product_id=$3 FOR UPDATE",
            )
            .bind(ctx.tenant_id)
            .bind(po)
            .bind(line.product)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?;
            let invoiced: i64 = sqlx::query_scalar(
                "SELECT COALESCE(sum(quantity_milli),0)::bigint FROM pos_supplier_invoice_lines WHERE tenant_id=$1 AND purchase_order_id=$2 AND purchase_order_product_id=$3",
            )
            .bind(ctx.tenant_id)
            .bind(po)
            .bind(line.product)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            if line.qty > received.0.saturating_sub(invoiced) {
                return Err(StatusCode::CONFLICT);
            }
            line.variance = Some(line.cost - received.1);
            any_matched = true;
        } else {
            all_matched = false;
        }
    }

    let status = if all_matched && any_matched {
        "matched"
    } else if any_matched {
        "partially_matched"
    } else {
        "recorded"
    };
    let invoice_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO pos_supplier_invoices(id,tenant_id,supplier_id,purchase_order_id,invoice_number,invoice_date,due_date,currency_code,status,net_total_minor,tax_total_minor,gross_total_minor,supplier_stated_gross_minor,notes,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
    )
    .bind(invoice_id)
    .bind(ctx.tenant_id)
    .bind(supplier)
    .bind(po_id)
    .bind(input.invoice_number.trim())
    .bind(invoice_date)
    .bind(due_date)
    .bind(&currency)
    .bind(status)
    .bind(net_total)
    .bind(tax_total)
    .bind(gross_total)
    .bind(input.supplier_stated_gross_minor)
    .bind(input.notes)
    .bind(ctx.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        if let sqlx::Error::Database(db) = &e {
            if db.code().as_deref() == Some("23505") {
                return StatusCode::CONFLICT;
            }
        }
        tracing::error!(%e, "invoice insert failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    for line in lines {
        sqlx::query(
            "INSERT INTO pos_supplier_invoice_lines(tenant_id,invoice_id,product_id,purchase_order_id,purchase_order_product_id,quantity_milli,unit_cost_minor,tax_rate_bps,net_amount_minor,tax_amount_minor,gross_amount_minor,unit_cost_variance_minor,matched) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
        )
        .bind(ctx.tenant_id)
        .bind(invoice_id)
        .bind(line.product)
        .bind(if line.matched { po_id } else { None })
        .bind(if line.matched { Some(line.product) } else { None })
        .bind(line.qty)
        .bind(line.cost)
        .bind(line.tax_rate)
        .bind(line.net)
        .bind(line.tax)
        .bind(line.net + line.tax)
        .bind(line.variance)
        .bind(line.matched)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(%e, "invoice line insert failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    }

    audit::record_event(
        &mut tx,
        &ctx,
        AuditEventType::SupplierInvoiceRecorded,
        AuditEntityType::SupplierInvoice,
        Some(invoice_id),
        serde_json::json!({
            "invoice_number": input.invoice_number.trim(),
            "supplier_id": supplier,
            "purchase_order_id": po_id,
            "status": status,
            "gross_total_minor": gross_total,
            "supplier_stated_gross_minor": input.supplier_stated_gross_minor
        }),
    )
    .await
    .map_err(|e| {
        tracing::error!(%e, "invoice audit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let detail = load_invoice(&mut tx, ctx.tenant_id, invoice_id).await?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((StatusCode::CREATED, Json(detail)))
}

#[cfg(test)]
mod tests {
    use super::{quantity_milli, round_div};

    #[test]
    fn quantities_are_exact_thousandths() {
        assert_eq!(quantity_milli("2.5"), Some(2500));
        assert_eq!(quantity_milli("0.125"), Some(125));
        assert_eq!(quantity_milli("1.0001"), None);
        assert_eq!(quantity_milli("-1"), None);
    }

    #[test]
    fn money_uses_integer_half_up_rounding() {
        assert_eq!(round_div(1500, 1000), Some(2));
        assert_eq!(round_div(5000, 10000), Some(1));
    }
}
