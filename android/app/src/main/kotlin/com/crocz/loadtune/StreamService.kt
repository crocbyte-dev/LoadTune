// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.provider.Settings
import android.util.Log
import java.io.BufferedInputStream
import java.io.DataInputStream
import java.io.IOException
import java.io.OutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Collections
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs
import kotlin.math.max

/**
 * Captures the music other apps are playing (via MediaProjection) and serves it as raw 16-bit
 * PCM to the Loadtune receiver on the PC. The PC connects to us, so its firewall never sees an
 * inbound connection. See desktop/src/net.rs for the wire format.
 */
class StreamService : Service() {

    data class State(
        val active: Boolean,
        val text: String,
        val level: Float,
        val muted: Boolean = false,
        /** Pairing mode is on: PCs on the network may ask to pair. */
        val pairing: Boolean = false,
        /** A PC is asking to pair and the user needs to compare this code with its screen. */
        val pairName: String? = null,
        val pairCode: String? = null,
        /** The PC playing the music, and whether it's on a USB cable rather than Wi-Fi. */
        val pc: String? = null,
        val usb: Boolean = false,
    )

    private class PairRequest(val name: String, val code: String)

    companion object {
        const val PORT = 50505
        const val DISCOVERY_PORT = 50506
        const val EXTRA_CODE = "code"
        const val EXTRA_DATA = "data"
        const val ACTION_STOP = "com.crocz.loadtune.STOP"
        const val ACTION_MUTE = "com.crocz.loadtune.MUTE"
        const val ACTION_UNMUTE = "com.crocz.loadtune.UNMUTE"
        const val ACTION_PAIR_ON = "com.crocz.loadtune.PAIR_ON"
        const val ACTION_PAIR_OFF = "com.crocz.loadtune.PAIR_OFF"

        /** Wire protocol version; the PC app must speak the same one. */
        private const val PROTOCOL = 3
        private val MAGIC = "LDTN".toByteArray()
        private const val REQ_CONNECT = 0x01
        private const val REQ_PAIR = 0x02
        private const val FRAME_FORMAT = 0x01
        private const val FRAME_AUDIO = 0x02
        /** Phone → PC: what's playing. State (`Media.STATE_`), title, artist. */
        private const val FRAME_NOW_PLAYING = 0x03
        /** Phone → PC, instead of audio while nothing is playing: still here. PCs skip it. */
        private const val FRAME_QUIET = 0x04
        private const val QUIET_EVERY_MS = 250L
        /** After this much silence, stop sending it. */
        private const val QUIET_AFTER_CHUNKS = 50 // 2 s
        private const val NO_SOUND_CHUNKS = 125 // 5 s
        /** Nobody listening for this long: stop, rather than sit there using the battery. */
        private const val NO_PC_STOP_MS = 10 * 60_000L
        private const val BIND_TRIES = 16
        /** PC → phone: a button press (`Media.PLAY_PAUSE` etc.). */
        private const val FRAME_COMMAND = 0x11
        /** Resume the music if the PC comes back within this long of us pausing it. */
        private const val RESUME_WITHIN_MS = 60_000L
        private const val ENCODING_PCM16 = 0
        private const val MAX_FRAME = 65_536

        private const val SAMPLE_RATE = 48_000
        private const val CHANNELS = 2
        private const val CHUNK_BYTES = SAMPLE_RATE / 25 * CHANNELS * 2 // 40 ms
        // The PC buffers 300 ms, so sending every 80 ms costs nothing audible and lets the phone rest.
        private const val BURST_BYTES = CHUNK_BYTES * 2
        // Past this much unsent audio (a slow or stalled link) the oldest is dropped.
        private const val QUEUE_BYTES = CHUNK_BYTES * 12
        // The PC pings every second; this long without hearing from it means it's gone.
        private const val PC_TIMEOUT_MS = 5_000
        /** How long either side waits for its user to confirm a pairing. */
        private const val PAIR_TIMEOUT_MS = 120_000L
        private const val NOTIFICATION_ID = 1
        private const val CHANNEL_ID = "stream"

        @Volatile
        var state = State(false, "Not sharing", 0f)
            private set

        /** Set by the visible activity; always called on the main thread. */
        @Volatile
        var listener: ((State) -> Unit)? = null

        private val main = Handler(Looper.getMainLooper())

        /** Phone media volume is held at 0 so only the PC plays. Capture is unaffected by it. */
        @Volatile
        private var muted = false

        @Volatile
        private var pairingMode = false

        @Volatile
        private var pairRequest: PairRequest? = null

        /** The user's answer to [pairRequest], from the activity's dialog. */
        private val decisions = ArrayBlockingQueue<Boolean>(1)

        fun answerPairing(accept: Boolean) {
            decisions.offer(accept)
        }

        private fun publish(s: State) {
            val req = pairRequest
            val st = s.copy(muted = muted, pairing = pairingMode, pairName = req?.name, pairCode = req?.code)
            state = st
            if (listener != null) main.post { listener?.invoke(st) }
        }
    }

