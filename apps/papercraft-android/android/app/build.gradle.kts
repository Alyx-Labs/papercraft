import java.io.File

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

fun readWorkspaceVersion(): String {
    val cargoToml = File(rootDir, "../../../Cargo.toml")
    if (!cargoToml.isFile) return "0.9.3"
    val match = Regex("""^\s*version\s*=\s*"([^"]+)"""", RegexOption.MULTILINE)
        .find(cargoToml.readText())
    return match?.groupValues?.getOrNull(1) ?: "0.9.3"
}

fun versionCodeFromSemver(version: String): Int {
    val core = version.substringBefore('-')
    val parts = core.split('.').mapNotNull { it.toIntOrNull() }
    val major = parts.getOrElse(0) { 0 }
    val minor = parts.getOrElse(1) { 9 }
    val patch = parts.getOrElse(2) { 1 }
    return (major * 10000) + (minor * 100) + patch
}

val resolvedVersionName = System.getenv("PAPERCRAFT_VERSION_NAME")
    ?.takeIf { it.isNotBlank() }
    ?: readWorkspaceVersion()

val resolvedVersionCode = System.getenv("PAPERCRAFT_VERSION_CODE")
    ?.toIntOrNull()
    ?: versionCodeFromSemver(resolvedVersionName)

val ksPath = System.getenv("PAPERCRAFT_ANDROID_KEYSTORE_PATH")?.takeIf { it.isNotBlank() }
val ksPass = System.getenv("PAPERCRAFT_ANDROID_KEYSTORE_PASSWORD") ?: ""
val ksAlias = System.getenv("PAPERCRAFT_ANDROID_KEY_ALIAS") ?: ""
val ksKeyPass = System.getenv("PAPERCRAFT_ANDROID_KEY_PASSWORD") ?: ""
val hasReleaseSigning = ksPath != null && File(ksPath).isFile && ksAlias.isNotBlank()

android {
    namespace = "ink.papercraft.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "ink.papercraft.app"
        minSdk = 26
        targetSdk = 35
        versionCode = resolvedVersionCode
        versionName = resolvedVersionName

        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = File(ksPath!!)
                storePassword = ksPass
                keyAlias = ksAlias
                keyPassword = ksKeyPass
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            signingConfig = if (hasReleaseSigning) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
        debug {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    packaging {
        resources {
            excludes += listOf(
                "META-INF/LICENSE*",
                "META-INF/NOTICE*",
                "META-INF/*.kotlin_module",
            )
        }
        jniLibs {
            useLegacyPackaging = false
        }
    }
}

dependencies {
    implementation("androidx.games:games-activity:4.4.2")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-ktx:1.9.3")
}
