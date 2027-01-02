package de.schatter.android

/** [Water] with an encrypted channel in it, `harbour`, in every way one can stand. */
object Harboured {
    const val ID = "c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4"
    private const val CODE = "40213 77186 05538 91027 66410 23859"

    fun device(key: Char, kind: String, more: String = "") = """{"key":"${key.toString().repeat(64)}","kind":"$kind","ts":${Water.AT}$more}"""
    fun reader(user: String, keeper: Boolean, vararg devices: String) = """{"user":"$user","keeper":$keeper,"devices":[${devices.joinToString(",")}]}"""

    private val me = reader(Water.gus, true, device('1', "android", ""","here":true"""), device('2', "desktop"))
    val people = listOf(
        me, reader(Water.olivia, true, device('3', "native")), reader(Water.mei, false, device('4', "web"), device('5', "android")), reader(Water.tide, false, device('6', "bot")),
    )

    fun channel(
        access: String = """{"is":"open"}""", readers: List<String> = people, keeper: Boolean = true, missing: Boolean = false,
        waiting: List<String> = emptyList(), more: Boolean = false, name: String = "harbour",
    ) = """{"channel":"$ID","name":"$name","access":$access,"missing":$missing,"readers":$readers,"code":"${if (readers.isEmpty()) "" else CODE}","keeper":$keeper,
        "waiting":${waiting.map { "\"$it\"" }},"repair":["${Water.gus}","${Water.olivia}","${Water.mei}"],"more":$more}"""

    fun known(vararg channels: String, devices: String? = null, new: String = "", trouble: String? = null, out: String? = null) =
        """{"channels":[${channels.joinToString(",")}],"devices":[${devices ?: listOf(device('1', "android", ""","here":true"""), device('2', "desktop", ""","seen":${Water.AT + 86_400_000}""")).joinToString(",")}],
        "new":[$new],"trouble":${trouble?.let { "\"$it\"" }},"out":${out?.let { "\"$it\"" }}}"""

    /** The server with that channel in its list, or without; [can] is what Gus may do there. */
    fun state(known: String, row: Boolean = true, can: String = """["view","send","react","manage_messages"]""", role: String = "admin", more: String = "", mls: Boolean = true): String {
        val there = """{"id":"$ID","name":"harbour","kind":"text","last_seq":4,"read_seq":4,"topic":"Who comes in, who goes out","restricted":true,"can":$can$more},"""
        return Water.state(me = Water.member(Water.gus, "Gus", role))
            .replace(""""channels":[""", """"encrypted":$known,"channels":[""" + if (row) there else "")
            .replace(""""features":[""", if (mls) """"features":["mls",""" else """"features":[""")
    }

    fun message(seq: Int, author: String, content: String, more: String = ""","seal":"open"""") = Water.message(seq, author, content, more).replace(Water.GENERAL, ID)
    fun shut(seq: Int, author: String, why: String) = message(seq, author, "", ""","seal":"shut","shut":"$why"""")

    val talk = listOf(
        shut(1, Water.olivia, "no_key"), shut(2, Water.mei, "no_key"), shut(3, Water.olivia, "no_key"),
        message(4, Water.olivia, "Morning, Gus. Now you can read along."),
        message(5, Water.mei, "The **night watch** comes in at six."),
        shut(6, Water.jonas, "author"),
        message(7, Water.gus, "I will be there.", ""","seal":"open","meta":"{\"re\":\"${"5".padStart(32, '0')}\"}""""),
    )
    val lines = """[{"at":1,"after":3,"is":"let_in","by":"${Water.olivia}","who":["${Water.gus}"]},
        {"at":1,"after":5,"is":"device","user":"${Water.mei}","kind":"web"},
        {"at":1,"after":7,"is":"taken_out","by":"${Water.olivia}","who":["${Water.jonas}"]},
        {"at":1,"after":7,"is":"keeper","by":"${Water.olivia}","who":"${Water.gus}"}]"""

    fun log(messages: List<String> = talk, lines: String = this.lines, more: Boolean = false) =
        """{"area":"chat","t":"log","server":"${Water.URL}","channel":"$ID","messages":$messages,"more_before":$more,"more_after":false,"loaded":true,"lines":$lines}"""
}