    /** A connected, paired PC. Only the send thread uses [send] once this exists. */
    private class Client(
        val socket: Socket, val out: OutputStream, val name: String, val key: ByteArray, val send: Aead,
        val usb: Boolean,
    )

    private val trust by lazy { Trust(this) }
    /** Only one pairing at a time. */
    private val pairBusy = AtomicBoolean(false)

    private var projection: MediaProjection? = null
    private var projectionCallback: MediaProjection.Callback? = null
    private val threads = mutableListOf<Thread>()
    private var multicastLock: WifiManager.MulticastLock? = null
    @Volatile private var running = false
    @Volatile private var record: AudioRecord? = null
    @Volatile private var server: ServerSocket? = null
    @Volatile private var discovery: DatagramSocket? = null
    @Volatile private var client: Client? = null
    /** Why the last PC couldn't connect (e.g. a version mismatch); shown while waiting. */
    @Volatile private var note: String? = null
    /** The "what's playing" frame, unsealed; the send thread passes it on when it changes. */
    @Volatile private var nowPlaying: ByteArray? = null
    /** When we last paused the music because the PC dropped off, to resume it if it's back soon. */
    @Volatile private var pausedForPcAt = 0L
    /** When captured audio last wasn't silent: something is playing. */
    @Volatile private var lastSoundAt = 0L
    private val media by lazy {
        Media(this) { np ->
            nowPlaying = byteArrayOf(FRAME_NOW_PLAYING.toByte(), np.state.toByte()) +
                stringBytes(np.title) + stringBytes(np.artist)
        }
    }
    private val queue = AudioQueue(QUEUE_BYTES)
    /** Nothing is playing, so no audio is queued. */
    @Volatile private var quiet = false
    /** Every PC connection not yet closed, including ones still handshaking. */
    private val pending: MutableSet<Socket> = Collections.synchronizedSet(HashSet())
    private var notificationText = "Waiting for the PC…"
    /** Why sharing ended by itself, for the app to show. */
    private var endNote: String? = null
    private val stopUnused = Runnable {
        endNote = "Stopped to save battery: no PC connected for 10 minutes."
        stopSelf()
    }
    /** Wakes the capture thread when a PC connects or sharing stops. */
    private val clientChanged = Object()

    /** The current PC, or none. Capturing, discovery and the auto-stop all follow from it. */
    private fun setClient(c: Client?) {
        synchronized(clientChanged) {
            client = c
            clientChanged.notifyAll()
        }
        main.removeCallbacks(stopUnused)
        // Broadcasts only matter while a PC is looking for us; receiving them all costs power.
        if (c != null) runCatching { multicastLock?.release() }
        else if (running) {
            main.postDelayed(stopUnused, NO_PC_STOP_MS)
            runCatching { multicastLock?.acquire() }
        }
    }

