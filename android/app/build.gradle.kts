import org.gradle.process.ExecOperations
import java.io.ByteArrayOutputStream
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
                // A core or a server built anew is tested anew, also where no Kotlin changed.
                it.inputs.files(rootDir.resolve("rust/target/debug/libschatter_android.so"), rootDir.resolve("../target/debug/schatter")).withPropertyName("built")
                // Pictures of the screens are written to app/screenshots/.
                it.systemProperty("roborazzi.test.record", "true")
                it.systemProperty("robolectric.graphicsMode", "NATIVE")
                it.systemProperty("robolectric.dependency.repo.url", "https://maven-central.storage-download.googleapis.com/maven2")
                it.maxHeapSize = "3g"
                // Half the machine: each fork brings a whole Android and may start a server beside it.
                it.maxParallelForks = (Runtime.getRuntime().availableProcessors() / 2).coerceAtLeast(1)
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
    /** The patch notes, for Settings → About: the whole repository's. */
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val changelog: RegularFileProperty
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
        changelog.get().asFile.copyTo(assets.get().asFile.resolve("CHANGELOG.md"), overwrite = true)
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

/**
 * The licences of what the APK contains and others wrote, for Settings → About: the crates of
 * the core with every licence, copying, notice and patents file they carry, and the libraries
 * from Maven. The same text is written once. What is not found is named as that, never made up
 * (native/packaging/notices.sh does it for the native client).
 */
abstract class Notices : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations
    @get:Input abstract val triples: ListProperty<String>
    /** `group:name:version` of everything on the runtime class path. */
    @get:Input abstract val libraries: ListProperty<String>
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val lock: RegularFileProperty
    @get:Internal abstract val crate: DirectoryProperty
    @get:OutputDirectory abstract val out: DirectoryProperty

    /** Whose libraries are known to be under the Apache License 2.0. Another one is looked up before it is added here. */
    private val apache = listOf("androidx.", "org.jetbrains.kotlin", "org.jetbrains:annotations:", "org.jspecify:", "com.google.guava:listenablefuture:", "com.google.zxing:")
    private val name = Regex("licen[cs]e|copying|notice|patents|copyright", RegexOption.IGNORE_CASE)
    private val code = setOf("rs", "c", "h", "cc", "cpp", "py", "toml", "js", "json", "html", "sh", "s", "S", "asm", "pl", "go", "yml", "yaml")
    private val aside = setOf("target", "tests", "test", "examples", "benches", "fuzz", "testdata", ".git")
    private val holder = Regex("""^\W*(copyright\b|©).*""", RegexOption.IGNORE_CASE)

    private class Crate(val label: String, val license: String, val home: String, val dir: File)

    /** The crates in the core for one kind of phone. */
    @Suppress("UNCHECKED_CAST")
    private fun crates(triple: String): List<Crate> {
        val json = ByteArrayOutputStream()
        exec.exec {
            workingDir = crate.get().asFile
            commandLine("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", triple)
            standardOutput = json
        }
        val meta = groovy.json.JsonSlurper().parse(json.toByteArray()) as Map<String, Any?>
        val packages = (meta["packages"] as List<Map<String, Any?>>).associateBy { it["id"] as String }
        val resolve = meta["resolve"] as Map<String, Any?>
        val nodes = (resolve["nodes"] as List<Map<String, Any?>>).associateBy { it["id"] as String }
        val seen = linkedSetOf<String>()
        val next = ArrayDeque(listOf(resolve["root"] as String))
        while (next.isNotEmpty()) {
            val id = next.removeFirst()
            if (!seen.add(id)) continue
            for (dep in nodes.getValue(id)["deps"] as List<Map<String, Any?>>) {
                // Not what only the tests or the build need.
                if ((dep["dep_kinds"] as List<Map<String, Any?>>).any { it["kind"] == null }) next += dep["pkg"] as String
            }
        }
        // Without a source it is Schatter's own.
        return seen.map(packages::getValue).filter { it["source"] != null }.map {
            Crate("${it["name"]} ${it["version"]}", it["license"] as String? ?: "no licence named", it["repository"] as String? ?: "", File(it["manifest_path"] as String).parentFile)
        }
    }

    @TaskAction
    fun gather() {
        val all = triples.get().flatMap(::crates).distinctBy { it.label }.sortedBy { it.label }
        val unknown = libraries.get().filter { lib -> apache.none(lib::startsWith) }
        check(unknown.isEmpty()) { "Under which licence are $unknown? Add them to `Notices` in app/build.gradle.kts, with their notices where they ask for it." }
        // Two texts that differ in who holds the copyright alone are one, with each holder beside the crate.
        val texts = linkedMapOf<String, Pair<String, MutableMap<String, MutableSet<String>>>>()
        val without = mutableListOf<Crate>()
        for (c in all) {
            val files = c.dir.walkTopDown().onEnter { it.name !in aside }.filter { it.isFile && name.containsMatchIn(it.name) && it.extension !in code }.sorted().toList()
            if (files.isEmpty()) without += c
            for (file in files) {
                val (held, body) = file.readText().replace("\r\n", "\n").lines().map { it.trimEnd() }.partition { holder.matches(it) && it.length < 200 }
                val key = body.joinToString(" ").replace(Regex("\\W+"), " ").trim().lowercase()
                texts.getOrPut(key) { body.joinToString("\n").trim('\n') to linkedMapOf() }.second.getOrPut(c.label) { linkedSetOf() } += held.map { it.trim() }
            }
        }
        out.get().asFile.resolve("notices.txt").writeText(buildString {
            appendLine("Schatter is free software under the GNU Affero General Public License, version 3 or later. This app contains the software of others listed here, each under a licence of its own.\n")
            appendLine("LIBRARIES FROM MAVEN, under the Apache License, Version 2.0 (its text is below):\n")
            appendLine(libraries.get().sorted().joinToString("\n") + "\n")
            appendLine("THE EMOJI and their names come from Unicode's data files, under the Unicode License v3 (its text is below).\n")
            appendLine("CRATES IN THE CORE, with the licence each one names:\n")
            for (c in all) appendLine("${c.label}: ${c.license}${if (c.home.isEmpty()) "" else "\n${c.home}"}\n")
            if (without.isNotEmpty()) appendLine("These carry no licence text of their own: ${without.joinToString { it.label }}.\n")
            for ((body, whose) in texts.values.sortedByDescending { it.second.size }) {
                appendLine("— — —\n")
                for ((label, held) in whose) appendLine((listOf(label) + held).joinToString("\n") + "\n")
                appendLine(body + "\n")
            }
        }.replace(Regex("\n{3,}"), "\n\n"))
        for (needed in listOf("apache license version 2 0 january 2004", "unicode license v3")) {
            check(texts.keys.any { needed in it }) { "No crate brings the text of \"$needed\" any more, and what is no crate needs it" }
        }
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
    changelog = rootDir.resolve("../CHANGELOG.md")
}
val cargoAndroid = tasks.register<CargoAndroid>("cargoAndroid") {
    abis = project.provider { project.providers.gradleProperty("abi").orNull?.split(',') ?: listOf("arm64-v8a", "armeabi-v7a", "x86_64") }
    crate = rootDir.resolve("rust")
}
tasks.register<CargoHost>("cargoHost") {
    crate = rootDir.resolve("rust")
    repo = rootDir.resolve("..")
}

