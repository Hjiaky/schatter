package de.schatter.android

import android.content.Context

/** Waits for what was told to a [ScriptDoor] to have come through. */
fun until(what: () -> Boolean) {
    val end = System.currentTimeMillis() + 5000
    while (!what()) {
        check(System.currentTimeMillis() < end) { "it did not come" }
        Thread.sleep(5)
    }
}

/**
 * [Water] on a busy day: more servers than fit on the rail, more channels than fit in the list,
 * names that are too long, people in voice in every state there is.
 */
object Harbour {
    const val NORTH = "https://north.example"
    private val others = listOf(NORTH to "Nordlicht", "https://a.example" to "Verein für Küstenfischerei und Seenotrettung e. V.") +
        (1..11).map { "https://s$it.example" to "Server $it" }

    fun channel(n: Int) = n.toString().padStart(32, '9')

    fun status(url: String, status: String, tries: Int = 1, more: String = "") =
        """{"area":"server","t":"status","server":"$url","status":"$status","tries":$tries$more}"""

    private const val V = "channel\":\""
    fun voices() = """[
        {"user":"${Water.olivia}","$V${Water.LOUNGE}"},
        {"user":"${Water.mei}","$V${Water.LOUNGE}","screen":true,"title":"Tide tables for the whole of next week, all harbours"},
        {"user":"${Water.gus}","$V${Water.LOUNGE}","muted":true},
        {"user":"${Water.jonas}","$V${Water.QUIET}","deafened":true,"screen":true},
        {"user":"${Water.tide}","$V${Water.QUIET}","listen_only":true}]"""

    fun state(role: String = "admin", positions: List<String> = listOf(Water.GENERAL, Water.BOATS, channel(1), channel(2), channel(3))): String {
        val names = mapOf(
            Water.GENERAL to """"name":"general","last_seq":9,"read_seq":9""",
            Water.BOATS to """"name":"boats","last_seq":7,"read_seq":4,"mentions":2""",
            channel(1) to """"name":"ankündigungen-und-termine-für-alle-im-hafen","last_seq":7,"read_seq":4,"guests":true""",
            channel(2) to """"name":"harbour-masters","restricted":true,"last_seq":3,"read_seq":3""",
            channel(3) to """"name":"old-ropes","last_seq":3,"read_seq":1""",
        )
        val text = positions.mapIndexed { at, id -> """{"id":"$id","kind":"text","position":$at,${names.getValue(id)}}""" }
        val voice = listOf(
            """{"id":"${Water.LOUNGE}","name":"Lounge","kind":"voice","position":5,"last_seq":4,"read_seq":1}""",
            """{"id":"${Water.QUIET}","name":"Quiet room","kind":"voice","position":6,"restricted":true}""",
        )
        val me = Water.member(Water.gus, "Gus", role)
        return """{"area":"server","t":"state","server":"${Water.URL}","me":$me,
          "info":{"id":"${"f".repeat(64)}","name":"Still Water","version":"0.1.0","guests":true,"features":${Water.FEATURES.dropLast(1)},"mod","cases_switch"],"limits":{"content":4000}},
          "channels":${text + voice},"voice":${voices()},"dm_mentions":{"${Water.DM}":1}}"""
    }

    /** The app with all of it; [role] is what Gus is on Still Water. */
    fun app(context: Context, door: ScriptDoor, role: String = "admin"): AppState {
        val app = Water.app(context, door)
        door.tell(Water.online().replace("\"cases\":null", """"cases":{"n":2}"""))
        door.tell(state(role))
        for ((at, server) in others.withIndex()) {
            val (url, name) = server
            door.tell("""{"area":"server","t":"state","server":"$url","info":{"id":"${at.toString().padStart(64, '0')}","name":"$name","features":["read"]},
                "me":${Water.member(Water.gus, "Gus")},
                "channels":[{"id":"${channel(at + 20)}","name":"general","kind":"text","last_seq":5,"read_seq":${if (at % 3 == 1) 2 else 5},"mentions":${if (at == 4) 120 else 0}}]}""")
            door.tell(status(url, if (at % 4 == 0) "offline" else "ready"))
        }
        until { app.core.servers.value.size == others.size + 1 && app.core.server(others.last().first)?.status != de.schatter.android.core.Status.CONNECTING }
        return app
    }
}
