# Suppliers and purchase orders API

All endpoints require an authenticated tenant session. Supplier and purchase-order data is tenant isolated by PostgreSQL row-level security.

## Permissions

- `suppliers.read`: list and view suppliers and purchase orders.
- `suppliers.manage`: create suppliers and purchase orders, issue orders and receive deliveries.

Owners receive both permissions. Staff receive read-only access by default; an owner can grant `suppliers.manage` through role management.

## Suppliers

### `GET /api/v1/suppliers`

Returns the tenant's suppliers, including inactive records.

### `POST /api/v1/suppliers`

Creates a supplier.

```json
{
  "name": "Example Wholesale Ltd",
  "contact_name": "Accounts team",
  "email": "orders@example.invalid",
  "phone": "+44 20 0000 0000",
  "website": "https://example.invalid",
  "address": { "line1": "1 High Street", "town": "London", "postcode": "SW1A 1AA", "country": "GB" },
  "notes": "Account reference held by the business"
}
```

The name is required and unique within the tenant (case-insensitive). Optional contact fields are length-limited. A duplicate supplier name returns `409 Conflict`.

## Purchase orders

### `GET /api/v1/purchase-orders`

Returns up to the 200 most recently created orders, with supplier and line details.

### `POST /api/v1/purchase-orders`

Creates a draft purchase order. Each product may appear once per order. Quantities support up to three decimal places; unit cost is integer minor units (pence for GBP).

```json
{
  "supplier_id": "SUPPLIER_UUID",
  "location_id": "LOCATION_UUID",
  "currency_code": "GBP",
  "expected_delivery_date": "2026-12-10",
  "notes": "Deliver to goods-in",
  "lines": [
    { "product_id": "PRODUCT_UUID", "ordered_quantity": "12", "unit_cost_minor": 1250 },
    { "product_id": "ANOTHER_PRODUCT_UUID", "ordered_quantity": "2.5", "unit_cost_minor": 499 }
  ]
}
```

The API verifies that the supplier, location and products are active and belong to the authenticated tenant. The server generates a unique `PO-XXXXXXXXXX` reference. Orders start in `draft` and do not change stock.

### `GET /api/v1/purchase-orders/{purchase_order_id}`

Returns one order and its line-level ordered and received quantities.

### `POST /api/v1/purchase-orders/{purchase_order_id}/issue`

Moves a draft order to `ordered`. Only draft orders can be issued.

### `POST /api/v1/purchase-orders/{purchase_order_id}/receipts`

Posts a partial or complete delivery. Only `ordered` and `partially_received` orders can receive stock. Each line must be an outstanding line on that order. Over-receiving is rejected with `409 Conflict`.

```json
{
  "note": "Delivery note DN-1042",
  "lines": [
    { "purchase_order_line_id": "ORDER_LINE_UUID", "quantity": "5" }
  ]
}
```

Each accepted line updates its received quantity and creates a `received` movement in `pos_stock_movements` for the purchase order's destination location. The line update, stock movement, order status transition and audit event commit in one transaction. The order becomes `partially_received` while quantities remain outstanding and `received` once every line is complete.

## Status and safety notes

- `draft`: created but not issued; no stock effect.
- `ordered`: issued and awaiting delivery.
- `partially_received`: one or more quantities received, with outstanding quantities remaining.
- `received`: all ordered quantities received.
- `cancelled`: reserved for a future cancellation workflow; cancellation is not currently exposed.
- Supplier, order and order-line tables have tenant RLS policies.
- Purchase-order receiving writes to the existing append-only stock ledger; it never edits stock balances directly.
- All supplier and purchasing mutations write server-defined audit events in the same transaction.
- The current release adds API and database foundations. A dedicated purchasing screen, editing/cancellation workflows, supplier statement matching and supplier invoice reconciliation remain follow-up work.


## Web application

Open **Suppliers & purchasing** in the TomOS POS workspace.

1. Add a supplier with its company name and optional contact details.
2. Create a draft purchase order by selecting a supplier, delivery location, product, quantity, unit cost and expected delivery date.
3. Review the generated PO reference and issue the order when it is ready to send.
4. When a delivery arrives, enter the quantity received against each outstanding line and record the delivery.
5. Partial receipts leave the order open as `partially_received`; the order closes as `received` when every line is complete. The destination location's stock balance is refreshed after receiving.

The first web form creates one product line per purchase order. The API supports multiple lines, so multi-line order entry can be added without a database change.
