package de.schatter.android.platform

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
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
import kotlinx.serialization.json.jsonObject
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Seals what must not be read from outside the app; a test, which has no Keystore, brings its own. */
interface Seal {
    fun seal(text: String): String
    fun open(sealed: String): String
}

/** With a key that lives in the Android Keystore and never leaves it. */
class KeystoreSeal : Seal {
    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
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
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, raw, 0, 12))
        return String(c.doFinal(raw, 12, raw.size - 12))
    }

    private companion object {
        /** The key the app has had since 0.1: what it sealed still opens. */
        const val ALIAS = "schatter-identity"
    }
}

/**
 * What the app keeps on the phone, under the names it has had since 0.1, so that an update finds
 * the identity, the servers and their keys: `identity.sealed`, `identity.name`, `servers`, `pins`.
 */
class Store(context: Context, private val seal: Seal = KeystoreSeal()) {
    private val prefs = context.getSharedPreferences("schatter", Context.MODE_PRIVATE)

    // ---------------------------------------------------------------- identities

    @Serializable
    private data class SealedOwn(val id: String, val name: String, val sealed: String)

    /** Whether an identity is kept that could not be opened: then none may be written over it. */
    var unreadable = false
        private set

    /** Those that could be opened, the first one the one used where none is named. */
    fun identities(of: (secret: String, name: String) -> Own?): List<Own> {
        val first = prefs.getString("identity.sealed", null)?.let { opened(it, prefs.getString("identity.name", "") ?: "", of) }
        val more = prefs.getString("identities", null)?.let { WireJson.decodeFromString<List<SealedOwn>>(it) }.orEmpty()
        return listOfNotNull(first) + more.mapNotNull { opened(it.sealed, it.name, of) }
    }

    private fun opened(sealed: String, name: String, of: (String, String) -> Own?): Own? = try {
        of(seal.open(sealed), name) ?: run { unreadable = true; null }
    } catch (_: Exception) {
        unreadable = true
        null
    }

    fun saveIdentities(all: List<Own>) {
        val first = all.firstOrNull() ?: return
        prefs.edit()
            .putString("identity.sealed", seal.seal(first.secret)).putString("identity.name", first.name)
            .putString("identities", WireJson.encodeToString(all.drop(1).map { SealedOwn(it.id, it.name, seal.seal(it.secret)) }))
            .apply()
        unreadable = false
    }

    // ---------------------------------------------------------------- servers

    @Synchronized
    fun servers(): List<Kept> = try {
        val pins = map("pins")
        val who = map("who")
        (WireJson.parseToJsonElement(prefs.getString("servers", "[]")!!) as JsonArray).mapNotNull {
            val o = it.jsonObject
            val base = o.text("base") ?: return@mapNotNull null
            Kept(base, o.text("name") ?: "", pins[base], who[base])
        }
    } catch (_: Exception) {
        emptyList()
    }

    private fun map(key: String): Map<String, String> = WireJson.decodeFromString(prefs.getString(key, "{}")!!)

    @Synchronized
    fun saveServers(all: List<Kept>) {
        val list = JsonArray(all.map { s -> WireJson.parseToJsonElement(WireJson.encodeToString(mapOf("base" to s.address, "name" to s.name))) })
        fun of(value: (Kept) -> String?) = WireJson.encodeToString(all.mapNotNull { s -> value(s)?.let { s.address to it } }.toMap())
        prefs.edit().putString("servers", list.toString()).putString("pins", of(Kept::pin)).putString("who", of(Kept::who)).apply()
    }

    /** The server on the screen, and the channel of each. */
    var current: String?
        get() = prefs.getString("current", null)
        set(v) = prefs.edit().putString("current", v).apply()

    fun lastChannel(server: String): String? = prefs.getString("channel.$server", null)
    fun setLastChannel(server: String, channel: String) = prefs.edit().putString("channel.$server", channel).apply()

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
}
