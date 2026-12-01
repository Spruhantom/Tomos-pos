-- Record supplier invoice payments without initiating external transfers.
ALTER TABLE pos_supplier_invoices
    ADD COLUMN payment_status TEXT NOT NULL DEFAULT 'unpaid'
        CHECK (payment_status IN ('unpaid', 'partially_paid', 'paid'));

CREATE TABLE pos_supplier_invoice_payments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL,
    invoice_id UUID NOT NULL,
    amount_minor BIGINT NOT NULL CHECK (amount_minor > 0),
    payment_date DATE NOT NULL,
    method TEXT NOT NULL CHECK (method IN ('bank_transfer', 'cash', 'card', 'cheque', 'other')),
    reference TEXT,
    notes TEXT,
    recorded_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (tenant_id, invoice_id)
        REFERENCES pos_supplier_invoices(tenant_id, id) ON DELETE RESTRICT,
    UNIQUE (tenant_id, id),
    CHECK (reference IS NULL OR length(reference) <= 160),
    CHECK (notes IS NULL OR length(notes) <= 2000)
);
CREATE INDEX pos_supplier_invoice_payments_invoice_idx
    ON pos_supplier_invoice_payments(tenant_id, invoice_id, payment_date DESC, created_at DESC);
ALTER TABLE pos_supplier_invoice_payments ENABLE ROW LEVEL SECURITY;
ALTER TABLE pos_supplier_invoice_payments FORCE ROW LEVEL SECURITY;
CREATE POLICY pos_supplier_invoice_payments_tenant_isolation
    ON pos_supplier_invoice_payments
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', TRUE), '')::uuid);
