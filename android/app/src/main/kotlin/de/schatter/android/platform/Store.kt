package de.schatter.android.platform

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import de.schatter.android.core.DeviceKey
import de.schatter.android.core.Kept
import de.schatter.android.core.Own
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import java.io.File
import java.security.KeyStore
import java.security.KeyStoreException
import java.security.SecureRandom
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Seals what must not be read from outside the app; a test, which has no Keystore, brings its own. */
interface Seal {
    fun seal(text: String): String
    fun open(sealed: String): String
    /** The same with a key of its own. */
    fun apart(name: String): Seal = this
}

/** With a key that lives in the Android Keystore and never leaves it. */
class KeystoreSeal(private val alias: String = ALIAS) : Seal {
    override fun apart(name: String): Seal = KeystoreSeal(name)

    private fun kept(): SecretKey? =
        KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.getKey(alias, null) as? SecretKey

    private fun key(): SecretKey {
        kept()?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    override fun seal(text: String): String {
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.ENCRYPT_MODE, key())
        return Base64.encodeToString(c.iv + c.doFinal(text.toByteArray()), Base64.NO_WRAP)
    }

    override fun open(sealed: String): String {
        val raw = Base64.decode(sealed, Base64.NO_WRAP)
        // Never with a key made for it: a new one opens nothing, and takes the old one's place.
        val key = kept() ?: throw NoKey()
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, raw, 0, 12))
        return String(c.doFinal(raw, 12, raw.size - 12))
    }

    private companion object {
        /** The key the app has had since 0.1: what it sealed still opens. */
        const val ALIAS = "schatter-identity"
    }
}

/** The Keystore answers, and has no such key (any more). */
class NoKey : KeyStoreException("no key")

/**
 * What the app keeps on the phone, under the names it has had since 0.1, so that an update finds
 * the identity, the servers and their keys: `identity.sealed`, `identity.name`, `servers`, `pins`.
 *
 * Each change is one write, and Android keeps the file from before until a write is whole: one that
 * is cut off leaves what was there. What is there and cannot be read is kept aside as it is.
 */
class Store(private val context: Context, private val seal: Seal = KeystoreSeal()) {
    private val prefs = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    // ---------------------------------------------------------------- identities

    @Serializable
    private data class SealedOwn(val id: String = "", val name: String = "", val sealed: String)

    /** Whether an identity is kept that could not be opened. It is never written over: see [saveIdentities]. */
    var unreadable = false
        private set

    /** An identity out of a file that has no name yet. Held here and not on disk, until it has one. */
    var taken: Own? = null

    /** Which of those put aside were opened, and so are among the identities again. */
    private var returned: Set<String> = emptySet()
    /** Which of those in use could be opened. */
    private var opened: Set<String> = emptySet()

    private val file get() = File(context.dataDir, "shared_prefs/$FILE.xml")

    /**
     * Android takes a file it cannot read for an empty one, and the next write puts a new one in its
     * place. One that held an identity is copied aside before that.
     */
    private fun damaged(): Boolean = try {
        val lost = prefs.all.isEmpty() && file.length() > 0 && "identity.sealed" in file.readText()
        // Once, however often it is looked at before something is written.
        val copy = File(file.parentFile, "$FILE.unreadable.${file.lastModified()}.xml")
        if (lost && !copy.exists()) file.copyTo(copy)
        lost
    } catch (_: Exception) {
        false
    }

    private fun inUse(): List<SealedOwn> {
        val first = prefs.getString("identity.sealed", null)?.let { SealedOwn("", prefs.getString("identity.name", "") ?: "", it) }
        return listOfNotNull(first) + list("identities")
    }

    /** A list that cannot be read counts as one entry that does not open, so that it is kept as well. */
    private fun list(key: String): List<SealedOwn> {
        val text = prefs.getString(key, null) ?: return emptyList()
        return try {
            WireJson.decodeFromString(text)
        } catch (_: Exception) {
            listOf(SealedOwn(sealed = text))
        }
    }

