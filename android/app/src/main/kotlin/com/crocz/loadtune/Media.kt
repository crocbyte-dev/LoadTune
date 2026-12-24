// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import android.service.notification.NotificationListenerService
import android.view.KeyEvent

/**
 * The phone's music player as Loadtune sees it: what's playing (shown on the PC) and remote
 * control (the PC's buttons, and pausing when the PC drops off).
 *
 * Controls need no permission: without more, they're media key presses to whichever app is
 * playing. Song titles need Notification access, because Android only shares media sessions
 * with notification listeners; Loadtune reads the media sessions, never the notifications.
 * Every method is called on the main thread.
 */
class Media(private val context: Context, private val onChange: (NowPlaying) -> Unit) {

    /** [state] is one of the `STATE_` values, as sent to the PC. */
    data class NowPlaying(val state: Int, val title: String = "", val artist: String = "")

    companion object {
        const val STATE_NONE = 0
        const val STATE_PLAYING = 1
        const val STATE_PAUSED = 2
        /** Notification access is off, so there are no titles to show. */
        const val STATE_NO_ACCESS = 3

        const val PLAY_PAUSE = 1
        const val NEXT = 2
        const val PREVIOUS = 3

        fun hasAccess(context: Context): Boolean =
            context.getSystemService(NotificationManager::class.java)
                .isNotificationListenerAccessGranted(ComponentName(context, NowPlayingListener::class.java))
    }

    private val main = Handler(Looper.getMainLooper())
    private val component = ComponentName(context, NowPlayingListener::class.java)
    private val sessions = context.getSystemService(MediaSessionManager::class.java)
    private var controller: MediaController? = null
    private var listening = false

    private val callback = object : MediaController.Callback() {
        override fun onMetadataChanged(metadata: MediaMetadata?) = report()
        override fun onPlaybackStateChanged(state: PlaybackState?) = report()
        override fun onSessionDestroyed() = pick(null)
    }

    private val sessionsChanged = MediaSessionManager.OnActiveSessionsChangedListener { pick(it) }

    /** Starts following the media sessions if Notification access is on; safe to call again. */
    fun start() {
        if (!listening && hasAccess(context)) {
            try {
                sessions.addOnActiveSessionsChangedListener(sessionsChanged, component, main)
                listening = true
                pick(sessions.getActiveSessions(component))
                return
            } catch (e: SecurityException) {
                // Access was just turned off.
            }
        }
        if (!listening) onChange(NowPlaying(STATE_NO_ACCESS))
    }

    fun stop() {
        if (listening) sessions.removeOnActiveSessionsChangedListener(sessionsChanged)
        listening = false
        controller?.unregisterCallback(callback)
        controller = null
    }

    /** Follows whichever app is playing, or else the most recent one. */
    private fun pick(list: List<MediaController>?) {
        val best = list?.firstOrNull { it.playbackState?.state == PlaybackState.STATE_PLAYING } ?: list?.firstOrNull()
        if (best?.sessionToken != controller?.sessionToken) {
            controller?.unregisterCallback(callback)
            controller = best
            best?.registerCallback(callback, main)
        }
        report()
    }

    private fun report() {
        val c = controller
        val m = c?.metadata
        if (c == null || m == null) {
            onChange(NowPlaying(if (listening) STATE_NONE else STATE_NO_ACCESS))
            return
        }
        val playing = c.playbackState?.state == PlaybackState.STATE_PLAYING
        onChange(NowPlaying(
            if (playing) STATE_PLAYING else STATE_PAUSED,
            m.getString(MediaMetadata.METADATA_KEY_TITLE).orEmpty(),
            (m.getString(MediaMetadata.METADATA_KEY_ARTIST) ?: m.getString(MediaMetadata.METADATA_KEY_ALBUM_ARTIST)).orEmpty(),
        ))
    }

    fun command(cmd: Int) {
        val tc = controller?.transportControls
        when (cmd) {
            PLAY_PAUSE -> when {
                tc == null -> key(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE)
                controller?.playbackState?.state == PlaybackState.STATE_PLAYING -> tc.pause()
                else -> tc.play()
            }
            NEXT -> tc?.skipToNext() ?: key(KeyEvent.KEYCODE_MEDIA_NEXT)
            PREVIOUS -> tc?.skipToPrevious() ?: key(KeyEvent.KEYCODE_MEDIA_PREVIOUS)
        }
    }

    fun pause() = controller?.transportControls?.pause() ?: key(KeyEvent.KEYCODE_MEDIA_PAUSE)

    fun play() = controller?.transportControls?.play() ?: key(KeyEvent.KEYCODE_MEDIA_PLAY)

    /** A media button press, delivered by Android to the app that's playing. */
    private fun key(code: Int) {
        val am = context.getSystemService(AudioManager::class.java)
        am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, code))
        am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_UP, code))
    }
}

/**
 * Exists only so Android shares media sessions with Loadtune once the user turns on
 * Notification access. It ignores the notifications themselves.
 */
class NowPlayingListener : NotificationListenerService() {
    companion object {
        /** Set by the running service, to pick up access turned on while sharing. */
        @Volatile
        var onConnected: (() -> Unit)? = null
    }

    override fun onListenerConnected() {
        onConnected?.let { Handler(Looper.getMainLooper()).post(it) }
        // Having the access is enough; staying connected would keep the app running all day.
        requestUnbind()
    }
}
