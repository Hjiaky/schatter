package de.schatter.android

import android.app.Application
import android.content.Context
import android.content.ContextWrapper
import android.content.SharedPreferences
import android.util.Base64
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Core
import de.schatter.android.core.Kept
import de.schatter.android.core.Own
import de.schatter.android.platform.KeystoreSeal
import de.schatter.android.platform.Seal
import de.schatter.android.platform.Store
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.security.KeyStoreException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator

/** What the app keeps: taken over from 0.2.0-rc1 as it was, and there again whatever cut a write off. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class StoreTest {
    private val base = ApplicationProvider.getApplicationContext<Application>()
    private val core = Core()
    private val file get() = File(base.dataDir, "shared_prefs/schatter.xml")

    /** The app started anew: the preferences are read from the disk again and not from memory. */
    private fun fresh(): Context = object : ContextWrapper(base) {
        private val read = HashMap<String, SharedPreferences>()
        override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = read.getOrPut(name) {
            Class.forName("android.app.SharedPreferencesImpl").getDeclaredConstructor(File::class.java, Int::class.javaPrimitiveType)
                .apply { isAccessible = true }.newInstance(File(base.dataDir, "shared_prefs/$name.xml"), mode) as SharedPreferences
        }
    }

    private fun Store.own() = identities { secret, name -> core.identityOf(secret, name).getOrNull() }
    private fun new(name: String): Own = core.newIdentity(name).getOrThrow()

    @Before
    fun clean() {
        FakeKeystore.install()
        file.parentFile!!.deleteRecursively()
        file.parentFile!!.mkdirs()
    }

    /** Sealed as 0.2.0-rc1 did it: AES-GCM with the Keystore's key, twelve bytes of nonce before it, in base64. */
    private fun sealedByRc1(secret: String): String {
        val key = KeyGenerator.getInstance("AES", "SunJCE").apply { init(256) }.generateKey()
        FakeKeystore.keys["schatter-identity"] = key
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key) }
        assertEquals(12, c.iv.size)
        return Base64.encodeToString(c.iv + c.doFinal(secret.toByteArray()), Base64.NO_WRAP)
    }

    /** The file as 0.2.0-rc1 left it. */
    private fun leftByRc1(sealed: String) = file.writeText(
        """<?xml version='1.0' encoding='utf-8' standalone='yes' ?>
<map>
    <string name="identity.sealed">$sealed</string>
    <string name="identity.name">Gus &amp; Co</string>
    <string name="servers">[{&quot;base&quot;:&quot;https://chat.example&quot;,&quot;name&quot;:&quot;Still Water&quot;},{&quot;base&quot;:&quot;http://192.168.1.5:4747&quot;,&quot;name&quot;:&quot;Home&quot;}]</string>
    <string name="pins">{&quot;https://chat.example&quot;:&quot;${"ab".repeat(32)}&quot;}</string>
    <string name="current">http://192.168.1.5:4747</string>
    <string name="channel.https://chat.example">${"1".repeat(32)}</string>
</map>
""",
    )

    @Test
    fun anUpdateOverRc1KeepsEverything() {
        val gus = new("Gus & Co")
        leftByRc1(sealedByRc1(gus.secret))
        val before = file.readText()
        val store = Store(fresh(), KeystoreSeal())
        assertEquals(listOf(gus), store.own())
        assertFalse(store.unreadable)
        assertEquals(
            listOf(Kept("https://chat.example", "Still Water", "ab".repeat(32)), Kept("http://192.168.1.5:4747", "Home")),
            store.servers { core.link(it).getOrNull()?.address },
        )
        assertEquals("http://192.168.1.5:4747", store.current)
        assertEquals("1".repeat(32), store.lastChannel("https://chat.example"))
        assertEquals("reading writes nothing", before, file.readText())

        // And from then on, with what only this version has.
        val mei = new("Mei")
        assertTrue(store.saveIdentities(listOf(gus, mei)))
        store.saveServers(store.servers().map { it.copy(who = mei.id) })
        store.current = "https://chat.example"
        assertFalse("the secret is in no file", listOf(gus, mei).any { it.secret in file.readText() })
        val again = Store(fresh(), KeystoreSeal())
        assertEquals(listOf(gus, mei), again.own())
        assertEquals("ab".repeat(32), again.servers()[0].pin)
        assertEquals(mei.id, again.servers()[1].who)
        assertEquals("https://chat.example", again.current)
    }

    @Test
    fun anAddressInAnotherSpellingMovesWithAllThatIsKeptUnderIt() {
        file.writeText(
            """<map><string name="servers">[{"base":"https://Chat.Example:443/","name":"W"},{"base":"https://chat.example","name":"X"},7]</string>
            <string name="pins">{"https://Chat.Example:443/":"${"cd".repeat(32)}"}</string>
            <string name="current">https://Chat.Example:443/</string>
            <string name="channel.https://Chat.Example:443/">c</string></map>""",
        )
        val store = Store(fresh())
        assertEquals(listOf(Kept("https://chat.example", "W", "cd".repeat(32))), store.servers { core.link(it).getOrNull()?.address })
        assertEquals("https://chat.example", store.current)
        assertEquals("c", store.lastChannel("https://chat.example"))
        // The list held something that is no server: it is kept as it was.
        assertTrue("7]" in fresh().getSharedPreferences("schatter", 0).getString("servers.unreadable", "")!!)
    }

    @Test
    fun aWriteThatIsCutOffLosesNothing() {
        val gus = new("Gus")
        val store = Store(fresh(), KeystoreSeal())
        assertTrue(store.saveIdentities(listOf(gus)))
        store.saveServers(listOf(Kept("https://chat.example", "Still Water", "ab".repeat(32))))
        Store(fresh(), KeystoreSeal()).own()
        val whole = file.readBytes()
        // Android puts the file aside, writes the new one and then removes the old: a process that
        // ends anywhere in between leaves both, the new one as long as it got.
        for (length in listOf(0, 1, 40, whole.size / 2, whole.size - 1)) {
            file.writeBytes(whole.copyOf(length))
            File(file.path + ".bak").writeBytes(whole)
            val again = Store(fresh(), KeystoreSeal())
            assertEquals(listOf(gus), again.own())
            assertFalse(again.unreadable)
            assertEquals("ab".repeat(32), again.servers().single().pin)
        }
    }

    @Test
    fun aFileThatIsDamagedIsKeptAndSaid() {
        val gus = new("Gus")
        assertTrue(Store(fresh(), KeystoreSeal()).saveIdentities(listOf(gus)))
        val half = file.readText().let { it.take(it.length - 12) }
        file.writeText(half)
        val store = Store(fresh(), KeystoreSeal())
        assertEquals(emptyList<Own>(), store.own())
        assertTrue(store.unreadable)
        store.own()
        assertTrue(store.saveIdentities(listOf(new("Gus"))))
        val copy = file.parentFile!!.listFiles()!!.single { "unreadable" in it.name }
        assertEquals(half, copy.readText())
    }

    @Test
    fun anIdentityThatDoesNotOpenIsNeverWrittenOver() {
        val gus = new("Gus")
        val mei = new("Mei")
        assertTrue(Store(fresh(), KeystoreSeal()).saveIdentities(listOf(gus, mei)))
        val sealed = fresh().getSharedPreferences("schatter", 0).getString("identity.sealed", "")!!

        // The Keystore is out of order: nobody, rather than the second one in the first one's place.
        FakeKeystore.broken = KeyStoreException("busy")
        val store = Store(fresh(), KeystoreSeal())
        assertEquals(emptyList<Own>(), store.own())
        assertTrue(store.unreadable)
        // Nor can anything be kept now, which is said and changes nothing.
        assertFalse(store.saveIdentities(listOf(new("Other"))))
        assertEquals(sealed, fresh().getSharedPreferences("schatter", 0).getString("identity.sealed", ""))
        // Tried again once it is back, everything is there.
        FakeKeystore.broken = null
        assertEquals(listOf(gus, mei), store.own())
        assertFalse(store.unreadable)

        // Its key is lost: a new identity takes its place and the old one is put aside as it was.
        val key = FakeKeystore.keys.remove("schatter-identity")!!
        val lost = Store(fresh(), KeystoreSeal())
        assertEquals(emptyList<Own>(), lost.own())
        assertNull("opening makes no key", FakeKeystore.keys["schatter-identity"])
        val other = new("Other")
        assertTrue(lost.saveIdentities(listOf(other)))
        assertTrue(sealed in fresh().getSharedPreferences("schatter", 0).getString("identity.aside", "")!!)
        val next = Store(fresh(), KeystoreSeal())
        assertEquals(listOf(other), next.own())
        assertFalse("said once, and not at each start", next.unreadable)
        // Saving again keeps what lies aside.
        assertTrue(next.saveIdentities(listOf(other.copy(name = "Renamed"))))
        assertTrue(sealed in fresh().getSharedPreferences("schatter", 0).getString("identity.aside", "")!!)
        assertTrue(key.encoded.isNotEmpty())
    }

    @Test
    fun whatLayAsideAndOpensIsBackAndCanBeRemoved() {
        // A seal that fails for one of them, once.
        var shut = ""
        val seal = object : Seal {
            override fun seal(text: String) = text.reversed()
            override fun open(sealed: String) = sealed.reversed().also { check(it != shut) }
        }
        val gus = new("Gus")
        val mei = new("Mei")
        Store(fresh(), seal).saveIdentities(listOf(gus, mei))
        shut = mei.secret
        val one = Store(fresh(), seal)
        assertEquals(listOf(gus), one.own())
        assertTrue(one.unreadable)
        shut = ""
        // `one` saves while only Gus was open to it; Mei goes aside.
        assertTrue(one.saveIdentities(listOf(gus.copy(name = "G"))))
        val two = Store(fresh(), seal)
        assertEquals(listOf(gus.copy(name = "G"), mei), two.own())
        assertTrue(two.saveIdentities(listOf(gus)))
        assertEquals("removed means removed", listOf(gus), Store(fresh(), seal).own())
    }

    @Test
    fun nonsenseInTheFileEndsNothing() {
        for (text in listOf("", "[", "{}", "null", "[null,{},{\"base\":[]}]")) {
            val xml = text.replace("\"", "&quot;")
            file.writeText(
                """<map><string name="identity.sealed">$xml</string><string name="identities">$xml</string><string name="servers">$xml</string>
                <string name="pins">$xml</string><string name="who">$xml</string><string name="settings">$xml</string></map>""",
            )
            val store = Store(fresh(), KeystoreSeal())
            assertEquals(emptyList<Own>(), store.own())
            assertTrue(store.unreadable)
            assertEquals(emptyList<Kept>(), store.servers())
            assertEquals("system", store.settings.value.theme)
        }
    }

    // ------------------------------------------------- what the phone is in encrypted channels

    private fun folder() = File(ApplicationProvider.getApplicationContext<Context>().noBackupFilesDir, "devices")

    @Test
    fun theKeyOfTheDeviceIsTheSameAtEachStartAndLiesNowhereOpen() {
        val first = Store(fresh(), KeystoreSeal()).deviceKey()!!
        assertEquals(32, first.key.size)
        assertEquals(folder().path, first.folder)
        val store = Store(fresh(), KeystoreSeal())
        assertTrue(first.key.contentEquals(store.deviceKey()!!.key))
        assertFalse(store.devicesLost)
        // With a key of the Keystore's own: losing one is not losing the identity.
        assertEquals(setOf("schatter-devices"), FakeKeystore.keys.keys.toSet())
        assertFalse(Base64.encodeToString(first.key, Base64.NO_WRAP) in file.readText())
    }

    /** Lost for good, whichever way: the phone begins anew with an empty folder, and says so until it was read. */
    @Test
    fun aKeyTheKeystoreLostIsFollowedByANewOne() {
        val ways = listOf<() -> Unit>(
            { FakeKeystore.keys.clear() },
            { FakeKeystore.keys["schatter-devices"] = KeyGenerator.getInstance("AES", "SunJCE").apply { init(256) }.generateKey() },
            { fresh().getSharedPreferences("schatter", Context.MODE_PRIVATE).edit().putString("devices.key", "AAAA").commit() },
        )
        for (lose in ways) {
            val before = Store(fresh(), KeystoreSeal()).deviceKey()!!
            folder().resolve("server").apply { mkdirs() }.resolve("device").writeText("sealed with the key before")
            lose()
            val store = Store(fresh(), KeystoreSeal())
            val now = store.deviceKey()!!
            assertFalse(before.key.contentEquals(now.key))
            assertFalse(folder().resolve("server/device").exists())
            assertTrue(store.devicesLost)
            store.devicesLost = false
            assertFalse(Store(fresh(), KeystoreSeal()).run { deviceKey(); devicesLost })
        }
    }

    /** Out of order for now: nothing is made anew, nothing thrown away, and there is no key at all rather than an open folder. */
    @Test
    fun aKeystoreThatDoesNotAnswerCostsNothing() {
        val before = Store(fresh(), KeystoreSeal()).deviceKey()!!
        folder().mkdirs()
        folder().resolve("device").writeText("sealed")
        FakeKeystore.broken = java.security.ProviderException("Keystore operation failed")
        val store = Store(fresh(), KeystoreSeal())
        assertNull(store.deviceKey())
        assertFalse(store.devicesLost)
        assertTrue(folder().resolve("device").exists())
        FakeKeystore.broken = null
        assertTrue(before.key.contentEquals(Store(fresh(), KeystoreSeal()).deviceKey()!!.key))
    }
}