    /**
     * Those that could be opened, the first one the one used where none is named. Where that one
     * does not open there are none: rather nobody than somebody else on the servers it goes to.
     */
    @Synchronized
    fun identities(of: (secret: String, name: String) -> Own?): List<Own> {
        fun open(s: SealedOwn): Own? = try {
            of(seal.open(s.sealed), s.name)
        } catch (_: Exception) {
            null
        }
        val all = inUse()
        val own = all.map(::open)
        unreadable = damaged() || own.any { it == null }
        returned = emptySet()
        if (own.isNotEmpty() && own[0] == null) {
            opened = emptySet()
            return emptyList()
        }
        opened = all.zip(own).filter { it.second != null }.map { it.first.sealed }.toSet()
        // One that did not open once, and does now, is back.
        val back = list("identity.aside").mapNotNull { s -> open(s)?.let { s.sealed to it } }
        returned = back.map { it.first }.toSet()
        return (own.filterNotNull() + back.map { it.second }).distinctBy(Own::id)
    }

    /**
     * Keeps [all] in place of what there was; what did not open goes aside, and is tried again at
     * each start. Written before this returns: a key that is lost cannot be had again. False where
     * the phone could not seal or write it.
     */
    @Synchronized
    fun saveIdentities(all: List<Own>): Boolean {
        val sealed = try {
            all.map { own -> SealedOwn(own.id, own.name, seal.seal(own.secret).also { check(seal.open(it) == own.secret) }) }
        } catch (_: Exception) {
            return false
        }
        val first = sealed.firstOrNull() ?: return false
        val aside = list("identity.aside").filter { it.sealed !in returned } +
            if (unreadable) inUse().filter { it.sealed !in opened } else emptyList()
        val edit = prefs.edit()
            .putString("identity.sealed", first.sealed).putString("identity.name", first.name)
            .putString("identities", WireJson.encodeToString(sealed.drop(1)))
        if (aside.isEmpty()) edit.remove("identity.aside") else edit.putString("identity.aside", WireJson.encodeToString(aside))
        if (!edit.commit()) return false
        unreadable = false
        returned = emptySet()
        opened = sealed.map { it.sealed }.toSet()
        return true
    }

    // ------------------------------------------------------- encrypted channels

    /** Where this phone keeps what it is in encrypted channels. Android takes it into no backup and to no other phone. */
    private val devices get() = File(context.noBackupFilesDir, "devices")

    /**
     * What this phone was in encrypted channels, and could read there, is lost: the Keystore no longer
     * has the key to it. Said until the person has put the word away.
     */
    var devicesLost: Boolean
        get() = prefs.getBoolean("devices.lost", false)
        set(v) = prefs.edit().putBoolean("devices.lost", v).apply()

    /**
     * The key for that, sealed with one of the Keystore's. One that is lost for good is followed by a
     * new one, in an empty folder: the phone is a new device then, and comes back into the channels
     * as such. Null where the Keystore does not answer now, or nothing can be written: then there are
     * no encrypted channels until the next start, and never ones whose keys lie open.
     */
    @Synchronized
    fun deviceKey(): DeviceKey? {
        val own = seal.apart("schatter-devices")
        val kept = prefs.getString("devices.key", null)
        if (kept != null) try {
            val key = Base64.decode(own.open(kept), Base64.NO_WRAP)
            require(key.size == KEY)
            return DeviceKey(devices.path, key)
        } catch (e: Exception) {
            val gone = e is NoKey || e is AEADBadTagException || e is KeyPermanentlyInvalidatedException ||
                // What was kept is no key: nothing opens it on another day either.
                e is IllegalArgumentException || e is IndexOutOfBoundsException
            if (!gone) return null
        }
        return try {
            val key = ByteArray(KEY).also(SecureRandom()::nextBytes)
            val had = kept != null || devices.exists()
            val sealed = own.seal(Base64.encodeToString(key, Base64.NO_WRAP))
            check(own.open(sealed) == Base64.encodeToString(key, Base64.NO_WRAP))
            // Nothing opens what is there without the key that is gone.
            check(!devices.exists() || devices.deleteRecursively())
            check(prefs.edit().putString("devices.key", sealed).putBoolean("devices.lost", had).commit())
            DeviceKey(devices.path, key)
        } catch (_: Exception) {
            null
        }
    }

