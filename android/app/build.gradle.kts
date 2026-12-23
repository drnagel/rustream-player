plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

// Addon installed by debug builds only, until there is an Addons screen.
val devAddonUrl = providers.gradleProperty("rustreamDevAddon")
    .getOrElse("https://caching.stremio.net/publicdomainmovies.now.sh/manifest.json")

// Where the app looks for new versions. To test: -PrustreamUpdateUrl=http://127.0.0.1:8099/latest.json
// (with `adb reverse tcp:8099 tcp:8099`), a file with the format of GitHub's API.
val updateUrl = providers.gradleProperty("rustreamUpdateUrl")
    .getOrElse("https://api.github.com/repos/drnagel/rustream-player/releases/latest")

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

// The version is the workspace's, the same as the desktop app: both go in the same release.
val appVersion: String = Regex("(?m)^version = \"(\\d+\\.\\d+\\.\\d+)\"")
    .find(rootDir.parentFile.resolve("Cargo.toml").readText())?.groupValues?.get(1)
    ?: error("no version in Cargo.toml")

// Release builds are signed when these are set (the release workflow takes them from the
// repository's secrets). Without them the APK stays unsigned.
val releaseKeystore: String? = System.getenv("RUSTREAMTV_KEYSTORE")?.takeIf { it.isNotBlank() }

android {
    namespace = "io.github.drnagel.rustreamtv"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.github.drnagel.rustreamtv"
        minSdk = 24
        targetSdk = 35
        // 1.2.3 is 10203: Android only installs an update with a higher number.
        versionCode = appVersion.split(".").map { it.toInt() }.let { (a, b, c) -> a * 10_000 + b * 100 + c }
        versionName = appVersion
        buildConfigField("String", "UPDATE_URL", "\"$updateUrl\"")
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("RUSTREAMTV_KEYSTORE_PASSWORD")
                keyAlias = "rustreamtv"
                keyPassword = System.getenv("RUSTREAMTV_KEYSTORE_PASSWORD")
            }
        }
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
            signingConfig = signingConfigs.findByName("release")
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

    // The .so is already stripped by stripRust (below); this only silences AGP's
    // "Unable to strip" warning, which happens because it has no NDK of its own.
    packaging {
        jniLibs { keepDebugSymbols += "**/librustream_ffi.so" }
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

/** The NDK's llvm-strip, from ANDROID_NDK_HOME / ANDROID_NDK_ROOT or the newest NDK in the SDK. */
fun llvmStrip(): File? {
    val sdk = System.getenv("ANDROID_HOME") ?: System.getenv("ANDROID_SDK_ROOT")
    val ndk = (System.getenv("ANDROID_NDK_HOME") ?: System.getenv("ANDROID_NDK_ROOT"))?.let(::File)
        ?: sdk?.let { File(it, "ndk").listFiles()?.maxByOrNull { dir -> dir.name } }
        ?: return null
    val bin = File(ndk, "toolchains/llvm/prebuilt").listFiles()?.firstOrNull()?.let { File(it, "bin") }
        ?: return null
    return listOf("llvm-strip", "llvm-strip.exe").map { File(bin, it) }.firstOrNull { it.exists() }
}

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
        // The workspace strips release builds, but uniffi-bindgen needs those symbols: stripRust
        // removes them after the bindings.
        environment("CARGO_PROFILE_RELEASE_STRIP", "false")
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

    // AGP can't strip the .so without its own NDK, so it's done here with the NDK's llvm-strip,
    // after the bindings: uniffi-bindgen reads its metadata from the symbols that strip removes.
    val strip = tasks.register("stripRust$variant") {
        group = "rust"
        description = "Strips librustream_ffi.so for ${abis.joinToString()}"
        dependsOn(bindings)
        doLast {
            val tool = llvmStrip()
            if (tool == null) {
                logger.warn("llvm-strip not found (set ANDROID_NDK_HOME): librustream_ffi.so stays unstripped")
                return@doLast
            }
            abis.forEach { abi ->
                val library = File(jniLibsDir, "$abi/librustream_ffi.so")
                val exit = ProcessBuilder(tool.path, "--strip-unneeded", library.path)
                    .inheritIO().start().waitFor()
                check(exit == 0) { "llvm-strip failed on ${library.path}" }
            }
        }
    }

    tasks.configureEach {
        if (name == "pre${variant}Build") dependsOn(strip)
    }
}
