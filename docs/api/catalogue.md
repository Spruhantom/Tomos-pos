# Product catalogue API

All routes require an authenticated session, an `X-Tenant-ID` header and the relevant tenant permission. Catalogue mutations are recorded in the append-only audit ledger.

## List and search products

`GET /api/v1/products?q={search}`

Requires `catalogue.read`. Returns active products for the selected tenant. Search matches product name, SKU and exact barcode.

## Create a product

`POST /api/v1/products`

Requires `catalogue.manage`.

```json
{
  "name": "Example product",
  "sku": "SKU-001",
  "barcode": "5012345678900",
  "description": "Optional product description",
  "unit_price_minor": 1299,
  "currency": "GBP",
  "tax_rate_bps": 2000
}
```

Returns `201 Created`. Price is an integer in the currency's minor unit. SKU and barcode are optional and unique per tenant. A uniqueness conflict returns `409 Conflict`.

## Update a product

`PUT /api/v1/products/{product_id}`

Requires `catalogue.manage`. The request uses the same complete product fields as create. Updates only an active product in the current tenant, returns the updated record, and writes an audit event. Duplicate SKU/barcode returns `409 Conflict`; a missing or archived product returns `404 Not Found`.

## Archive a product

`DELETE /api/v1/products/{product_id}`

Requires `catalogue.manage`. This is a soft archive: it sets `is_active` to false rather than deleting the row. Existing sales and historical snapshots are not modified. Returns `204 No Content` and records an audit event.

## Current barcode limitation

The current schema supports one optional barcode per product. Multiple barcode aliases, symbology validation and printable labels remain planned work.
