use crate::{
    audit::{self, AuditEntityType, AuditEventType},
    auth::{self, AuthContext, AuthState},
};
use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    Json,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Deserialize)]
pub struct RecordPaymentInput {
    pub amount_minor: i64,
    pub payment_date: String,
    pub method: String,
    pub reference: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct SupplierInvoicePayment {
    pub id: uuid::Uuid,
    pub invoice_id: uuid::Uuid,
    pub amount_minor: i64,
    pub payment_date: NaiveDate,
    pub method: String,
    pub reference: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PaymentSummary {
    pub payment: SupplierInvoicePayment,
    pub paid_total_minor: i64,
    pub outstanding_minor: i64,
    pub payment_status: String,
}

fn valid_method(method: &str) -> bool {
    matches!(
        method,
        "bank_transfer" | "cash" | "card" | "cheque" | "other"
    )
}

pub async fn list_payments(
    State(state): State<AuthState>,
    Extension(ctx): Extension<AuthContext>,
    Path(invoice_id): Path<uuid::Uuid>,
) -> Result<Json<Vec<SupplierInvoicePayment>>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &ctx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let exists = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM pos_supplier_invoices WHERE tenant_id=$1 AND id=$2)",
    )
    .bind(ctx.tenant_id)
    .bind(invoice_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !exists {
        return Err(StatusCode::NOT_FOUND);
    }
    let rows = sqlx::query_as::<_, SupplierInvoicePayment>(
        "SELECT id,invoice_id,amount_minor,payment_date,method,reference,notes
         FROM pos_supplier_invoice_payments
         WHERE tenant_id=$1 AND invoice_id=$2
         ORDER BY payment_date DESC,created_at DESC,id",
    )
    .bind(ctx.tenant_id)
    .bind(invoice_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "supplier invoice payments list failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(rows))
}

pub async fn record_payment(
    State(state): State<AuthState>,
    Extension(ctx): Extension<AuthContext>,
    Path(invoice_id): Path<uuid::Uuid>,
    Json(input): Json<RecordPaymentInput>,
) -> Result<(StatusCode, Json<PaymentSummary>), StatusCode> {
    if input.amount_minor <= 0
        || !valid_method(&input.method)
        || input.reference.as_ref().is_some_and(|v| v.len() > 160)
        || input.notes.as_ref().is_some_and(|v| v.len() > 2000)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let payment_date = NaiveDate::parse_from_str(&input.payment_date, "%Y-%m-%d")
        .map_err(|_| StatusCode::BAD_REQUEST)?;

    let mut tx = auth::begin_tenant_transaction(&state, &ctx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let invoice = sqlx::query_as::<_, (i64, String)>(
        "SELECT gross_total_minor,currency_code::text
         FROM pos_supplier_invoices WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(ctx.tenant_id)
    .bind(invoice_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "supplier invoice payment lock failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::NOT_FOUND)?;
    let today = sqlx::query_scalar::<_, NaiveDate>("SELECT CURRENT_DATE")
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if payment_date > today {
        return Err(StatusCode::BAD_REQUEST);
    }

    let paid: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(amount_minor),0)::bigint
         FROM pos_supplier_invoice_payments WHERE tenant_id=$1 AND invoice_id=$2",
    )
    .bind(ctx.tenant_id)
    .bind(invoice_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let outstanding = invoice.0.checked_sub(paid).ok_or(StatusCode::CONFLICT)?;
    if input.amount_minor > outstanding || outstanding <= 0 {
        return Err(StatusCode::CONFLICT);
    }
    let next_paid = paid
        .checked_add(input.amount_minor)
        .ok_or(StatusCode::BAD_REQUEST)?;
    let next_outstanding = invoice.0 - next_paid;
    let payment_status = if next_outstanding == 0 {
        "paid"
    } else {
        "partially_paid"
    };
    let payment_id = uuid::Uuid::new_v4();

    sqlx::query(
        "INSERT INTO pos_supplier_invoice_payments
         (id,tenant_id,invoice_id,amount_minor,payment_date,method,reference,notes,recorded_by)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(payment_id)
    .bind(ctx.tenant_id)
    .bind(invoice_id)
    .bind(input.amount_minor)
    .bind(payment_date)
    .bind(&input.method)
    .bind(
        input
            .reference
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty()),
    )
    .bind(
        input
            .notes
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty()),
    )
    .bind(ctx.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!(%e, "supplier invoice payment insert failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    sqlx::query(
        "UPDATE pos_supplier_invoices SET payment_status=$3,updated_at=now()
         WHERE tenant_id=$1 AND id=$2",
    )
    .bind(ctx.tenant_id)
    .bind(invoice_id)
    .bind(payment_status)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    audit::record_event(
        &mut tx,
        &ctx,
        AuditEventType::SupplierPaymentRecorded,
        AuditEntityType::SupplierInvoice,
        Some(invoice_id),
        serde_json::json!({
            "payment_id": payment_id,
            "amount_minor": input.amount_minor,
            "currency_code": invoice.1,
            "payment_date": payment_date,
            "method": input.method,
            "paid_total_minor": next_paid,
            "outstanding_minor": next_outstanding,
            "payment_status": payment_status
        }),
    )
    .await
    .map_err(|e| {
        tracing::error!(%e, "supplier invoice payment audit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let payment = sqlx::query_as::<_, SupplierInvoicePayment>(
        "SELECT id,invoice_id,amount_minor,payment_date,method,reference,notes
         FROM pos_supplier_invoice_payments WHERE tenant_id=$1 AND id=$2",
    )
    .bind(ctx.tenant_id)
    .bind(payment_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((
        StatusCode::CREATED,
        Json(PaymentSummary {
            payment,
            paid_total_minor: next_paid,
            outstanding_minor: next_outstanding,
            payment_status: payment_status.to_string(),
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::valid_method;

    #[test]
    fn accepts_only_supported_payment_methods() {
        for method in ["bank_transfer", "cash", "card", "cheque", "other"] {
            assert!(valid_method(method));
        }
        assert!(!valid_method("paypal"));
        assert!(!valid_method("direct_debit"));
    }
}
