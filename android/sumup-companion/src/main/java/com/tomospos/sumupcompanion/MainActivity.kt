package com.tomospos.sumupcompanion

import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.activity.ComponentActivity
import com.sumup.merchant.reader.api.SumUpAPI
import com.sumup.merchant.reader.api.SumUpCardReaderPageContract
import com.sumup.merchant.reader.api.SumUpCheckoutContract
import com.sumup.merchant.reader.api.SumUpLogin
import com.sumup.merchant.reader.api.SumUpLoginContract
import com.sumup.merchant.reader.api.SumUpPayment
import java.math.BigDecimal
import java.util.UUID

class MainActivity : ComponentActivity() {
    private lateinit var status: TextView
    private lateinit var amount: EditText
    private lateinit var sandboxAcknowledgement: CheckBox

    private val loginLauncher = registerForActivityResult(SumUpLoginContract()) { result ->
        val code = result.data?.getIntExtra(SumUpAPI.Response.RESULT_CODE, -1)
        if (code == SumUpAPI.Response.ResultCode.SUCCESSFUL) {
            updateStatus("SumUp merchant connected. Pair your Solo Lite reader.")
        } else {
            updateStatus("SumUp sign-in was not completed. " +
                result.data?.getStringExtra(SumUpAPI.Response.MESSAGE).orEmpty())
        }
    }

    private val readerLauncher = registerForActivityResult(SumUpCardReaderPageContract()) {
        refreshReaderStatus()
    }

    private val checkoutLauncher = registerForActivityResult(SumUpCheckoutContract()) { result ->
        val data = result.data
        val code = data?.getIntExtra(SumUpAPI.Response.RESULT_CODE, -1)
        when (code) {
            SumUpAPI.Response.ResultCode.SUCCESSFUL -> {
                val transactionCode = data?.getStringExtra(SumUpAPI.Response.TX_CODE).orEmpty()
                clearPendingTransactionId()
                updateStatus("SumUp reports payment successful. Transaction: $transactionCode")
            }
            SumUpAPI.Response.ResultCode.ERROR_UNKNOWN_TRANSACTION_STATUS ->
                updateStatus("Payment status is unknown. Attempt ${pendingTransactionId().orEmpty()} is saved. Do not retry until it is reconciled in SumUp.")
            else -> updateStatus(
                "Payment was not confirmed. Attempt ${pendingTransactionId().orEmpty()} remains locked until its status is reconciled. " +
                    data?.getStringExtra(SumUpAPI.Response.MESSAGE).orEmpty()
            )
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        buildScreen()
        refreshReaderStatus()
    }

    private fun buildScreen() {
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(28, 32, 28, 32)
        }
        content.addView(TextView(this).apply {
            text = "TomOS SumUp Companion"
            textSize = 24f
            setTextColor(0xff14213d.toInt())
        })
        content.addView(TextView(this).apply {
            text = "Connect a SumUp Solo Lite reader over Bluetooth."
            textSize = 15f
        })
        status = TextView(this).apply {
            textSize = 14f
            setPadding(0, 20, 0, 20)
        }
        content.addView(status)
        content.addView(actionButton("Sign in to SumUp") { signIn() })
        content.addView(actionButton("Pair / manage Solo Lite") {
            if (isMerchantLoggedIn()) readerLauncher.launch(null)
            else updateStatus("Sign in to SumUp first.")
        })
        content.addView(actionButton("Refresh reader connection") { refreshReaderStatus() })
        content.addView(TextView(this).apply {
            text = "Sandbox checkout test"
            textSize = 18f
            setPadding(0, 28, 0, 8)
        })
        amount = EditText(this).apply {
            hint = "Amount in GBP, e.g. 1.00"
            inputType = 8194
            setText("1.00")
        }
        sandboxAcknowledgement = CheckBox(this).apply {
            text = "I have signed in with a SumUp sandbox merchant account"
            isEnabled = BuildConfig.SANDBOX_CHECKOUT_ENABLED
        }
        content.addView(amount)
        content.addView(sandboxAcknowledgement)
        content.addView(actionButton("Run sandbox reader payment") { startSandboxCheckout() }.apply {
            isEnabled = BuildConfig.SANDBOX_CHECKOUT_ENABLED
        })
        content.addView(TextView(this).apply {
            text = "This initial companion build is for sandbox SDK validation only. It is not yet linked to a TomOS POS sale and must not be used to collect live payments."
            textSize = 12f
            setPadding(0, 20, 0, 0)
        })
        setContentView(ScrollView(this).apply { addView(content) })
    }

