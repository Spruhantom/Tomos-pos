-- Multiple tenant-scoped barcodes per product and the first stocktaking ledger.
CREATE TABLE pos_product_barcodes (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL,
    product_id UUID NOT NULL,
    barcode TEXT NOT NULL CHECK (length(trim(barcode)) BETWEEN 1 AND 128),
    symbology TEXT NOT NULL CHECK (symbology IN ('EAN_13', 'EAN_8', 'UPC_A', 'UPC_E', 'CODE_128', 'CODE_39', 'QR')),
    is_primary BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (tenant_id, product_id)
        REFERENCES pos_products(tenant_id, id) ON DELETE CASCADE,
    UNIQUE (tenant_id, barcode),
    UNIQUE (tenant_id, product_id, barcode)
);

CREATE UNIQUE INDEX pos_product_barcodes_one_primary
    ON pos_product_barcodes(tenant_id, product_id) WHERE is_primary;
CREATE INDEX pos_product_barcodes_product_idx
    ON pos_product_barcodes(tenant_id, product_id);

-- Preserve every existing primary barcode and classify standard numeric formats.
INSERT INTO pos_product_barcodes (tenant_id, product_id, barcode, symbology, is_primary)
SELECT tenant_id, id, barcode,
       CASE
           WHEN barcode ~ '^[0-9]{13}$' THEN 'EAN_13'
           WHEN barcode ~ '^[0-9]{12}$' THEN 'UPC_A'
           WHEN barcode ~ '^[0-9]{8}$' THEN 'EAN_8'
           ELSE 'CODE_128'
       END,
       TRUE
FROM pos_products
WHERE barcode IS NOT NULL AND length(trim(barcode)) BETWEEN 1 AND 128;

ALTER TABLE pos_product_barcodes ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_product_barcodes FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_product_barcodes_tenant_isolation ON pos_product_barcodes
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

-- Make tenant/location a directly referenceable key for inventory foreign keys.
CREATE UNIQUE INDEX business_locations_tenant_id_unique
    ON business_locations(tenant_id, id);

-- Inventory starts with an append-only movement ledger; balances are derived from movements.
CREATE TABLE pos_stock_movements (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL,
    location_id UUID NOT NULL,
    product_id UUID NOT NULL,
    movement_type TEXT NOT NULL CHECK (
        movement_type IN ('opening', 'received', 'sold', 'adjustment', 'transfer_in', 'transfer_out', 'count_adjustment')
    ),
    quantity_delta NUMERIC(18, 3) NOT NULL CHECK (quantity_delta <> 0),
    reference_type TEXT,
    reference_id UUID,
    note TEXT,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (tenant_id, location_id)
        REFERENCES business_locations(tenant_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (tenant_id, product_id)
        REFERENCES pos_products(tenant_id, id) ON DELETE RESTRICT
);
CREATE INDEX pos_stock_movements_balance_idx
    ON pos_stock_movements(tenant_id, location_id, product_id, created_at);
ALTER TABLE pos_stock_movements ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_stock_movements FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_stock_movements_tenant_isolation ON pos_stock_movements
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

CREATE OR REPLACE FUNCTION prevent_stock_movement_mutation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'pos_stock_movements is append-only; % is not permitted', TG_OP
        USING ERRCODE = '55000';
END;
$$;
CREATE TRIGGER pos_stock_movements_no_row_mutation
    BEFORE UPDATE OR DELETE ON pos_stock_movements
    FOR EACH ROW EXECUTE FUNCTION prevent_stock_movement_mutation();
CREATE TRIGGER pos_stock_movements_no_truncate
    BEFORE TRUNCATE ON pos_stock_movements
    FOR EACH STATEMENT EXECUTE FUNCTION prevent_stock_movement_mutation();

CREATE TABLE pos_stock_counts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL,
    location_id UUID NOT NULL,
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'completed', 'cancelled')),
    started_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    completed_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    started_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    completed_at TIMESTAMPTZ,
    FOREIGN KEY (tenant_id, location_id)
        REFERENCES business_locations(tenant_id, id) ON DELETE RESTRICT,
    UNIQUE (tenant_id, id)
);
CREATE INDEX pos_stock_counts_location_idx
    ON pos_stock_counts(tenant_id, location_id, started_at DESC);

CREATE TABLE pos_stock_count_lines (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL,
    count_id UUID NOT NULL,
    product_id UUID NOT NULL,
    expected_quantity NUMERIC(18, 3) NOT NULL,
    counted_quantity NUMERIC(18, 3),
    counted_at TIMESTAMPTZ,
    FOREIGN KEY (tenant_id, count_id)
        REFERENCES pos_stock_counts(tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, product_id)
        REFERENCES pos_products(tenant_id, id) ON DELETE RESTRICT,
    UNIQUE (tenant_id, count_id, product_id)
);
CREATE INDEX pos_stock_count_lines_count_idx
    ON pos_stock_count_lines(tenant_id, count_id);

ALTER TABLE pos_stock_counts ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_stock_counts FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_stock_counts_tenant_isolation ON pos_stock_counts
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);
ALTER TABLE pos_stock_count_lines ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_stock_count_lines FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_stock_count_lines_tenant_isolation ON pos_stock_count_lines
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

INSERT INTO permissions (permission_key, description) VALUES
    ('inventory.read', 'View stock levels and stock counts'),
    ('inventory.manage', 'Start and complete stock counts and record stock movements')
ON CONFLICT (permission_key) DO NOTHING;

INSERT INTO role_permissions (tenant_id, role_id, permission_id)
SELECT r.tenant_id, r.id, p.id
FROM roles r
JOIN permissions p ON p.permission_key IN ('inventory.read', 'inventory.manage')
WHERE r.role_key = 'owner'
ON CONFLICT DO NOTHING;

INSERT INTO role_permissions (tenant_id, role_id, permission_id)
SELECT r.tenant_id, r.id, p.id
FROM roles r
JOIN permissions p ON p.permission_key = 'inventory.read'
WHERE r.role_key = 'staff'
ON CONFLICT DO NOTHING;
