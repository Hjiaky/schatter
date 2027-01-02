package de.schatter.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.NativeDoor
import kotlinx.serialization.json.JsonPrimitive
import java.io.ByteArrayOutputStream

/** Ephemeral messages on the server of [Water], for tests of what draws them. */
object EphemeralWater {
    /** What a server of today says it can do, which is what these screens ask. */
    private val state = Water.state(
        me = """{"id":"${Water.gus}","name":"Gus","role":"admin","online":true}""",
    ).replace(Water.FEATURES, """["msg2","act","mod","edit","mention","read","reply","react","files","dm","eph","acl"]""")
        .replace(""""upload":26214400""", """"upload":26214400,"eph_files":8388608,"eph_piece":196608""")

    fun app(door: ScriptDoor, more: List<String> = emptyList()): AppState {
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = "moss-dark", language = "en") }
        tell(app, door, listOf(state) + more)
        return app
    }

    /** Tells updates, and waits until the last of them was taken. */
    fun tell(app: AppState, door: ScriptDoor, updates: List<String>) {
        var done = false
        app.core.onPin = { _, _, _ -> done = true }
        for (u in updates + Water.online()) door.tell(u)
        until("the updates") { done }
    }

    fun until(what: String, holds: () -> Boolean) {
        val end = System.currentTimeMillis() + 5000
        while (!holds()) {
            check(System.currentTimeMillis() < end) { "no $what" }
            Thread.sleep(5)
        }
    }

    fun id(n: Int) = n.toString().padStart(20, '0')

    fun item(n: Int, author: String, content: String, seconds: Int = 247, files: String = "", more: String = "", channel: String = Water.GENERAL) =
        """{"id":"${id(n)}","channel":"$channel","author":"$author","content":${JsonPrimitive(content)},"blocks":${NativeDoor.ask("markup", content)},
            "at":${Water.AT},"until":${System.currentTimeMillis() + seconds * 1000L},"files":[$files],"mine":${author == Water.gus},"sending":false$more}"""

    fun file(name: String, size: Int, kind: String = "", whole: Boolean = true, got: Int = if (whole) size else 0, more: String = "") =
        """{"name":"$name","size":$size,"spoiler":false,"got":$got,"whole":$whole,"kind":"$kind","picture":${kind.startsWith("image/")}$more}"""

    fun list(vararg items: String) = """{"area":"ephemeral","t":"list","server":"${Water.URL}","items":[${items.joinToString(",")}]}"""

    /** A boat on the water, as good as a test can draw it. */
    fun boat(): ByteArray {
        val b = Bitmap.createBitmap(1200, 800, Bitmap.Config.ARGB_8888)
        val c = Canvas(b)
        val p = Paint().apply { isAntiAlias = true }
        c.drawColor(Color.rgb(196, 214, 212))
        p.color = Color.rgb(70, 104, 108)
        c.drawRect(0f, 480f, 1200f, 800f, p)
        p.color = Color.rgb(120, 72, 44)
        c.drawArc(360f, 380f, 840f, 600f, 0f, 180f, true, p)
        p.color = Color.WHITE
        c.drawPath(android.graphics.Path().apply { moveTo(610f, 130f); lineTo(610f, 460f); lineTo(820f, 460f); close() }, p)
        return ByteArrayOutputStream().also { b.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }
}
