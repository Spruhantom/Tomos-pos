# Stocktaking API

All endpoints require an authenticated session and tenant context. Stock reads require `inventory.read`; creating, editing and completing counts require `inventory.manage`.

## Start a stocktake

`POST /api/v1/stock/counts`

Body:

```json
{ "location_id": "00000000-0000-0000-0000-000000000000" }
```

Creates an open count for an active location in the current tenant. The server snapshots the expected on-hand quantity for every active product from the stock movement ledger. Quantities are represented as decimal strings with up to three fractional digits.

## Read a stocktake

`GET /api/v1/stock/counts/{count_id}`

Returns the count status, location and product lines with expected and counted quantities.

## Save physical counts

`PUT /api/v1/stock/counts/{count_id}/lines`

Body:

```json
{
  "lines": [
    { "product_id": "00000000-0000-0000-0000-000000000000", "counted_quantity": "12.000" }
  ]
}
```

Accepts non-negative quantities with up to three decimal places. A count must remain open; product lines must belong to the count. Duplicate product lines and invalid quantities are rejected.

## Complete a stocktake

`POST /api/v1/stock/counts/{count_id}/complete`

Requires every product line to have a physical count. In one transaction, the API writes a `count_adjustment` movement for each non-zero variance, marks the count complete and records an audit event. Stock movements are append-only; corrections must be represented by further movements.
