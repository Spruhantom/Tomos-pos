use axum::{
    extract::{Extension, Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, Postgres, Transaction};

use crate::{
    audit::{self, AuditEntityType, AuditEventType},
    auth::{self, AuthContext, AuthState},
};

#[derive(Debug, Deserialize)]
pub struct CreateProductRequest {
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub barcodes: Option<Vec<BarcodeInput>>,
    pub name: String,
    pub description: Option<String>,
    pub unit_price_minor: u64,
    pub currency: String,
    pub tax_rate_bps: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct BarcodeInput {
    pub value: String,
    pub symbology: String,
    #[serde(default)]
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BarcodeResponse {
    pub value: String,
    pub symbology: String,
    pub is_primary: bool,
}

#[derive(FromRow)]
struct BarcodeRow {
    barcode: String,
    symbology: String,
    is_primary: bool,
}

#[derive(Debug, Serialize)]
pub struct ProductResponse {
    pub id: String,
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub barcodes: Vec<BarcodeResponse>,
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
            barcodes: Vec::new(),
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

fn gtin_check_digit_is_valid(value: &str) -> bool {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) || value.len() < 2 {
        return false;
    }
    let digits = value.as_bytes();
    let body = &digits[..digits.len() - 1];
    let sum: u32 = body
        .iter()
        .rev()
        .enumerate()
        .map(|(index, digit)| u32::from(digit - b'0') * if index % 2 == 0 { 3 } else { 1 })
        .sum();
    ((10 - (sum % 10)) % 10) as u8 == digits[digits.len() - 1] - b'0'
}

fn upce_to_upca(value: &str) -> Option<String> {
    if value.len() != 8 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let digits = value.as_bytes();
    let number_system = digits[0] as char;
    if number_system != '0' && number_system != '1' {
        return None;
    }
    let body = &value[1..7];
    let expanded = match body.as_bytes()[5] as char {
        '0'..='2' => format!(
            "{}{}{}0000{}",
            number_system,
            &body[..2],
            &body[5..6],
            &body[2..5]
        ),
        '3' => format!("{}{}00000{}", number_system, &body[..3], &body[3..5]),
        '4' => format!("{}{}00000{}", number_system, &body[..4], &body[4..5]),
        _ => format!("{}{}0000{}", number_system, &body[..5], &body[5..6]),
    };
    (expanded.len() == 11).then(|| format!("{expanded}{}", &value[7..8]))
}

fn barcode_is_valid(value: &str, symbology: &str) -> bool {
    if value.is_empty() || value.len() > 128 || value.trim() != value {
        return false;
    }
    match symbology {
        "EAN_13" => value.len() == 13 && gtin_check_digit_is_valid(value),
        "EAN_8" => value.len() == 8 && gtin_check_digit_is_valid(value),
        "UPC_A" => value.len() == 12 && gtin_check_digit_is_valid(value),
        "UPC_E" => upce_to_upca(value).is_some_and(|expanded| gtin_check_digit_is_valid(&expanded)),
        "CODE_128" => value.bytes().all(|byte| (32..=126).contains(&byte)),
        "CODE_39" => value
            .bytes()
            .all(|byte| b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%".contains(&byte)),
        "QR" => value.chars().all(|character| !character.is_control()),
        _ => false,
    }
}

fn infer_symbology(value: &str) -> String {
    match value.len() {
        13 if gtin_check_digit_is_valid(value) => "EAN_13".to_string(),
        12 if gtin_check_digit_is_valid(value) => "UPC_A".to_string(),
        8 if gtin_check_digit_is_valid(value) => "EAN_8".to_string(),
        _ => "CODE_128".to_string(),
    }
}

fn normalize_barcodes(
    legacy_barcode: Option<String>,
    requested: Option<Vec<BarcodeInput>>,
) -> Result<Vec<BarcodeInput>, StatusCode> {
    let legacy = clean_optional(legacy_barcode, 128);
    let mut values = requested.unwrap_or_else(|| {
        legacy
            .as_ref()
            .map(|value| {
                vec![BarcodeInput {
                    value: value.clone(),
                    symbology: infer_symbology(value),
                    is_primary: true,
                }]
            })
            .unwrap_or_default()
    });
    if values.len() > 20 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut seen = std::collections::HashSet::new();
    for item in &mut values {
        item.value = item.value.trim().to_string();
        if !barcode_is_valid(&item.value, &item.symbology) || !seen.insert(item.value.clone()) {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    if !values.is_empty() && !values.iter().any(|item| item.is_primary) {
        values[0].is_primary = true;
    }
    if values.iter().filter(|item| item.is_primary).count() > 1 {
        return Err(StatusCode::BAD_REQUEST);
    }
    if let Some(legacy) = legacy {
        if values
            .iter()
            .find(|item| item.is_primary)
            .map(|item| item.value.as_str())
            != Some(legacy.as_str())
        {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    Ok(values)
}

async fn replace_product_barcodes(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: uuid::Uuid,
    product_id: uuid::Uuid,
    barcodes: &[BarcodeInput],
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM pos_product_barcodes WHERE tenant_id = $1 AND product_id = $2")
        .bind(tenant_id)
        .bind(product_id)
        .execute(&mut **tx)
        .await?;
    for barcode in barcodes {
        sqlx::query(
            "INSERT INTO pos_product_barcodes (tenant_id, product_id, barcode, symbology, is_primary) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(tenant_id).bind(product_id).bind(&barcode.value)
        .bind(&barcode.symbology).bind(barcode.is_primary)
        .execute(&mut **tx).await?;
    }
    Ok(())
}

async fn load_product_barcodes(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: uuid::Uuid,
    product_id: uuid::Uuid,
) -> Result<Vec<BarcodeResponse>, sqlx::Error> {
    let rows = sqlx::query_as::<_, BarcodeRow>(
        "SELECT barcode, symbology, is_primary FROM pos_product_barcodes \
         WHERE tenant_id = $1 AND product_id = $2 ORDER BY is_primary DESC, barcode",
    )
    .bind(tenant_id)
    .bind(product_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| BarcodeResponse {
            value: row.barcode,
            symbology: row.symbology,
            is_primary: row.is_primary,
        })
        .collect())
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
              OR COALESCE(sku, '') ILIKE '%' || $1 || '%' OR barcode = $1 \
              OR EXISTS (SELECT 1 FROM pos_product_barcodes pb \
                         WHERE pb.tenant_id = pos_products.tenant_id \
                           AND pb.product_id = pos_products.id AND pb.barcode = $1)) \
         ORDER BY lower(name), id LIMIT 200",
    )
    .bind(search_term)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "product catalogue lookup failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let mut response: Vec<ProductResponse> = products.into_iter().map(Into::into).collect();
    for product in &mut response {
        let product_id = product
            .id
            .parse()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        product.barcodes = load_product_barcodes(&mut tx, context.tenant_id, product_id)
            .await
            .map_err(|error| {
                tracing::error!(%error, "product barcode lookup failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
    }
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "product catalogue transaction commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(response))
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
    let barcodes = normalize_barcodes(request.barcode, request.barcodes)?;
    let barcode = barcodes
        .iter()
        .find(|item| item.is_primary)
        .map(|item| item.value.clone());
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

    replace_product_barcodes(&mut tx, context.tenant_id, product.id, &barcodes)
        .await
        .map_err(|error| {
            if error
                .as_database_error()
                .is_some_and(|database_error| database_error.is_unique_violation())
            {
                return StatusCode::CONFLICT;
            }
            tracing::error!(%error, "product barcodes could not be saved");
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

    let mut response: ProductResponse = product.into();
    response.barcodes = load_product_barcodes(
        &mut tx,
        context.tenant_id,
        response
            .id
            .parse()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "created product barcodes could not be loaded");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "product creation commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok((StatusCode::CREATED, Json(response)))
}

#[derive(Debug, Deserialize)]
pub struct UpdateProductRequest {
    pub sku: Option<String>,
    pub barcode: Option<String>,
    pub barcodes: Option<Vec<BarcodeInput>>,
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
    let barcodes = normalize_barcodes(request.barcode, request.barcodes)?;
    let barcode = barcodes
        .iter()
        .find(|item| item.is_primary)
        .map(|item| item.value.clone());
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

    replace_product_barcodes(&mut tx, context.tenant_id, product_id, &barcodes)
        .await
        .map_err(|error| {
            if error
                .as_database_error()
                .is_some_and(|database_error| database_error.is_unique_violation())
            {
                return StatusCode::CONFLICT;
            }
            tracing::error!(%error, "product barcodes could not be saved");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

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

    let mut response: ProductResponse = product.into();
    response.barcodes = load_product_barcodes(&mut tx, context.tenant_id, product_id)
        .await
        .map_err(|error| {
            tracing::error!(%error, "updated product barcodes could not be loaded");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    tx.commit().await.map_err(|error| {
        tracing::error!(%error, "product update commit failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(response))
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
    use super::{barcode_is_valid, normalize_barcodes, validate_product_fields, BarcodeInput};
    use axum::http::StatusCode;

    #[test]
    fn barcode_formats_validate_gtin_checksums_and_code_sets() {
        assert!(barcode_is_valid("4006381333931", "EAN_13"));
        assert!(barcode_is_valid("96385074", "EAN_8"));
        assert!(barcode_is_valid("036000291452", "UPC_A"));
        assert!(barcode_is_valid("ABC-123", "CODE_39"));
        assert!(barcode_is_valid("TomOS product 42", "CODE_128"));
        assert!(barcode_is_valid("https://example.test/item/42", "QR"));
        assert!(!barcode_is_valid("4006381333932", "EAN_13"));
        assert!(!barcode_is_valid("abc-123", "CODE_39"));
        assert!(!barcode_is_valid("123", "UPC_A"));
    }

    #[test]
    fn barcode_normalization_selects_primary_and_rejects_duplicates() {
        let result = normalize_barcodes(
            None,
            Some(vec![
                BarcodeInput {
                    value: "4006381333931".into(),
                    symbology: "EAN_13".into(),
                    is_primary: false,
                },
                BarcodeInput {
                    value: "036000291452".into(),
                    symbology: "UPC_A".into(),
                    is_primary: false,
                },
            ]),
        )
        .expect("valid barcode set");
        assert_eq!(result.iter().filter(|item| item.is_primary).count(), 1);
        assert!(result[0].is_primary);
        let duplicate = normalize_barcodes(
            None,
            Some(vec![
                BarcodeInput {
                    value: "ABC".into(),
                    symbology: "CODE_128".into(),
                    is_primary: true,
                },
                BarcodeInput {
                    value: "ABC".into(),
                    symbology: "CODE_128".into(),
                    is_primary: false,
                },
            ]),
        );
        assert_eq!(duplicate, Err(StatusCode::BAD_REQUEST));
    }

    #[test]
    fn legacy_barcode_is_preserved_as_primary_alias() {
        let result =
            normalize_barcodes(Some("4006381333931".into()), None).expect("legacy barcode");
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].symbology, "EAN_13");
        assert!(result[0].is_primary);
    }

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
