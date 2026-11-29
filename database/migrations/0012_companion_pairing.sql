-- Short-lived, single-use QR pairing codes and tenant-scoped companion registrations.
-- Pairing-code hashes are only queried by the server-side redemption handler; plaintext
-- codes are returned once and are never stored.
CREATE TABLE companion_pairing_codes (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL REFERENCES tenants(id) ON DELETE RESTRICT,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    code_hash CHAR(64) NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    CHECK (expires_at > created_at)
);
CREATE INDEX companion_pairing_codes_expiry_idx
    ON companion_pairing_codes(expires_at)
    WHERE consumed_at IS NULL;

CREATE TABLE companion_devices (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL REFERENCES tenants(id) ON DELETE RESTRICT,
    paired_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    label TEXT NOT NULL DEFAULT 'Android companion'
        CHECK (char_length(label) BETWEEN 1 AND 80),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    UNIQUE (tenant_id, id)
);
CREATE INDEX companion_devices_tenant_created_idx
    ON companion_devices(tenant_id, created_at DESC);

ALTER TABLE companion_devices ENABLE ROW LEVEL SECURITY;
ALTER TABLE companion_devices FORCE ROW LEVEL SECURITY;
CREATE POLICY companion_devices_tenant_isolation ON companion_devices
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

INSERT INTO permissions (permission_key, description)
VALUES ('companion.manage', 'Pair and revoke POS companion devices')
ON CONFLICT (permission_key) DO NOTHING;

-- Existing tenant owners receive the new device-management permission.
-- Future tenants receive it through initial setup's full Owner permission grant.
INSERT INTO role_permissions (tenant_id, role_id, permission_id)
SELECT r.tenant_id, r.id, p.id
FROM roles r
JOIN permissions p ON p.permission_key = 'companion.manage'
WHERE r.tenant_id IS NOT NULL AND r.role_key = 'owner'
ON CONFLICT DO NOTHING;

ALTER TABLE companion_pairing_codes ENABLE ROW LEVEL SECURITY;
ALTER TABLE companion_pairing_codes FORCE ROW LEVEL SECURITY;
CREATE POLICY companion_pairing_code_insert ON companion_pairing_codes
    FOR INSERT
    WITH CHECK (
        tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid
        AND created_by = NULLIF(current_setting('app.user_id', TRUE), '')::uuid
    );
CREATE POLICY companion_pairing_code_lookup ON companion_pairing_codes
    FOR SELECT
    USING (
        code_hash = NULLIF(current_setting('app.pairing_code_hash', TRUE), '')
    );
CREATE POLICY companion_pairing_code_consume ON companion_pairing_codes
    FOR UPDATE
    USING (
        code_hash = NULLIF(current_setting('app.pairing_code_hash', TRUE), '')
    )
    WITH CHECK (
        tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid
    );
