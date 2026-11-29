# Product catalogue API

All routes require an authenticated session, an `X-Tenant-ID` header and the relevant tenant permission. Catalogue mutations are recorded in the append-only audit ledger.

## Barcode formats

Products support up to 20 barcode values. Each value has one symbology: `EAN_13`, `EAN_8`, `UPC_A`, `UPC_E`, `CODE_128`, `CODE_39` or `QR`. EAN and UPC numeric formats validate their check digits. Code 39 validates its permitted character set; Code 128 and QR values reject control characters and enforce the maximum length. Barcode values are unique within a tenant. Exactly one value is primary when a product has barcodes.

## List and search products

`GET /api/v1/products?q={search}`

Requires `catalogue.read`. Returns active products for the selected tenant. Search matches product name, SKU and any exact primary or alternate barcode. Each product includes a `barcodes` array; the legacy `barcode` field remains the primary value for older clients.

## Create a product

`POST /api/v1/products`

Requires `catalogue.manage`.

```json
{
  "name": "Example product",
  "sku": "SKU-001",
  "barcodes": [
    { "value": "5012345678900", "symbology": "EAN_13", "is_primary": true },
    { "value": "ABC-001", "symbology": "CODE_39", "is_primary": false }
  ],
  "description": "Optional product description",
  "unit_price_minor": 1299,
  "currency": "GBP",
  "tax_rate_bps": 2000
}
```

Returns `201 Created`. Price is an integer in the currency's minor unit. SKU and barcodes are optional and unique per tenant. A uniqueness conflict returns `409 Conflict`. The older single `barcode` field remains accepted and is converted to a primary barcode alias.

## Update a product

`PUT /api/v1/products/{product_id}`

Requires `catalogue.manage`. The request uses the same complete product fields as create. Updates only an active product in the current tenant, returns the updated record, and writes an audit event. Duplicate SKU/barcode returns `409 Conflict`; malformed barcode data returns `400 Bad Request`; a missing or archived product returns `404 Not Found`.

## Archive a product

`DELETE /api/v1/products/{product_id}`

Requires `catalogue.manage`. This is a soft archive: it sets `is_active` to false rather than deleting the row. Existing sales and historical snapshots are not modified. Returns `204 No Content` and records an audit event.

## Printable labels

The management screen can open an A4 label sheet with one text label per barcode. The current template prints the barcode value and symbology as human-readable text; generated machine-readable barcode graphics and dedicated thermal-label sizing are not yet included.
