// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.app.Activity
import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.Switch
import android.widget.TextView

/** The same four looks as the PC window (desktop/src/theme.rs). */
class Palette(
    val bg: Int, val panel: Int, val line: Int, val text: Int, val dim: Int, val accent: Int, val onAccent: Int,
    val record: Int, val groove: Int, val label: Int, val head: Int, val arm: Int,
)

private fun rgb(v: Int) = v or (0xFF shl 24)

private val HIFI_LIGHT = Palette(rgb(0xe9dfcb), rgb(0xf6efe0), rgb(0xc2b496), rgb(0x2a2620), rgb(0x665c49),
    rgb(0xc4421f), rgb(0xfff7e8), rgb(0x1d1b19), rgb(0x3b3733), rgb(0xc4421f), rgb(0xf6efe0), rgb(0x8c8679))
private val HIFI_DARK = Palette(rgb(0x20282c), rgb(0x2c363b), rgb(0x4d5a60), rgb(0xf1e8d6), rgb(0xaab3b2),
    rgb(0xf0603a), rgb(0x1a1410), rgb(0x0d1012), rgb(0x2b3236), rgb(0xf0603a), rgb(0xf1e8d6), rgb(0xc3c8c6))
private val PRESSING_LIGHT = Palette(rgb(0xfdebdc), rgb(0xfffaf4), rgb(0xe3bfae), rgb(0x17324a), rgb(0x566b7c),
    rgb(0xc92f55), rgb(0xfffaf4), rgb(0xf2607d), rgb(0xd1405f), rgb(0xffd23f), rgb(0x17324a), rgb(0x17324a))
private val PRESSING_DARK = Palette(rgb(0x17324a), rgb(0x214563), rgb(0x3a6286), rgb(0xfdf0e6), rgb(0xa9c3d6),
    rgb(0xffd23f), rgb(0x17324a), rgb(0xf2607d), rgb(0xd1405f), rgb(0xffd23f), rgb(0x17324a), rgb(0xfdf0e6))

/** The look the user picked: Hi-Fi Deck or Coloured Pressing, light, dark or as the phone is set. */
class Look(context: Context) {
    companion object {
        const val SYSTEM = 0
        const val LIGHT = 1
        const val DARK = 2
        private const val PREFS = "look"

        fun save(context: Context, pressing: Boolean, mode: Int) {
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putBoolean("pressing", pressing).putInt("mode", mode).apply()
        }
    }

    val pressing: Boolean
    val mode: Int

    init {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        pressing = prefs.getBoolean("pressing", false)
        mode = prefs.getInt("mode", DARK)
    }

    val dark = when (mode) {
        LIGHT -> false
        DARK -> true
        else -> context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK ==
            Configuration.UI_MODE_NIGHT_YES
    }
    val palette = when {
        pressing -> if (dark) PRESSING_DARK else PRESSING_LIGHT
        else -> if (dark) HIFI_DARK else HIFI_LIGHT
    }

    private val res = context.resources
    /** Headings and the main button; characters it lacks come from the phone's own fonts. */
    val display: Typeface by lazy { res.getFont(if (pressing) R.font.shrikhand else R.font.gugi) }
    val body: Typeface by lazy { res.getFont(if (pressing) R.font.figtree_medium else R.font.barlow_medium) }
    val bold: Typeface by lazy { res.getFont(if (pressing) R.font.figtree_bold else R.font.barlow_semibold) }

    override fun equals(other: Any?) =
        other is Look && other.pressing == pressing && other.mode == mode && other.dark == dark

    override fun hashCode() = (if (pressing) 6 else 0) + mode * 2 + (if (dark) 1 else 0)
}

/** A screen in the chosen look, with the plain views both screens are built from. */
abstract class LookActivity : Activity() {
    protected lateinit var look: Look
        private set
    protected val p get() = look.palette