    /** Volume keys (or anything else) raising media volume while muted: put it back to 0. */
    private val volumeReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (muted) enforceMute()
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        // The start intent has no action; only stop/mute/unmute carry one.
        when (intent.action) {
            ACTION_STOP -> {
                clearNotification()
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_MUTE, ACTION_UNMUTE -> {
                if (running) setMuted(intent.action == ACTION_MUTE) else stopSelf()
                return START_NOT_STICKY
            }
            ACTION_PAIR_ON, ACTION_PAIR_OFF -> {
                if (!running) {
                    stopSelf()
                    return START_NOT_STICKY
                }
                pairingMode = intent.action == ACTION_PAIR_ON
                if (!pairingMode) decisions.offer(false) // Ends a pairing waiting on the user.
                note = null
                publish(state.copy(text = waitingText()))
                if (client == null) updateNotification(waitingNotification())
                return START_NOT_STICKY
            }
        }
        val code = intent.getIntExtra(EXTRA_CODE, 0)
        val data = if (Build.VERSION.SDK_INT >= 33) {
            intent.getParcelableExtra(EXTRA_DATA, Intent::class.java)
        } else {
            @Suppress("DEPRECATION") intent.getParcelableExtra(EXTRA_DATA)
        }
        if (data == null) {
            stopSelf()
            return START_NOT_STICKY
        }

        stopSharing()
        // Android 14+ requires the foreground service to be running before getMediaProjection().
        startForeground(NOTIFICATION_ID, notification("Waiting for the PC…"),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)

        val mp = getSystemService(MediaProjectionManager::class.java).getMediaProjection(code, data)
        if (mp == null) {
            publish(State(false, "Android refused the capture permission. Try again.", 0f))
            stopSelf()
            return START_NOT_STICKY
        }
        val callback = object : MediaProjection.Callback() {
            // The user stopped sharing from the status bar or Android revoked it.
            override fun onStop() { stopSelf() }
        }
        mp.registerCallback(callback, main)
        projection = mp
        projectionCallback = callback

        val wifi = getSystemService(WifiManager::class.java)
        multicastLock = wifi.createMulticastLock("loadtune")
            .apply { setReferenceCounted(false); acquire() }

        // With no PC paired yet, starting to share is the first step of pairing one.
        pairingMode = trust.pcs().isEmpty()
        NowPlayingListener.onConnected = { if (running) media.start() }
        media.start()
        ShareTile.refresh(this)
        running = true
        main.postDelayed(stopUnused, NO_PC_STOP_MS)
        publish(State(true, waitingText(), 0f))
        updateNotification(waitingNotification())
        threads += Thread({ capture(mp) }, "capture")
        threads += Thread(::sendBursts, "send")
        threads += Thread(::acceptClients, "accept")
        threads += Thread(::answerDiscovery, "discovery")
        threads.forEach { it.start() }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        // Android has already taken the notification down; from here nothing may put it back.
        running = false
        main.removeCallbacks(stopUnused)
        setMuted(false)
        NowPlayingListener.onConnected = null
        media.stop()
        pairingMode = false
        decisions.offer(false)
        stopSharing()
        pairRequest = null
        clearNotification()
        publish(State(false, endNote ?: "Not sharing", 0f))
        endNote = null
        ShareTile.refresh(this)
        super.onDestroy()
    }

    private fun setMuted(on: Boolean) {
        if (on == muted) return
        if (on) {
            val am = getSystemService(AudioManager::class.java)
            getSharedPreferences(PREFS, MODE_PRIVATE).edit()
                .putInt(KEY_RESTORE_VOLUME, am.getStreamVolume(AudioManager.STREAM_MUSIC)).apply()
            muted = true
            enforceMute()
            val filter = IntentFilter("android.media.VOLUME_CHANGED_ACTION")
            if (Build.VERSION.SDK_INT >= 33) {
                registerReceiver(volumeReceiver, filter, RECEIVER_NOT_EXPORTED)
            } else {
                registerReceiver(volumeReceiver, filter)
            }
        } else {
            muted = false
            unregisterReceiver(volumeReceiver)
            restoreMutedVolume()
        }
        publish(state)
        updateNotification(notificationText)
    }

    private fun enforceMute() {
        val am = getSystemService(AudioManager::class.java)
        if (am.getStreamVolume(AudioManager.STREAM_MUSIC) > 0) {
            runCatching { am.setStreamVolume(AudioManager.STREAM_MUSIC, 0, 0) }
        }
    }