/** Everything a resolved class path has, as `group:name:version`. */
fun modules(root: org.gradle.api.artifacts.result.ResolvedComponentResult): List<String> {
    val seen = linkedSetOf(root)
    val next = ArrayDeque(listOf(root))
    while (next.isNotEmpty()) for (d in next.removeFirst().dependencies) {
        val to = (d as? org.gradle.api.artifacts.result.ResolvedDependencyResult)?.selected ?: continue
        if (seen.add(to)) next += to
    }
    return seen.mapNotNull { (it.id as? org.gradle.api.artifacts.component.ModuleComponentIdentifier)?.displayName }.sorted()
}

androidComponents {
    cargoAndroid.configure { ndk = sdkComponents.sdkDirectory.map { it.dir("ndk/29.0.14206865") } }
    onVariants { variant ->
        variant.sources.assets?.addGeneratedSourceDirectory(fromClient, FromClient::assets)
        variant.sources.kotlin?.addGeneratedSourceDirectory(fromClient, FromClient::kotlin)
        val notices = tasks.register<Notices>("${variant.name}Notices") {
            triples = listOf("aarch64-linux-android", "armv7-linux-androideabi", "x86_64-linux-android")
            libraries = variant.runtimeConfiguration.incoming.resolutionResult.rootComponent.map(::modules)
            lock = rootDir.resolve("rust/Cargo.lock")
            crate = rootDir.resolve("rust")
        }
        variant.sources.assets?.addGeneratedSourceDirectory(notices, Notices::out)
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoAndroid, CargoAndroid::out)
    }
}
