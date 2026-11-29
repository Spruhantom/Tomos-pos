# TomOS SumUp Companion (Android)

Native Android companion for the **SumUp Solo Lite**, using SumUp's official Android Reader SDK. It does not implement the reader Bluetooth protocol itself.

## First milestone

- Initialise the official SumUp SDK.
- Sign in through the SDK merchant login flow.
- Pair/manage Solo Lite through SumUp's reader-management screen.
- Read the SDK reader-connected state.
- Optionally run a sandbox checkout when the build is explicitly configured for sandbox testing.
- Persist the unique foreign transaction ID synchronously before opening checkout; if persistence fails, checkout is not launched.
- Keep unresolved attempts locked across app restarts and prevent duplicate checkout launches while the SDK checkout activity is opening.

The app is **not yet connected to a TomOS POS sale**. Secure POS-to-companion pairing, server-issued single-use payment intents, result callbacks, backend transaction verification/reconciliation and end-to-end tests are follow-on milestones. Do not use this initial build for live payment collection.

## Requirements

- Android SDK 37 for compilation (target SDK 36) and Java 17.
- Android Gradle Plugin 9.2.1 and Kotlin 2.4.0.
- SumUp merchant or sandbox account.
- Affiliate Key registered for application ID `com.tomospos.sumupcompanion`.
- Physical Android device and Solo Lite for Bluetooth acceptance testing.

The SDK requires Android API 26 or later. The project compiles against API 37 because the Compose artifacts pulled in by the current SDK metadata require it; the app target remains API 36. See the [official Android setup guide](https://developer.sumup.com/terminal-payments/sdks/android/setup/) and [quickstart](https://developer.sumup.com/terminal-payments/sdks/android/quickstart/).

## Local build

Create `~/.gradle/gradle.properties` (do not commit it) with:

```properties
SUMUP_AFFILIATE_KEY=your_affiliate_key
TOMOS_SANDBOX_CHECKOUT=true
TOMOS_PAYMENT_CURRENCY=EUR
```

Then run:

```bash
gradle :sumup-companion:assembleDebug
```

The sandbox checkout button is disabled unless `TOMOS_SANDBOX_CHECKOUT=true` is set. For SumUp's documented sandbox example, set `TOMOS_PAYMENT_CURRENCY=EUR` and use a sandbox merchant configured for EUR. The app checks the logged-in merchant currency against this build setting before checkout. The checkbox is only an operator acknowledgement; it does not prove that an account is a sandbox account. For a UK live merchant build, configure `TOMOS_PAYMENT_CURRENCY=GBP` and keep sandbox checkout disabled.

## Payment-attempt safety

- The foreign transaction ID is written with synchronous SharedPreferences `commit()` before the SDK checkout is launched. If the write fails, no checkout is started.
- The pending ID is retained for unknown, cancelled, failed or otherwise unconfirmed results. The operator must reconcile the attempt in SumUp before retrying.
- If the SDK reports success but the local safety lock cannot be cleared durably, the app continues to block another attempt.
- This local lock is a device-side safeguard, not backend payment verification or a substitute for reconciling against SumUp's Transactions API.

## Security

- Never commit Affiliate Keys, merchant credentials, access tokens or signing secrets.
- The Affiliate Key is supplied through local Gradle properties and is not stored in source control.
- A successful SDK result is not yet sufficient to settle a TomOS POS sale; the planned backend callback must verify transaction reference, amount and currency first.