    private fun stopSharing() {
        running = false
        synchronized(clientChanged) { clientChanged.notifyAll() }
        // Unblock every thread: stop() ends a pending read(), close() ends accept/receive/write.
        record?.let { runCatching { it.stop() } }
        server?.let { runCatching { it.close() } }
        discovery?.let { runCatching { it.close() } }
        client?.let { runCatching { it.socket.close() } }
        synchronized(pending) { pending.forEach { runCatching { it.close() } } }
        threads.forEach { it.join(1000) }
        queue.clear()
        note = null
        threads.clear()
        projection?.let { mp ->
            projectionCallback?.let { mp.unregisterCallback(it) }
            mp.stop()
        }
        projection = null
        projectionCallback = null
        multicastLock?.release()
        multicastLock = null
    }

    private fun waitingText() = note
        ?: if (pairingMode) "Open Loadtune on the PC. Both screens will show a code to compare."
        else "Open Loadtune on the PC. It finds this phone by itself."

    /** Whether a PC reached us over USB tethering, going by the name of our end of the link. */
    private fun onUsb(sock: Socket) = runCatching {
        val name = NetworkInterface.getByInetAddress(sock.localAddress)?.name.orEmpty()
        listOf("rndis", "usb", "ncm").any { name.startsWith(it) }
    }.getOrDefault(false)

