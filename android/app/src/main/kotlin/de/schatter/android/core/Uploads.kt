package de.schatter.android.core

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import java.util.concurrent.ConcurrentHashMap

/** How an upload does. */
sealed interface UploadNews {
    data class Progress(val sent: Long, val size: Long) : UploadNews
    /** The server has it, under [hash]; [size] is what was sent of it, [thumb] the hash of its small picture. */
    data class Done(val hash: String, val size: Long, val thumb: String?) : UploadNews
    /** [why] is a key of the words with [values] to fill in, or what the server said. */
    data class Failed(val why: String, val values: List<Pair<String, String>> = emptyList()) : UploadNews
}

/** Files on their way to a server (android/rust/src/upload.rs). */
class Uploads internal constructor(private val core: Core) {
    private val waiting = ConcurrentHashMap<String, (UploadNews) -> Unit>()

    /**
     * Sends the file at [path], which stays there until the upload has ended, for a message in
     * [channel]. [news] is told how it does, on a thread of the core's; nothing after [cancel].
     * Returns the upload's id.
     */
    fun start(server: String, channel: String, path: String, thumb: String?, strip: Boolean, news: (UploadNews) -> Unit): String {
        val id = core.newId()
        waiting[id] = news
        core.send("upload", "start") {
            put("server", server); put("channel", channel); put("id", id)
            put("path", path); put("thumb", thumb); put("strip", strip)
        }
        return id
    }

    fun cancel(id: String) {
        if (waiting.remove(id) != null) core.send("upload", "cancel") { put("id", id) }
    }

    internal fun take(u: JsonObject) {
        val id = u.text("id") ?: return
        val news = when (u.text("t")) {
            "progress" -> UploadNews.Progress(u.long("sent") ?: 0, u.long("size") ?: 0)
            "done" -> UploadNews.Done(u.text("hash") ?: return, u.long("size") ?: 0, u.text("thumb"))
            else -> UploadNews.Failed(
                u.text("why") ?: "chat.upload.failed",
                (u["values"] as? JsonObject).orEmpty().map { (k, v) -> k to ((v as? JsonPrimitive)?.contentOrNull ?: "") },
            )
        }
        val told = if (news is UploadNews.Progress) waiting[id] else waiting.remove(id)
        told?.invoke(news)
    }
}
