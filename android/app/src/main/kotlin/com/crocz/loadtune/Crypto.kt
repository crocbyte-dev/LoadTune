// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.content.Context
import android.util.Base64
import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.PrivateKey
import java.security.PublicKey
import java.security.SecureRandom
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPublicKeySpec
import java.security.spec.PKCS8EncodedKeySpec
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * The phone's half of pairing and encryption; it must match desktop/src/pairing.rs exactly,
 * which explains the design. Everything here is built into Android 10+: P-256 key exchange,
 * SHA-256/HMAC and ChaCha20-Poly1305.
 */
object Crypto {
    const val PUB_LEN = 65
    const val NONCE_LEN = 16
    const val TAG_LEN = 16

    private val random = SecureRandom()

    private val params: ECParameterSpec by lazy { (newKeyPair().public as ECPublicKey).params }

    fun random(n: Int) = ByteArray(n).also { random.nextBytes(it) }

    fun newKeyPair(): KeyPair = KeyPairGenerator.getInstance("EC")
        .apply { initialize(ECGenParameterSpec("secp256r1")) }
        .generateKeyPair()

    /** 0x04, then x and y as 32 bytes each. */
    fun encode(key: PublicKey): ByteArray {
        val w = (key as ECPublicKey).w
        return byteArrayOf(4) + fixed32(w.affineX) + fixed32(w.affineY)
    }

    /** Returns null for anything that isn't a point on the curve. */
    fun decode(raw: ByteArray): PublicKey? {
        if (raw.size != PUB_LEN || raw[0] != 4.toByte()) return null
        val x = BigInteger(1, raw.copyOfRange(1, 33))
        val y = BigInteger(1, raw.copyOfRange(33, 65))
        val curve = params.curve
        val p = (curve.field as java.security.spec.ECFieldFp).p
        if (x >= p || y >= p) return null
        // y² = x³ + ax + b (mod p)
        if (y.modPow(BigInteger.valueOf(2), p) !=x.pow(3).add(curve.a.multiply(x)).add(curve.b).mod(p)) return null
        return runCatching {
            KeyFactory.getInstance("EC").generatePublic(ECPublicKeySpec(ECPoint(x, y), params))
        }.getOrNull()
    }

    fun dh(priv: PrivateKey, pub: PublicKey): ByteArray = KeyAgreement.getInstance("ECDH").run {
        init(priv)
        doPhase(pub, true)
        generateSecret()
    }

    fun sha256(vararg parts: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").run {
        parts.forEach { update(it) }
        digest()
    }

    fun commitment(phone: ByteArray, phoneNonce: ByteArray) =
        sha256("LDTN v3 commit".toByteArray(), phone, phoneNonce)

    /** The code both screens show, e.g. "042 917". */
    fun pairCode(phone: ByteArray, pc: ByteArray, phoneNonce: ByteArray, pcNonce: ByteArray): String {
        val h = sha256("LDTN v3 pair".toByteArray(), phone, pc, phoneNonce, pcNonce)
        val v = (((h[0].toLong() and 0xff) shl 24) or ((h[1].toLong() and 0xff) shl 16) or
            ((h[2].toLong() and 0xff) shl 8) or (h[3].toLong() and 0xff)) % 1_000_000
        return "%03d %03d".format(v / 1000, v % 1000)
    }

    fun discoveryId(phone: ByteArray, queryNonce: ByteArray) =
        hex(sha256("LDTN v3 id".toByteArray(), phone, queryNonce).copyOf(8))

    /**
     * Session keys for one connection, as (phone → PC, PC → phone). Mixes the three key
     * exchanges in the same order as the PC.
     */
    fun sessionKeys(
        phone: KeyPair, phoneEph: KeyPair, pc: PublicKey, pcEph: PublicKey,
    ): Pair<ByteArray, ByteArray> {
        val ikm = dh(phoneEph.private, pcEph) + dh(phoneEph.private, pc) + dh(phone.private, pcEph)
        val salt = sha256("LDTN v3 session".toByteArray(),
            encode(pc), encode(pcEph), encode(phone.public), encode(phoneEph.public))
        val okm = hkdf(salt, ikm, "LDTN keys".toByteArray(), 64)
        return okm.copyOf(32) to okm.copyOfRange(32, 64)
    }

    private fun hkdf(salt: ByteArray, ikm: ByteArray, info: ByteArray, len: Int): ByteArray {
        val prk = hmac(salt, ikm)
        val out = ByteArray(len)
        var t = ByteArray(0)
        var done = 0
        var i = 1
        while (done < len) {
            t = hmac(prk, t + info + byteArrayOf(i++.toByte()))
            val n = minOf(t.size, len - done)
            System.arraycopy(t, 0, out, done, n)
            done += n
        }
        return out
    }