    private fun actionButton(label: String, action: () -> Unit) = Button(this).apply {
        text = label
        gravity = Gravity.CENTER
        setOnClickListener { action() }
        layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = 8 }
    }

    private fun signIn() {
        val key = BuildConfig.SUMUP_AFFILIATE_KEY
        if (key.isBlank()) {
            updateStatus("Missing SUMUP_AFFILIATE_KEY. Configure it in local Gradle properties; never commit the key.")
            return
        }
        loginLauncher.launch(SumUpLogin.builder(key).build())
    }

    private fun isMerchantLoggedIn(): Boolean = SumUpAPI.getCurrentMerchant() != null

    private fun refreshReaderStatus() {
        val pending = pendingTransactionId()
        if (pending != null) {
            updateStatus("Unreconciled payment attempt $pending. Do not start another payment until you have checked its status in SumUp.")
            return
        }
        val connected = runCatching { SumUpAPI.isCardReaderConnected() }.getOrDefault(false)
        updateStatus(if (connected) "SumUp reader connected." else "No reader connection detected. Sign in and pair your Solo Lite.")
    }

    private fun pendingTransactionId(): String? =
        getSharedPreferences("sumup_companion_payments", MODE_PRIVATE)
            .getString("pending_foreign_transaction_id", null)

    private fun savePendingTransactionId(id: String) {
        getSharedPreferences("sumup_companion_payments", MODE_PRIVATE)
            .edit()
            .putString("pending_foreign_transaction_id", id)
            .apply()
    }

    private fun clearPendingTransactionId() {
        getSharedPreferences("sumup_companion_payments", MODE_PRIVATE)
            .edit()
            .remove("pending_foreign_transaction_id")
            .apply()
    }

    private fun startSandboxCheckout() {
        if (!BuildConfig.SANDBOX_CHECKOUT_ENABLED) {
            updateStatus("Sandbox checkout is disabled in this build.")
            return
        }
        val unresolvedAttempt = pendingTransactionId()
        if (unresolvedAttempt != null) {
            updateStatus("Payment attempt $unresolvedAttempt is still unresolved. Reconcile it in SumUp before retrying.")
            return
        }
        if (!sandboxAcknowledgement.isChecked) {
            updateStatus("Confirm that the logged-in SumUp account is a sandbox merchant.")
            return
        }
        if (!isMerchantLoggedIn()) {
            updateStatus("Sign in to your SumUp sandbox merchant first.")
            return
        }
        if (!SumUpAPI.isCardReaderConnected()) {
            updateStatus("Connect your Solo Lite reader before starting checkout.")
            return
        }
        val value = runCatching { BigDecimal(amount.text.toString().trim()) }.getOrNull()
        if (value == null || value < BigDecimal("1.00") || value.scale() > 2) {
            updateStatus("Enter a valid GBP amount of at least £1.00 with no more than two decimal places.")
            return
        }
        val merchantCurrency = SumUpAPI.getCurrentMerchant()?.currency?.isoCode
        if (merchantCurrency != BuildConfig.PAYMENT_CURRENCY) {
            updateStatus("Currency mismatch: merchant uses $merchantCurrency but this build is configured for ${BuildConfig.PAYMENT_CURRENCY}.")
            return
        }
        val currency = runCatching {
            SumUpPayment.Currency.valueOf(BuildConfig.PAYMENT_CURRENCY)
        }.getOrNull()
        if (currency == null) {
            updateStatus("Unsupported payment currency configured in this build.")
            return
        }
        val foreignTransactionId = UUID.randomUUID().toString()
        val payment = SumUpPayment.builder()
            .total(value)
            .currency(currency)
            .foreignTransactionId(foreignTransactionId)
            .configureRetryPolicy(2_000, 60_000, true)
            .build()
        savePendingTransactionId(foreignTransactionId)
        SumUpAPI.prepareForCheckout()
        updateStatus("Preparing the Solo Lite for sandbox checkout…")
        checkoutLauncher.launch(payment)
    }

    private fun updateStatus(message: String) {
        status.text = message
    }
}
