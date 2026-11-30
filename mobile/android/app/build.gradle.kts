import java.io.FileInputStream
import java.util.Properties

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

android {
    namespace = "app.rillune.player"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = "27.3.13750724"

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "app.rillune.player"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        // The sound output (AAudio) is an Android 8 thing.
        minSdk = 26
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    // Only for phones the player core was built for: a library's leftovers for others would
    // let the app be installed where it cannot start.
    packaging {
        jniLibs {
            // FFmpeg is a program: it has to be a file of its own once the app is installed.
            useLegacyPackaging = true
            excludes += listOf("arm64-v8a", "armeabi-v7a", "x86_64", "x86")
                .filter { !file("src/main/jniLibs/$it").exists() }
                .map { "lib/$it/**" }
        }
    }

    // The key stays on the publisher's computer; without it a release build is only for testing.
    val keys = rootProject.file("key.properties").takeIf { it.exists() }?.let { file ->
        Properties().apply { FileInputStream(file).use { load(it) } }
    }
    if (keys != null) {
        signingConfigs.create("release") {
            storeFile = file(keys.getProperty("storeFile"))
            storePassword = keys.getProperty("storePassword")
            keyAlias = keys.getProperty("keyAlias")
            keyPassword = keys.getProperty("keyPassword")
        }
    }
    buildTypes {
        release {
            signingConfig = signingConfigs.getByName(if (keys != null) "release" else "debug")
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
