package de.schatter.android

import de.schatter.android.core.WireJson
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.JsonObject

/** `Still Water` with a crowd in it, for the list of members and the card of each: every role, groups, two who bear one name. */
object Crowd {
    fun key(n: Int) = n.toString(16).padStart(4, '0') + "9c3f".repeat(15)

    val anna = key(0x1a2b)
    val other = key(0x7f00) // another Mei
    val ines = key(0x3344) // a guest
    val lars = key(0x5566) // timed out
    val sail = "g1".padEnd(32, '0')
    val shore = "g2".padEnd(32, '0')

    const val FEATURES = """["msg2","act","mod","dm","presence","poke","avatar","card","cases","cases_switch","case_craft","regular","guests","bot","acl","voice_text"]"""

    fun me(role: String) = Water.member(Water.gus, "Gus", role, more = ""","groups":["$sail"]""")

    fun members(me: String) = listOf(
        me,
        if (me.contains("\"owner\"")) Water.member(Water.olivia, "Olivia", "admin", more = ""","groups":["$sail","$shore"]""")
        else Water.member(Water.olivia, "Olivia", "owner", more = ""","groups":["$sail","$shore"]"""),
        Water.member(Water.mei, "Mei", "mod"),
        Water.member(Water.jonas, "Jonas", online = false),
        Water.member(Water.tide, "Tide", more = ""","bot":true"""),
        Water.member(anna, "Anna-Magdalena von der Hohenwarte", more = ""","groups":["$shore"]"""),
        Water.member(other, "mei"),
        Water.member(lars, "Lars", more = ""","muted_until":4102444800000"""),
        Water.member(ines, "Ines", "member"),
        Water.member(key(0x0777), "Émile", "member", online = false),
    )

    const val GROUPS = """[{"id":"g1000000000000000000000000000000","name":"Sailors","color":"#4f8fcf"},{"id":"g2000000000000000000000000000000","name":"Shore crew","color":"#c98a4b"},{"id":"g3000000000000000000000000000000","name":"Night watch"}]"""

    fun state(
        role: String = "owner", features: String = FEATURES, guests: Boolean = true, voice: String = "[]", dms: String = "[]",
        members: List<String> = members(me(role)),
    ) = """{"area":"server","t":"state","server":"${Water.URL}","me":${me(role)},
        "info":{"id":"${"f".repeat(64)}","name":"Still Water","version":"0.1.0","features":$features,"guests":$guests,"limits":{"case_gift":10}},
        "channels":[{"id":"${Water.GENERAL}","name":"general","kind":"text","last_seq":9,"read_seq":9},{"id":"${Water.LOUNGE}","name":"Lounge","kind":"voice"}],
        "dms":$dms,"groups":$GROUPS,"members":$members,"former":{"${key(0x9999)}":"Rosa"},"voice":$voice}"""

    fun inVoice(user: String, more: String = "") = """{"user":"$user","channel":"${Water.LOUNGE}"$more}"""

    fun call(vararg speaking: String) = listOf(
        """{"area":"voice","t":"call","status":"connected","server":"${Water.URL}","channel":"${Water.LOUNGE}"}""",
        """{"area":"voice","t":"speaking","users":[${speaking.joinToString { "\"$it\"" }}]}""",
    )

    fun frame(frame: String, server: String = Water.URL) = """{"area":"server","t":"frame","server":"$server","frame":$frame}"""

    fun poke(id: Int, from: String, text: String = "") = frame("""{"t":"poke","from":"$from","id":"p$id","ts":1,"text":"$text","sig":""}""")

    fun presence(user: String, now: Long = System.currentTimeMillis(), voice: Boolean = true) = frame(
        """{"t":"presence","presence":{"user":"$user","joined_at":${Water.AT},"online_since":${now - 12_000_000},"active_at":${now - 840_000},"devices":2""" +
            (if (voice) ""","voice":{"since":${now - 4_500_000},"rtt":23.4,"loss_up":0.004,"loss_down":0.0,"bytes_up":18400000,"bytes_down":92100000,"rate_up":5200,"rate_down":21400}""" else "") + "}}",
    )
}

/** What the app sent, as the commands of the protocol: kind and fields. */
fun ScriptDoor.commands(): List<JsonObject> = synchronized(sent) { sent.toList() }.map { WireJson.parseToJsonElement(it).jsonObject }

/** The signed actions among them. */
fun ScriptDoor.actions(): List<JsonObject> = commands().mapNotNull { it["action"]?.jsonObject }

fun ScriptDoor.requests(t: String): List<JsonObject> = commands().mapNotNull { it["request"]?.jsonObject }.filter { it["t"]?.jsonPrimitive?.content == t }
