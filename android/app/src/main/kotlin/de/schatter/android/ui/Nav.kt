package de.schatter.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.InFile
import de.schatter.android.core.Message
import de.schatter.android.core.Own

/** Where one is in the app. */
class Nav {
    enum class Drawer { NONE, NAV, MEMBERS }

    /** The address of the server on the screen. */
    var server: String? by mutableStateOf(null)
    /** The channel on the screen, by server. */
    var channels: Map<String, String> by mutableStateOf(emptyMap())
    /** The drawer shows the conversations rather than the channels of a server. */
    var dms: Boolean by mutableStateOf(false)
    /** The conversation open there: its server's address and its channel. */
    var dm: Pair<String, String>? by mutableStateOf(null)
    var drawer: Drawer by mutableStateOf(Drawer.NONE)

    /** What has come up from below, the last on top. */
    var sheets: List<Place> by mutableStateOf(emptyList())
        private set
    /** What covers the whole screen (settings, a picture, a shared screen), the last on top. */
    var pages: List<Place> by mutableStateOf(emptyList())
        private set

    /** Shared to the app from another one, until something has taken it. */
    var shared: String? by mutableStateOf(null)

    /** A remark that goes by itself: something failed, or was done. Words, or a key of them. */
    var remark: String? by mutableStateOf(null)

    fun up(place: Place) { sheets = sheets + place }
    /** In place of the sheet that is up: from a menu to what was picked in it. */
    fun instead(place: Place) { sheets = sheets.dropLast(1) + place }
    fun down() { sheets = sheets.dropLast(1) }
    fun to(place: Place) { sheets = emptyList(); pages = pages + place }
    fun back() { pages = pages.dropLast(1) }
    /** Closes a page that ends by itself, also when another lies over it. */
    fun close(place: Place) { pages = pages.filter { it != place } }
}

/**
 * Everything that opens over the chat. What each of them is drawn by is in Places.kt; the
 * server is named, because what is open belongs to it whatever is on the screen below.
 */
sealed interface Place {
    // setup
    data object AddServer : Place
    data class ServerMenu(val server: String) : Place
    // sidebar
    data object UserMenu : Place
    data class ChannelMenu(val server: String, val channel: String) : Place
    data object NewDm : Place
    data class DmMenu(val server: String, val channel: String) : Place
    // chat
    data class Topic(val server: String, val channel: String) : Place
    data class MessageMenu(val server: String, val message: Message) : Place
    data class React(val server: String, val message: Message) : Place
    data class Reactions(val server: String, val message: Message) : Place
    data class Attach(val server: String, val channel: String) : Place
    data class Ephemeral(val server: String, val channel: String) : Place
    data class EphemeralPicture(val server: String, val message: String, val file: Int) : Place
    /** [search]: with the keyboard up, to type what it is called. */
    data class Emoji(val pick: (String) -> Unit, val search: Boolean = false) : Place
    // people
    data class Person(val server: String, val user: String) : Place
    data class Poke(val server: String, val user: String) : Place
    // server
    /**
     * [channel] null: a new one, of the kind [kind]; `""`: who may what in all channels, where one
     * says nothing itself.
     */
    data class ChannelSettings(val server: String, val channel: String?, val kind: ChannelKind = ChannelKind.TEXT) : Place
    /** Who can read an encrypted channel. */
    data class Readers(val server: String, val channel: String) : Place
    data class ServerSettings(val server: String) : Place
    data class Invites(val server: String) : Place
    data class Groups(val server: String) : Place
    /** [action]: `timeout`, `kick` or `ban`, where that was chosen already for [user]. */
    data class Moderation(val server: String, val user: String?, val action: String? = null) : Place
    data class Notifications(val server: String, val channel: String?) : Place
    // files
    data class Files(val server: String, val channel: String?) : Place
    /** Files shared from another app: where to. */
    data class SendTo(val files: List<android.net.Uri>) : Place
    data class Picture(val server: String, val message: Message, val file: String) : Place
    // voice
    data class Soundboard(val server: String) : Place
    data class Screen(val user: String) : Place
    data object Call : Place
    /** Where the call is heard. */
    data object Routes : Place
    // cards
    data class Collection(val server: String) : Place
    /** The owner gives cases: to [user], or to someone chosen there. */
    data class GiftCases(val server: String, val user: String? = null) : Place
    // settings and the bell
    /** [tab]: a page of the settings (SettingsPage.kt); without one, the list of them. */
    data class Settings(val tab: String = "") : Place
    data object Inbox : Place
    /** How this phone notifies, and whether it stays connected. */
    data object Notify : Place
    /** Told once: what the app does while it is closed. */
    data object WhileAway : Place
    /** How an identity goes into a file; [run] gets the file. */
    data class ExportIdentity(val own: Own, val run: (file: String) -> Unit) : Place
    /** The password of an identity's file; [run] gets what was in it. */
    data class UnlockIdentity(val file: InFile.Locked, val run: (Own) -> Unit) : Place
    /** A question before something that cannot be taken back. */
    data class Confirm(val title: String, val body: String, val action: String, val danger: Boolean = true, val run: () -> Unit) : Place
}
