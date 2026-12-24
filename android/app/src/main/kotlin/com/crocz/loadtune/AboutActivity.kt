// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

package com.crocz.loadtune

import android.app.AlertDialog
import android.graphics.text.LineBreaker
import android.os.Bundle
import android.text.Layout
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.util.Locale

/** What Loadtune is for, and answers to common questions: res/raw/about.txt, which the PC app shows too. */
class AboutActivity : LookActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val parts = resources.openRawResource(R.raw.about).bufferedReader().use { it.readText() }.split("\n# ")
        val version = packageManager.getPackageInfo(packageName, 0).versionName
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(12), dp(20), dp(24))
            addView(LinearLayout(context).apply {
                gravity = Gravity.CENTER_VERTICAL
                addView(label("About", 26f, face = look.display),
                    LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
                addView(button("Done", filled = true) { finish() })
            })
            addView(label(parts[0].trim(), 16f).apply { justify() }, spaced(16))
            addView(label("Questions", 20f, face = look.display), spaced(24))
            for (part in parts.drop(1)) {
                val (question, answer) = part.split("\n", limit = 2)
                addView(this@AboutActivity.question(question, answer.trim()), spaced(10))
            }
            addView(crocbyte(), LinearLayout.LayoutParams(dp(150), dp(72)).apply { topMargin = dp(28) })
            addView(label("Loadtune $version, \u00a9 2026 Crocbyte, GPL-3.0", 14f, p.dim), spaced(8))
            addView(button("Loadtune's licence") { showText("Loadtune's licence", R.raw.notice, R.raw.gpl) }, spaced(12))
            addView(button("Fonts and licences") { showText("Fonts and licences", R.raw.licences) }, spaced(8))
        }
        setContentView(ScrollView(this).apply {
            setBackgroundColor(p.bg)
            clipToPadding = false
            addView(column)
            insetFromBars(this)
        })
    }

    /** Straight edges on both sides, with long words split so the gaps stay small. */
    private fun TextView.justify() {
        setLineSpacing(0f, 1.15f)
        justificationMode = LineBreaker.JUSTIFICATION_MODE_INTER_WORD
        breakStrategy = LineBreaker.BREAK_STRATEGY_HIGH_QUALITY
        hyphenationFrequency = Layout.HYPHENATION_FREQUENCY_NORMAL
        textLocale = Locale.ENGLISH
    }

    /** A question that opens its answer when tapped. */
    private fun question(title: String, text: String): View {
        val answer = label(text, 15f, p.dim).apply {
            justify()
            visibility = View.GONE
        }
        val sign = label("+", 22f, p.accent, look.bold)
        return card(LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(label(title, 16f, face = look.bold),
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(sign)
        }, answer.also { it.layoutParams = spaced(6) }).apply {
            stateDescriptionCompat(false)
            setOnClickListener {
                val open = answer.visibility != View.VISIBLE
                answer.visibility = if (open) View.VISIBLE else View.GONE
                sign.text = if (open) "\u2212" else "+"
                stateDescriptionCompat(open)
            }
        }
    }

    private fun View.stateDescriptionCompat(open: Boolean) {
        if (android.os.Build.VERSION.SDK_INT >= 30) stateDescription = if (open) "Open" else "Closed"
    }

    private fun showText(title: String, vararg ids: Int) {
        val text = ids.joinToString("\n\n") { id -> resources.openRawResource(id).bufferedReader().use { it.readText() } }
        AlertDialog.Builder(this)
            .setTitle(title)
            .setMessage(text)
            .setPositiveButton("Close", null)
            .show()
    }
}
