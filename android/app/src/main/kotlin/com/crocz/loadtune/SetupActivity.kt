// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import kotlin.math.min

/** The first steps, one at a time. Shown on the first start, and from the settings after that. */
class SetupActivity : LookActivity() {

    companion object {
        private const val PREFS = "setup"
        private const val SEEN = "seen"
        private const val STEP = "step"
        private const val SHARED = "shared"

        fun seen(context: Context) = context.getSharedPreferences(PREFS, MODE_PRIVATE).getBoolean(SEEN, false)

        /** Whether sharing has started before, so the user knows Android's prompts. */
        fun shared(context: Context) = context.getSharedPreferences(PREFS, MODE_PRIVATE).getBoolean(SHARED, false)

        fun setShared(context: Context) =
            context.getSharedPreferences(PREFS, MODE_PRIVATE).edit().putBoolean(SHARED, true).apply()
    }

    private val steps = listOf(
        "Get the PC app" to "Loadtune has two parts: this app, and a small free one for your Windows or Linux PC. " +
            "On the PC, get it from:\n\ngithub.com/crocbyte-dev/Loadtune/releases\n\nInstall it there and open it.",
        "Connect the two" to "Put the phone and PC on the same Wi-Fi.\n\n" +
            "Or use a USB cable: connect it, then turn on USB tethering in the phone's settings.",
        "Share your music" to if (Build.VERSION.SDK_INT >= 35) {
            "Tap Start sharing and allow what Android asks. When it asks what to share, choose a single app, " +
                "then Loadtune. Music from any app still comes through.\n\n" +
                "Android talks about screen recording because it uses the same prompt. Loadtune only takes the " +
                "music, never your screen or microphone."
        } else {
            "Tap Start sharing and allow what Android asks. It warns about recording or casting your screen, " +
                "because it uses the same prompt.\n\n" +
                "Loadtune only takes the music. It never records your screen or microphone."
        },
        "Match the code" to "The first time, the phone and PC both show a code. If it's the same, accept on both.\n\n" +
            "Then play music in any app. Next time they connect by themselves.",
    )

    private var step = 0
    private lateinit var track: List<View>
    private lateinit var picture: SetupPicture
    private lateinit var count: TextView
    private lateinit var title: TextView
    private lateinit var text: TextView
    private lateinit var page: ScrollView
    private lateinit var back: TextView
    private lateinit var next: TextView
    private var backCallback: OnBackInvokedCallback? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        step = savedInstanceState?.getInt(STEP) ?: 0
        setContentView(buildUi())
        show(step)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(STEP, step)
    }

    private fun buildUi(): View {
        track = steps.mapIndexed { i, (name, _) ->
            label("${i + 1}", 15f, face = look.bold).apply {
                gravity = Gravity.CENTER
                contentDescription = "Step ${i + 1}: $name"
                setOnClickListener { show(i) }
            }
        }
        picture = SetupPicture(this, look)
        count = label(size = 14f, colour = p.dim, face = look.bold)
        title = label(size = 26f, face = look.display).apply {
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        text = label(size = 16f).apply { setLineSpacing(0f, 1.2f) }
        back = button("Back") { show(step - 1) }
        next = button("Next", filled = true) { if (step < steps.lastIndex) show(step + 1) else finishSetup() }

        page = ScrollView(this).apply {
            addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(20), dp(16), dp(20), dp(16))
                addView(picture.apply { background = shape(p.panel) },
                    LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(230)))
                addView(count, spaced(22))
                addView(title, spaced(2))
                addView(text, spaced(10))
            })
        }
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
            addView(LinearLayout(context).apply {
                gravity = Gravity.CENTER_VERTICAL
                setPadding(dp(20), dp(12), dp(8), 0)
                addView(waypoints(), LinearLayout.LayoutParams(0, dp(48), 1f))
                addView(button("Skip") { leave() }.apply { background = null; setTextColor(p.dim) })
            })
            addView(page, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f))
            addView(LinearLayout(context).apply {
                setPadding(dp(20), dp(8), dp(20), dp(16))
                addView(back, LinearLayout.LayoutParams(0, dp(56), 1f).apply { marginEnd = dp(10) })
                addView(next, LinearLayout.LayoutParams(0, dp(56), 2f))
            })
            insetFromBars(this)
        }
    }

    /** The steps as stops along a line. */
    private fun waypoints() = LinearLayout(this).apply {
        gravity = Gravity.CENTER_VERTICAL
        track.forEachIndexed { i, stop ->
            if (i > 0) {
                addView(View(context).apply { setBackgroundColor(p.line) }, LinearLayout.LayoutParams(0, dp(3), 1f))
            }
            addView(stop, LinearLayout.LayoutParams(dp(36), dp(36)))
        }
    }

    private fun show(to: Int) {
        step = to
        val last = to == steps.lastIndex
        track.forEachIndexed { i, stop ->
            val done = i <= to
            stop.background = shape(if (done) p.accent else p.panel).apply {
                cornerRadius = dp(18).toFloat()
                if (!done) setStroke(dp(2), p.line)
            }
            (stop as TextView).setTextColor(if (done) p.onAccent else p.dim)
            stop.isSelected = i == to
        }
        picture.step = to
        count.text = "Step ${to + 1} of ${steps.size}"
        title.text = steps[to].first
        text.text = steps[to].second
        back.visibility = if (to == 0) View.GONE else View.VISIBLE
        next.text = when {
            !last -> "Next"
            StreamService.state.active -> "Done"
            else -> "Start sharing"
        }
        page.scrollTo(0, 0)
        watchBack(to > 0)
    }

    // --- Leaving ------------------------------------------------------------------------------

    /** Back goes to the previous step. Newer Androids ask for a callback, only while it's needed. */
    private fun watchBack(on: Boolean) {
        if (Build.VERSION.SDK_INT < 33 || on == (backCallback != null)) return
        if (on) {
            val callback = OnBackInvokedCallback { show(step - 1) }
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
            backCallback = callback
        } else {
            backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
            backCallback = null
        }
    }

    @SuppressLint("GestureBackNavigation") // Older Androids only; the newer ones use the callback.
    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (step > 0) show(step - 1) else leave()
    }

    override fun finish() {
        getSharedPreferences(PREFS, MODE_PRIVATE).edit().putBoolean(SEEN, true).apply()
        super.finish()
    }

    private fun leave() = finish()

    private fun finishSetup() {
        val home = Intent(this, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        if (!StreamService.state.active) home.action = MainActivity.ACTION_START
        startActivity(home)
        finish()
    }
}

