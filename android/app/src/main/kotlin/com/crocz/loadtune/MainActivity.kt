// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.Manifest
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView

/**
 * The main screen: asks for capture permission and starts [StreamService]; the PC finds and
 * connects to us. Built in code with plain views, in the same looks as the PC window.
 */
class MainActivity : LookActivity() {

    companion object {
        /** Opened from the Quick Settings tile: start sharing straight away. */
        const val ACTION_START = "com.crocz.loadtune.START"
        private const val REQ_PERMISSIONS = 1
        private const val REQ_PROJECTION = 2
    }

    private lateinit var deck: DeckView
    private lateinit var headline: TextView
    private lateinit var status: TextView
    private lateinit var chooseLink: (Int) -> Unit
    private lateinit var steps: View
    private lateinit var pcCard: View
    private lateinit var pcName: TextView
    private lateinit var pcState: TextView
    private lateinit var mute: Switch
    private lateinit var main: TextView
    private val trust by lazy { Trust(this) }
    private var pcs = emptyList<String>()
    private var pairDialog: AlertDialog? = null
    private var shownLink = -1

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Picking Loadtune as the app to share opens it again, on top of the screen that asked.
        if (!isTaskRoot && intent?.hasCategory(Intent.CATEGORY_LAUNCHER) == true) {
            finish()
            return
        }
        setContentView(buildUi())
        if (savedInstanceState != null) return
        if (intent?.action != ACTION_START && !SetupActivity.seen(this) && trust.pcs().isEmpty()) {
            startActivity(Intent(this, SetupActivity::class.java))
        } else {
            startIfAsked(intent)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        startIfAsked(intent)
    }

    private fun startIfAsked(intent: Intent?) {
        if (intent?.action == ACTION_START && !StreamService.state.active) start()
    }

    override fun onStart() {
        super.onStart()
        StreamService.listener = ::render
        // Not sharing but a muted volume is still saved: the service was killed while muted.
        if (!StreamService.state.active) restoreMutedVolume()
        pcs = trust.pcs().map { it.name }
        render(StreamService.state)
    }

    override fun onStop() {
        StreamService.listener = null
        pairDialog?.dismiss()
        pairDialog = null
        super.onStop()
    }

    // --- UI ---------------------------------------------------------------------------------

