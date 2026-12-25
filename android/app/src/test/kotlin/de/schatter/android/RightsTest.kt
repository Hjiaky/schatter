package de.schatter.android

import de.schatter.android.core.Dm
import de.schatter.android.core.Group
import de.schatter.android.core.Member
import de.schatter.android.core.Role
import de.schatter.android.core.Role.ADMIN
import de.schatter.android.core.Role.MEMBER
import de.schatter.android.core.Role.MOD
import de.schatter.android.core.Role.OWNER
import de.schatter.android.core.Role.REGULAR
import de.schatter.android.core.Role.UNKNOWN
import de.schatter.android.core.Server
import de.schatter.android.core.ServerInfo
import de.schatter.android.core.Status
import de.schatter.android.core.VoiceState
import de.schatter.android.ui.people.Rights
import de.schatter.android.ui.people.hasRegular
import de.schatter.android.ui.people.outranks
import de.schatter.android.ui.people.rights
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What is offered to whom, as PersonCard.svelte and server.svelte.ts have it. */
class RightsTest {
    private val all = listOf("mod", "dm", "poke", "presence", "bot", "regular", "guests", "cases", "cases_switch")

    private fun server(mine: Role, theirs: Role, features: List<String> = all, guests: Boolean = true, change: (Server) -> Server = { it }) = change(
        Server(
            "s", status = Status.READY, me = Member("me", "Me", mine, online = true),
            info = ServerInfo("i", "S", features = features, guests = guests), groups = listOf(Group("g", "G")),
            members = mapOf("me" to Member("me", "Me", mine, online = true), "them" to Member("them", "Them", theirs, online = true)),
        ),
    )

    private fun of(mine: Role, theirs: Role, features: List<String> = all, change: (Server) -> Server = { it }) =
        server(mine, theirs, features, change = change).rights("them")

    private fun Rights.keys() = roles.map { it.key.removePrefix("people.") to it.to }

    @Test
    fun rolesAreGivenAndTakenByWhomTheServerLets() {
        assertEquals(listOf("makeAdmin" to ADMIN, "makeRegular" to REGULAR, "makeMod" to MOD), of(OWNER, MEMBER).keys())
        assertEquals(listOf("makeAdmin" to ADMIN, "removeRegular" to MEMBER, "makeMod" to MOD), of(OWNER, REGULAR).keys())
        assertEquals(listOf("makeAdmin" to ADMIN, "removeMod" to REGULAR), of(OWNER, MOD).keys())
        assertEquals(listOf("removeAdmin" to REGULAR), of(OWNER, ADMIN).keys())
        assertEquals(listOf("makeRegular" to REGULAR, "makeMod" to MOD), of(ADMIN, MEMBER).keys())
        assertEquals(listOf("removeMod" to REGULAR), of(ADMIN, MOD).keys())
        assertEquals(listOf("makeRegular" to REGULAR), of(MOD, MEMBER).keys())
        assertEquals(listOf("removeRegular" to MEMBER), of(MOD, REGULAR).keys())
        for ((mine, theirs) in listOf(ADMIN to ADMIN, ADMIN to OWNER, MOD to MOD, MOD to ADMIN, REGULAR to MEMBER, REGULAR to REGULAR, MEMBER to MEMBER)) {
            assertEquals("$mine over $theirs", emptyList<Any>(), of(mine, theirs).keys())
        }
    }

    @Test
    fun aServerWithoutGuestsMakesPlainMembers() {
        val old = all - "regular"
        assertEquals(listOf("removeAdmin" to MEMBER), of(OWNER, ADMIN, old).keys())
        assertEquals(listOf("makeMod" to MOD), of(ADMIN, MEMBER, old).keys())
        assertEquals(emptyList<Any>(), of(MOD, MEMBER, old).keys())
        // It does not say so, but someone bears the role: then it has it.
        assertTrue(server(MOD, REGULAR, old).hasRegular)
        // From before moderators: only the owner makes admins.
        assertEquals(listOf("makeAdmin" to ADMIN), of(OWNER, MEMBER, old - "mod").keys())
        assertFalse(of(OWNER, MEMBER, old - "mod").moderate)
    }

    @Test
    fun onlyWhoeverStandsAboveModerates() {
        for (mine in Role.entries) for (theirs in Role.entries) {
            assertEquals("$mine over $theirs", mine >= MOD && mine > theirs, of(mine, theirs).moderate)
        }
        val inVoice = { s: Server -> s.copy(voice = mapOf("them" to VoiceState("them", "c"))) }
        assertTrue(of(MOD, REGULAR, change = inVoice).voice)
        assertFalse(of(MOD, REGULAR).voice)
        assertFalse(of(REGULAR, MEMBER, change = inVoice).voice)
        assertFalse("nobody moderates themselves", server(OWNER, MEMBER).outranks("me"))
        assertFalse(server(OWNER, MEMBER).rights("me").moderate)
        assertTrue("who left is below everyone", server(MOD, MEMBER).outranks("gone"))
    }

    @Test
    fun aGuestReachesOnlyWhomTheyAlreadyTalkTo() {
        val guest = of(MEMBER, REGULAR)
        assertFalse(guest.message || guest.poke || guest.details || guest.origin)
        assertTrue(guest.block)
        val talking = of(MEMBER, REGULAR) { it.copy(dms = listOf(Dm("d", "them"))) }
        assertTrue(talking.message && talking.poke)
        assertTrue("how one is connected oneself", server(MEMBER, REGULAR).rights("me").details)
        // Without guest mode the same role is a member like any other.
        val member = server(MEMBER, REGULAR, guests = false).rights("them")
        assertTrue(member.message && member.poke && member.details)
    }

    @Test
    fun whatTheServerDoesNotKnowIsNotOffered() {
        val bare = of(OWNER, MEMBER, emptyList()) { it.copy(groups = emptyList()) }
        assertEquals(Rights(roles = bare.roles), bare)
        assertFalse(of(REGULAR, REGULAR) { s -> s.copy(members = s.members + ("them" to s.members.getValue("them").copy(online = false))) }.poke)
    }

    @Test
    fun botsGroupsAndCasesAreForThoseWhoManage() {
        assertTrue(of(ADMIN, MOD).bot)
        assertFalse(of(ADMIN, ADMIN).bot || of(MOD, MEMBER).bot)
        // An admin puts anybody in a group, also themselves and the owner.
        assertTrue(of(ADMIN, OWNER).groups && server(ADMIN, OWNER).rights("me").groups)
        assertFalse(of(MOD, MEMBER).groups)
        assertTrue(of(OWNER, MEMBER).gift)
        assertFalse(of(ADMIN, MEMBER).gift || of(OWNER, MEMBER, all - "cases").gift)
        assertTrue(of(MOD, OWNER).origin)
        assertFalse(of(REGULAR, OWNER).origin)
    }

    @Test
    fun aRoleNobodyKnowsHereGivesNothing() {
        val r = of(UNKNOWN, MEMBER)
        assertFalse(r.moderate || r.bot || r.groups || r.gift || r.roles.isNotEmpty())
        assertEquals(listOf("makeAdmin" to ADMIN), of(OWNER, UNKNOWN).keys())
    }

    @Test
    fun nothingIsOfferedWithoutAServerOrAPerson() {
        assertEquals(Rights(), of(OWNER, MEMBER) { it.copy(status = Status.OFFLINE) })
        assertEquals(Rights(), server(OWNER, MEMBER).rights("gone"))
        assertEquals(Rights(), of(OWNER, MEMBER) { it.copy(me = null) })
    }
}
