-- Associate product basket sales with the location where stock must be depleted.
-- Nullable for legacy amount-only sales and existing records created before POS location selection.
ALTER TABLE pos_sales
    ADD COLUMN location_id UUID;

ALTER TABLE pos_sales
    ADD CONSTRAINT pos_sales_tenant_location_fk
    FOREIGN KEY (tenant_id, location_id)
    REFERENCES business_locations(tenant_id, id)
    ON DELETE RESTRICT;

CREATE INDEX pos_sales_location_idx
    ON pos_sales(tenant_id, location_id, created_at DESC)
    WHERE location_id IS NOT NULL;
