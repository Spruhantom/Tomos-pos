# Android companion pairing API

These endpoints establish the first pairing handshake for the TomOS SumUp companion. They do not yet authorize a device to initiate or confirm payments.

## Create a pairing code

`POST /api/v1/companion/pairing-codes`

Requires the normal TomOS POS session, an `X-Tenant-ID` header and the `companion.manage` permission.

The server returns a random 256-bit hexadecimal code and a five-minute expiry:

```json
{
  "pairing_code": "<one-time secret>",
  "expires_in_seconds": 300
}
```

Display the code as a QR payload over a trusted local handoff. Do not log it, put it in analytics, or persist the plaintext. The database stores only its SHA-256 digest.

## Redeem on Android

`POST /api/v1/companion/pair`

No POS session cookie is required; possession of the high-entropy code is the proof of pairing authority. Send:

```json
{
  "pairing_code": "<one-time secret>",
  "label": "TomOS Android companion"
}
```

A successful response contains the new tenant-scoped device ID and label. The code is consumed atomically; expired, malformed, unknown or already-used codes cannot register a device.

## Manage paired devices

- `GET /api/v1/companion/devices` — authenticated tenant members with `companion.manage` can list devices.
- `DELETE /api/v1/companion/devices/{device_id}` — revoke a device registration.

## Important current limitation

The pairing endpoint currently registers the device but does **not** issue a device bearer credential. A device ID is an identifier, not an authentication secret. Companion device authentication, revocation enforcement on device requests, server-issued sale-bound payment intents and provider transaction verification must be implemented before the Android app can initiate a POS payment. Do not treat a successful pairing response as payment authorization.
