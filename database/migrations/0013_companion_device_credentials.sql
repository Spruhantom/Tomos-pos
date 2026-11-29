-- Opaque companion bearer credentials. The API stores only a SHA-256 digest of
-- a uniformly random 256-bit token; plaintext is returned once during pairing.
-- This table is intentionally queried only by the API authentication handler.
CREATE TABLE companion_device_credentials (
    device_id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id) ON DELETE RESTRICT,
    token_hash CHAR(64) NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    revoked_at TIMESTAMPTZ,
    CONSTRAINT companion_device_credentials_device_tenant_fk
        FOREIGN KEY (tenant_id, device_id)
        REFERENCES companion_devices(tenant_id, id)
        ON DELETE RESTRICT,
    CHECK (token_hash ~ '^[0-9a-f]{64}$')
);
CREATE INDEX companion_device_credentials_active_hash_idx
    ON companion_device_credentials(token_hash)
    WHERE revoked_at IS NULL;

COMMENT ON TABLE companion_device_credentials IS
    'API-internal hashed bearer credentials for paired devices; never expose token hashes through application APIs.';