    /** The name the user gave this phone ("Galaxy S24"), or its model number. */
    private val deviceName by lazy {
        Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)?.trim()
            .takeUnless { it.isNullOrEmpty() } ?: Build.MODEL
    }

    private fun waitingNotification() =
        if (pairingMode) "Pairing mode: open Loadtune on the PC" else "Waiting for the PC…"

    @SuppressLint("MissingPermission") // MainActivity asks for it before starting the service.
    /** Reads captured audio continuously and queues it for the PC when one is connected. */
    private fun capture(mp: MediaProjection) {
        // Music and videos only: games, ringtones and notification sounds stay on the phone.
        val config = AudioPlaybackCaptureConfiguration.Builder(mp)
            .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
            .build()
        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setSampleRate(SAMPLE_RATE)
            .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
            .build()
        val minBuffer = AudioRecord.getMinBufferSize(
            SAMPLE_RATE, AudioFormat.CHANNEL_IN_STEREO, AudioFormat.ENCODING_PCM_16BIT)

        val rec = try {
            AudioRecord.Builder()
                .setAudioFormat(format)
                .setBufferSizeInBytes(max(minBuffer, CHUNK_BYTES * 8))
                .setAudioPlaybackCaptureConfig(config)
                .build()
        } catch (e: Exception) {
            fail("Can't capture audio: ${e.message}")
            return
        }
        record = rec
        try {
            val buf = ByteArray(CHUNK_BYTES)
            var peak = 0
            var chunks = 0
            var silentChunks = 0
            while (running) {
                // With no PC there's nobody to capture for: wait without using any power.
                if (client == null) {
                    if (rec.recordingState == AudioRecord.RECORDSTATE_RECORDING) rec.stop()
                    publish(State(true, waitingText(), 0f))
                    synchronized(clientChanged) { while (running && client == null) clientChanged.wait() }
                    peak = 0
                    silentChunks = 0
                    continue
                }
                if (rec.recordingState != AudioRecord.RECORDSTATE_RECORDING) rec.startRecording()
                val n = rec.read(buf, 0, buf.size)
                if (n < 0) {
                    if (running) fail("Capture stopped (error $n)")
                    return
                }
                if (n == 0) continue

                var chunkPeak = 0
                for (i in 0 until n - 1 step 2) {
                    val s = abs(((buf[i + 1].toInt() shl 8) or (buf[i].toInt() and 0xff)).toShort().toInt())
                    if (s > chunkPeak) chunkPeak = s
                }
                peak = max(peak, chunkPeak)
                silentChunks = if (chunkPeak == 0) silentChunks + 1 else 0
                if (chunkPeak > 0) lastSoundAt = System.currentTimeMillis()
                quiet = silentChunks > QUIET_AFTER_CHUNKS
                if (!quiet) queue.put(buf, n - n % 4)
                // Volume is per output device, so switching earbuds can bring sound back.
                if (muted && chunks % 25 == 0) enforceMute()
                if (++chunks % 3 == 0) { // ~8 updates a second, which only a visible screen gets
                    val c = client
                    val text = when {
                        c == null -> waitingText()
                        silentChunks > NO_SOUND_CHUNKS -> "No sound for 5 seconds. If music is playing, that app doesn't allow capture."
                        else -> "Playing on ${c.name}"
                    }
                    publish(State(true, text, peak / 32768f, pc = c?.name, usb = c?.usb == true))
                    peak = 0
                }
            }
        } finally {
            runCatching { rec.stop() }
            rec.release()
            record = null
        }
    }

    /**
     * Seals queued audio and sends it to the PC in ~40 ms bursts, along with what's playing when
     * that changes. This is the only thread that sends once a PC is connected (each frame's
     * nonce counts up), and the only one that can block on a slow link; capture keeps going
     * meanwhile.
     */
    private fun sendBursts() {
        val plain = ByteArray(1 + QUEUE_BYTES)
        plain[0] = FRAME_AUDIO.toByte()
        val frame = ByteArray(4 + plain.size + Crypto.TAG_LEN)
        var infoFor: Client? = null
        var infoSent: ByteArray? = null
        while (running) {
            if (client == null) {
                synchronized(clientChanged) { while (running && client == null) clientChanged.wait() }
                continue
            }
            val n = queue.take(plain, 1, BURST_BYTES, QUIET_EVERY_MS)
            if (n == 0 && !quiet) continue
            val c = client ?: continue
            try {
                val info = nowPlaying
                if (info != null && (c !== infoFor || info !== infoSent)) {
                    val sealed = c.send.seal(info, 0, info.size, frame, 4)
                    putIntLE(frame, 0, sealed)
                    c.out.write(frame, 0, 4 + sealed)
                    infoFor = c
                    infoSent = info
                }
                val sealed = if (n > 0) c.send.seal(plain, 0, 1 + n, frame, 4)
                    else c.send.seal(byteArrayOf(FRAME_QUIET.toByte()), 0, 1, frame, 4)
                putIntLE(frame, 0, sealed)
                c.out.write(frame, 0, 4 + sealed)
            } catch (e: Exception) {
                // IOException from the socket, or a crypto failure: either way this PC is done.
                dropClient(c)
            }
        }
    }

    /** One PC at a time; a new connection replaces the old one (e.g. the receiver restarted). */
    /**
     * Listens on our port. Android can lend it to another app's connection for a while, so a port
     * that's taken is tried again for a few seconds.
     */
    private fun bind(): ServerSocket {
        var tries = 0
        while (true) {
            val ss = ServerSocket()
            try {
                ss.reuseAddress = true
                ss.bind(InetSocketAddress(PORT))
                return ss
            } catch (e: IOException) {
                ss.close()
                if (!running || ++tries == BIND_TRIES) throw e
                Thread.sleep(500)
            }
        }
    }

    private fun acceptClients() {
        try {
            bind().use { ss ->
                server = ss
                if (!running) return // Stopped while waiting for the port.
                while (running) {
                    val sock = ss.accept()
                    pending += sock
                    Thread({ serve(sock) }, "pc").start()
                }
            }
        } catch (e: IOException) {
            if (running) fail("Another app is using the connection Loadtune needs. Try again in a minute, or restart the phone.")
        }
    }

    /**
     * Handshakes with a PC: pairs with it, or (if it's paired) sets up encryption, makes it the
     * current one and reads what it sends until it goes quiet. The PC pings every second, so 5 s
     * of silence means it's gone even when the socket never reports an error (e.g. it left
     * Wi-Fi). Closing the socket then also frees a send that's stuck waiting on it.
     */
    private fun serve(sock: Socket) {
        var c: Client? = null
        try {
            sock.tcpNoDelay = true
            sock.soTimeout = PC_TIMEOUT_MS
            val out = sock.getOutputStream()
            val input = DataInputStream(BufferedInputStream(sock.getInputStream()))
            out.write(ByteBuffer.allocate(6).order(ByteOrder.LITTLE_ENDIAN)
                .put(MAGIC).putShort(PROTOCOL.toShort()).array())
            val hello = ByteArray(6)
            input.readFully(hello)
            if (!hello.copyOf(4).contentEquals(MAGIC)) return
            val version = (hello[4].toInt() and 0xff) or ((hello[5].toInt() and 0xff) shl 8)
            if (version != PROTOCOL) {
                note = if (version < PROTOCOL) "The PC has an older Loadtune: update it."
                    else "The PC has a newer Loadtune: update this app."
                if (client == null) publish(state.copy(text = waitingText()))
                return
            }
            when (input.readUnsignedByte()) {
                REQ_PAIR -> {
                    pair(sock, input, out)
                    return
                }
                REQ_CONNECT -> {}
                else -> return
            }

            val pcKey = ByteArray(Crypto.PUB_LEN).also { input.readFully(it) }
            val pcEphRaw = ByteArray(Crypto.PUB_LEN).also { input.readFully(it) }
            val pc = trust.find(pcKey)
            val pcPub = Crypto.decode(pcKey)
            val pcEph = Crypto.decode(pcEphRaw)
            if (pc == null || pcPub == null || pcEph == null) {
                // Tells an unknown PC nothing about us beyond "not paired".
                out.write(0)
                return
            }
            val eph = Crypto.newKeyPair()
            out.write(byteArrayOf(1) + trust.identityRaw + Crypto.encode(eph.public))
            val (sendKey, recvKey) = Crypto.sessionKeys(trust.identity, eph, pcPub, pcEph)
            val send = Aead(sendKey)
            val recv = Aead(recvKey)

            val format = ByteBuffer.allocate(7).order(ByteOrder.LITTLE_ENDIAN)
                .put(FRAME_FORMAT.toByte()).putInt(SAMPLE_RATE).put(CHANNELS.toByte())
                .put(ENCODING_PCM16.toByte()).array()
            val frame = ByteArray(4 + format.size + Crypto.TAG_LEN)
            val sealed = send.seal(format, 0, format.size, frame, 4)
            putIntLE(frame, 0, sealed)
            out.write(frame, 0, 4 + sealed)

            // Fresh audio for the new PC, not what was queued for the old one.
            queue.clear()
            client?.let { dropClient(it, pause = false) }
            c = Client(sock, out, pc.name, pc.key, send, onUsb(sock))
            setClient(c)
            note = null
            updateNotification("Playing on ${pc.name}")
            // We paused the music when this PC dropped off a moment ago: carry on.
            if (System.currentTimeMillis() - pausedForPcAt < RESUME_WITHIN_MS) {
                pausedForPcAt = 0
                main.post { media.play() }
            }

            // Pings carry nothing; any frame that opens proves the paired PC is still there.
            val buf = ByteArray(MAX_FRAME + 1 + Crypto.TAG_LEN)
            while (running && client === c) {
                val len = Integer.reverseBytes(input.readInt())
                if (len !in (1 + Crypto.TAG_LEN)..buf.size) return
                input.readFully(buf, 0, len)
                val plain = recv.open(buf, 0, len) ?: return
                if (trust.find(pc.key) == null) return // Forgotten in the app meanwhile.
                if (plain[0].toInt() == FRAME_COMMAND && plain.size >= 2) {
                    val cmd = plain[1].toInt()
                    main.post { media.command(cmd) }
                }
            }
        } catch (e: Exception) {
            // Went quiet, closed, wasn't a Loadtune PC, or sent something that didn't decrypt.
        } finally {
            pending -= sock
            if (c != null) dropClient(c) else runCatching { sock.close() }
        }
    }

    /**
     * Pairs with a PC while pairing mode is on: both screens show a code and both users must
     * accept. We commit to our key before seeing the PC's (see desktop/src/pairing.rs).
     */
    private fun pair(sock: Socket, input: DataInputStream, out: OutputStream) {
        if (!pairingMode || !pairBusy.compareAndSet(false, true)) {
            out.write(0)
            return
        }
        var pcName = "the PC"
        var paired = false
        try {
            sock.soTimeout = PAIR_TIMEOUT_MS.toInt()
            val me = trust.identityRaw
            val nonce = Crypto.random(Crypto.NONCE_LEN)
            out.write(byteArrayOf(1) + Crypto.commitment(me, nonce))
            val pcKey = ByteArray(Crypto.PUB_LEN).also { input.readFully(it) }
            val pcNonce = ByteArray(Crypto.NONCE_LEN).also { input.readFully(it) }
            pcName = readString(input).ifBlank { "PC" }
            if (Crypto.decode(pcKey) == null) return
            out.write(me + nonce + stringBytes(deviceName))

            val code = Crypto.pairCode(me, pcKey, nonce, pcNonce)
            decisions.clear()
            pairRequest = PairRequest(pcName, code)
            publish(state)
            updateNotification("$pcName wants to pair: open Loadtune to compare the code")

            // Wait for our user, but give up early if the PC's user declines first.
            val deadline = System.currentTimeMillis() + PAIR_TIMEOUT_MS
            var accepted: Boolean? = null
            var pcAnswer: Int? = null
            while (accepted == null && System.currentTimeMillis() < deadline) {
                accepted = decisions.poll(250, TimeUnit.MILLISECONDS)
                if (accepted == null && input.available() > 0) {
                    pcAnswer = input.readUnsignedByte()
                    if (pcAnswer != 1) break
                }
            }
            pairRequest = null
            out.write(if (accepted == true) 1 else 0)
            if (accepted == true && pcAnswer == null) {
                // Our half is done; without this it looks like nothing is happening.
                note = "Waiting for $pcName to accept the code too…"
                publish(state.copy(text = waitingText()))
            }
            if (accepted == true && (pcAnswer ?: input.readUnsignedByte()) == 1) {
                trust.add(pcKey, pcName)
                paired = true
            }
        } finally {
            pairRequest = null
            pairingMode = false
            pairBusy.set(false)
            note = if (paired) "Paired with $pcName." else "Pairing with $pcName didn't finish."
            publish(state.copy(text = waitingText()))
            if (running && client == null) updateNotification(waitingNotification())
        }
    }

    /**
     * Answers the PC's "LDTN? <nonce>" broadcast so it can find this phone without an IP
     * address. The reply only identifies us to a PC that already knows our key, except in
     * pairing mode, when it also carries our name.
     */
    private fun answerDiscovery() {
        try {
            DatagramSocket(null).use { sock ->
                sock.reuseAddress = true
                sock.broadcast = true
                sock.bind(InetSocketAddress(DISCOVERY_PORT))
                discovery = sock
                val me = trust.identityRaw
                val buf = ByteArray(64)
                while (running) {
                    val packet = DatagramPacket(buf, buf.size)
                    sock.receive(packet)
                    val query = String(packet.data, 0, packet.length)
                    if (!query.startsWith("LDTN?")) continue
                    // An older PC sends no nonce; the bare version is enough for it to say so.
                    val nonce = Crypto.unhex(query.removePrefix("LDTN?").trim())
                    val reply = buildString {
                        append("LDTN $PROTOCOL $PORT")
                        if (nonce != null && nonce.isNotEmpty()) {
                            append(' ').append(Crypto.discoveryId(me, nonce))
                            if (pairingMode) append(" pair ").append(deviceName)
                        }
                    }.toByteArray()
                    sock.send(DatagramPacket(reply, reply.size, packet.socketAddress))
                }
            }
        } catch (e: IOException) {
            // Closed by stopSharing(). Discovery is optional: the PC can be given the IP instead.
        }
    }

    /**
     * Ends a PC's connection. If it dropped off while sharing (rather than being replaced by a
     * new connection), the music is paused so it doesn't carry on unheard, or suddenly play
     * from the phone; it resumes if the PC is back within a minute.
     */
    private fun dropClient(c: Client, pause: Boolean = true) {
        runCatching { c.socket.close() }
        if (client === c) {
            setClient(null)
            if (running) {
                updateNotification(waitingNotification())
                // Only if something is actually playing, so a reconnect never starts music.
                if (pause && System.currentTimeMillis() - lastSoundAt < 2_000) {
                    pausedForPcAt = System.currentTimeMillis()
                    main.post { media.pause() }
                }
            }
        }
    }

    private fun fail(message: String) {
        Log.w("Loadtune", message)
        endNote = message // Still there after onDestroy, so the user sees why it stopped.
        main.post { stopSelf() }
    }

    private fun notification(text: String): Notification {
        val nm = getSystemService(NotificationManager::class.java)
        if (nm.getNotificationChannel(CHANNEL_ID) == null) {
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_ID, "Sharing", NotificationManager.IMPORTANCE_LOW))
        }
        val open = PendingIntent.getActivity(this, 0,
            Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1,
            Intent(this, StreamService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE)
        val mute = PendingIntent.getService(this, 2,
            Intent(this, StreamService::class.java).setAction(if (muted) ACTION_UNMUTE else ACTION_MUTE),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_tile)
            .setContentTitle("Loadtune")
            .setContentText(text)
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, if (muted) "Unmute phone" else "Mute phone", mute).build())
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build()
    }

    private fun clearNotification() {
        getSystemService(NotificationManager::class.java).cancel(NOTIFICATION_ID)
    }

    private fun updateNotification(text: String) {
        notificationText = text
        // Posting one after the service has stopped would leave it there with nothing behind it.
        if (!running) return
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(text))
    }
}

