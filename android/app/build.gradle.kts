plugins {
    id("com.android.application")
}

android {
    namespace = "com.verusminer"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.verusminer"
        minSdk = 21
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            // 32-bit x86 (x86) is intentionally omitted: API 21+ devices and
            // emulators are served by arm64-v8a, armeabi-v7a and x86_64.
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
}
