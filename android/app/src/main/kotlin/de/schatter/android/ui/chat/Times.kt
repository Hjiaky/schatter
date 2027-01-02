package de.schatter.android.ui.chat

import android.text.format.DateFormat
import de.schatter.android.ui.Words
import java.text.SimpleDateFormat
import java.util.Date
import java.util.TimeZone

/** Times as the language in use writes them (client/src/lib/util.ts). Used from the main thread. */
object Times {
    private val formats = HashMap<String, SimpleDateFormat>()

    private fun format(skeleton: String, ms: Long): String {
        val zone = TimeZone.getDefault()
        return formats.getOrPut("${Words.language} $skeleton ${zone.id}") {
            SimpleDateFormat(DateFormat.getBestDateTimePattern(Words.locale, skeleton), Words.locale).apply { timeZone = zone }
        }.format(Date(ms))
    }

    /** `18:41`, `06:41 PM`. */
    fun time(ms: Long): String = format("jjmm", ms)

    /** The day alone. */
    fun day(ms: Long): String = format("yMMMd", ms)

    /** Day and time, to the second. */
    fun full(ms: Long): String = format("yMMMdjjmmss", ms)
}
