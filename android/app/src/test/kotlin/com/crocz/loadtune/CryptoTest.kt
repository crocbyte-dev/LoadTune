// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPair
import java.security.interfaces.ECPublicKey
import java.security.spec.ECPrivateKeySpec
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * Known answers printed by the PC side (desktop/examples/crypto_vectors.rs) from the same fixed
 * keys. If any of these fail, the phone and the PC can't understand each other.
 */
class CryptoTest {
    private fun bytes(hex: String) = Crypto.unhex(hex)!!

    /** The key pair whose private scalar is 32 copies of [fill], with its public key from the PC. */
    private fun keyPair(fill: Int, publicHex: String): KeyPair {
        val pub = Crypto.decode(bytes(publicHex))!!
        val spec = ECPrivateKeySpec(BigInteger(1, ByteArray(32) { fill.toByte() }), (pub as ECPublicKey).params)
        return KeyPair(pub, KeyFactory.getInstance("EC").generatePrivate(spec))
    }

    private val pc = keyPair(1, "046ff03b949241ce1dadd43519e6960e0a85b41a69a05c328103aa2bce1594ca163c4f753a55bf01dc53f6c0b0c7eee78b40c6ff7d25a96e2282b989cef71c144a")
    private val pcEph = keyPair(2, "04550f471003f3df97c3df506ac797f6721fb1a1fb7b8f6f83d224498a65c88e24136093d7012e509a73715cbd0b00a3cc0ff4b5c01b3ffa196ab1fb327036b8e6")
    private val phone = keyPair(3, "04591ab771ebbcfd6d9cb9094d106528add1a69d44c2c1f627f089ec58b9c61adf9f4e6abf0d045c0c693a3c68ad7c97ca72be64def4a26fecd263dd98a92780f0")
    private val phoneEph = keyPair(4, "0473103ec30b3ccf57daae08e93534aef144a35940cf6bbba12a0cf7cbd5d65a64d82c8c99e9d3c45f9245ba9b27982c9aea8ec1db94b19c44795942c0eb22aa32")
    private val phoneNonce = ByteArray(16) { 5 }
    private val pcNonce = ByteArray(16) { 6 }

    @Test
    fun keysEncodeLikeThePc() {
        assertEquals("04591ab771ebbcfd6d9cb9094d106528add1a69d44c2c1f627f089ec58b9c61adf9f4e6abf0d045c0c693a3c68ad7c97ca72be64def4a26fecd263dd98a92780f0", Crypto.hex(Crypto.encode(phone.public)))
    }

    @Test
    fun sessionKeysMatch() {
        val (phoneToPc, pcToPhone) = Crypto.sessionKeys(phone, phoneEph, pc.public, pcEph.public)
        assertEquals("2bfb6d91af2ce2ad907381459896d9182c2cd966a0d19859508d6f49d4a50227", Crypto.hex(phoneToPc))
        assertEquals("461bb50eac03c2b366450f1358811edf6b87f6ab6587f2a82ac1f43d330c5ffb", Crypto.hex(pcToPhone))
    }

    @Test
    fun pairingValuesMatch() {
        val me = Crypto.encode(phone.public)
        assertEquals("951f799df0364b1df3c791747198e8a543685bc1357dd77fbcf64ff287eb4a10", Crypto.hex(Crypto.commitment(me, phoneNonce)))
        assertEquals("304 974", Crypto.pairCode(me, Crypto.encode(pc.public), phoneNonce, pcNonce))
        assertEquals("c0a4bc38472a87ae", Crypto.discoveryId(me, ByteArray(8) { 7 }))
    }

    @Test
    fun framesMatchInBothDirections() {
        val (phoneToPc, pcToPhone) = Crypto.sessionKeys(phone, phoneEph, pc.public, pcEph.public)
        val send = Aead(phoneToPc)
        val out = ByteArray(64)
        for ((plain, expected) in listOf("\u0002hello" to "783d779eb1fdbcbcbe910b611c1f19eeb3e4b39644a1", "\u0002again" to "9c9466b3b3d9319629a6346b51974030bd9c6ec75167")) {
            val p = plain.toByteArray()
            val n = send.seal(p, 0, p.size, out, 0)
            assertEquals(expected, Crypto.hex(out.copyOf(n)))
        }
        val ping = bytes("781042c4ca043d729c68e4c3827373fa49")
        assertArrayEquals(byteArrayOf(0x10), Aead(pcToPhone).open(ping, 0, ping.size))
    }

    @Test
    fun tamperedFramesAndBadKeysAreRejected() {
        val (_, pcToPhone) = Crypto.sessionKeys(phone, phoneEph, pc.public, pcEph.public)
        val ping = bytes("781042c4ca043d729c68e4c3827373fa49")
        ping[0] = (ping[0].toInt() xor 1).toByte()
        assertNull(Aead(pcToPhone).open(ping, 0, ping.size))
        // A point that isn't on the curve.
        val bad = bytes("04591ab771ebbcfd6d9cb9094d106528add1a69d44c2c1f627f089ec58b9c61adf9f4e6abf0d045c0c693a3c68ad7c97ca72be64def4a26fecd263dd98a92780f0")
        bad[64] = (bad[64].toInt() xor 1).toByte()
        assertNull(Crypto.decode(bad))
    }
}
