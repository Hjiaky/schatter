package de.schatter.android.ui.people

import android.icu.text.DateFormat
import android.icu.text.NumberFormat
import de.schatter.android.core.WireJson
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.decodeFromJsonElement
import java.util.Calendar
import java.util.Date
import java.util.Locale

/** How someone is connected: the answer `presence` to `presence_get`. */
@Serializable
data class Presence(
    val user: String,
    @SerialName("joined_at") val joinedAt: Long,
    @SerialName("online_since") val onlineSince: Long? = null,
    @SerialName("active_at") val activeAt: Long? = null,
    val devices: Long = 0,
    val voice: VoiceLink? = null,
)

@Serializable
data class VoiceLink(
    val since: Long = 0,
    val rtt: Float? = null,
    @SerialName("loss_up") val lossUp: Float? = null,
    @SerialName("loss_down") val lossDown: Float? = null,
    @SerialName("bytes_up") val bytesUp: Double = 0.0,
    @SerialName("bytes_down") val bytesDown: Double = 0.0,
    /** Bytes a second. */
    @SerialName("rate_up") val rateUp: Double = 0.0,
    @SerialName("rate_down") val rateDown: Double = 0.0,
)

/** How someone came here: the answer `member_info`, for moderators. */
@Serializable
data class MemberInfo(
    val user: String,
    val name: String = "",
    val status: String = "",
    @SerialName("joined_at") val joinedAt: Long = 0,
    val invite: String? = null,
    @SerialName("invited_by") val invitedBy: String? = null,
)

/** What a server answered, or null where it is not that: a screen asks for it and must not end by it. */
internal inline fun <reified T> readOrNull(e: JsonElement?): T? = try {
    e?.let { WireJson.decodeFromJsonElement<T>(it) }
} catch (_: IllegalArgumentException) {
    null
}

// As the web client writes them (client/src/lib/util.ts). The numbers are a server's: any of them may come.

/** How long, in the two largest units: `3 h 20 min`. */
fun formatSpan(ms: Long): String {
    val s = maxOf(0, ms / 1000)
    val m = s / 60
    val h = m / 60
    return when {
        s < 60 -> "$s s"
        m < 60 -> "$m min"
        h < 48 -> if (m % 60 > 0) "$h h ${m % 60} min" else "$h h"
        else -> "${h / 24} d ${h % 24} h"
    }
}

private fun oneDecimal(n: Double): String = NumberFormat.getInstance(Words.locale).apply {
    minimumFractionDigits = 1
    maximumFractionDigits = 1
}.format(n)

fun formatBytes(n: Double): String = when {
    n < 1024 -> "${maxOf(0.0, n).toLong()} B"
    n < 1024 * 1024 -> "${oneDecimal(n / 1024)} KB"
    else -> "${oneDecimal(n / 1024 / 1024)} MB"
}

/** A share of one, as `1.5 %`. */
fun formatShare(share: Float?): String = if (share == null) "–" else "${oneDecimal(share * 100.0)} %"

/** The day in few letters: `17 Nov 2026`, or that it was today. */
fun formatDay(ms: Long, now: Long = System.currentTimeMillis(), locale: Locale = Words.locale): String {
    fun day(at: Long) = Calendar.getInstance().run { timeInMillis = at; get(Calendar.ERA) to (get(Calendar.YEAR) to get(Calendar.DAY_OF_YEAR)) }
    return when (day(ms)) {
        day(now) -> t("core.day.today")
        day(now - 86_400_000) -> t("core.day.yesterday")
        else -> DateFormat.getInstanceForSkeleton("yMMMd", locale).format(Date(ms))
    }
}
