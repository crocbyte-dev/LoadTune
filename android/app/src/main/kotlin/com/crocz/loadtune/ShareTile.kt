// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

/**
 * The Quick Settings tile: tap to stop sharing, or to start. Starting needs Android's capture
 * prompt, which only an activity can show, so it opens the app, which starts right away.
 */
class ShareTile : TileService() {

    companion object {
        /** Asks Android to refresh the tile, e.g. when sharing starts or stops. */
        fun refresh(context: Context) {
            requestListeningState(context, ComponentName(context, ShareTile::class.java))
        }
    }

    override fun onStartListening() = update()

    @SuppressLint("StartActivityAndCollapseDeprecated") // Only used before Android 14.
    override fun onClick() {
        if (StreamService.state.active) {
            stopSharing()
            return
        }
        val intent = Intent(this, MainActivity::class.java)
            .setAction(MainActivity.ACTION_START)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (Build.VERSION.SDK_INT >= 34) {
            startActivityAndCollapse(PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE))
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(intent)
        }
    }

    private fun update() {
        val tile = qsTile ?: return
        val active = StreamService.state.active
        tile.state = if (active) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        tile.subtitle = if (active) "Sharing" else "Off"
        tile.updateTile()
    }
}