private fun readString(input: DataInputStream): String {
    val b = ByteArray(input.readUnsignedByte())
    input.readFully(b)
    return String(b, Charsets.UTF_8)
}

/** A length byte + UTF-8, cut to fit in 255 bytes without splitting a character. */
private fun stringBytes(s: String): ByteArray {
    var t = s
    while (t.toByteArray(Charsets.UTF_8).size > 255) t = t.dropLast(1)
    val b = t.toByteArray(Charsets.UTF_8)
    return byteArrayOf(b.size.toByte()) + b
}

private fun putIntLE(buf: ByteArray, at: Int, v: Int) {
    buf[at] = v.toByte()
    buf[at + 1] = (v shr 8).toByte()
    buf[at + 2] = (v shr 16).toByte()
    buf[at + 3] = (v shr 24).toByte()
}

private const val PREFS = "audio"
private const val KEY_RESTORE_VOLUME = "restoreVolume"

/**
 * Puts back the media volume saved when the phone was muted. Also called when the app opens,
 * in case Android killed the service while it was muted.
 */
fun Context.restoreMutedVolume() {
    val prefs = getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val volume = prefs.getInt(KEY_RESTORE_VOLUME, -1)
    if (volume < 0) return
    runCatching {
        getSystemService(AudioManager::class.java).setStreamVolume(AudioManager.STREAM_MUSIC, volume, 0)
    }
    prefs.edit().remove(KEY_RESTORE_VOLUME).apply()
}

fun Context.setPhoneMuted(on: Boolean) {
    startService(Intent(this, StreamService::class.java)
        .setAction(if (on) StreamService.ACTION_MUTE else StreamService.ACTION_UNMUTE))
}

fun Context.setPairingMode(on: Boolean) {
    startService(Intent(this, StreamService::class.java)
        .setAction(if (on) StreamService.ACTION_PAIR_ON else StreamService.ACTION_PAIR_OFF))
}

fun Context.startSharing(code: Int, data: Intent) {
    startForegroundService(Intent(this, StreamService::class.java)
        .putExtra(StreamService.EXTRA_CODE, code)
        .putExtra(StreamService.EXTRA_DATA, data))
}

fun Context.stopSharing() {
    startService(Intent(this, StreamService::class.java).setAction(StreamService.ACTION_STOP))
}
