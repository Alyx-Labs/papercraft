import java.io.File
import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

fun readWorkspaceVersion(): String {
    val cargoToml = File(rootDir, "../../../Cargo.toml")
    if (!cargoToml.isFile) return "0.9.6"
    var inWorkspacePackage = false
    for (rawLine in cargoToml.readLines()) {
        val line = rawLine.trim()
        if (line.startsWith("[")) {
            inWorkspacePackage = line == "[workspace.package]"
            continue
        }
        if (inWorkspacePackage) {
            val match = Regex("""^version\s*=\s*"([^"]+)"""").find(line)
            if (match != null) {
                return match.groupValues[1]
            }
        }
    }
    return "0.9.6"
}

fun versionCodeFromSemver(version: String): Int {
    val clean = version
        .trim()
        .removePrefix("v")
        .removePrefix("V")
        .substringBefore('+')
    val dashIdx = clean.indexOf('-')
    val core = if (dashIdx >= 0) clean.substring(0, dashIdx) else clean
    val prerelease = if (dashIdx >= 0) clean.substring(dashIdx + 1).trim() else ""

    val parts = core.split('.')
    require(parts.size == 3) {
        "Expected SemVer major.minor.patch for Android versionCode, got '$version'"
    }
    val major = parts[0].toIntOrNull()
        ?: throw IllegalArgumentException("Invalid major version in '$version'")
    val minor = parts[1].toIntOrNull()
        ?: throw IllegalArgumentException("Invalid minor version in '$version'")
    val patch = parts[2].toIntOrNull()
        ?: throw IllegalArgumentException("Invalid patch version in '$version'")

    require(major in 0..2000 && minor in 0..99 && patch in 0..99) {
        "Version components out of Android versionCode bounds (major 0..2000, minor/patch 0..99): '$version'"
    }

    val preOffset = if (prerelease.isEmpty()) {
        99
    } else {
        val match = Regex("""^(alpha|beta|rc)(?:[.-]?(\d+))?(?:$|[.-].*)""")
            .find(prerelease.lowercase())
        if (match == null) {
            0
        } else {
            val label = match.groupValues[1]
            val num = match.groupValues[2].toIntOrNull() ?: 0
            when (label) {
                "rc" -> 80 + num.coerceIn(0, 18)
                "beta" -> 40 + num.coerceIn(0, 39)
                "alpha" -> 1 + num.coerceIn(0, 38)
                else -> 0
            }
        }
    }

    return (major * 1_000_000) + (minor * 10_000) + (patch * 100) + preOffset
}

fun loadSigningProperties(): Properties {
    val props = Properties()
    val propsFile = File(rootDir, "signing.properties")
    if (propsFile.isFile) {
        propsFile.inputStream().use { props.load(it) }
    }
    return props
}

val resolvedVersionName = System.getenv("PAPERCRAFT_VERSION_NAME")
    ?.trim()
    ?.takeIf { it.isNotEmpty() }
    ?: readWorkspaceVersion()

val resolvedVersionCode = System.getenv("PAPERCRAFT_VERSION_CODE")
    ?.trim()
    ?.toIntOrNull()
    ?: versionCodeFromSemver(resolvedVersionName)

val signingProps = loadSigningProperties()
val rawStorePath = System.getenv("PAPERCRAFT_ANDROID_KEYSTORE_PATH")
    ?.trim()
    ?.takeIf { it.isNotEmpty() }
    ?: signingProps.getProperty("storeFile")?.trim()?.takeIf { it.isNotEmpty() }
val ksFile = rawStorePath?.let { path ->
    val candidate = File(path)
    if (candidate.isAbsolute) candidate else File(rootDir, path)
}
val ksPass = System.getenv("PAPERCRAFT_ANDROID_KEYSTORE_PASSWORD")
    ?.takeIf { it.isNotEmpty() }
    ?: signingProps.getProperty("storePassword")
    ?: ""
val ksAlias = System.getenv("PAPERCRAFT_ANDROID_KEY_ALIAS")
    ?.trim()
    ?.takeIf { it.isNotEmpty() }
    ?: signingProps.getProperty("keyAlias")?.trim()
    ?: ""
val ksKeyPass = System.getenv("PAPERCRAFT_ANDROID_KEY_PASSWORD")
    ?.takeIf { it.isNotEmpty() }
    ?: signingProps.getProperty("keyPassword")
    ?: ""
val hasReleaseSigning = ksFile != null &&
    ksFile.isFile &&
    ksAlias.isNotBlank() &&
    ksPass.isNotBlank() &&
    ksKeyPass.isNotBlank()

val allowDebugReleaseSigning = System.getenv("PAPERCRAFT_ANDROID_ALLOW_DEBUG_SIGNING")
    .equals("true", ignoreCase = true)

val resolvedAbis = System.getenv("PAPERCRAFT_ANDROID_ABIS")
    ?.split(',')
    ?.map { it.trim() }
    ?.filter { it.isNotEmpty() }
    ?.takeIf { it.isNotEmpty() }
    ?: listOf("arm64-v8a")

val enableAbiSplits = System.getenv("PAPERCRAFT_ANDROID_SPLIT_APKS")
    .equals("true", ignoreCase = true)

val includeBundleSymbols = System.getenv("PAPERCRAFT_ANDROID_BUNDLE_SYMBOLS")
    .equals("true", ignoreCase = true)

android {
    namespace = "ink.papercraft.app"
    compileSdk = 35

    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }

    defaultConfig {
        applicationId = "ink.papercraft.app"
        minSdk = 26
        targetSdk = 35
        versionCode = resolvedVersionCode
        versionName = resolvedVersionName

        if (!enableAbiSplits) {
            ndk {
                abiFilters += resolvedAbis
            }
        }
    }

    if (enableAbiSplits) {
        splits {
            abi {
                isEnable = true
                reset()
                include(*resolvedAbis.toTypedArray())
                isUniversalApk = true
            }
        }
    }

    bundle {
        language {
            enableSplit = false
        }
        density {
            enableSplit = true
        }
        abi {
            enableSplit = true
        }
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = ksFile
                storePassword = ksPass
                keyAlias = ksAlias
                keyPassword = ksKeyPass
                enableV1Signing = false
                enableV2Signing = true
                enableV3Signing = true
                enableV4Signing = false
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
            vcsInfo {
                include = false
            }
            if (includeBundleSymbols) {
                ndk {
                    debugSymbolLevel = "SYMBOL_TABLE"
                }
            }
            signingConfig = when {
                hasReleaseSigning -> signingConfigs.getByName("release")
                allowDebugReleaseSigning -> signingConfigs.getByName("debug")
                else -> null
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
