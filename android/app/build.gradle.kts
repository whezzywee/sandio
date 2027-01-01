plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// The engine's native modules need the NDK's C++ library. fbjni ships Google's build of it.
val cxx: Configuration by configurations.creating
val cxxLibs = tasks.register<Sync>("cxxLibs") {
    from({ zipTree(cxx.singleFile) }) {
        include("jni/*/libc++_shared.so")
        eachFile { path = path.removePrefix("jni/") }
        includeEmptyDirs = false
    }
    into(layout.buildDirectory.dir("cxx"))
}

android {
    namespace = "app.sandio"
    compileSdk = 36
    buildToolsVersion = "36.0.0"

    defaultConfig {
        applicationId = "app.sandio"
        minSdk = 29
        targetSdk = 36
        versionCode = 16
        versionName = "0.15.1"
        // -Pabi=arm64-v8a builds only for real phones and halves the download.
        val abi = providers.gradleProperty("abi").orNull
        ndk { abiFilters += if (abi != null) listOf(abi) else listOf("arm64-v8a", "x86_64") }
    }

    // Test builds use this computer's debug key. Android only installs an update that has the
    // same key, so choose a lasting key before giving the app to other people.
    buildTypes { release { signingConfig = signingConfigs["debug"] } }

    // The engine is a program, not a library. Android only lets an app start programs
    // that were installed with it, and it only installs files named lib*.so.
    sourceSets["main"].jniLibs.srcDirs("engine", "build/cxx")
    packaging {
        jniLibs {
            useLegacyPackaging = true
            keepDebugSymbols += "**/libsandio-peer.so"
        }
    }

    buildFeatures { compose = true; buildConfig = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    cxx("com.facebook.fbjni:fbjni:0.7.0@aar")
    implementation(platform("androidx.compose:compose-bom:2025.12.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.12.4")
    implementation("org.bouncycastle:bcprov-jdk18on:1.87")
    // Reads QR codes from camera pictures on the phone itself.
    implementation("com.google.zxing:core:3.5.3")
    testImplementation("junit:junit:4.13.2")
    // Android's own copy is only a stub outside a phone.
    testImplementation("org.json:json:20250517")
}

tasks.named("preBuild") { dependsOn(cxxLibs) }
