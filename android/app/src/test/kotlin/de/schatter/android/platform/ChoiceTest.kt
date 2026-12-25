package de.schatter.android.platform

import de.schatter.android.platform.Route.Kind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

internal val speaker = Route(1, Kind.SPEAKER)
internal val earpiece = Route(2, Kind.EARPIECE)
internal val cable = Route(3, Kind.WIRED)
internal val buds = Route(4, Kind.BLUETOOTH, "Buds")

/** Where a call is heard, from what there is and what the person picked. */
class ChoiceTest {
    private val choice = Choice().apply { begin() }

    @Test
    fun byItselfOnWhatIsWornAndElseLoud() {
        assertEquals(speaker, choice.devices(listOf(speaker, earpiece)))
        choice.begin()
        assertEquals(buds, choice.devices(listOf(speaker, earpiece, buds)))
        choice.begin()
        assertEquals("a cable was put in on purpose", cable, choice.devices(listOf(speaker, cable, buds)))
        choice.begin()
        assertNull(choice.devices(emptyList()))
    }

    @Test
    fun whatIsPutOnTakesTheCall() {
        choice.devices(listOf(speaker, earpiece))
        choice.pick(earpiece.id)
        assertEquals(buds, choice.devices(listOf(speaker, earpiece, buds)))
        assertEquals("the newer one", cable, choice.devices(listOf(speaker, cable, buds)))
        assertEquals("and the other when it goes", buds, choice.devices(listOf(speaker, earpiece, buds)))
    }

    @Test
    fun whatWasWornIsNotSuddenlyLoud() {
        choice.devices(listOf(speaker, earpiece, buds))
        assertEquals(earpiece, choice.devices(listOf(speaker, earpiece)))
        // A tablet has no earpiece.
        choice.begin()
        choice.devices(listOf(speaker, buds))
        assertEquals(speaker, choice.devices(listOf(speaker)))
    }

    @Test
    fun aPickHoldsUntilItGoes() {
        choice.devices(listOf(speaker, earpiece, buds))
        assertEquals(speaker, choice.pick(speaker.id))
        assertEquals("nothing new", speaker, choice.devices(listOf(speaker, earpiece)))
        assertEquals("not there", speaker, choice.pick(99))
        choice.pick(earpiece.id)
        choice.begin()
        assertEquals("also in the next call", earpiece, choice.devices(listOf(speaker, earpiece)))
        choice.begin()
        assertEquals("but what is worn comes first", buds, choice.devices(listOf(speaker, earpiece, buds)))
    }

    @Test
    fun whatThePhoneRefusesIsPassedOverUntilSomethingChanges() {
        choice.devices(listOf(speaker, earpiece, buds))
        assertEquals(speaker, choice.refused(buds))
        assertEquals(earpiece, choice.refused(speaker))
        assertNull(choice.refused(earpiece))
        assertEquals("asked for again", buds, choice.pick(buds.id))
    }
}
