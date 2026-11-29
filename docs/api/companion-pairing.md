# Android companion pairing and authentication API

These endpoints establish the authenticated device identity for the TomOS SumUp companion. Pairing does not itself authorize payment collection.

## Create a pairing code

`POST /api/v1/companion/pairing-codes`

Requires the normal TomOS POS session, an `X-Tenant-ID` header and the `companion.manage` permission. The server returns a random 256-bit hexadecimal code with a five-minute expiry. Display it as a QR payload over a trusted local handoff. Do not log it, put it in analytics, or persist the plaintext; only its SHA-256 digest is stored.

## Redeem on Android

`POST /api/v1/companion/pair`

No POS session cookie is required; possession of the high-entropy code is the proof of pairing authority. Send:

```json
{
  "pairing_code": "<one-time secret>",
  "label": "TomOS Android companion"
}
```

A successful response contains `device_id`, `label` and a random 256-bit `device_token`. The pairing code is consumed atomically. The device token is returned once only; the database stores only its SHA-256 digest. Store the token using Android Keystore-backed encrypted storage and never log or include it in analytics.

## Authenticate the companion

`GET /api/v1/companion/session`

Send the device token as `Authorization: Bearer <device_token>`. The API returns the paired device ID, tenant ID and label, and updates the device's last-seen timestamp. Expired/invalid credentials and revoked devices receive `401 Unauthorized`.

## Manage paired devices

- `GET /api/v1/companion/devices` — authenticated tenant members with `companion.manage` can list devices.
- `DELETE /api/v1/companion/devices/{device_id}` — revoke a device and its bearer credential in one transaction. Subsequent device authentication fails.

## Payment boundary

Device authentication establishes identity only. It does **not** authorize a payment or settle a sale. Before enabling checkout, implement server-issued single-use payment intents bound to tenant, sale, amount, currency and operator; verify the final SumUp transaction against the intent; and reconcile uncertain outcomes. The till must mark a sale paid only after backend verification. Do not treat a successful pairing or session response as payment authorization.
