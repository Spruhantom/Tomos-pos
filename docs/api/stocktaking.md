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


## Receive stock

`POST /api/v1/stock/receipts`

Requires `inventory.manage`.

```json
{
  "location_id": "00000000-0000-0000-0000-000000000000",
  "product_id": "00000000-0000-0000-0000-000000000000",
  "quantity": "24",
  "note": "Supplier delivery"
}
```

Records a positive `received` movement for an active product and active location. The movement and audit event commit together. Quantity must be positive and use no more than three decimal places.

## Transfer stock between locations

`POST /api/v1/stock/transfers`

Requires `inventory.manage`.

```json
{
  "source_location_id": "00000000-0000-0000-0000-000000000000",
  "destination_location_id": "00000000-0000-0000-0000-000000000000",
  "product_id": "00000000-0000-0000-0000-000000000000",
  "quantity": "5",
  "note": "Move stock to the high street shop"
}
```

Creates a linked negative `transfer_out` and positive `transfer_in` movement in one transaction. The source must have enough stock; insufficient stock returns `409 Conflict`. The same source and destination are rejected. Product-row locking serialises concurrent movements for a product so two transfers cannot both spend the same available balance.

## Read stock balances

`GET /api/v1/stock/balances?location_id={location_id}`

Requires `inventory.read`. Returns each active product and its current quantity at the selected active location. Balances are derived from the append-only movement ledger, not maintained as a separate mutable counter.


## Stock deduction on completed sales

Product basket checkout now requires an active `location_id` in the current tenant. The till asks the operator to select the sale location and preserves that location when recovering an unpaid checkout after a refresh.

When cash is accepted or SumUp confirms a successful card payment, the payment settlement transaction appends one negative `sold` movement per product to `pos_stock_movements`, linked to the sale. Failed or pending payments do not change stock. Duplicate provider callbacks do not post duplicate movements because the sale/payment transition is applied once.

Stock quantities are derived from the movement ledger. Sales are recorded even when the resulting balance is negative; this preserves the record of a completed payment and highlights that stock needs reconciliation rather than silently losing a paid sale. Use receiving, transfers and stocktaking to correct on-hand quantities.
