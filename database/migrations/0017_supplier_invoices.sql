-- Tenant-scoped supplier invoices with received-quantity matching.
CREATE TABLE pos_supplier_invoices (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 tenant_id UUID NOT NULL,
 supplier_id UUID NOT NULL,
 purchase_order_id UUID,
 invoice_number TEXT NOT NULL CHECK (length(trim(invoice_number)) BETWEEN 1 AND 120),
 invoice_date DATE NOT NULL,
 due_date DATE,
 currency_code CHAR(3) NOT NULL DEFAULT 'GBP',
 status TEXT NOT NULL DEFAULT 'recorded' CHECK (status IN ('recorded','partially_matched','matched')),
 net_total_minor BIGINT NOT NULL CHECK (net_total_minor >= 0),
 tax_total_minor BIGINT NOT NULL CHECK (tax_total_minor >= 0),
 gross_total_minor BIGINT NOT NULL CHECK (gross_total_minor >= 0),
 notes TEXT,
 created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
 created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
 updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
 FOREIGN KEY (tenant_id,supplier_id) REFERENCES pos_suppliers(tenant_id,id) ON DELETE RESTRICT,
 FOREIGN KEY (tenant_id,purchase_order_id) REFERENCES pos_purchase_orders(tenant_id,id) ON DELETE RESTRICT,
 UNIQUE (tenant_id,id),
 CHECK (gross_total_minor = net_total_minor + tax_total_minor),
 CHECK (due_date IS NULL OR due_date >= invoice_date)
);
CREATE UNIQUE INDEX pos_supplier_invoice_number_unique ON pos_supplier_invoices(tenant_id,supplier_id,lower(invoice_number));
CREATE INDEX pos_supplier_invoices_status_idx ON pos_supplier_invoices(tenant_id,status,created_at DESC);
ALTER TABLE pos_supplier_invoices ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_supplier_invoices FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_supplier_invoices_tenant_isolation ON pos_supplier_invoices
 USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
 WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

CREATE TABLE pos_supplier_invoice_lines (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
 tenant_id UUID NOT NULL,
 invoice_id UUID NOT NULL,
 product_id UUID NOT NULL,
 purchase_order_id UUID,
 purchase_order_product_id UUID,
 quantity_milli BIGINT NOT NULL CHECK (quantity_milli > 0),
 unit_cost_minor BIGINT NOT NULL CHECK (unit_cost_minor >= 0),
 tax_rate_bps INTEGER NOT NULL CHECK (tax_rate_bps BETWEEN 0 AND 10000),
 net_amount_minor BIGINT NOT NULL CHECK (net_amount_minor >= 0),
 tax_amount_minor BIGINT NOT NULL CHECK (tax_amount_minor >= 0),
 gross_amount_minor BIGINT NOT NULL CHECK (gross_amount_minor = net_amount_minor + tax_amount_minor),
 unit_cost_variance_minor BIGINT,
 matched BOOLEAN NOT NULL DEFAULT FALSE,
 created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
 FOREIGN KEY (tenant_id,invoice_id) REFERENCES pos_supplier_invoices(tenant_id,id) ON DELETE CASCADE,
 FOREIGN KEY (tenant_id,product_id) REFERENCES pos_products(tenant_id,id) ON DELETE RESTRICT,
 FOREIGN KEY (tenant_id,purchase_order_id) REFERENCES pos_purchase_orders(tenant_id,id) ON DELETE RESTRICT,
 FOREIGN KEY (tenant_id,purchase_order_id,purchase_order_product_id)
  REFERENCES pos_purchase_order_lines(tenant_id,purchase_order_id,product_id) ON DELETE RESTRICT,
 CHECK ((purchase_order_id IS NULL) = (purchase_order_product_id IS NULL)),
 CHECK (matched = (purchase_order_id IS NOT NULL))
);
CREATE INDEX pos_supplier_invoice_lines_invoice_idx ON pos_supplier_invoice_lines(tenant_id,invoice_id);
CREATE INDEX pos_supplier_invoice_lines_po_idx ON pos_supplier_invoice_lines(tenant_id,purchase_order_id,purchase_order_product_id) WHERE matched;
ALTER TABLE pos_supplier_invoice_lines ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_supplier_invoice_lines FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_supplier_invoice_lines_tenant_isolation ON pos_supplier_invoice_lines
 USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
 WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);

ALTER TABLE pos_supplier_invoices
    ADD COLUMN supplier_stated_gross_minor BIGINT CHECK (supplier_stated_gross_minor >= 0);
