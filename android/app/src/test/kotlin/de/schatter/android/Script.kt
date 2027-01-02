package de.schatter.android

import android.content.Context
import android.os.Looper
import de.schatter.android.core.DeviceKey
import de.schatter.android.core.Door
import de.schatter.android.core.NativeDoor
import de.schatter.android.platform.Seal
import java.util.Collections
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.rules.ExternalResource
import org.robolectric.Shadows.shadowOf
import java.time.Duration

/** There is no Keystore in a test. */
object OpenSeal : Seal {
    override fun seal(text: String) = text
    override fun open(sealed: String) = sealed
}

/**
 * The Rust side for a test of a screen: gives the updates it is told to and remembers what it was
 * sent. What needs no server (markup, links, identities) is the real one's.
 */
open class ScriptDoor : Door {
    val sent: MutableList<String> = Collections.synchronizedList(mutableListOf())
    private val updates = LinkedBlockingQueue<String>()

    fun tell(update: String) = updates.put(update)

    override fun start(config: String, device: DeviceKey?): String? = null
    override fun stop() = Unit
    override fun send(cmd: String): String? { sent += cmd; return null }
    override fun next(millis: Int): String? = updates.poll(millis.toLong(), TimeUnit.MILLISECONDS)
    override fun ask(what: String, a: String?, b: String?) = NativeDoor.ask(what, a, b)

    /** Files of ephemeral messages, by message and place in it. */
    val files = java.util.concurrent.ConcurrentHashMap<Pair<String, Int>, ByteArray>()
    override fun ephemeralRead(server: String, id: String, file: Int, at: Long, length: Int): ByteArray? =
        files[id to file]?.let { it.copyOfRange(minOf(at, it.size.toLong()).toInt(), minOf(at + length, it.size.toLong()).toInt()) }
}

/**
 * Ends the apps a test made, so that nothing of them plays on into the tests after it: they share a
 * process. A class that makes one has this as a rule; [Water.app] enters its own, others go
 * through [add]. It is around the screen's rule, which lets go of the app first.
 *
 *     @get:Rule(order = Apps.FIRST) val apps = Apps()
 */
class Apps : ExternalResource() {
    fun add(app: AppState): AppState = app.also { made += it }

    /** The provider of files keeps where its folders are for the life of the process; each test has folders of its own. */
    override fun before() {
        val cache = androidx.core.content.FileProvider::class.java.getDeclaredField("sCache").apply { isAccessible = true }.get(null) as MutableMap<*, *>
        synchronized(cache) { cache.clear() }
    }

    override fun after() {
        val all = made.toList()
        made.clear()
        all.forEach(AppState::close)
        val until = System.currentTimeMillis() + 5000
        while (Thread.getAllStackTraces().keys.any { it.name == "schatter-player" || it.name == "schatter-recorder" }) {
            check(System.currentTimeMillis() < until) { "the sound of a call goes on" }
            Thread.sleep(5)
        }
        // Compose tells what changed through one queue for the whole process. What a test leaves
        // waiting on the main thread is thrown away with that thread, and the queue then waits for
        // it for ever: in every test after this one a change would go unseen until something idles.
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
    }

    companion object {
        const val FIRST = -2
        internal val made = mutableListOf<AppState>()
    }
}

/**
 * A server with a few people in it, for pictures of screens and for trying them: `Still Water`,
 * as in the README of the project. `gus` is who holds the phone.
 */
object Water {
    const val URL = "https://chat.example"
    val gus = id('a')
    val olivia = id('b')
    val mei = id('c')
    val jonas = id('d')
    val tide = id('e')
    const val GENERAL = "000000000000000000000001"
    const val BOATS = "000000000000000000000002"
    const val LOUNGE = "000000000000000000000003"
    const val QUIET = "000000000000000000000004"
    const val DM = "000000000000000000000005"

    private fun id(c: Char) = c.toString().repeat(64)
    const val AT = 1_766_688_000_000 // 25 December 2025, 18:40 UTC

    fun member(id: String, name: String, role: String = "regular", online: Boolean = true, more: String = "") =
        """{"id":"$id","name":"$name","role":"$role","online":$online$more}"""