    private fun hmac(key: ByteArray, data: ByteArray): ByteArray =
        Mac.getInstance("HmacSHA256").run {
            init(SecretKeySpec(key, "HmacSHA256"))
            doFinal(data)
        }

    private fun fixed32(v: BigInteger): ByteArray {
        val b = v.toByteArray()
        return when {
            b.size == 32 -> b
            b.size > 32 -> b.copyOfRange(b.size - 32, b.size) // leading sign byte
            else -> ByteArray(32 - b.size) + b
        }
    }

    fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    fun unhex(s: String): ByteArray? {
        if (s.length % 2 != 0) return null
        return runCatching { ByteArray(s.length / 2) { s.substring(it * 2, it * 2 + 2).toInt(16).toByte() } }
            .getOrNull()
    }
}

/**
 * ChaCha20-Poly1305 in one direction of a connection. Each direction has its own key, so a
 * counter alone never repeats a nonce. Frames must be opened in the order they were sealed.
 */
class Aead(private val key: ByteArray) {
    // Android's name for it, then the desktop JVM's (for the unit tests).
    private val cipher = runCatching { Cipher.getInstance("ChaCha20/Poly1305/NoPadding") }
        .getOrElse { Cipher.getInstance("ChaCha20-Poly1305") }
    private val spec = SecretKeySpec(key, "ChaCha20")
    private val nonce = ByteArray(12)
    private var counter = 0L

    private fun next(mode: Int) {
        var n = counter++
        for (i in 4 until 12) {
            nonce[i] = n.toByte()
            n = n shr 8
        }
        cipher.init(mode, spec, IvParameterSpec(nonce))
    }

    /** Encrypts [len] bytes of [src] into [dst] at [dstOff], followed by the tag. Returns the size written. */
    fun seal(src: ByteArray, off: Int, len: Int, dst: ByteArray, dstOff: Int): Int {
        next(Cipher.ENCRYPT_MODE)
        return cipher.doFinal(src, off, len, dst, dstOff)
    }

    /** Decrypts ciphertext + tag. Returns the plaintext, or null if it was tampered with. */
    fun open(src: ByteArray, off: Int, len: Int): ByteArray? {
        next(Cipher.DECRYPT_MODE)
        return runCatching { cipher.doFinal(src, off, len) }.getOrNull()
    }
}

/** This phone's identity and the PCs it trusts, kept in the app's private storage. */
class Trust(context: Context) {
    data class Pc(val key: ByteArray, val name: String)

    private val prefs = context.getSharedPreferences("pairing", Context.MODE_PRIVATE)

    val identity: KeyPair by lazy { loadIdentity() }

    val identityRaw: ByteArray by lazy { Crypto.encode(identity.public) }

    fun pcs(): List<Pc> = prefs.getStringSet(KEY_PCS, emptySet())!!.mapNotNull { entry ->
        val key = Crypto.unhex(entry.substringBefore(' ')) ?: return@mapNotNull null
        Pc(key, entry.substringAfter(' ', "PC"))
    }.sortedBy { it.name.lowercase() }

    fun find(key: ByteArray) = pcs().find { it.key.contentEquals(key) }

    fun add(key: ByteArray, name: String) {
        val others = pcs().filterNot { it.key.contentEquals(key) }
        save(others + Pc(key, name))
    }

    fun forget(key: ByteArray) = save(pcs().filterNot { it.key.contentEquals(key) })

    private fun save(pcs: List<Pc>) {
        prefs.edit().putStringSet(KEY_PCS, pcs.map { "${Crypto.hex(it.key)} ${it.name}" }.toSet()).apply()
    }

    private fun loadIdentity(): KeyPair {
        val priv = prefs.getString(KEY_PRIVATE, null)
        val pub = prefs.getString(KEY_PUBLIC, null)?.let { Crypto.unhex(it) }?.let { Crypto.decode(it) }
        if (priv != null && pub != null) {
            val key = runCatching {
                KeyFactory.getInstance("EC").generatePrivate(PKCS8EncodedKeySpec(Base64.decode(priv, Base64.NO_WRAP)))
            }.getOrNull()
            if (key != null) return KeyPair(pub, key)
        }
        // First run (or unreadable): make a new identity. Paired PCs won't know it, so drop them.
        val kp = Crypto.newKeyPair()
        prefs.edit()
            .putString(KEY_PRIVATE, Base64.encodeToString(kp.private.encoded, Base64.NO_WRAP))
            .putString(KEY_PUBLIC, Crypto.hex(Crypto.encode(kp.public)))
            .remove(KEY_PCS)
            .commit()
        return kp
    }

    private companion object {
        const val KEY_PRIVATE = "private"
        const val KEY_PUBLIC = "public"
        const val KEY_PCS = "pcs"
    }
}
