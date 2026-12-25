import org.gradle.process.ExecOperations
import javax.inject.Inject

// The Android app: Compose on top of the Rust core (../rust). What it shares with the web client
// (words, colours, icons, emoji) is read from ../../client when it is built, so that it cannot
// fall behind.
plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

// The release key, from the environment so that it is in no file of the repository:
// SCHATTER_KEYSTORE (path), SCHATTER_KEYSTORE_PASSWORD, SCHATTER_KEY_ALIAS, SCHATTER_KEY_PASSWORD.
// Without them a release build is signed with the debug key and named so.
val keystore: String? = System.getenv("SCHATTER_KEYSTORE")?.takeIf { it.isNotBlank() && file(it).isFile }

// Which phones: all three, or for a quick build one, `-Pabi=arm64-v8a`.
val abis: List<String> = providers.gradleProperty("abi").orNull?.split(',')
    ?: listOf("arm64-v8a", "armeabi-v7a", "x86_64")
val ndk = "29.0.14206865"

android {
    namespace = "de.schatter.android"
    compileSdk = 37
    ndkVersion = ndk

    defaultConfig {
        applicationId = "de.schatter.android"
        minSdk = 26
        targetSdk = 36
        // 2 was 0.2.0-rc1, the last build of the app before this one.
        versionCode = 3
        versionName = "0.3.0"
    }

    signingConfigs {
        if (keystore != null) {
            create("release") {
                storeFile = file(keystore)
                storePassword = System.getenv("SCHATTER_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("SCHATTER_KEY_ALIAS")
                keyPassword = System.getenv("SCHATTER_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.getByName(if (keystore != null) "release" else "debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures { compose = true }

    splits {
        abi {
            isEnable = true
            reset()
            include(*abis.toTypedArray())
            isUniversalApk = false
        }
    }

    testOptions {
        unitTests {
            isIncludeAndroidResources = true
            all {
                it.dependsOn("cargoHost")
                it.systemProperty("schatter.lib", rootDir.resolve("rust/target/debug/libschatter_android.so").path)
                it.systemProperty("schatter.server", rootDir.resolve("../target/debug/schatter").path)
                // Pictures of the screens are written to app/screenshots/.
                it.systemProperty("roborazzi.test.record", "true")
                it.systemProperty("robolectric.graphicsMode", "NATIVE")
                it.systemProperty("robolectric.dependency.repo.url", "https://maven-central.storage-download.googleapis.com/maven2")
                it.maxHeapSize = "3g"
            }
        }
    }

    packaging {
        resources.excludes += setOf("META-INF/versions/9/OSGI-INF/MANIFEST.MF", "META-INF/DEPENDENCIES")
    }
}

// Schatter-android-0.3.0-arm64-v8a-release.apk; "-devkey" marks one not signed with the release key.
base {
    archivesName = "Schatter-android-${android.defaultConfig.versionName}" + if (keystore == null) "-devkey" else ""
}

dependencies {
    implementation(libs.coroutines.android)
    implementation(libs.serialization.json)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.runtime)
    implementation(libs.lifecycle.process)
    implementation(libs.core.ktx)
    // Reads the QR code of an invite; no services of the phone's.
    implementation(libs.zxing)

    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test)
    debugImplementation(libs.compose.ui.test.manifest)
}

/** Builds the Rust core for phones, into the folders an APK takes native libraries from. */
abstract class CargoAndroid : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations
    @get:Input abstract val abis: ListProperty<String>
    @get:Internal abstract val crate: DirectoryProperty
    @get:Internal abstract val ndk: DirectoryProperty
    @get:OutputDirectory abstract val out: DirectoryProperty

    // Cargo knows best whether anything changed.
    init { outputs.upToDateWhen { false } }

    @TaskAction
    fun build() {
        val triples = mapOf(
            "arm64-v8a" to ("aarch64-linux-android" to "aarch64-linux-android26"),
            "armeabi-v7a" to ("armv7-linux-androideabi" to "armv7a-linux-androideabi26"),
            "x86_64" to ("x86_64-linux-android" to "x86_64-linux-android26"),
        )
        val host = if (System.getProperty("os.name").startsWith("Mac")) "darwin-x86_64" else "linux-x86_64"
        val bin = ndk.get().asFile.resolve("toolchains/llvm/prebuilt/$host/bin")
        for (abi in abis.get()) {
            val (triple, clang) = triples.getValue(abi)
            val snake = triple.replace('-', '_')
            exec.exec {
                workingDir = crate.get().asFile
                environment("CC_$snake", bin.resolve("$clang-clang").path)
                environment("CXX_$snake", bin.resolve("$clang-clang++").path)
                environment("AR_$snake", bin.resolve("llvm-ar").path)
                environment("CARGO_TARGET_${snake.uppercase()}_LINKER", bin.resolve("$clang-clang").path)
                // Android's pages may be 16 kB.
                environment("CARGO_TARGET_${snake.uppercase()}_RUSTFLAGS", "-C link-arg=-Wl,-z,max-page-size=16384")
                environment("ANDROID_NDK_HOME", ndk.get().asFile.path)
                environment("ANDROID_NDK_ROOT", ndk.get().asFile.path)
                commandLine("cargo", "build", "--release", "--locked", "--lib", "--target", triple)
            }
            crate.get().asFile.resolve("target/$triple/release/libschatter_android.so")
                .copyTo(out.get().asFile.resolve("$abi/libschatter_android.so"), overwrite = true)
        }
    }
}

/** The core for this computer, which the unit tests load; and the server they talk to. */
abstract class CargoHost : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations
    @get:Internal abstract val crate: DirectoryProperty
    @get:Internal abstract val repo: DirectoryProperty

    init { outputs.upToDateWhen { false } }

    @TaskAction
    fun build() {
        exec.exec {
            workingDir = crate.get().asFile
            commandLine("cargo", "build", "--locked", "--lib")
        }
        // The server embeds the web client, which only has to be there: nothing here opens it.
        repo.get().asFile.resolve("client/dist").mkdirs()
        exec.exec {
            workingDir = repo.get().asFile
            commandLine("cargo", "build", "--locked", "-p", "schatter-server")
        }
    }
}

/**
 * What is the web client's: words (client/src/locales, and this app's own in ../locales), the
 * themes, the icons, the emoji. What cannot be read fails the build rather than being left out.
 */
abstract class FromClient : DefaultTask() {
    @get:InputDirectory @get:PathSensitive(PathSensitivity.RELATIVE) abstract val locales: DirectoryProperty
    @get:InputDirectory @get:PathSensitive(PathSensitivity.RELATIVE) abstract val own: DirectoryProperty
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val themes: RegularFileProperty
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val themeNames: RegularFileProperty
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val icons: RegularFileProperty
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val emoji: RegularFileProperty
    @get:OutputDirectory abstract val assets: DirectoryProperty
    @get:OutputDirectory abstract val kotlin: DirectoryProperty

    private fun unquote(s: String) = s.replace(Regex("""\\(.)""")) { if (it.groupValues[1] == "n") "\n" else it.groupValues[1] }

    private fun json(s: String) = buildString {
        append('"')
        for (c in s) when {
            c == '"' || c == '\\' -> append('\\').append(c)
            c == '\n' -> append("\\n")
            c < ' ' -> append("\\u%04x".format(c.code))
            else -> append(c)
        }
        append('"')
    }

    @TaskAction
    fun generate() {
        words()
        val out = kotlin.get().asFile.resolve("de/schatter/android/ui/theme").apply { mkdirs() }
        out.resolve("Generated.kt").writeText(
            "// Written by the build from client/src: change it there.\npackage de.schatter.android.ui.theme\n\nimport androidx.compose.ui.graphics.Color\n\n" + themes() + icons(),
        )
        emoji.get().asFile.copyTo(assets.get().asFile.resolve("emoji.json"), overwrite = true)
    }

    private fun words() {
        val string = """(?:'((?:\\.|[^'\\\n])*)'|"((?:\\.|[^"\\\n])*)")"""
        val pair = Regex("""^\s*'([\w.]+)':\s*$string,?\s*(?://.*)?$""", RegexOption.MULTILINE)
        val key = Regex("""^\s*['"][\w.]+['"]:""", RegexOption.MULTILINE)
        for (language in listOf("en", "de")) {
            val table = sortedMapOf<String, String>()
            val files = locales.get().asFile.resolve(language).listFiles { f -> f.extension == "ts" && f.name != "index.ts" }!!.sorted() +
                own.get().asFile.resolve("$language.ts")
            for (file in files) {
                val text = file.readText()
                val found = pair.findAll(text).toList()
                check(found.size == key.findAll(text).count()) {
                    val read = found.map { it.groupValues[1] }.toSet()
                    "$file: cannot read ${key.findAll(text).map { it.value.trim() }.filter { k -> k.trim('\'', '"', ':') !in read }.toList()}"
                }
                for (m in found) table[m.groupValues[1]] = unquote(m.groupValues[2] + m.groupValues[3])
            }
            assets.get().asFile.resolve("words").apply { mkdirs() }.resolve("$language.json")
                .writeText(table.entries.joinToString(",\n", "{\n", "\n}\n") { "${json(it.key)}: ${json(it.value)}" })
        }
    }

    private fun colour(css: String): String {
        val hex = Regex("#([0-9a-fA-F]{6})").matchEntire(css)
        if (hex != null) return "Color(0xFF${hex.groupValues[1].uppercase()})"
        val rgb = Regex("""rgb\((\d+) (\d+) (\d+) / ([\d.]+)\)""").matchEntire(css) ?: error("$css: not a colour this reads")
        val (r, g, b, a) = rgb.destructured
        return "Color($r, $g, $b, ${Math.round(a.toFloat() * 255)})"
    }

    private fun themes(): String {
        val css = themes.get().asFile.readText().replace(Regex("""/\*.*?\*/""", RegexOption.DOT_MATCHES_ALL), "")
        val names = Regex("""id: '([\w-]+)', name: '([^']+)'""").findAll(themeNames.get().asFile.readText())
            .associate { it.groupValues[1] to it.groupValues[2] }
        val blocks = Regex("""\[data-theme='([\w-]+)'\]\s*\{(.*?)\n\}""", RegexOption.DOT_MATCHES_ALL).findAll(css).associate { m ->
            m.groupValues[1] to Regex("""([\w-]+):\s*([^;]+);""").findAll(m.groupValues[2]).associate { it.groupValues[1] to it.groupValues[2].trim() }
        }
        check(blocks.keys == names.keys && blocks.isNotEmpty()) { "themes.css has ${blocks.keys}, themes.ts ${names.keys}" }
        return "/** Every theme of the web client (client/src/theme/themes.css), in its order. */\nval Themes: List<Palette> = listOf(\n" +
            names.entries.joinToString("") { (id, name) ->
                val v = blocks.getValue(id)
                fun c(n: String) = colour(v.getValue(n))
                """
                |    Palette(
                |        id = "$id", name = "$name", dark = ${v.getValue("color-scheme") == "dark"},
                |        surfaceRail = ${c("--surface-rail")}, surfaceSide = ${c("--surface-side")}, surface = ${c("--surface")},
                |        fill = ${c("--fill")}, fillHover = ${c("--fill-hover")}, ring = ${c("--ring")}, veil = ${c("--veil")},
                |        text = ${c("--text")}, text2 = ${c("--text-2")}, text3 = ${c("--text-3")},
                |        accentL = ${v.getValue("--accent-l").toDouble()}, accentC = ${v.getValue("--accent-c").toDouble()}, accentH = ${v.getValue("--accent-h").toDouble()}, accentLift = ${v.getValue("--accent-lift").toDouble()},
                |        onAccent = ${c("--on-accent")}, danger = ${c("--danger")}, onDanger = ${c("--on-danger")},
                |    ),
                |""".trimMargin()
            } + ")\n\n"
    }

    private fun icons(): String {
        val body = icons.get().asFile.readText().substringAfter("const paths = {").substringBefore("} as const")
        val found = Regex("""'?([\w-]+)'?:\s*'([^']+)'""").findAll(body).toList()
        check(found.size > 40) { "Icon.svelte: read ${found.size} icons" }
        return "/** The icons of the web client (client/src/components/Icon.svelte): strokes on a field of 24. */\n" +
            "val IconPaths: Map<String, String> = mapOf(\n" +
            found.joinToString("") { "    \"${it.groupValues[1]}\" to \"${it.groupValues[2]}\",\n" } + ")\n"
    }
}

val client = rootDir.resolve("../client/src")
val fromClient = tasks.register<FromClient>("fromClient") {
    locales = client.resolve("locales")
    own = rootDir.resolve("locales")
    themes = client.resolve("theme/themes.css")
    themeNames = client.resolve("lib/themes.ts")
    icons = client.resolve("components/Icon.svelte")
    emoji = client.resolve("data/emoji.json")
}
val cargoAndroid = tasks.register<CargoAndroid>("cargoAndroid") {
    abis = project.provider { project.providers.gradleProperty("abi").orNull?.split(',') ?: listOf("arm64-v8a", "armeabi-v7a", "x86_64") }
    crate = rootDir.resolve("rust")
}
tasks.register<CargoHost>("cargoHost") {
    crate = rootDir.resolve("rust")
    repo = rootDir.resolve("..")
}

androidComponents {
    cargoAndroid.configure { ndk = sdkComponents.sdkDirectory.map { it.dir("ndk/29.0.14206865") } }
    onVariants { variant ->
        variant.sources.assets?.addGeneratedSourceDirectory(fromClient, FromClient::assets)
        variant.sources.kotlin?.addGeneratedSourceDirectory(fromClient, FromClient::kotlin)
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoAndroid, CargoAndroid::out)
    }
}
