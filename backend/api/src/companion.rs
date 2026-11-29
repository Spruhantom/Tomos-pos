use axum::{
    extract::{Extension, Path, State},
    http::{header, HeaderMap, StatusCode},
    Json,
};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::FromRow;

use crate::auth::{self, AuthContext, AuthState};

const PAIRING_CODE_TTL_SECONDS: i64 = 300;

fn new_secret() -> String {
    let mut bytes = [0_u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn secret_hash(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

#[derive(Debug, Serialize)]
pub struct CreatePairingCodeResponse {
    pub pairing_code: String,
    pub expires_in_seconds: i64,
}

pub async fn create_pairing_code(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<CreatePairingCodeResponse>, StatusCode> {
    let code = new_secret();
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    sqlx::query(
        "INSERT INTO companion_pairing_codes (tenant_id, created_by, code_hash, expires_at)
         VALUES ($1, $2, $3, now() + ($4 * interval '1 second'))",
    )
    .bind(context.tenant_id)
    .bind(context.user_id)
    .bind(secret_hash(&code))
    .bind(PAIRING_CODE_TTL_SECONDS as f64)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion pairing code creation failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(CreatePairingCodeResponse {
        pairing_code: code,
        expires_in_seconds: PAIRING_CODE_TTL_SECONDS,
    }))
}

#[derive(Debug, Deserialize)]
pub struct RedeemPairingCodeRequest {
    pub pairing_code: String,
    pub label: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RedeemPairingCodeResponse {
    pub device_id: String,
    pub device_token: String,
    pub label: String,
}

#[derive(FromRow)]
struct PairingCodeRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    created_by: uuid::Uuid,
}

pub async fn redeem_pairing_code(
    State(state): State<AuthState>,
    Json(request): Json<RedeemPairingCodeRequest>,
) -> Result<Json<RedeemPairingCodeResponse>, StatusCode> {
    let code = request.pairing_code.trim().to_ascii_lowercase();
    if code.len() != 64 || !code.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let label = request
        .label
        .as_deref()
        .unwrap_or("Android companion")
        .trim();
    if label.is_empty() || label.chars().count() > 80 {
        return Err(StatusCode::BAD_REQUEST);
    }

    let device_token = new_secret();
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    sqlx::query("SELECT set_config('app.pairing_code_hash', $1, true)")
        .bind(secret_hash(&code))
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    let record = sqlx::query_as::<_, PairingCodeRow>(
        "SELECT id, tenant_id, created_by FROM companion_pairing_codes
         WHERE code_hash = $1 AND consumed_at IS NULL AND expires_at > now()",
    )
    .bind(secret_hash(&code))
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion pairing code lookup failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?
    .ok_or(StatusCode::GONE)?;

    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(record.tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    let consumed = sqlx::query(
        "UPDATE companion_pairing_codes SET consumed_at = now()
         WHERE id = $1 AND tenant_id = $2 AND consumed_at IS NULL AND expires_at > now()",
    )
    .bind(record.id)
    .bind(record.tenant_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if consumed.rows_affected() != 1 {
        return Err(StatusCode::GONE);
    }

    let device_id: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO companion_devices (tenant_id, paired_by, label)
         VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(record.tenant_id)
    .bind(record.created_by)
    .bind(label)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion device registration failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;

    sqlx::query(
        "INSERT INTO companion_device_credentials (tenant_id, device_id, token_hash)
         VALUES ($1, $2, $3)",
    )
    .bind(record.tenant_id)
    .bind(device_id)
    .bind(secret_hash(&device_token))
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion device credential creation failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;

    sqlx::query(
        "INSERT INTO audit_events (tenant_id, actor_user_id, event_type, entity_type, entity_id, event_data)
         VALUES ($1, $2, 'companion.paired', 'companion_device', $3, jsonb_build_object('label', $4))",
    )
    .bind(record.tenant_id)
    .bind(record.created_by)
    .bind(device_id)
    .bind(label)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion pairing audit event failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;

    tx.commit()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(Json(RedeemPairingCodeResponse {
        device_id: device_id.to_string(),
        device_token,
        label: label.to_owned(),
    }))
}

#[derive(Debug, Serialize, FromRow)]
pub struct CompanionDeviceResponse {
    pub id: uuid::Uuid,
    pub label: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub last_seen_at: Option<chrono::DateTime<chrono::Utc>>,
    pub revoked_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub async fn list_devices(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
) -> Result<Json<Vec<CompanionDeviceResponse>>, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let devices = sqlx::query_as::<_, CompanionDeviceResponse>(
        "SELECT id, label, created_at, last_seen_at, revoked_at FROM companion_devices
         WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT 100",
    )
    .bind(context.tenant_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion device listing failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(devices))
}

pub async fn revoke_device(
    State(state): State<AuthState>,
    Extension(context): Extension<AuthContext>,
    Path(device_id): Path<uuid::Uuid>,
) -> Result<StatusCode, StatusCode> {
    let mut tx = auth::begin_tenant_transaction(&state, &context)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let result = sqlx::query(
        "UPDATE companion_devices SET revoked_at = now()
         WHERE tenant_id = $1 AND id = $2 AND revoked_at IS NULL",
    )
    .bind(context.tenant_id)
    .bind(device_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion device revocation failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    sqlx::query(
        "UPDATE companion_device_credentials SET revoked_at = now()
         WHERE tenant_id = $1 AND device_id = $2 AND revoked_at IS NULL",
    )
    .bind(context.tenant_id)
    .bind(device_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion credential revocation failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct CompanionSessionResponse {
    pub device_id: String,
    pub tenant_id: String,
    pub label: String,
}

#[derive(FromRow)]
struct DeviceCredentialRow {
    device_id: uuid::Uuid,
    tenant_id: uuid::Uuid,
}

#[derive(FromRow)]
struct AuthenticatedDeviceRow {
    id: uuid::Uuid,
    tenant_id: uuid::Uuid,
    label: String,
}

pub async fn authenticate_device(
    State(state): State<AuthState>,
    headers: HeaderMap,
) -> Result<Json<CompanionSessionResponse>, StatusCode> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| {
            value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    // Resolve the tenant from the internal credential table before querying
    // tenant-RLS-protected companion device data.
    let credential = sqlx::query_as::<_, DeviceCredentialRow>(
        "SELECT device_id, tenant_id
         FROM companion_device_credentials
         WHERE token_hash = $1 AND revoked_at IS NULL",
    )
    .bind(secret_hash(token))
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion credential lookup failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?
    .ok_or(StatusCode::UNAUTHORIZED)?;

    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(credential.tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    let device = sqlx::query_as::<_, AuthenticatedDeviceRow>(
        "SELECT id, tenant_id, label
         FROM companion_devices
         WHERE id = $1 AND tenant_id = $2 AND revoked_at IS NULL",
    )
    .bind(credential.device_id)
    .bind(credential.tenant_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion device lookup failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?
    .ok_or(StatusCode::UNAUTHORIZED)?;

    sqlx::query(
        "UPDATE companion_devices SET last_seen_at = now()
         WHERE id = $1 AND tenant_id = $2 AND revoked_at IS NULL",
    )
    .bind(device.id)
    .bind(device.tenant_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| {
        tracing::error!(%error, "companion last-seen update failed");
        StatusCode::SERVICE_UNAVAILABLE
    })?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

    Ok(Json(CompanionSessionResponse {
        device_id: device.id.to_string(),
        tenant_id: device.tenant_id.to_string(),
        label: device.label,
    }))
}

#[cfg(test)]
mod tests {
    use super::{new_secret, secret_hash};

    #[test]
    fn generated_secrets_are_256_bit_hex_and_only_hashes_are_stored() {
        let secret = new_secret();
        assert_eq!(secret.len(), 64);
        assert!(secret.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(secret_hash(&secret).len(), 64);
        assert_ne!(secret_hash(&secret), secret);
    }

    #[test]
    fn secret_hashes_are_stable_and_case_sensitive() {
        assert_eq!(secret_hash("abcd"), secret_hash("abcd"));
        assert_ne!(secret_hash("abcd"), secret_hash("ABCD"));
    }
}