    // ---------------------------------------------------------------- servers

    /**
     * The servers in their order. [canonical] gives the one spelling of an address (null: it is
     * none); what is kept under another one moves to it.
     */
    @Synchronized
    fun servers(canonical: (String) -> String? = { it }): List<Kept> {
        val pins = map("pins")
        val who = map("who")
        val text = prefs.getString("servers", null) ?: return emptyList()
        val list = try {
            WireJson.parseToJsonElement(text) as JsonArray
        } catch (_: Exception) {
            aside("servers")
            return emptyList()
        }
        val bases = list.mapNotNull { it as? JsonObject }.mapNotNull { o -> o.text("base")?.let { it to (o.text("name") ?: "") } }
        if (bases.size < list.size) aside("servers")
        val moved = bases.map { it.first }.associateWith { canonical(it) ?: it }.filter { (from, to) -> from != to }
        val all = bases.map { (base, name) -> Kept(moved[base] ?: base, name, pins[base], who[base]) }
            // Twice under one address: the one whose key is known.
            .sortedBy { it.pin == null }.distinctBy(Kept::address)
            .sortedBy { kept -> bases.indexOfFirst { (moved[it.first] ?: it.first) == kept.address } }
        if (moved.isNotEmpty()) {
            val edit = put(all)
            for ((from, to) in moved) {
                if (current == from) edit.putString("current", to)
                lastChannel(from)?.let { edit.putString("channel.$to", it).remove("channel.$from") }
            }
            edit.apply()
        }
        return all
    }

    private fun aside(key: String) = prefs.edit().putString("$key.unreadable", prefs.getString(key, null)).apply()

    private fun map(key: String): Map<String, String> = try {
        WireJson.decodeFromString(prefs.getString(key, "{}")!!)
    } catch (_: Exception) {
        aside(key)
        emptyMap()
    }

    private fun put(all: List<Kept>): SharedPreferences.Editor {
        val list = JsonArray(all.map { s -> WireJson.parseToJsonElement(WireJson.encodeToString(mapOf("base" to s.address, "name" to s.name))) })
        fun of(value: (Kept) -> String?) = WireJson.encodeToString(all.mapNotNull { s -> value(s)?.let { s.address to it } }.toMap())
        return prefs.edit().putString("servers", list.toString()).putString("pins", of(Kept::pin)).putString("who", of(Kept::who))
    }

    @Synchronized
    fun saveServers(all: List<Kept>) = put(all).apply()

    /** The server on the screen, and the channel of each. */
    var current: String?
        get() = prefs.getString("current", null)
        set(v) = prefs.edit().putString("current", v).apply()

    fun lastChannel(server: String): String? = prefs.getString("channel.$server", null)
    fun setLastChannel(server: String, channel: String) = prefs.edit().putString("channel.$server", channel).apply()
    /** What the channel opened last was called, for when an encrypted one is no longer there. */
    fun lastName(server: String): String? = prefs.getString("channel.name.$server", null)
    fun setLastName(server: String, name: String) = prefs.edit().putString("channel.name.$server", name).apply()

    // ---------------------------------------------------------------- settings

    private val _settings = MutableStateFlow(
        try {
            WireJson.decodeFromString(prefs.getString("settings", "{}")!!)
        } catch (_: Exception) {
            Settings()
        },
    )
    val settings: StateFlow<Settings> = _settings.asStateFlow()

    @Synchronized
    fun set(change: (Settings) -> Settings) {
        _settings.value = change(_settings.value)
        prefs.edit().putString("settings", WireJson.encodeToString(_settings.value)).apply()
    }

    private companion object {
        const val FILE = "schatter"
        /** Bytes of a key. */
        const val KEY = 32
    }
}
