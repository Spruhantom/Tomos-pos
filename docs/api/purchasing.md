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
- Supplier invoice recording and purchase-order matching are available through the supplier invoice API and web workspace. Invoice editing, cancellation, supplier statement matching and payment recording remain future work.


## Web application

Open **Suppliers & purchasing** in the TomOS POS workspace.

1. Add a supplier with its company name and optional contact details.
2. Create a draft purchase order by selecting a supplier, delivery location, product, quantity, unit cost and expected delivery date.
3. Review the generated PO reference and issue the order when it is ready to send.
4. When a delivery arrives, enter the quantity received against each outstanding line and record the delivery.
5. Partial receipts leave the order open as `partially_received`; the order closes as `received` when every line is complete. The destination location's stock balance is refreshed after receiving.

The web form supports multiple product lines per purchase order and prevents selecting the same product twice.


## Supplier invoices and purchase-order matching

### `GET /api/v1/supplier-invoices`
Returns the 300 most recent supplier invoices, including supplier, dates, currency, status and totals.

### `POST /api/v1/supplier-invoices`
Records an invoice with product, quantity, unit cost and VAT rate on each line. Amounts use integer minor currency units and quantities support three decimal places. Tax is calculated per line with integer half-up rounding. Optionally provide `supplier_stated_gross_minor` to compare the supplier's printed gross total with the total calculated from the entered lines.

Provide `purchase_order_id` to associate the invoice with an order. Set `match_purchase_order` to true on a line to match it to that product on the order. Matching is allowed only for an order belonging to the same supplier and currency which has received goods. The API prevents invoicing more units than have actually been received, after subtracting quantities already invoiced against the order.

Matched lines include `unit_cost_variance_minor`: invoice unit cost minus the purchase-order unit cost. A positive value means the supplier charged more. Variances are shown for review; they do not silently change the purchase order or stock. Invoice statuses are `recorded`, `partially_matched` and `matched`.

### `GET /api/v1/supplier-invoices/{invoice_id}`
Returns the invoice header, totals and line-level match and unit-cost variance details.

Invoice recording never creates stock movements, marks an invoice paid or initiates a bank payment. Goods receipts remain the only purchasing workflow that adds stock.


## Supplier invoice web workflow

Open **Supplier invoices** in the POS workspace. Select an active supplier, enter the invoice number and dates, add product lines with quantities, unit costs and VAT rates, and optionally select a received purchase order. Tick the match option on each relevant line to reconcile it against received quantities. The workspace previews net, VAT and gross totals before submission.

The invoice register shows recorded totals, matching status and (when entered) the difference between the supplier-stated gross total and the calculated line total. Open **View matching details** to review each matched line's unit-cost variance against the purchase order. A positive variance means the supplier's unit price is higher than the agreed purchase-order price. The server enforces remaining uninvoiced received quantities; the UI's displayed received quantity is informational only.

Invoice recording is not payment approval or payment settlement. Supplier payments are recorded separately using the payment endpoints below. The current workflow does not initiate bank transfers or attach scanned invoice files.

### `GET /api/v1/supplier-invoices/{invoice_id}/payments`
Returns the invoice's recorded payment history in payment-date order. Each record includes amount in minor units, date, method, optional reference and notes.

### `POST /api/v1/supplier-invoices/{invoice_id}/payments`
Records a payment that has already been made. This endpoint does not contact a bank, card processor or payment provider.

```json
{
  "amount_minor": 12500,
  "payment_date": "2026-12-01",
  "method": "bank_transfer",
  "reference": "BANK-REF-1042",
  "notes": "Part payment"
}
```

Supported methods are `bank_transfer`, `cash`, `card`, `cheque` and `other`. Payment dates cannot be in the future. The invoice row is locked while the outstanding balance is calculated and the payment is inserted, preventing concurrent payments from exceeding the invoice total. An overpayment or payment against an already-paid invoice returns `409 Conflict`. The payment, invoice payment-status update and audit event commit in one transaction.

Invoice list and detail responses include `payment_status` (`unpaid`, `partially_paid`, or `paid`), `paid_total_minor` and `outstanding_minor`. Payment history is immutable in this workflow; corrections and reversals are reserved for a dedicated reversal workflow.
