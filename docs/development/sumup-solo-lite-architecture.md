# SumUp Solo Lite integration decision

## Decision

TomOS POS will target **SumUp Solo Lite** as the preferred reader for the next mobile checkout integration. Solo Lite must not be configured as a Cloud API Solo reader.

The existing server-side Cloud API adapter is for standalone Solo-class readers. SumUp's current reader compatibility guidance lists Solo Lite for its Android and iOS reader SDKs, but not Cloud API. Solo Lite pairs over Bluetooth with a compatible phone or tablet running the companion payment integration.

Official references:
- [Solo Lite reader guide](https://developer.sumup.com/terminal-payments/readers/solo-lite/)
- [In-person integration and reader compatibility](https://developer.sumup.com/terminal-payments/)
- [Mobile SDK overview](https://developer.sumup.com/terminal-payments/sdks/)

## Target architecture

1. The TomOS POS till creates the sale and immutable item/tax snapshots on the backend.
2. The till asks the authenticated Android companion to collect the exact server-calculated amount and currency for that sale.
3. The companion validates the one-time payment intent against the TomOS POS API before opening the SumUp Android SDK payment flow.
4. The SumUp Android SDK pairs with and communicates with Solo Lite over Bluetooth.
5. The companion returns a provider transaction reference and final result to the TomOS POS backend over an authenticated HTTPS request.
6. The backend verifies the transaction against the expected sale, amount, currency, merchant and idempotency reference before settling the sale.
7. The till displays a receipt only after the backend confirms the sale is paid.

The browser must never be trusted to assert that a payment succeeded. SDK handoff, app return, or a reader accepting a request is not final settlement. Uncertain outcomes remain blocked from another tender until reconciled.

## Security and recovery requirements

- Use short-lived, single-use payment intents bound to tenant, sale, amount, currency and authenticated operator.
- Never place SumUp API secrets or long-lived merchant credentials in browser code.
- Persist the checkout and payment attempt before launching the companion.
- On browser refresh, recover the current operator's unpaid sale and its immutable lines from the backend; do not create a replacement sale.
- Make payment-result submission idempotent and reject mismatched sale, amount, currency or transaction references.
- Treat app termination, Bluetooth loss, SDK timeout and network loss as uncertain until provider state is reconciled.
- Never automatically start a second payment after an uncertain outcome.
- Keep sandbox and physical Solo Lite acceptance tests separate; Virtual Solo cannot prove Bluetooth or physical card behaviour.

## Current Android companion scaffold

A first Android application module now lives at `android/sumup-companion`. It initializes the official SumUp SDK, provides merchant login, opens SumUp reader pairing/management, reports reader connection state, and includes an opt-in sandbox checkout screen. It uses the SDK's `SOLO_LITE`-capable reader-management flow rather than a custom Bluetooth protocol. The sandbox checkout is disabled by default and the app is not yet linked to TomOS POS sales.

## Migration plan

- Keep the current Solo Cloud API implementation isolated as a legacy adapter while Solo Lite support is built and tested.
- Extend the Android companion module using the official SumUp Android reader SDK.
- Define the authenticated one-time intent and result APIs before wiring the UI handoff.
- Add recovery after browser refresh and after Android process death.
- Add automated tests for duplicate results, stale intents, mismatched amounts, cancellation, timeout and interrupted Bluetooth.
- Verify the supported SDK version, merchant authentication requirements and UK availability against the current SumUp Android SDK documentation before release.
- Do not advertise Solo Lite as supported until sandbox tests and a physical reader acceptance run pass.

## Current implementation status

The merged checkout recovery API returns the latest unpaid sale created by the signed-in operator, including immutable sale lines and latest payment-attempt state. The till restores that checkout after a page refresh. The companion pairing foundation now issues a random 256-bit pairing code that expires after five minutes, stores only its SHA-256 digest, redeems it once, registers the device under the originating tenant/operator, and supports tenant-scoped device listing and revocation. Successful pairing is audited. The pairing endpoint deliberately does not yet issue a device bearer credential or authorize payment operations; device authentication, payment intents, callbacks and SumUp transaction verification remain required before the companion can initiate POS payments.
