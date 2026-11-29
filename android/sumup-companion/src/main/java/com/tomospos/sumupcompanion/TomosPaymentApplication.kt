package com.tomospos.sumupcompanion
import android.app.Application
import com.sumup.reader.sdk.api.SumUpState
class TomosPaymentApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        SumUpState.init(this)
    }
}
