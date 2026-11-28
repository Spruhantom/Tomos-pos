-- Persisted draft baskets are separate from financial sales and cannot be paid directly.
CREATE TABLE pos_held_sales (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL REFERENCES tenants(id) ON DELETE RESTRICT,
    title TEXT NOT NULL DEFAULT '' CHECK (char_length(title) <= 120),
    currency CHAR(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    net_minor BIGINT NOT NULL CHECK (net_minor >= 0),
    tax_minor BIGINT NOT NULL CHECK (tax_minor >= 0),
    amount_minor BIGINT NOT NULL CHECK (amount_minor > 0),
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    updated_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id),
    CHECK (net_minor + tax_minor = amount_minor)
);
CREATE INDEX pos_held_sales_tenant_updated_idx
    ON pos_held_sales(tenant_id, updated_at DESC);

CREATE TABLE pos_held_sale_lines (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL REFERENCES tenants(id) ON DELETE RESTRICT,
    held_sale_id UUID NOT NULL,
    product_id UUID NOT NULL,
    product_name TEXT NOT NULL CHECK (char_length(product_name) BETWEEN 1 AND 200),
    product_sku TEXT,
    quantity INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 10000),
    unit_price_minor BIGINT NOT NULL CHECK (unit_price_minor >= 0),
    tax_rate_bps INTEGER NOT NULL CHECK (tax_rate_bps BETWEEN 0 AND 10000),
    net_minor BIGINT NOT NULL CHECK (net_minor >= 0),
    tax_minor BIGINT NOT NULL CHECK (tax_minor >= 0),
    gross_minor BIGINT NOT NULL CHECK (gross_minor > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (tenant_id, held_sale_id)
        REFERENCES pos_held_sales(tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, product_id)
        REFERENCES pos_products(tenant_id, id) ON DELETE RESTRICT,
    CHECK (net_minor + tax_minor = gross_minor)
);
CREATE INDEX pos_held_sale_lines_parent_idx
    ON pos_held_sale_lines(tenant_id, held_sale_id);

ALTER TABLE pos_held_sales ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_held_sales FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_held_sales_tenant_isolation ON pos_held_sales
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

ALTER TABLE pos_held_sale_lines ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_held_sale_lines FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_held_sale_lines_tenant_isolation ON pos_held_sale_lines
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);
