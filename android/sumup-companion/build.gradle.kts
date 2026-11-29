plugins {
    id("com.android.application")
}
val affiliateKey = providers.gradleProperty("SUMUP_AFFILIATE_KEY").orElse("")
val sandboxCheckoutEnabled = providers.gradleProperty("TOMOS_SANDBOX_CHECKOUT").orElse("false")
val paymentCurrency = providers.gradleProperty("TOMOS_PAYMENT_CURRENCY").orElse("GBP")
android {
    namespace = "com.tomospos.sumupcompanion"
    compileSdk = 37
    defaultConfig {
        applicationId = "com.tomospos.sumupcompanion"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        buildConfigField("String", "SUMUP_AFFILIATE_KEY", "\"${affiliateKey.get()}\"")
        buildConfigField("boolean", "SANDBOX_CHECKOUT_ENABLED", sandboxCheckoutEnabled.get())
        buildConfigField("String", "PAYMENT_CURRENCY", "\"${paymentCurrency.get()}\"")
    }
    buildFeatures { buildConfig = true }
    compileOptions {
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlin {
        compilerOptions {
            jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }
}
dependencies {
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs:2.1.5")
    // SumUp SDK metadata leaves Compose artifacts versionless; constrain them via the official Compose BOM.
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.activity:activity-ktx:1.12.2")
    implementation("com.sumup:merchant-sdk:7.2.0")
}
