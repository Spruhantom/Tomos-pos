-- Tenant-scoped supplier directory and purchase-order receiving.
CREATE TABLE pos_suppliers (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL REFERENCES tenants(id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    contact_name TEXT,
    email TEXT,
    phone TEXT,
    website TEXT,
    address_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    notes TEXT,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX pos_suppliers_tenant_name_unique ON pos_suppliers(tenant_id, lower(name));
CREATE INDEX pos_suppliers_active_name_idx ON pos_suppliers(tenant_id, is_active, lower(name));
ALTER TABLE pos_suppliers ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_suppliers FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_suppliers_tenant_isolation ON pos_suppliers
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

CREATE TABLE pos_purchase_orders (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL,
    supplier_id UUID NOT NULL,
    location_id UUID NOT NULL,
    po_number TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'ordered', 'partially_received', 'received', 'cancelled')),
    currency_code CHAR(3) NOT NULL DEFAULT 'GBP',
    expected_delivery_date DATE,
    notes TEXT,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    ordered_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    ordered_at TIMESTAMPTZ,
    received_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (tenant_id, supplier_id) REFERENCES pos_suppliers(tenant_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (tenant_id, location_id) REFERENCES business_locations(tenant_id, id) ON DELETE RESTRICT,
    UNIQUE (tenant_id, id),
    UNIQUE (tenant_id, po_number)
);
CREATE INDEX pos_purchase_orders_supplier_idx ON pos_purchase_orders(tenant_id, supplier_id, created_at DESC);
CREATE INDEX pos_purchase_orders_status_idx ON pos_purchase_orders(tenant_id, status, created_at DESC);
ALTER TABLE pos_purchase_orders ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_purchase_orders FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_purchase_orders_tenant_isolation ON pos_purchase_orders
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

CREATE TABLE pos_purchase_order_lines (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL,
    purchase_order_id UUID NOT NULL,
    product_id UUID NOT NULL,
    ordered_quantity NUMERIC(18, 3) NOT NULL CHECK (ordered_quantity > 0),
    received_quantity NUMERIC(18, 3) NOT NULL DEFAULT 0 CHECK (received_quantity >= 0),
    unit_cost_minor BIGINT NOT NULL CHECK (unit_cost_minor >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (tenant_id, purchase_order_id) REFERENCES pos_purchase_orders(tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, product_id) REFERENCES pos_products(tenant_id, id) ON DELETE RESTRICT,
    UNIQUE (tenant_id, purchase_order_id, product_id),
    CHECK (received_quantity <= ordered_quantity)
);
CREATE INDEX pos_purchase_order_lines_order_idx ON pos_purchase_order_lines(tenant_id, purchase_order_id);
ALTER TABLE pos_purchase_order_lines ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_purchase_order_lines FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_purchase_order_lines_tenant_isolation ON pos_purchase_order_lines
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

INSERT INTO permissions (permission_key, description) VALUES
    ('suppliers.read', 'View suppliers and purchase orders'),
    ('suppliers.manage', 'Manage suppliers and purchase orders')
ON CONFLICT (permission_key) DO NOTHING;
INSERT INTO role_permissions (tenant_id, role_id, permission_id)
SELECT r.tenant_id, r.id, p.id
FROM roles r JOIN permissions p ON p.permission_key IN ('suppliers.read', 'suppliers.manage')
WHERE r.role_key = 'owner'
ON CONFLICT DO NOTHING;
INSERT INTO role_permissions (tenant_id, role_id, permission_id)
SELECT r.tenant_id, r.id, p.id
FROM roles r JOIN permissions p ON p.permission_key = 'suppliers.read'
WHERE r.role_key = 'staff'
ON CONFLICT DO NOTHING;
