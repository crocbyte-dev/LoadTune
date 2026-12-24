// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import kotlin.math.min

/**
 * Captured audio waiting to be sent, in a fixed ring buffer so nothing is allocated per chunk.
 * The capture thread never waits on the network: if the PC falls behind, the oldest audio is
 * dropped instead. The sender takes it out in bursts so the Wi-Fi radio can rest in between.
 *
 * Callers only put and take whole frames (multiples of 4 bytes), so dropping and wrapping always
 * keep left/right aligned.
 */
class AudioQueue(private val capacity: Int) {
    private val buf = ByteArray(capacity)
    private val lock = Object()
    private var start = 0
    private var size = 0

    fun put(src: ByteArray, n: Int) = synchronized(lock) {
        var off = 0
        var len = n
        if (len > capacity) {
            off = len - capacity
            len = capacity
        }
        val overflow = size + len - capacity
        if (overflow > 0) {
            start = (start + overflow) % capacity
            size -= overflow
        }
        val end = (start + size) % capacity
        val first = min(len, capacity - end)
        System.arraycopy(src, off, buf, end, first)
        System.arraycopy(src, off + first, buf, 0, len - first)
        size += len
        lock.notifyAll()
    }

    /**
     * Waits up to [timeoutMs] for at least [min] bytes, then moves as many as fit into [dst] from
     * [offset]. Returns the number moved, or 0 if not enough arrived in time (they stay queued).
     */
    fun take(dst: ByteArray, offset: Int, min: Int, timeoutMs: Long): Int = synchronized(lock) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (size < min) {
            val left = deadline - System.currentTimeMillis()
            if (left <= 0) return 0
            lock.wait(left)
        }
        val n = min(size, dst.size - offset)
        val first = min(n, capacity - start)
        System.arraycopy(buf, start, dst, offset, first)
        System.arraycopy(buf, 0, dst, offset + first, n - first)
        start = (start + n) % capacity
        size -= n
        n
    }

    fun clear() = synchronized(lock) {
        start = 0
        size = 0
    }
}
