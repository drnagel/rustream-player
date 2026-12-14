plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

// Addon installed by debug builds only, until there is an Addons screen.
val devAddonUrl = providers.gradleProperty("rustreamDevAddon")
    .getOrElse("https://caching.stremio.net/publicdomainmovies.now.sh/manifest.json")

// ABIs to build the Rust core for. Debug builds one ABI, the one the emulator on this machine
// runs (arm64-v8a on Apple Silicon and other ARM hosts, x86_64 elsewhere); release builds all.
// Override with -PrustreamAbis=arm64-v8a,armeabi-v7a,...
fun abisFor(variant: String): List<String> =
    providers.gradleProperty("rustreamAbis").orNull?.split(",")?.map { it.trim() }
        ?: if (variant == "Debug") {
            val arch = System.getProperty("os.arch").lowercase()
            listOf(if (arch == "aarch64" || arch == "arm64") "arm64-v8a" else "x86_64")
        } else {
            listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }

android {
    namespace = "io.github.drnagel.rustreamtv"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.github.drnagel.rustreamtv"
        minSdk = 24
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        // Only the ABIs the Rust core was built for go in the APK, so it can't be installed
        // where librustream_ffi.so is missing (JNA and AndroidX bring their own for more ABIs).
        debug {
            buildConfigField("String", "DEV_ADDON_URL", "\"$devAddonUrl\"")
            ndk { abiFilters += abisFor("Debug") }
        }
        release {
            buildConfigField("String", "DEV_ADDON_URL", "\"\"")
            isMinifyEnabled = false
            ndk { abiFilters += abisFor("Release") }
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    sourceSets["main"].java.srcDir(layout.buildDirectory.dir("generated/uniffi"))
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.foundation)
    implementation(libs.compose.ui)
    implementation(libs.tv.material)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.ui)
    implementation(libs.coil.compose)
    implementation(libs.coil.network)
    implementation("${libs.jna.get()}@aar")
}

// --- Rust core ------------------------------------------------------------------------------
// `cargo ndk` builds crates/rustream-ffi for each ABI into jniLibs; then `uniffi-bindgen`
// generates the Kotlin bindings from one of the .so files.

val repoRoot: File = rootDir.parentFile
val jniLibsDir: File = file("src/main/jniLibs")
val bindingsDir = layout.buildDirectory.dir("generated/uniffi")

listOf("Debug", "Release").forEach { variant ->
    val abis = abisFor(variant)

    val cargoNdk = tasks.register<Exec>("cargoNdk$variant") {
        group = "rust"
        description = "Builds librustream_ffi.so for ${abis.joinToString()}"
        workingDir = repoRoot
        val targets = abis.flatMap { listOf("-t", it) }
        commandLine(
            listOf("cargo", "ndk") + targets +
                listOf("-P", "24", "-o", jniLibsDir.path, "build", "-p", "rustream-ffi", "--release")
        )
        // AGP can't strip the .so without its own NDK, so Cargo does it (14 MB -> a few MB).
        environment("CARGO_PROFILE_RELEASE_STRIP", "symbols")
        if (variant == "Debug") {
            // Full LTO is slow and not needed for testing.
            environment("CARGO_PROFILE_RELEASE_LTO", "false")
            environment("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16")
        }
    }

    val bindings = tasks.register<Exec>("uniffiBindings$variant") {
        group = "rust"
        description = "Generates the Kotlin bindings for rustream-ffi"
        dependsOn(cargoNdk)
        workingDir = repoRoot
        val library = File(jniLibsDir, "${abis.first()}/librustream_ffi.so")
        commandLine(
            "cargo", "run", "-q", "-p", "rustream-ffi", "--features", "bindgen",
            "--bin", "uniffi-bindgen", "--", "generate", "--library", library.path,
            "--language", "kotlin", "--no-format", "--out-dir", bindingsDir.get().asFile.path,
        )
    }

    tasks.configureEach {
        if (name == "pre${variant}Build") dependsOn(bindings)
    }
}
