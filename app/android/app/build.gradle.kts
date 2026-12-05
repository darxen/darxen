import java.util.Properties

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// The upload key (README: "Release builds"). `android/key.properties` is
// gitignored and the keystore lives outside the repository.
val keyProperties = Properties().apply {
    val file = rootProject.file("key.properties")
    if (file.exists()) file.inputStream().use { load(it) }
}
val hasUploadKey = keyProperties.getProperty("storeFile") != null

android {
    namespace = "org.darxen.darxen"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "org.darxen.darxen"
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        versionName = flutter.versionName
    }

    // Two builds of one app. Play reviews any release that declares
    // Android Auto against the car app quality guidelines, so the car
    // service ships only in `auto` (internal testing) and `phone` can go to
    // production without that review.
    flavorDimensions += "car"
    productFlavors {
        // Each upload needs its own versionCode, and both come from the
        // pubspec build number N: phone N*10, auto N*10+1. Play gives a
        // device on a track with both the highest it is eligible for.
        create("phone") {
            dimension = "car"
            versionCode = flutter.versionCode * 10
        }
        create("auto") {
            dimension = "car"
            versionCode = flutter.versionCode * 10 + 1
        }
    }

    signingConfigs {
        if (hasUploadKey) {
            create("release") {
                storeFile = file(keyProperties.getProperty("storeFile"))
                storePassword = keyProperties.getProperty("storePassword")
                keyAlias = keyProperties.getProperty("keyAlias")
                keyPassword = keyProperties.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            signingConfig = if (hasUploadKey) {
                signingConfigs.getByName("release")
            } else {
                // `flutter run --release` still works; the bundle can't be uploaded.
                logger.warn("darxen: no android/key.properties: release builds are signed with the debug key")
                signingConfigs.getByName("debug")
            }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

dependencies {
    // Android Auto: the weather radar on the car display (auto only).
    "autoImplementation"("androidx.car.app:app:1.7.0")
}
