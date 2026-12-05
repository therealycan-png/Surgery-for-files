import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "app.surgeryforfiles.docsurgery"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

dependencies {
    // FileProvider (share files with other apps) and activity results
    // (folder picker). The app already ships both, so the plugin only
    // compiles against them.
    compileOnly("androidx.core:core:1.13.1")
    compileOnly("androidx.activity:activity:1.10.1")
    compileOnly("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation(project(":tauri-android"))
}