    private fun buildUi(): View {
        deck = DeckView(this, look)
        val settings = ImageButton(this).apply {
            setImageResource(R.drawable.ic_settings)
            imageTintList = ColorStateList.valueOf(p.text)
            background = shape(p.panel, 24)
            contentDescription = "Settings"
            setOnClickListener { startActivity(Intent(this@MainActivity, SettingsActivity::class.java)) }
        }
        val top = if (look.pressing) {
            FrameLayout(this).apply {
                addView(deck, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, dp(300)))
                addView(settings, FrameLayout.LayoutParams(dp(48), dp(48), Gravity.START or Gravity.TOP)
                    .apply { setMargins(dp(16), dp(16), 0, 0) })
            }
        } else {
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(20), dp(12), dp(20), 0)
                addView(LinearLayout(context).apply {
                    gravity = Gravity.CENTER_VERTICAL
                    addView(label("loadtune", 28f, face = look.display),
                        LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
                    addView(settings, LinearLayout.LayoutParams(dp(48), dp(48)))
                })
                addView(deck.apply { background = shape(p.panel).apply { setStroke(dp(1), p.line) } },
                    LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(260)).apply { topMargin = dp(12) })
            }
        }

        val align = if (look.pressing) Gravity.START else Gravity.CENTER_HORIZONTAL
        headline = label(size = if (look.pressing) 26f else 21f, face = look.display).apply { gravity = align }
        status = label(size = 15f, colour = p.dim).apply { gravity = align }
        val (linkRow, choose) = segments(listOf("Wi-Fi", "USB cable")) { if (it == 0) explainWifi() else explainUsb() }
        chooseLink = choose
        steps = card(
            label("First time", 16f, face = look.bold),
            label("1. Tap Start sharing and allow what Android asks.\n" +
                "2. Open Loadtune on your PC, on the same Wi-Fi.\n" +
                "3. Check both screens show the same code, and accept on both.\n" +
                "4. Play music in any app.", 15f, p.dim).apply { setLineSpacing(0f, 1.15f) }
                .also { it.layoutParams = spaced(6) },
            button("Show me the steps") { startActivity(Intent(this, SetupActivity::class.java)) }
                .also { it.layoutParams = spaced(12) },
        )
        pcName = label(size = 16f, face = look.bold)
        pcState = label(size = 14f, colour = p.dim)
        pcCard = card().apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(18), dp(8), dp(8), dp(8))
            addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(pcName)
                addView(pcState)
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(button("Manage") { startActivity(Intent(context, SettingsActivity::class.java)) }
                .apply { background = null; setTextColor(p.accent) })
        }
        mute = toggle("Mute phone, play only on the PC") { setPhoneMuted(it) }
        main = button("", filled = true) { if (StreamService.state.active) stopSharing() else start() }.apply {
            typeface = look.display
            setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 19f)
            minHeight = dp(58)
        }

        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(top)
            addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(20), dp(16), dp(20), dp(16))
                addView(headline)
                addView(status, spaced(4))
                addView(linkRow, spaced(16))
                addView(steps, spaced(12))
                addView(pcCard, spaced(12))
                addView(mute, spaced(8))
            })
        }
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
            addView(ScrollView(context).apply { addView(column) },
                LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f))
            // Always in reach, whatever is scrolled.
            addView(main, spaced(8).apply { setMargins(dp(20), dp(8), dp(20), dp(16)) })
            insetFromBars(this)
        }
    }

    private fun render(s: StreamService.State) {
        deck.playing = s.pc != null
        deck.level = if (s.active) s.level else 0f
        headline.show(when {
            s.pc != null -> "Playing on ${s.pc}"
            s.active && s.pairing -> "Ready to pair"
            s.active -> "Waiting for your PC"
            else -> "Ready when you are"
        })
        val text = when {
            s.pc != null && s.text == "Playing on ${s.pc}" -> if (s.level > 0f) "" else "Play music in any app."
            s.text == "Not sharing" -> "Your phone's music, in your PC's headphones."
            else -> s.text
        }
        status.show(text)
        status.visibility = if (text.isEmpty()) View.INVISIBLE else View.VISIBLE
        val link = if (s.usb) 1 else 0
        if (link != shownLink) chooseLink(link)
        shownLink = link
        if (s.pc != null && s.pc !in pcs) pcs = trust.pcs().map { it.name } // Paired just now.
        steps.visibility = if (pcs.isEmpty()) View.VISIBLE else View.GONE
        pcCard.visibility = if (pcs.isEmpty()) View.GONE else View.VISIBLE
        pcName.show(s.pc ?: if (pcs.size == 1) pcs[0] else "${pcs.size} paired PCs")
        pcState.show(when {
            s.pc == null -> "Not connected"
            s.usb -> "Connected over USB"
            else -> "Connected over Wi-Fi"
        })
        mute.visibility = if (s.active) View.VISIBLE else View.GONE
        if (mute.isChecked != s.muted) mute.isChecked = s.muted
        main.show(if (s.active) "Stop sharing" else "Start sharing")
        renderPairRequest(s)
    }

    /** Setting the same text again would still lay out the screen, ten times a second. */
    private fun TextView.show(s: String) {
        if (text.toString() != s) text = s
    }

    private fun notice(text: String) {
        status.text = text
        status.visibility = View.VISIBLE
    }

    private fun explainUsb() {
        if (StreamService.state.usb) return
        AlertDialog.Builder(this)
            .setTitle("Use a USB cable")
            .setMessage("1. Connect the phone to the PC with a data cable.\n" +
                "2. Turn on USB tethering on the next screen.\n\n" +
                "Loadtune then switches to the cable by itself, and back to Wi-Fi when you unplug it.\n\n" +
                "While tethering is on, the PC may also use this phone for internet. If the phone is on " +
                "mobile data, that can use up your data plan.")
            .setPositiveButton("Open settings") { _, _ -> openTethering() }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun explainWifi() {
        if (!StreamService.state.usb) return
        AlertDialog.Builder(this)
            .setTitle("Back to Wi-Fi")
            .setMessage("Turn off USB tethering or unplug the cable. If the phone and PC are on the same " +
                "Wi-Fi, the music carries on there after a few seconds.")
            .setPositiveButton("Open settings") { _, _ -> openTethering() }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun openTethering() {
        // Android has no official shortcut to this page; the general network page is one step away.
        runCatching {
            startActivity(Intent().setClassName("com.android.settings", "com.android.settings.TetherSettings"))
        }.onFailure { startActivity(Intent(Settings.ACTION_WIRELESS_SETTINGS)) }
    }

    /** Shows the code a PC is pairing with, until the user answers or the request ends. */
    private fun renderPairRequest(s: StreamService.State) {
        if (s.pairCode == null) {
            if (pairDialog != null) pcs = trust.pcs().map { it.name }
            pairDialog?.dismiss()
            pairDialog = null
            return
        }
        if (pairDialog != null) return
        val code = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(16), dp(24), 0)
            addView(label("Accept only if the PC shows the same code:", 15f).apply { gravity = Gravity.CENTER })
            addView(label(s.pairCode, 40f, p.accent, look.bold).apply { gravity = Gravity.CENTER }, spaced(12))
        }
        pairDialog = AlertDialog.Builder(this)
            .setTitle("Pair with ${s.pairName}?")
            .setView(code)
            .setPositiveButton("Pair") { _, _ -> StreamService.answerPairing(true) }
            .setNegativeButton("Cancel") { _, _ -> StreamService.answerPairing(false) }
            .setOnCancelListener { StreamService.answerPairing(false) }
            .show()
    }

    // --- Starting -----------------------------------------------------------------------------

    private fun start() {
        val needed = buildList {
            add(Manifest.permission.RECORD_AUDIO)
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
        }
        val missing = needed.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) explainCapture() else requestPermissions(missing.toTypedArray(), REQ_PERMISSIONS)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQ_PERMISSIONS) return
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            explainCapture()
        } else {
            notice("Loadtune needs the audio permission to capture music playing on this phone.")
        }
    }

    /** Says what to pick on Android's next screens, until sharing has started once. */
    private fun explainCapture() {
        if (Build.VERSION.SDK_INT < 35 || SetupActivity.shared(this)) return askForCapture()
        AlertDialog.Builder(this)
            .setTitle("Pick Loadtune on the next screen")
            .setMessage("Android will ask what to share. Choose a single app, then Loadtune. Your music " +
                "still comes through from any app.\n\n" +
                "If you share the entire screen instead, Snapchat and some other apps may say you're " +
                "screen recording, even though Loadtune only takes the sound.")
            .setPositiveButton("Continue") { _, _ -> askForCapture() }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun askForCapture() {
        val mpm = getSystemService(MediaProjectionManager::class.java)
        // The sound is the same whichever is shared. But from Android 15, apps can ask to be told when
        // they're in what's shared, so let the user share just Loadtune instead of the whole screen.
        val intent = when {
            Build.VERSION.SDK_INT >= 35 ->
                mpm.createScreenCaptureIntent(MediaProjectionConfig.createConfigForUserChoice())
            Build.VERSION.SDK_INT == 34 ->
                mpm.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
            else -> mpm.createScreenCaptureIntent()
        }
        @Suppress("DEPRECATION")
        startActivityForResult(intent, REQ_PROJECTION)
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQ_PROJECTION) return
        if (resultCode == RESULT_OK && data != null) {
            startSharing(resultCode, data)
            SetupActivity.setShared(this)
        } else {
            notice("Capture wasn't allowed. Tap Start sharing to try again.")
        }
    }
}
