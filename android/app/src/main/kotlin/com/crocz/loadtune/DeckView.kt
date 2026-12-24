// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.view.View
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/**
 * The record player from the PC window: the needle is on the record while a PC plays the music,
 * and rests beside it otherwise. The ring around the label fills with the music's level.
 */
class DeckView(context: Context, private val look: Look) : View(context) {
    private val p = look.palette
    private val d = resources.displayMetrics.density
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val path = Path()
    private val oval = RectF()

    var playing = false
        set(v) { if (field != v) { field = v; invalidate() } }

    /** 0..1. */
    var level = 0f
        set(v) { if (field != v) { field = v; invalidate() } }

    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO // The text below says it all.
    }

    private fun circle(c: Canvas, x: Float, y: Float, r: Float, colour: Int, stroke: Float = 0f) {
        paint.color = colour
        paint.style = if (stroke > 0) Paint.Style.STROKE else Paint.Style.FILL
        paint.strokeWidth = stroke
        c.drawCircle(x, y, r, paint)
    }

    override fun onDraw(c: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        val cx: Float
        val cy: Float
        val r: Float
        if (look.pressing) {
            // As wide as the screen, cut off at the top and bottom.
            cx = w / 2
            cy = h * 0.5f
            r = min(w * 0.63f, h * 0.72f)
        } else {
            r = min(h / 2 - 20 * d, w / 2 - 44 * d)
            cx = w / 2 - 14 * d
            cy = h / 2
            circle(c, cx, cy, r + 7 * d, p.line)
        }
        circle(c, cx, cy, r, p.record)
        val label = r * 0.27f
        for (i in 1..8) circle(c, cx, cy, label + (r - label) * i / 8.6f, p.groove, 1.2f * d)

        val px = min(cx + r + 6 * d, w - 24 * d)
        val py = max(cy - r * 0.98f, 26 * d)
        val on = playing
        val nx = if (on) cx + r * 0.42f else min(cx + r + 12 * d, w - 16 * d)
        val ny = if (on) cy - r * 0.38f else cy + r * 0.25f

        if (on) {
            // The music, opening towards your head.
            val len = hypot(cx - nx, cy - ny)
            val ux = (cx - nx) / len
            val uy = (cy - ny) / len
            val half = label * 0.42f
            path.rewind()
            path.moveTo(nx, ny)
            path.lineTo(cx - uy * half, cy + ux * half)
            path.lineTo(cx + uy * half, cy - ux * half)
            path.close()
            paint.style = Paint.Style.FILL
            paint.color = p.accent and 0x5AFFFFFF
            c.drawPath(path, paint)
        }
        circle(c, cx, cy, label, p.label)
        if (level > 0.01f) {
            paint.style = Paint.Style.STROKE
            paint.strokeCap = Paint.Cap.ROUND
            paint.strokeWidth = 4 * d
            paint.color = p.head
            val q = label + 7 * d
            oval.set(cx - q, cy - q, cx + q, cy + q)
            c.drawArc(oval, -90f, 360f * level.coerceAtMost(1f), false, paint)
        }
        head(c, cx, cy, label / 22f)

        paint.style = Paint.Style.STROKE
        paint.strokeCap = Paint.Cap.ROUND
        paint.strokeWidth = 5 * d
        paint.color = p.arm
        c.drawLine(px, py, nx, ny, paint)
        circle(c, px, py, 13 * d, p.arm)
        circle(c, px, py, 5 * d, p.bg)
        circle(c, nx, ny, 11.5f * d, p.text)
        circle(c, nx, ny, 9 * d, if (on) p.accent else p.dim)
    }

    /** Your head from above, facing up. */
    private fun head(c: Canvas, x: Float, y: Float, s: Float) {
        paint.style = Paint.Style.FILL
        paint.color = p.head
        c.drawOval(x - 10 * s, y - 12 * s, x + 10 * s, y + 12 * s, paint)
        path.rewind()
        path.moveTo(x - 3.5f * s, y - 10 * s)
        path.quadTo(x - 1.5f * s, y - 15 * s, x, y - 15 * s)
        path.quadTo(x + 1.5f * s, y - 15 * s, x + 3.5f * s, y - 10 * s)
        path.close()
        c.drawPath(path, paint)
        for (ex in floatArrayOf(-13f, 9f)) {
            c.drawRoundRect(x + ex * s, y - 4 * s, x + (ex + 4) * s, y + 4 * s, 2 * s, 2 * s, paint)
        }
    }
}
