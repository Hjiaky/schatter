package de.schatter.android

import android.app.Notification
import android.app.NotificationManager
import android.app.RemoteInput
import android.content.Intent
import android.os.Looper
import androidx.compose.runtime.snapshots.Snapshot
import androidx.core.app.NotificationCompat
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.platform.InboxKind
import de.schatter.android.platform.Notifier
import de.schatter.android.platform.NotifyActions
import de.schatter.android.platform.Settings
import de.schatter.android.ui.Nav
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

/** The app with [Water] in it, for what Android starts: receivers and the service. */
class WaterApp : SchatterApp() {
    val door = ScriptDoor()
    override val state by lazy { Water.app(this, door) }
}

/** What is put into the shade when something comes, and what takes it away again. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = WaterApp::class)
class NotifierTest {
    private val context = ApplicationProvider.getApplicationContext<WaterApp>()
    private val door = context.door
    private val manager = context.getSystemService(NotificationManager::class.java)
    private lateinit var app: AppState
    private var marks = 0
    @get:Rule val apps = Apps()

    @Before fun behind() {
        app = apps.add(context.state)
        app.store.set { it.copy(language = "en") }
        de.schatter.android.ui.Words.use("en")
        app.connected.inFront.value = false
        settle()
    }

    /** Until everything that was told has reached the app. */
    private fun settle(millis: Long = 0) {
        val mark = (++marks).toFloat()
        door.tell("""{"area":"voice","t":"link","rtt":$mark}""")
        val until = System.currentTimeMillis() + 5000
        while (app.core.link.value.rtt != mark) check(System.currentTimeMillis() < until) { "not taken" }.also { Thread.sleep(2) }
        shadowOf(Looper.getMainLooper()).idle()
        if (millis > 0) shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(millis))
    }

    /** What Compose does with every frame: says what changed. */
    private fun drawn() = Snapshot.sendApplyNotifications()

    private fun tell(vararg updates: String, wait: Long = 1100) {
        updates.forEach(door::tell)
        settle(wait)
    }

    private fun set(change: (Settings) -> Settings) { app.store.set(change); settle(1100) }

    private fun came(seq: Int, author: String, content: String, channel: String = Water.GENERAL, more: String = "", server: String = Water.URL) =
        """{"area":"chat","t":"came","server":"$server","message":${Water.message(seq, author, content, more).replace("\"channel\":\"${Water.GENERAL}\"", "\"channel\":\"$channel\"")}}"""

    private fun frame(body: String) = """{"area":"server","t":"frame","server":"${Water.URL}","frame":$body}"""
    private val mention = ""","meta":"{\"at\":[\"${Water.gus}\"]}""""

    private fun all() = manager.activeNotifications.filter { it.id == Notifier.ID }
    private fun children() = all().filter { it.notification.flags and Notification.FLAG_GROUP_SUMMARY == 0 }
    private fun talk(channel: String) = all().firstOrNull { it.tag == Notifier.tagOf(Water.URL, channel) }?.notification
    private fun style(n: Notification) = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(n)!!
    private fun lines(channel: String) = style(talk(channel)!!).messages.map { it.text.toString() }
    @Suppress("DEPRECATION")
    private fun extras(n: Notification) = n.extras.keySet().joinToString { k -> n.extras.get(k).let { if (it is Array<*>) it.contentDeepToString() else "$it" } }
    private fun rings(n: Notification) = n.groupAlertBehavior == Notification.GROUP_ALERT_CHILDREN
    private fun press(n: Notification, action: Int) = NotificationCompat.getAction(n, action)!!.actionIntent!!.send()
    private fun sent(t: String) = door.sent.filter { "\"t\":\"$t\"" in it }

    @Test fun aMentionIsAConversationWithNameAndFace() {
        tell(came(10, Water.olivia, "**Gus**, are you ||still|| in?", more = mention))
        val n = talk(Water.GENERAL)!!
        val s = style(n)
        assertEquals("#general · Still Water", s.conversationTitle)
        assertTrue(s.isGroupConversation)
        assertEquals("Olivia", s.messages[0].person!!.name)
        assertNotNull(s.messages[0].person!!.icon)
        assertEquals(listOf("Gus, are you ▒▒▒ in?"), lines(Water.GENERAL))
        assertEquals("mentions", n.channelId)
        assertTrue(rings(n))
        // Grouped by server.
        assertEquals(Water.URL, n.group)
        assertEquals(1, all().size - children().size)
        // And behind the bell.
        assertEquals(1, app.inbox.unread)
        assertEquals(InboxKind.MENTION, app.inbox.entries[0].kind)
    }

    @Test fun onlyWhatWasAskedForIsTold() {
        tell(came(10, Water.olivia, "to nobody in particular"))
        assertNull(talk(Water.GENERAL))
        tell(frame("""{"t":"notify","scope":"${Water.GENERAL}","level":"all"}"""), came(11, Water.olivia, "now this"))
        assertEquals(listOf("now this"), lines(Water.GENERAL))
        assertEquals("messages", talk(Water.GENERAL)!!.channelId)
        assertEquals("not meant for us in particular", 0, app.inbox.entries.size)
        tell(frame("""{"t":"notify","scope":"${Water.BOATS}","level":"none"}"""), came(12, Water.olivia, "hey", Water.BOATS, mention))
        assertNull(talk(Water.BOATS))
        assertEquals(0, app.inbox.entries.size)
        // Forged, our own, from someone blocked.
        tell(came(13, Water.olivia, "x", Water.DM).replace("\"verified\":true", "\"verified\":false"), came(14, Water.gus, "mine", Water.DM))
        tell(frame("""{"t":"dm_settings","blocked":["${Water.olivia}"],"dm_open":true}"""), came(15, Water.olivia, "let me in", Water.DM))
        assertNull(talk(Water.DM))
    }

    @Test fun nothingWhileInFrontOrNotToBeDisturbedOrSwitchedOff() {
        app.connected.inFront.value = true
        tell(came(10, Water.olivia, "one", Water.DM))
        app.connected.inFront.value = false
        set { it.copy(dnd = true) }
        tell(came(11, Water.olivia, "two", Water.DM))
        set { it.copy(dnd = false, notifications = false) }
        tell(came(12, Water.olivia, "three", Water.DM))
        assertEquals(0, all().size)
        assertEquals("the bell lists them either way", 3, app.inbox.unread)
        set { it.copy(notifications = true) }
        tell(came(13, Water.olivia, "four", Water.DM))
        assertEquals(1, children().size)
        set { it.copy(notifications = false) }
        assertEquals("switched off, what is there goes", 0, all().size)
    }

    @Test fun whatIsLookedAtIsRead() {
        app.nav.channels = mapOf(Water.URL to Water.GENERAL)
        app.connected.inFront.value = true
        settle()
        tell(came(10, Water.olivia, "you see this", more = mention))
        assertEquals(0, app.inbox.entries.size)
        // Behind a drawer nobody sees it; once it is put away, it is seen.
        app.nav.drawer = Nav.Drawer.NAV
        drawn()
        tell(came(11, Water.olivia, "and this", more = mention))
        assertEquals(1, app.inbox.unread)
        app.nav.drawer = Nav.Drawer.NONE
        drawn()
        settle()
        assertEquals(0, app.inbox.unread)
        assertEquals("read, and still listed", 1, app.inbox.entries.size)
    }

    @Test fun withoutPreviewItSaysOnlyWhoAndWhere() {
        tell(came(10, Water.olivia, "the secret", Water.DM), came(11, Water.mei, "another secret", more = mention))
        assertTrue(rings(talk(Water.GENERAL)!!))
        assertTrue("secret" in extras(talk(Water.DM)!!))
        set { it.copy(notifyPreview = false) }
        assertEquals(listOf("New message"), lines(Water.DM))
        assertEquals("Olivia", style(talk(Water.DM)!!).messages[0].person!!.name)
        assertFalse("brought up to date without a sound", rings(talk(Water.DM)!!))
        for (n in all()) assertFalse("secret" in "${n.notification} ${extras(n.notification)}")
        tell(frame("""{"t":"poke","from":"${Water.jonas}","id":"p1","ts":1,"text":"a secret too","sig":""}"""))
        val poke = children().first { it.tag.startsWith("poke") }.notification
        assertEquals("Jonas pokes you · Still Water", poke.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("", poke.extras.getString(Notification.EXTRA_TEXT))
    }

    @Test fun aLockScreenThatHidesSaysNeitherWhoNorWhat() {
        tell(came(10, Water.olivia, "the secret", Water.DM), frame("""{"t":"poke","from":"${Water.mei}","id":"p1","ts":1,"text":"psst","sig":""}"""))
        assertEquals(3, all().size)
        for (n in all().map { it.notification }) {
            assertEquals(Notification.VISIBILITY_PRIVATE, n.visibility)
            val public = n.publicVersion!!
            assertEquals("Schatter" to "New message", public.extras.getString(Notification.EXTRA_TITLE) to public.extras.getString(Notification.EXTRA_TEXT))
        }
    }

    @Test fun readElsewhereItGoes() {
        tell(came(10, Water.olivia, "one", Water.DM), came(11, Water.olivia, "two", Water.DM), came(12, Water.mei, "three", more = mention))
        assertEquals(2, children().size)
        tell(frame("""{"t":"read","channel":"${Water.DM}","seq":10}"""))
        assertEquals("only up to there", listOf("two"), lines(Water.DM))
        assertEquals(3, app.inbox.unread)
        tell(frame("""{"t":"read","channel":"${Water.DM}","seq":11}"""))
        assertNull(talk(Water.DM))
        assertEquals(1, app.inbox.unread)
        // Read while this phone was away: the state says so when it is back.
        tell(Water.state().replace("\"last_seq\":9,\"read_seq\":9", "\"last_seq\":12,\"read_seq\":12"))
        assertEquals("the group goes with the last of them", 0, all().size)
        assertEquals(0, app.inbox.unread)
    }

    @Test fun deletedItGoesButOnlyIfSomeoneSignedThat() {
        tell(came(10, Water.olivia, "one", Water.DM), came(11, Water.olivia, "two", Water.DM))
        fun gone(seq: Int, signed: Boolean) = frame("""{"t":"deleted","channel":"${Water.DM}","id":"${seq.toString().padStart(32, '0')}","by":"${Water.olivia}","ts":1,"sig":"","verified":$signed}""")
        tell(gone(10, false))
        assertEquals(listOf("one", "two"), lines(Water.DM))
        tell(gone(10, true))
        assertEquals(listOf("two"), lines(Water.DM))
        assertEquals(1, app.inbox.entries.size)
        tell(gone(11, true))
        assertEquals(0, all().size)
    }

    @Test fun aReplyGoesOutAndTheConversationIsRead() {
        tell(came(10, Water.olivia, "coming?", Water.DM))
        val reply = NotificationCompat.getAction(talk(Water.DM)!!, 0)!!
        assertEquals("Reply", reply.title)
        assertTrue("not by whoever finds the phone", reply.isAuthenticationRequired)
        val typed = Intent()
        RemoteInput.addResultsToIntent(arrayOf(RemoteInput.Builder(NotifyActions.TEXT).build()), typed, android.os.Bundle().apply { putCharSequence(NotifyActions.TEXT, "on my way") })
        reply.actionIntent!!.send(context, 0, typed)
        settle()
        assertEquals("shown while it is on its way", listOf("coming?", "on my way"), lines(Water.DM))
        val said = sent("say").single()
        assertTrue(said, "\"content\":\"on my way\"" in said && Water.DM in said)
        val id = Regex("\"id\":\"(\\w+)\"").find(said)!!.groupValues[1]
        tell(came(11, Water.gus, "on my way", Water.DM).replace(Regex("\"id\":\"0+11\""), "\"id\":\"$id\""))
        assertNull(talk(Water.DM))
        assertEquals(0, app.inbox.unread)
        assertTrue(sent("read").single().let { "\"seq\":11" in it && Water.DM in it })
    }

    @Test fun aReplyThatIsRefusedSaysSo() {
        tell(came(10, Water.olivia, "coming?", Water.DM))
        val typed = Intent()
        RemoteInput.addResultsToIntent(arrayOf(RemoteInput.Builder(NotifyActions.TEXT).build()), typed, android.os.Bundle().apply { putCharSequence(NotifyActions.TEXT, "on my way") })
        NotificationCompat.getAction(talk(Water.DM)!!, 0)!!.actionIntent!!.send(context, 0, typed)
        settle()
        val id = Regex("\"id\":\"(\\w+)\"").find(sent("say").single())!!.groupValues[1]
        tell(frame("""{"t":"error","code":"muted","message":"You are timed out.","ref":"$id"}"""))
        assertEquals(listOf("coming?", "Not sent: on my way"), lines(Water.DM))
        assertTrue(rings(talk(Water.DM)!!))
        assertEquals(1, app.inbox.unread)
        assertEquals(0, sent("read").size)
    }

    @Test fun markedReadItIsReadOnTheServerToo() {
        tell(came(10, Water.olivia, "one", Water.DM), came(11, Water.olivia, "two", Water.DM))
        press(talk(Water.DM)!!, 1)
        settle()
        assertEquals(0, all().size)
        assertEquals(0, app.inbox.unread)
        assertTrue(sent("read").single().let { "\"seq\":11" in it && Water.DM in it })
    }

    @Test fun swipedAwayItIsNotRead() {
        tell(came(10, Water.olivia, "one", Water.DM))
        talk(Water.DM)!!.deleteIntent.send()
        settle()
        assertEquals(0, all().size)
        assertEquals(1, app.inbox.unread)
        tell(came(11, Water.olivia, "two", Water.DM))
        assertEquals("what comes next starts anew", listOf("two"), lines(Water.DM))
    }

    @Test fun aReactionToAMessageOfOurs() {
        tell(came(10, Water.gus, "what I wrote", Water.BOATS))
        fun reacted(on: Boolean, user: String = Water.mei, seq: Int = 10, emoji: String = "⛵") =
            frame("""{"t":"reaction","channel":"${Water.BOATS}","id":"${seq.toString().padStart(32, '0')}","user":"$user","emoji":"$emoji","on":$on,"ts":1,"sig":""}""")
        tell(reacted(true))
        assertEquals("only if it was asked for", 0, all().size)
        assertEquals(1, app.inbox.unread)
        tell(reacted(true, seq = 4), reacted(true, Water.gus))
        assertEquals("to someone else's, or one's own", 1, app.inbox.entries.size)
        set { it.copy(notifyReactions = true) }
        tell(reacted(true, Water.olivia))
        val n = children().single().notification
        assertEquals("Olivia reacted with ⛵ in #boats · Still Water", n.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("what I wrote", n.extras.getString(Notification.EXTRA_TEXT))
        tell(reacted(false, Water.olivia))
        assertEquals("taken back", 0, all().size)
        assertEquals(1, app.inbox.entries.size)
    }

    @Test fun anEphemeralMessageLeavesNothingBehind() {
        tell(frame("""{"t":"eph","e":{"id":"e1","channel":"${Water.DM}","author":"${Water.olivia}","ts":1,"ttl":30,"content":"burn this","sig":"","at":1}}"""))
        val n = talk(Water.DM)!!
        assertEquals(listOf("An ephemeral message: open the app to see it before it is gone."), lines(Water.DM))
        assertFalse("burn" in extras(n))
        assertTrue(n.timeoutAfter in 1..30_000)
        assertEquals("nothing to answer it with that would stay", 0, NotificationCompat.getActionCount(n))
        assertEquals(0, app.inbox.entries.size)
        settle(31_000)
        assertEquals(0, all().size)
    }

    @Test fun aFloodDoesNotBuryThePhone() {
        val more = (0 until 60).joinToString("") { """,{"id":"c$it","name":"c$it","kind":"text","last_seq":1,"read_seq":1}""" }
        tell(Water.state().replace(""""restricted":true}]""", """"restricted":true}$more]"""))
        assertNotNull(app.core.server(Water.URL)!!.channel("c59"))
        val times = 400
        repeat(times) { door.tell(came(100 + it, Water.tide, "spam $it ".repeat(100), "c${it % 60}", mention)); if (it % 50 == 0) settle() }
        settle(30_000)
        assertTrue("${children().size}", children().size <= 8)
        for (n in children()) assertTrue(style(n.notification).messages.all { it.text!!.length <= 200 } && style(n.notification).messages.size <= 8)
        // The same message again, however often: once.
        val before = app.inbox.entries
        tell(came(100 + times - 1, Water.tide, "again", "c1", mention))
        assertEquals(before, app.inbox.entries)
    }

    @Test fun pokesAreFewAndGoWhenThePersonComes() {
        fun poke(id: String, from: String) = frame("""{"t":"poke","from":"$from","id":"$id","ts":1,"text":"","sig":""}""")
        tell(poke("p1", Water.mei), poke("p1", Water.mei), poke("p2", Water.mei), *(0 until 6).map { poke("q$it", "$it".repeat(64)) }.toTypedArray())
        settle(3000)
        assertEquals(4, children().size)
        assertEquals("Someone wants your attention.", children()[0].notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals(8, app.inbox.unread)
        app.connected.inFront.value = true
        settle()
        assertEquals(0, all().size)
        assertEquals(8, app.inbox.unread)
    }

    @Test fun theFirstMessageOfAConversationMayOvertakeIt() {
        val dm = "0123456789abcdef01234567"
        door.tell(came(1, Water.jonas, "hello Gus", dm))
        settle()
        assertEquals(0, all().size)
        tell(Water.state().replace("\"dms\":[", "\"dms\":[{\"channel\":\"$dm\",\"peer\":\"${Water.jonas}\",\"last_seq\":0,\"read_seq\":null},"))
        assertEquals(listOf("hello Gus"), lines(dm))
        // One that never comes is none of ours.
        tell(came(2, Water.jonas, "hello?", "nowhere"), wait = 3000)
        assertEquals(1, children().size)
    }

    @Test fun whatCameWhileTheConnectionWasGoneIsReadUpOn() {
        val lost = """{"area":"server","t":"status","server":"${Water.URL}","status":"offline","tries":2,"changed":false}"""
        tell(lost)
        tell(Water.state().replace("\"last_seq\":3,\"read_seq\":2", "\"last_seq\":5,\"read_seq\":3"), Water.ready(), wait = 0)
        assertTrue(sent("open").any { Water.DM in it })
        val log = listOf(message(3, Water.olivia, "old"), message(4, Water.olivia, "missed"), message(5, Water.gus, "from the desk"))
        tell(Water.log(Water.DM, log))
        assertEquals("only what is new, and not one's own", listOf("missed"), lines(Water.DM))
        assertTrue(sent("close").any { Water.DM in it })
        assertEquals(1, app.inbox.unread)
    }

    /** The person opened it while it was being read: the screen goes on wanting it. And one that a new message brought back is no longer put away. */
    @Test fun whatIsOnTheScreenByThenIsNotClosed() {
        tell("""{"area":"server","t":"status","server":"${Water.URL}","status":"offline","tries":2,"changed":false}""")
        tell(Water.state().replace("\"last_seq\":3,\"read_seq\":2", "\"last_seq\":5,\"read_seq\":3,\"archived\":3"), Water.ready(), wait = 0)
        assertTrue(sent("open").any { Water.DM in it })
        app.open(Water.URL, Water.DM)
        tell(Water.log(Water.DM, listOf(message(4, Water.olivia, "missed"), message(5, Water.olivia, "too"))))
        assertEquals(listOf("missed", "too"), lines(Water.DM))
        assertTrue(sent("close").none { Water.DM in it })
    }

    private fun message(seq: Int, author: String, content: String) = Water.message(seq, author, content).replace(Water.GENERAL + "\",\"author", Water.DM + "\",\"author")

    @Test fun theLeftServerTakesItsNotificationsAlong() {
        tell(came(10, Water.olivia, "one", Water.DM))
        tell("""{"area":"server","t":"removed","server":"${Water.URL}"}""")
        assertEquals(0, all().size)
        assertEquals(0, app.inbox.entries.size)
    }

    @Test fun afterTheAppWasEndedItsNotificationsAreStillItsOwn() {
        tell(came(10, Water.olivia, "one", Water.DM), came(11, Water.mei, "two", more = mention))
        app.inbox.save()
        // Another start, over what is in the shade.
        val door = ScriptDoor()
        val again = apps.add(Water.app(context, door))
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("one"), lines(Water.DM))
        assertEquals("Olivia", style(talk(Water.DM)!!).messages[0].person!!.name)
        assertEquals("#general · Still Water", style(talk(Water.GENERAL)!!).conversationTitle)
        door.tell(frame("""{"t":"read","channel":"${Water.DM}","seq":10}"""))
        val until = System.currentTimeMillis() + 5000
        while (talk(Water.DM) != null && System.currentTimeMillis() < until) { Thread.sleep(5); shadowOf(Looper.getMainLooper()).idle() }
        assertNull(talk(Water.DM))
        assertNotNull(talk(Water.GENERAL))
        assertNotNull(again)
    }

    @Test fun tappedItLeadsToItsPlace() {
        tell(came(10, Water.olivia, "one", Water.DM))
        val open = shadowOf(talk(Water.DM)!!.contentIntent).savedIntent
        assertEquals(MainActivity::class.java.name, open.component!!.className)
        app.nav.to(de.schatter.android.ui.Place.Inbox)
        // What waits breathes for ever, and an activity made here waits for the screen to come to rest.
        app.store.set { it.copy(lessMotion = true) }
        Robolectric.buildActivity(MainActivity::class.java, open).setup()
        app.connected.inFront.value = true
        drawn()
        settle()
        assertEquals(Water.URL to Water.DM, app.nav.dm)
        assertTrue(app.nav.dms)
        assertEquals(0, all().size)
        assertEquals(0, app.inbox.unread)
        // Another app can start this one with anything in it: a server that is not here is none.
        app.notifier.open("https://evil.example", "x")
        assertEquals(Water.URL, app.nav.server)
    }

    @Test fun allReadIsReadOnTheServersToo() {
        tell(came(10, Water.olivia, "one", Water.DM), came(12, Water.mei, "two", more = mention), frame("""{"t":"poke","from":"${Water.mei}","id":"p1","ts":1,"text":"","sig":""}"""))
        assertEquals(3, app.inbox.unread)
        app.notifier.readAll()
        settle()
        assertEquals(0, app.inbox.unread)
        assertEquals(3, app.inbox.entries.size)
        assertEquals(2, sent("read").size)
        assertEquals(0, all().size)
    }

    // -------------------------------------------------------- encrypted channels

    private fun harboured(access: String = """{"is":"open"}""", row: Boolean = true, more: String = "") = Harboured.state(
        if (row) Harboured.known(Harboured.channel(access)) else Harboured.known(Harboured.channel(missing = true)), row = row, more = more,
    )

    @Test fun whatIsSaidInAnEncryptedChannelIsShownAsIsAndKeptWithoutItsWords() {
        tell(harboured(), came(10, Water.olivia, "the **safe** is open", Harboured.ID, mention + ""","seal":"open""""))
        assertEquals(listOf("the safe is open"), lines(Harboured.ID))
        assertEquals(Notification.VISIBILITY_PRIVATE, talk(Harboured.ID)!!.visibility)
        assertEquals("the safe is open", app.inbox.entries.first().text)
        tell(came(11, Water.gus, "noted: the safe", Harboured.ID, ""","seal":"open""""))
        app.inbox.save()
        val kept = context.getSharedPreferences("inbox", android.content.Context.MODE_PRIVATE).all.toString()
        assertTrue(Harboured.ID in kept)
        assertFalse(kept, "safe" in kept)
        // One that does not open says why.
        set { it.copy(notifyPreview = true) }
        tell(frame("""{"t":"notify","scope":"${Harboured.ID}","level":"all"}"""), came(12, Water.mei, "", Harboured.ID, ""","seal":"shut","shut":"split""""))
        assertEquals(de.schatter.android.ui.t("encrypted.shut.split"), lines(Harboured.ID).last())
    }

    /** What was written into the notification of a channel that is gone goes nowhere, and least of all into another one. */
    @Test fun anAnswerToAChannelThatIsGoneIsNotSent() {
        tell(harboured(), came(10, Water.olivia, "are you there?", Harboured.ID, mention + ""","seal":"open""""))
        val reply = NotificationCompat.getAction(talk(Harboured.ID)!!, 0)!!
        for (state in listOf(harboured(row = false), harboured("""{"is":"waiting"}"""), harboured("""{"is":"broken","why":"split"}"""))) {
            tell(state)
            door.sent.clear()
            app.scope.launch { app.notifier.reply(Water.URL, Harboured.ID, "the code is 4711") }
            settle(7000)
            assertTrue(sent("say").isEmpty())
            assertFalse(door.sent.any { "4711" in it })
            assertEquals("Not sent: the code is 4711", lines(Harboured.ID).last())
        }
        // It is there again, and takes one.
        tell(harboured())
        app.scope.launch { app.notifier.reply(Water.URL, Harboured.ID, "now") }
        settle(100)
        assertTrue(Harboured.ID in sent("say").single())
        assertNotNull(reply.actionIntent)
    }

    /** After a gap such a channel has to catch up first: only then is it read up on, and once. */
    @Test fun whatWasMissedInAnEncryptedChannelIsToldOnceItHasCaughtUp() {
        tell(harboured("""{"is":"waiting"}"""), """{"area":"server","t":"status","server":"${Water.URL}","status":"offline","tries":1}""")
        door.sent.clear()
        tell(Water.online(), harboured("""{"is":"waiting"}"""), Water.ready())
        assertFalse(door.sent.any { "\"open\"" in it && Harboured.ID in it })
        tell(harboured().replace(""""last_seq":4""", """"last_seq":6""").replace(""""name":"harbour","kind"""", """"name":"harbour","mentions":1,"kind""""))
        assertEquals(1, door.sent.count { "\"open\"" in it && Harboured.ID in it })
        tell(Harboured.log(listOf(Harboured.message(5, Water.olivia, "Gus?", mention + ""","seal":"open""""), Harboured.message(6, Water.mei, "never mind")), "[]"))
        assertEquals(listOf("Gus?"), lines(Harboured.ID))
        tell(harboured().replace(""""last_seq":4""", """"last_seq":6"""))
        assertEquals(1, door.sent.count { "\"open\"" in it && Harboured.ID in it })
    }
}