/** A small drawing for each step, in the look's colours. Drawn on a 320 x 220 sheet. */
class SetupPicture(context: Context, private val look: Look) : View(context) {
    private val p = look.palette
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val box = RectF()

    var step = 0
        set(v) { field = v; invalidate() }

    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO // The text below says it all.
    }

    override fun onDraw(c: Canvas) {
        val s = min(width / 320f, height / 220f)
        c.translate((width - 320 * s) / 2, (height - 220 * s) / 2)
        c.scale(s, s)
        when (step) {
            0 -> {
                laptop(c, 160f, 100f, 1.5f)
                record(c, 160f, 94f, 46f)
            }
            1 -> {
                phone(c, 66f, 104f, 1f)
                laptop(c, 236f, 100f, 0.92f)
                record(c, 66f, 104f, 20f)
                record(c, 236f, 96f, 26f)
                for (i in 1..3) {
                    stroke(p.accent, 5f)
                    val r = 11f * i
                    box.set(140 - r, 84 - r, 140 + r, 84 + r)
                    c.drawArc(box, -135f, 90f, false, paint)
                }
                dot(c, 140f, 84f, 4.5f, p.accent)
                stroke(p.arm, 4f)
                c.drawLine(66f, 172f, 66f, 192f, paint)
                c.drawLine(66f, 192f, 236f, 192f, paint)
                c.drawLine(236f, 192f, 236f, 146f, paint)
            }
            2 -> {
                phone(c, 160f, 110f, 1.45f)
                record(c, 160f, 84f, 33f)
                stroke(p.accent, 4f)
                box.set(121f, 45f, 199f, 123f)
                c.drawArc(box, -90f, 230f, false, paint)
                block(c, 124f, 150f, 196f, 174f, if (look.pressing) 12f else 4f, p.accent)
                words(c, "Start sharing", 160f, 162f, 10f, p.onAccent)
            }
            3 -> {
                phone(c, 70f, 104f, 1.1f)
                laptop(c, 228f, 100f, 1.06f)
                words(c, "482 913", 70f, 104f, 16f, p.accent)
                words(c, "482 913", 228f, 96f, 24f, p.accent)
                dot(c, 134f, 188f, 17f, p.accent)
                stroke(p.onAccent, 4.5f)
                c.drawLine(126f, 188f, 132f, 194f, paint)
                c.drawLine(132f, 194f, 143f, 182f, paint)
            }
        }
    }

    private fun stroke(colour: Int, w: Float) {
        paint.style = Paint.Style.STROKE
        paint.strokeCap = Paint.Cap.ROUND
        paint.strokeWidth = w
        paint.color = colour
    }

    private fun dot(c: Canvas, x: Float, y: Float, r: Float, colour: Int) {
        paint.style = Paint.Style.FILL
        paint.color = colour
        c.drawCircle(x, y, r, paint)
    }

    private fun block(c: Canvas, l: Float, t: Float, r: Float, b: Float, round: Float, colour: Int) {
        paint.style = Paint.Style.FILL
        paint.color = colour
        c.drawRoundRect(l, t, r, b, round, round, paint)
    }

    private fun phone(c: Canvas, x: Float, y: Float, s: Float) {
        block(c, x - 36 * s, y - 66 * s, x + 36 * s, y + 66 * s, 11 * s, p.arm)
        block(c, x - 32 * s, y - 62 * s, x + 32 * s, y + 62 * s, 8 * s, p.bg)
    }

    private fun laptop(c: Canvas, x: Float, y: Float, s: Float) {
        block(c, x - 62 * s, y - 46 * s, x + 62 * s, y + 38 * s, 7 * s, p.arm)
        block(c, x - 58 * s, y - 42 * s, x + 58 * s, y + 34 * s, 4 * s, p.bg)
        block(c, x - 74 * s, y + 40 * s, x + 74 * s, y + 48 * s, 4 * s, p.arm)
    }

    private fun record(c: Canvas, x: Float, y: Float, r: Float) {
        dot(c, x, y, r, p.record)
        for (i in 1..3) {
            stroke(p.groove, 1.2f)
            c.drawCircle(x, y, r * (0.4f + 0.15f * i), paint)
        }
        dot(c, x, y, r * 0.32f, p.label)
        dot(c, x, y, r * 0.09f, p.head)
    }

    private fun words(c: Canvas, s: String, x: Float, y: Float, size: Float, colour: Int) {
        paint.style = Paint.Style.FILL
        paint.color = colour
        paint.typeface = look.bold
        paint.textSize = size
        paint.textAlign = Paint.Align.CENTER
        c.drawText(s, x, y - (paint.ascent() + paint.descent()) / 2, paint)
    }
}
