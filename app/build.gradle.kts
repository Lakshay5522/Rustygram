import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// ---------------------------------------------------------------------------
// Local configuration
// ---------------------------------------------------------------------------
// local.properties (never committed) must contain:
//   rustgram.apiId=<your api_id from my.telegram.org>
//   rustgram.apiHash=<your api_hash>
// See README.md. Missing values are passed through as 0 / "" so the project
// still assembles; the app then reports the missing credential at runtime
// instead of silently failing inside TDLib.
val localProps = Properties().apply {
    val f = rootProject.file("local.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}

fun prop(key: String, fallback: String = ""): String =
    localProps.getProperty(key) ?: System.getenv(key) ?: fallback

val abiList: List<String> =
    (project.findProperty("rustgram.abiList") as? String ?: "arm64-v8a,armeabi-v7a")
        .split(",").map { it.trim() }.filter { it.isNotEmpty() }

val rustProfile: String = (project.findProperty("rustProfile") as? String) ?: "debug"

android {
    namespace = "com.rustgram.app"
    compileSdk = 34
    ndkVersion = "26.1.10909125"

    defaultConfig {
        applicationId = "com.rustgram.app"
        minSdk = 26
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            abiFilters += abiList
        }

        buildConfigField("int", "TG_API_ID", prop("rustgram.apiId", "0"))
        buildConfigField("String", "TG_API_HASH", "\"${prop("rustgram.apiHash")}\"")
    }

    signingConfigs {
        val keystorePropsFile = rootProject.file("keystore.properties")
        if (keystorePropsFile.exists()) {
            create("release") {
                val kp = Properties().apply {
                    keystorePropsFile.inputStream().use { load(it) }
                }
                storeFile = rootProject.file(kp.getProperty("storeFile"))
                storePassword = kp.getProperty("storePassword")
                keyAlias = kp.getProperty("keyAlias")
                keyPassword = kp.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
            applicationIdSuffix = ".debug"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            // Null when keystore.properties is absent: the release APK is then
            // produced unsigned (use scripts/build-release.sh to sign).
            signingConfig = signingConfigs.findByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    composeOptions {
        kotlinCompilerExtensionVersion = "1.5.14"
    }

    packaging {
        resources.excludes += setOf("/META-INF/{AL2.0,LGPL2.1}")
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.06.00")
    implementation(composeBom)

    implementation("androidx.core:core-ktx:1.13.1")
    implementation("androidx.activity:activity-compose:1.9.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.8.1")

    debugImplementation("androidx.compose.ui:ui-tooling")
}

// ---------------------------------------------------------------------------
// Rust core
// ---------------------------------------------------------------------------
// Builds librustgram_core.so for every ABI in rustgram.abiList and drops it in
// app/src/main/jniLibs/<abi>/. The script is idempotent; it fails loudly when
// cargo or the NDK is missing rather than producing an APK without the core.
val buildRust = tasks.register<Exec>("buildRust") {
    group = "rust"
    description = "Builds the Rust core for ${abiList.joinToString(",")} ($rustProfile)"
    workingDir = rootProject.projectDir
    commandLine("bash", "scripts/build-rust.sh", rustProfile, abiList.joinToString(","))
}

tasks.named("preBuild") {
    dependsOn(buildRust)
}

// Verifies that the TDLib shared object is present for every ABI before the
// APK is packaged, so a missing libtdjson.so fails the build instead of the app.
val checkTdjson = tasks.register("checkTdjson") {
    group = "rust"
    description = "Fails if libtdjson.so is missing from jniLibs"
    doLast {
        val missing = abiList.filter { abi ->
            !file("src/main/jniLibs/$abi/libtdjson.so").exists()
        }
        if (missing.isNotEmpty()) {
            throw GradleException(
                "libtdjson.so missing for: ${missing.joinToString(", ")}.\n" +
                    "Run scripts/fetch-tdlib.sh (see README.md) or drop prebuilt " +
                    "libtdjson.so into app/src/main/jniLibs/<abi>/."
            )
        }
    }
}

tasks.named("preBuild") {
    dependsOn(checkTdjson)
}