    /** All a server has today (server/src/proto.rs, `FEATURES`). */
    const val FEATURES = """["msg2","act","mod","edit","reply","react","read","mention","acl","dm","presence","avatar","sound","files","codecs","archive","eph","poke","table","table_switch","voice_text","card","cases","cases_switch","case_craft","regular","screen_title","guests","files_all","bot","files_ttl","camera","dm_enc"]"""

    fun online() = """{"area":"server","t":"online","server":"$URL","id":"${"f".repeat(64)}","who":"$gus","prefs":{},"blocked":[],"dm_open":true,"soundboard":{"slots":{"member":0,"mod":4,"admin":8},"sounds":[]},"storage":{"used":52428800,"quota":1073741824},"cases":null,"cases_group":null}"""

    fun state(voice: String = "[]", me: String = member(gus, "Gus", "admin")) = """{"area":"server","t":"state","server":"$URL",
        "me":$me,
        "info":{"id":"${"f".repeat(64)}","name":"Still Water","version":"0.1.0","features":$FEATURES,"limits":{"content":4000,"upload":26214400,"files_per_msg":10}},
        "channels":[
          {"id":"$GENERAL","name":"general","kind":"text","last_seq":9,"read_seq":9,"topic":"Anything goes"},
          {"id":"$BOATS","name":"boats","kind":"text","last_seq":7,"read_seq":4,"mentions":2},
          {"id":"$LOUNGE","name":"Lounge","kind":"voice"},
          {"id":"$QUIET","name":"Quiet room","kind":"voice","restricted":true}],
        "dms":[{"channel":"$DM","peer":"$olivia","last_seq":3,"read_seq":2}],
        "groups":[],
        "members":[$me,${member(olivia, "Olivia", "owner")},${member(mei, "Mei", "mod")},${member(jonas, "Jonas", online = false)},${member(tide, "Tide", more = ""","bot":true""")}],
        "former":{},"voice":$voice}"""

    fun ready() = """{"area":"server","t":"status","server":"$URL","status":"ready","tries":1,"changed":false}"""

    fun message(seq: Int, author: String, content: String, more: String = ""): String {
        val blocks = NativeDoor.ask("markup", content)
        val text = kotlinx.serialization.json.JsonPrimitive(content)
        return """{"seq":$seq,"id":"${seq.toString().padStart(32, '0')}","channel":"$GENERAL","author":"$author","content":$text,"ts":${AT + seq * 60_000L},"at":${AT + seq * 60_000L},"sig":"","verified":true,"blocks":$blocks,"commands":[]$more}"""
    }

    val talk = listOf(
        message(1, olivia, "Morning. The water is calm today."),
        message(2, mei, "Then let us not disturb it."),
        message(3, jonas, "The mooring script is fixed: `tide --at dawn` answers again."),
        message(4, olivia, "**Friday** we take the boat out. Who is in?", ""","reactions":[{"e":"👍","n":2,"me":true},{"e":"⛵","n":1}]"""),
        message(5, mei, "In. I bring the charts, see https://example.org/tides"),
        message(6, tide, "High water 06:42 and 19:05."),
        message(7, gus, "*On my way*, joining from the phone ||with cake||"),
        message(8, olivia, "<@$gus> are you joining? We are in Lounge.", ""","ping":true"""),
        message(9, jonas, "> Who is in?\nMe.\n```\ntide --at dawn\n06:42\n```"),
    )

    fun log(channel: String = GENERAL, messages: List<String> = talk) =
        """{"area":"chat","t":"log","server":"$URL","channel":"$channel","messages":$messages,"more_before":false,"more_after":false,"loaded":true}"""

    /** The app, with this server in it and Gus logged in. The test has [Apps] as a rule, which ends it. */
    fun app(context: Context, door: ScriptDoor): AppState {
        context.getSharedPreferences("schatter", Context.MODE_PRIVATE).edit()
            .putString("identity.sealed", "1".repeat(64)).putString("identity.name", "Gus")
            .putString("servers", """[{"base":"$URL","name":"Still Water"}]""").commit()
        val app = AppState(context, door, OpenSeal)
        Apps.made += app
        for (u in listOf(online(), state(), ready(), log())) door.tell(u)
        val until = System.currentTimeMillis() + 5000
        while (app.core.server(URL)?.logs?.containsKey(GENERAL) != true) {
            check(System.currentTimeMillis() < until) { "the server did not come" }
            Thread.sleep(5)
        }
        return app
    }
}
