plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "app.cctvmanager"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    defaultConfig {
        applicationId = "app.cctvmanager"
        minSdk = 29
        targetSdk = 36
        versionCode = 2
        versionName = "1.1"
    }
    // A release is signed with your own key when these are set; otherwise it is not signed, so that nobody publishes one with the test key by accident. For your own phone, use a debug build.
    val store = System.getenv("CCTV_MANAGER_KEYSTORE")
    if (store != null) signingConfigs.create("own") {
        storeFile = file(store)
        storePassword = System.getenv("CCTV_MANAGER_KEY_PASSWORD")
        keyAlias = "cctv-manager"
        keyPassword = System.getenv("CCTV_MANAGER_KEY_PASSWORD")
    }
    buildTypes {
        debug { ndk { abiFilters += listOf("arm64-v8a", "x86_64") } }
        release {
            // CCTV_MANAGER_ABIS=x86_64 makes a release build that runs on an emulator.
            ndk { abiFilters += System.getenv("CCTV_MANAGER_ABIS")?.split(",") ?: listOf("arm64-v8a", "armeabi-v7a") }
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "rules.pro")
            signingConfig = if (store != null) signingConfigs.getByName("own") else null
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
}

kotlin {
    compilerOptions {
        freeCompilerArgs.addAll("-opt-in=androidx.compose.material3.ExperimentalMaterial3Api", "-opt-in=androidx.compose.foundation.ExperimentalFoundationApi")
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
}
