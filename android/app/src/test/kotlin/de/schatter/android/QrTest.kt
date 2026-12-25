package de.schatter.android

import de.schatter.android.ui.server.Qr
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import java.security.MessageDigest

/** Against what another encoder (python-qrcode 8: bytes, M, the mask named here) makes of the same texts. */
class QrTest {
    private fun sum(code: Qr): String {
        val rows = (0 until code.size).joinToString("\n") { y -> (0 until code.size).joinToString("") { x -> if (code.dark(x, y)) "1" else "0" } }
        return MessageDigest.getInstance("SHA-256").digest(rows.toByteArray()).joinToString("") { "%02x".format(it) }
    }

    private fun same(text: String, version: Int, mask: Int, sum: String) {
        val code = Qr.of(text, mask)!!
        assertEquals(version * 4 + 17, code.size)
        assertEquals("version $version", sum, sum(code))
        // Left to itself it takes one of the eight, and nothing but the mask differs.
        val own = sum(Qr.of(text)!!)
        assertEquals(1, (0..7).count { sum(Qr.of(text, it)!!) == own })
    }

    @Test
    fun aCodeIsWhatOthersMakeOfIt() {
        same("https://chat.example/#invite=abc123", 3, 5, "4b8f34aea421f99358d623bb143748b6ca00a7b9e3b3be83a2a1c0e192231f2c")
        same("https://a.example:8443/#invite=" + "x".repeat(43), 5, 0, "a2b0a158eea44d2d9011a20a29ffc9b02e634bff120fcde06ea970572be20986")
        // From version 7 on it carries its version, from 8 on blocks of two lengths, from 10 on a longer count.
        same("y".repeat(150), 8, 1, "230adb2b282df71c405a01a24dc833c1eab6b49b30c774cf62628459aa935412")
        same("z".repeat(250), 11, 1, "b8cd67890342418aa00c3f91fce2e83a2bc7668d318874dee1e3a21be1b5eee9")
        same("w".repeat(600), 19, 4, "e6d0c9f7eb21c73a0f5483a63189c2452bd9d0db84a9b4f354ca2cee402d7ecd")
    }

    @Test
    fun whatDoesNotFitIsNone() {
        assertNotNull(Qr.of(""))
        assertNotNull(Qr.of("a".repeat(666)))
        assertNull(Qr.of("a".repeat(667)))
        assertNull(Qr.of("a".repeat(100_000)))
    }
}
