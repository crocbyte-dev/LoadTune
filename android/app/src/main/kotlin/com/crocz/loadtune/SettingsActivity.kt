// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.app.AlertDialog
import android.content.ComponentName
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.ScrollView

/** The look, paired PCs, song titles and help. */
class SettingsActivity : LookActivity() {
    private val trust by lazy { Trust(this) }
    private lateinit var pcList: LinearLayout
    private lateinit var titles: LinearLayout

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(buildUi())
    }

    override fun onStart() {
        super.onStart()
        renderPcs()
        renderTitles()
    }

    private fun heading(text: String) = label(text, 16f, face = look.bold)

    private fun buildUi(): View {
        val (styleRow, chooseStyle) = segments(listOf("Hi-Fi Deck", "Coloured Pressing")) { pick(it == 1, look.mode) }
        val (modeRow, chooseMode) = segments(listOf("System", "Light", "Dark")) { pick(look.pressing, it) }
        chooseStyle(if (look.pressing) 1 else 0)
        chooseMode(look.mode)
        pcList = card()
        titles = card()
        val version = packageManager.getPackageInfo(packageName, 0).versionName

        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(12), dp(20), dp(24))
            addView(LinearLayout(context).apply {
                gravity = Gravity.CENTER_VERTICAL
                addView(label("Settings", 26f, face = look.display),
                    LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
                addView(button("Done", filled = true) { finish() })
            })
            addView(heading("Look"), spaced(20))
            addView(styleRow, spaced(8))
            addView(modeRow, spaced(10))
            addView(pcList, spaced(24))
            addView(titles, spaced(12))
            addView(card(
                heading("Tips"),
                label("Add the Loadtune tile to Quick Settings to start and stop from anywhere.\n\n" +
                    "No sound on the PC? Some apps don't allow their audio to be captured. " +
                    "The ring on the record moves when music is getting through.\n\n" +
                    "Drag the needle in the PC window to place the music around you.", 14f, p.dim)
                    .also { it.layoutParams = spaced(6) },
            ), spaced(12))
            addView(button("Setup steps") { startActivity(Intent(context, SetupActivity::class.java)) }, spaced(16))
            addView(button("About and questions") { startActivity(Intent(context, AboutActivity::class.java)) }, spaced(10))
            addView(crocbyte(), LinearLayout.LayoutParams(dp(125), dp(60)).apply { topMargin = dp(24) })
            addView(label("Loadtune $version", 14f, p.dim), spaced(6))
        }
        return ScrollView(this).apply {
            setBackgroundColor(p.bg)
            clipToPadding = false
            addView(column)
            insetFromBars(this)
        }
    }

    private fun pick(pressing: Boolean, mode: Int) {
        if (pressing == look.pressing && mode == look.mode) return
        Look.save(this, pressing, mode)
        recreate()
    }

    private fun renderPcs() {
        pcList.removeAllViews()
        pcList.addView(heading("Paired PCs"))
        val pcs = trust.pcs()
        if (pcs.isEmpty()) {
            pcList.addView(label("None yet. Tap Start sharing, then open Loadtune on a PC.", 14f, p.dim), spaced(4))
            return
        }
        for (pc in pcs) {
            pcList.addView(LinearLayout(this).apply {
                gravity = Gravity.CENTER_VERTICAL
                addView(label(pc.name), LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
                addView(button("Forget") { confirmForget(pc.name, pc.key) })
            }, spaced(8))
        }
        if (StreamService.state.active) {
            pcList.addView(button("Pair a new PC") {
                setPairingMode(true)
                finish() // The main screen shows the code.
            }, spaced(12))
        } else {
            pcList.addView(label("To pair another PC, start sharing first.", 14f, p.dim), spaced(10))
        }
    }

    private fun confirmForget(name: String, key: ByteArray) {
        AlertDialog.Builder(this)
            .setTitle("Forget $name?")
            .setMessage("It can't play this phone's music again until you pair it again.")
            .setPositiveButton("Forget") { _, _ ->
                trust.forget(key)
                renderPcs()
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun renderTitles() {
        val on = Media.hasAccess(this)
        titles.removeAllViews()
        titles.addView(heading("Song titles on the PC"))
        titles.addView(label(if (on) "On. The PC window shows what's playing."
            else "Shows what's playing in the PC window. Needs Notification access; Loadtune only reads " +
                "which song is playing, never your notifications.", 14f, p.dim), spaced(4))
        titles.addView(button(if (on) "Change" else "Turn on") {
            if (on) openNotificationAccess() else explainNotificationAccess()
        }, spaced(12))
    }

    /**
     * Android's own page warns that a notification-access app could read notifications and change
     * Do Not Disturb, because the access comes as one block. Say first what Loadtune does with it.
     */
    private fun explainNotificationAccess() {
        AlertDialog.Builder(this)
            .setTitle("Song titles on the PC")
            .setMessage("Android only shares which song is playing with apps that have " +
                "Notification access, so the next screen asks for it.\n\n" +
                "Android will warn that such an app could read your notifications and change Do " +
                "Not Disturb. Loadtune doesn't: it only reads the song's title and artist, and only " +
                "while sharing, to show them on your paired PC. You can turn it off there any time.")
            .setPositiveButton("Continue") { _, _ -> openNotificationAccess() }
            .setNegativeButton("Not now", null)
            .show()
    }

    private fun openNotificationAccess() {
        val component = ComponentName(this, NowPlayingListener::class.java)
        val intent = if (Build.VERSION.SDK_INT >= 30) {
            Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, component.flattenToString())
        } else {
            Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)
        }
        runCatching { startActivity(intent) }
            .onFailure { startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
    }
}