    override fun onCreate(savedInstanceState: Bundle?) {
        look = Look(this)
        // Android's own dialogs follow the light or dark choice.
        setTheme(if (look.dark) android.R.style.Theme_DeviceDefault else android.R.style.Theme_DeviceDefault_Light)
        super.onCreate(savedInstanceState)
        actionBar?.hide()
        window.decorView.setBackgroundColor(p.bg)
        @Suppress("DEPRECATION")
        if (Build.VERSION.SDK_INT < 35) {
            window.statusBarColor = p.bg
            window.navigationBarColor = p.bg
        }
        if (Build.VERSION.SDK_INT >= 30) {
            val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            window.decorView.windowInsetsController?.setSystemBarsAppearance(if (look.dark) 0 else light, light)
        } else if (!look.dark) {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility =
                View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        }
    }

    override fun onStart() {
        super.onStart()
        // Changed on the other screen, or the phone switched to dark.
        if (Look(this) != look) recreate()
    }

    protected fun dp(v: Int) = TypedValue.applyDimension(
        TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()

    /** Hi-Fi Deck is square-edged; Coloured Pressing is round. */
    private fun corner(round: Int) = dp(if (look.pressing) round else 4).toFloat()

    protected fun shape(colour: Int, round: Int = 22) = GradientDrawable().apply {
        setColor(colour)
        cornerRadius = corner(round)
    }

    protected fun label(text: String = "", size: Float = 15f, colour: Int = p.text, face: Typeface = look.body) =
        TextView(this).apply {
            this.text = text
            setTextColor(colour)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
            typeface = face
        }

    protected fun button(text: String, filled: Boolean = false, onClick: () -> Unit) =
        label(text, 15f, if (filled) p.onAccent else p.text, look.bold).apply {
            gravity = Gravity.CENTER
            minHeight = dp(48)
            setPadding(dp(18), dp(8), dp(18), dp(8))
            background = RippleDrawable(ColorStateList.valueOf(p.dim and 0x55FFFFFF),
                shape(if (filled) p.accent else p.line, 24), null)
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(
                    host: View, info: android.view.accessibility.AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.className = "android.widget.Button"
                }
            }
            setOnClickListener { onClick() }
        }

    protected fun crocbyte() = ImageView(this).apply {
        setImageResource(R.drawable.crocbyte)
        imageTintList = ColorStateList.valueOf(p.text)
        contentDescription = "Crocbyte"
    }

    protected fun card(vararg children: View) = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        background = shape(p.panel)
        setPadding(dp(18), dp(16), dp(18), dp(16))
        children.forEach { addView(it) }
    }

    protected fun spaced(top: Int) = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(top) }

    protected fun toggle(text: String, onChange: (Boolean) -> Unit) = Switch(this).apply {
        this.text = text
        setTextColor(p.text)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
        typeface = look.bold
        minHeight = dp(48)
        val states = arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf())
        thumbTintList = ColorStateList(states, intArrayOf(p.onAccent, p.dim))
        trackTintList = ColorStateList(states, intArrayOf(p.accent, p.line))
        // Only taps: render() sets it too, to match what's really happening.
        setOnClickListener { onChange(isChecked) }
    }

    /** One choice out of a few, side by side. Returns the row and a way to change what's chosen. */
    protected fun segments(names: List<String>, onPick: (Int) -> Unit): Pair<View, (Int) -> Unit> {
        val parts = names.mapIndexed { i, name ->
            label(name, 15f, face = look.bold).apply {
                gravity = Gravity.CENTER
                minHeight = dp(44)
                setPadding(dp(4), dp(6), dp(4), dp(6))
                setOnClickListener { onPick(i) }
            }
        }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            background = shape(p.panel, 26)
            setPadding(dp(4), dp(4), dp(4), dp(4))
            parts.forEach {
                addView(it, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f))
            }
        }
        return row to { chosen: Int ->
            parts.forEachIndexed { i, v ->
                v.isSelected = i == chosen
                v.background = if (i == chosen) shape(p.accent) else null
                v.setTextColor(if (i == chosen) p.onAccent else p.text)
            }
        }
    }

    /** Keeps [view] clear of the system bars, which apps draw behind from Android 15. */
    protected fun insetFromBars(view: View, top: Boolean = true) {
        if (Build.VERSION.SDK_INT < 30) return
        view.setOnApplyWindowInsetsListener { v, insets ->
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            v.setPadding(bars.left, if (top) bars.top else 0, bars.right, bars.bottom)
            insets
        }
    }
}
