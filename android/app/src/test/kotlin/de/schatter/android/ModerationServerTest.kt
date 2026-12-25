package de.schatter.android

import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Core
import de.schatter.android.core.NativeDoor
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.nio.file.Files

/** Moderation through the real server: what is pressed on the phone holds there, and stands in its log. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ModerationServerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private lateinit var server: Process
    private lateinit var data: File
    private lateinit var claim: String
    private lateinit var app: AppState

    @Before
    fun start() {
        data = Files.createTempDirectory("schatter-moderation").toFile()
        server = ProcessBuilder(
            System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1",
            "--data-dir", data.path, "--guest-mode", "on",
        ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
        val out = server.inputStream.bufferedReader()
        claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
        Thread { out.forEachLine { } }.apply { isDaemon = true }.start()
    }

    @After
    fun stop() {
        app.close()
        server.destroy()
        data.deleteRecursively()
    }

    private fun wait(what: String, holds: () -> Boolean) = try {
        compose.waitUntil(20_000, holds)
    } catch (e: Throwable) {
        throw AssertionError("$what did not come: remark ${app.nav.remark}, ${app.core.servers.value.map { "${it.address} ${it.status} ${it.why} ${it.detail}" }}", e)
    }
    private fun waitText(what: String) = wait("\"$what\"") { compose.onAllNodesWithText(what, substring = true).fetchSemanticsNodes().isNotEmpty() }
    private fun press(what: String) { waitText(what); compose.onAllNodesWithText(what).onLast().performClick() }
    private fun at(address: String): Server? = app.core.server(address)

    @Test
    fun someoneIsMadeAMemberTimedOutBannedAndLetBackAndTheLogSaysSo() {
        app = AppState(ApplicationProvider.getApplicationContext(), NativeDoor, OpenSeal)
        app.store.set { it.copy(language = "en", theme = "moss-dark", lessMotion = true) }
        val gus = app.core.newIdentity("Gus").getOrThrow()
        val mei = app.core.newIdentity("Mei").getOrThrow()
        app.setIdentities(listOf(gus, mei))
        compose.setContent { Root(app) }

        val link = app.core.link(claim).getOrThrow()
        val here = link.address
        app.join(here, link.invite, link.claim, gus.id)
        wait("Gus") { at(here)?.let { it.status == Status.READY && it.me?.role == Role.OWNER } == true }

        // Mei comes by an invite, to the same server under its other name.
        val there = if ("localhost" in here) here.replace("localhost", "127.0.0.1") else here.replace("127.0.0.1", "localhost")
        val code = runBlocking { app.core.askForInvite(here) }
        app.core.add(there, code, who = mei.id)
        wait("Mei") { at(there)?.status == Status.READY && at(here)?.members?.containsKey(mei.id) == true }
        assertEquals(Role.MEMBER, at(there)?.me?.role)

        app.nav.to(Place.Moderation(here, null))
        waitText("People · 1")
        press("Make member")
        wait("Mei as a member") { at(there)?.me?.role == Role.REGULAR }

        app.nav.to(Place.Moderation(here, mei.id))
        press("Time out…")
        waitText("Time out Mei")
        compose.onNodeWithContentDescription("Reason", substring = true).performTextInput("Let it rest")
        press("Time out")
        wait("the time-out") { (at(there)?.me?.mutedUntil ?: 0) > System.currentTimeMillis() + 3_000_000 }
        press("End timeout")
        wait("its end") { at(there)?.me?.let { it.mutedUntil == null } == true }

        press("Ban…")
        waitText("Joined through an invite by Gus")
        compose.onNodeWithContentDescription("Reason", substring = true).performScrollTo().performTextInput("Advertising")
        press("Ban")
        waitText("No longer a member")
        // The page says who, until when and why, from the server's list.
        waitText("Banned by Gus, until lifted — Advertising")
        assertTrue(at(here)!!.members[mei.id] == null)
        press("Lift")
        waitText("Lift the ban on Mei?")
        press("Lift")
        wait("the lifted ban") { compose.onAllNodesWithText("Lift").fetchSemanticsNodes().isEmpty() }

        compose.runOnIdle { app.nav.back() }
        press("Audit log")
        waitText("Gus lifted the ban on Mei")
        for (said in listOf(
            "Gus made Mei a member", "Gus timed out Mei until", "Let it rest", "Gus ended the timeout of Mei", "Gus banned Mei — Advertising", "Gus created an invite",
        )) compose.onNodeWithText(said, substring = true).assertExists(said)
        // Each signed by who did it; the core checked.
        val rows = compose.onAllNodes(hasText("· signed", substring = true)).fetchSemanticsNodes().size
        assertTrue("$rows", rows >= 6)
        compose.onAllNodesWithText("not signed", substring = true).onFirst().assertDoesNotExist()
    }

    /** Makes an invite, and returns its code. */
    private suspend fun Core.askForInvite(server: String): String = coroutineScope {
        val came = async(start = CoroutineStart.UNDISPATCHED) { frames.first { it.server == server && it.t == "invite" } }
        assertNull(act(server, "invite_create"))
        came.await().frame.text("code")!!
    }
}
