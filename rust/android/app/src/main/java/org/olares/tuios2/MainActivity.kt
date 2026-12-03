package org.olares.tuios2

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.text.InputType
import android.util.TypedValue
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

/**
 * TUI OS v2 on the Boox: a thin client for tuiosd on the Olares One.
 *
 * Pairing (once): run `tuiosd pair` on the Olares, then either send the link
 * it prints over adb, or type the server and code in the Pair dialog:
 *
 *   adb shell am start -a android.intent.action.VIEW -d 'tuios2://pair?url=...&code=...&fp=...'
 *
 * After that, opening the app or waking the Boox asks for the fingerprint,
 * which unlocks the device key that logs in to tuiosd. Turning the screen off
 * disconnects. Ctrl+Alt+S opens settings (font size, pair again).
 */
class MainActivity : Activity() {

    private lateinit var view: TermView
    private lateinit var deviceKey: DeviceKey
    private val prefs by lazy { getSharedPreferences("tuios", Context.MODE_PRIVATE) }

    /** True while visible; signatures are only made for a visible app. */
    private var started = false
    /** True while not connected for lack of a fingerprint (or refused). */
    private var locked = true

    private val url get() = prefs.getString("url", DEFAULT_URL) ?: DEFAULT_URL
    private val cert get() = prefs.getString("cert", "") ?: ""
    private val paired get() = cert.isNotEmpty()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        deviceKey = DeviceKey(this, prefs)
        view = TermView(this, onTap = ::onTap, onPaste = ::pasteClipboard)
        setContentView(view)
        view.requestFocus()
        Native.listener = { kind, text, data -> runOnUiThread { onNativeEvent(kind, text, data) } }
        val pairing = pairLink(intent)
        when {
            pairing != null -> startPairing(pairing.first, pairing.second, pairing.third)
            paired -> connect(locked = true)
            else -> showPair(null)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        pairLink(intent)?.let { startPairing(it.first, it.second, it.third) }
    }

    /**
     * (url, code, cert hex) from a tuios2://pair link. A link whose code was
     * already used (Android replays the launch intent from Recents) is ignored.
     */
    private fun pairLink(intent: Intent?): Triple<String, String, String>? {
        val uri: Uri = intent?.data ?: return null
        if (uri.scheme != "tuios2" || uri.host != "pair") return null
        val u = uri.getQueryParameter("url") ?: return null
        val code = uri.getQueryParameter("code")?.filter { it.isDigit() } ?: return null
        if (code == prefs.getString("usedCode", "")) return null
        return Triple(u, code, uri.getQueryParameter("fp") ?: "")
    }

    private fun fontPx(): Float {
        val sp = prefs.getFloat("fontSp", DEFAULT_FONT_SP)
        return TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, sp, resources.displayMetrics)
    }

    private fun connect(locked: Boolean) {
        this.locked = locked
        Native.start(url, cert, deviceKey.publicKey(), "", fontPx(), locked)
    }

    /** Server being paired with; saved once pairing works. */
    private var pairingUrl: String? = null

    /**
     * Connects with a pairing code; [certHex] may be empty for a typed code.
     * The old pairing stays saved until the new one works.
     */
    private fun startPairing(serverUrl: String, code: String, certHex: String) {
        pairingUrl = serverUrl
        prefs.edit().putString("usedCode", code).apply()
        locked = false
        Native.start(serverUrl, certHex, deviceKey.publicKey(), code, fontPx(), false)
    }

    override fun onStart() {
        super.onStart()
        started = true
        // Opening the app or waking the Boox: ask for the fingerprint.
        if (paired) Native.unlock()
    }

    override fun onStop() {
        super.onStop()
        started = false
        // Screen off or app hidden: drop the connection and the resume token.
        if (paired) Native.lock()
    }

    override fun onResume() {
        super.onResume()
        hideSystemBars()
        // One clean repaint after sleep clears E-ink ghosting.
        Native.redrawAll()
    }

    private fun onNativeEvent(kind: Int, text: String, data: ByteArray) {
        when (kind) {
            Native.EV_NEED_SIGNATURE -> {
                if (!started) {
                    Native.signature(null); return
                }
                deviceKey.sign(data, { sig -> Native.signature(sig) }) {
                    Native.signature(null)
                    deviceKey.reset()
                    prefs.edit().putString("cert", "").apply()
                    showPair("The device key can no longer be used (fingerprints changed?). Pair again.")
                }
            }
            Native.EV_PAIRED -> {
                prefs.edit().putString("cert", text).putString("url", pairingUrl ?: url).apply()
                pairingUrl = null
                Toast.makeText(this, "Paired with tuiosd", Toast.LENGTH_SHORT).show()
            }
            Native.EV_CONNECTED -> locked = false
            Native.EV_LOCKED -> locked = true
            Native.EV_FATAL -> locked = true
            Native.EV_CLIPBOARD -> {
                val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                cm.setPrimaryClip(ClipData.newPlainText("TUI OS", text))
                Toast.makeText(this, "Copied", Toast.LENGTH_SHORT).show()
            }
        }
    }

    private fun onTap(x: Float, y: Float) {
        if (!paired && locked) showPair(null)
        else if (locked) Native.unlock()
        else Native.tap(x, y)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) hideSystemBars()
    }

    private fun hideSystemBars() {
        window.insetsController?.let {
            it.hide(WindowInsets.Type.systemBars())
            it.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }
    }

    private fun form(): Pair<LinearLayout, (String, String, Int) -> EditText> {
        val pad = (16 * resources.displayMetrics.density).toInt()
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        val field = { label: String, value: String, type: Int ->
            layout.addView(TextView(this).apply { this.text = label })
            val e = EditText(this).apply { setText(value); inputType = type; isSingleLine = true }
            layout.addView(e)
            e
        }
        return layout to field
    }

    /** Pair dialog: server address and the code from `tuiosd pair`. */
    private fun showPair(message: String?) {
        val (layout, field) = form()
        layout.addView(TextView(this).apply {
            text = (message?.let { "$it\n\n" } ?: "") +
                "On the Olares run: tuiosd pair\nThen enter the code it shows."
        })
        val server = field("Server", url, InputType.TYPE_TEXT_VARIATION_URI)
        val code = field("Pairing code", "", InputType.TYPE_CLASS_NUMBER)
        AlertDialog.Builder(this)
            .setTitle("Pair with tuiosd")
            .setView(layout)
            .setPositiveButton("Pair") { _, _ ->
                val c = code.text.toString().filter { it.isDigit() }
                if (c.isNotEmpty()) startPairing(server.text.toString().trim(), c, "")
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun showSettings() {
        val (layout, field) = form()
        val font = field(
            "Font size (sp)",
            prefs.getFloat("fontSp", DEFAULT_FONT_SP).toString(),
            InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL,
        )
        layout.addView(TextView(this).apply {
            text = "Server: $url\nKey: ${deviceKey.mode.ifEmpty { "not made yet" }}" +
                "\nCertificate: ${cert.take(16).ifEmpty { "not paired" }}"
        })
        AlertDialog.Builder(this)
            .setTitle("TUI OS v2 settings")
            .setView(layout)
            .setPositiveButton("Save") { _, _ ->
                prefs.edit()
                    .putFloat("fontSp", font.text.toString().toFloatOrNull() ?: DEFAULT_FONT_SP)
                    .apply()
                if (paired) connect(locked = false)
            }
            .setNeutralButton("Pair again") { _, _ -> showPair(null) }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun pasteClipboard() {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val text = cm.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString()
        if (!text.isNullOrEmpty()) Native.paste(text)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val code = event.keyCode
        // Leave volume and power keys to the system.
        if (code == KeyEvent.KEYCODE_VOLUME_UP || code == KeyEvent.KEYCODE_VOLUME_DOWN ||
            code == KeyEvent.KEYCODE_POWER
        ) return super.dispatchKeyEvent(event)

        // IMEs may deliver a whole string at once.
        if (event.action == KeyEvent.ACTION_MULTIPLE && code == KeyEvent.KEYCODE_UNKNOWN) {
            event.characters?.let { Native.text(it) }
            return true
        }
        if (event.action != KeyEvent.ACTION_DOWN) return true

        val meta = event.metaState
        val ctrl = event.isCtrlPressed
        val alt = event.isAltPressed
        val shift = event.isShiftPressed

        if ((ctrl && code == KeyEvent.KEYCODE_V) || (shift && code == KeyEvent.KEYCODE_INSERT)) {
            pasteClipboard(); return true
        }
        if (ctrl && alt && code == KeyEvent.KEYCODE_S) {
            showSettings(); return true
        }
        if (ctrl && shift && code == KeyEvent.KEYCODE_C) {
            Native.copyScreen(); return true
        }

        val special = when (code) {
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> Native.ENTER
            KeyEvent.KEYCODE_TAB -> Native.TAB
            KeyEvent.KEYCODE_DEL -> Native.BACKSPACE
            // BACK never closes the app; it is Escape, as in v1.
            KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_BACK -> Native.ESCAPE
            KeyEvent.KEYCODE_DPAD_UP -> Native.UP
            KeyEvent.KEYCODE_DPAD_DOWN -> Native.DOWN
            KeyEvent.KEYCODE_DPAD_LEFT -> Native.LEFT
            KeyEvent.KEYCODE_DPAD_RIGHT -> Native.RIGHT
            KeyEvent.KEYCODE_MOVE_HOME -> Native.HOME
            KeyEvent.KEYCODE_MOVE_END -> Native.END
            KeyEvent.KEYCODE_PAGE_UP -> Native.PAGE_UP
            KeyEvent.KEYCODE_PAGE_DOWN -> Native.PAGE_DOWN
            KeyEvent.KEYCODE_INSERT -> Native.INSERT
            KeyEvent.KEYCODE_FORWARD_DEL -> Native.DELETE
            in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> Native.F_BASE + 1 + (code - KeyEvent.KEYCODE_F1)
            else -> 0
        }
        if (special != 0) {
            Native.key(special, meta); return true
        }

        if (ctrl || alt) {
            // Unshifted character for the chord (Ctrl+C, Alt+X, Ctrl+B for tmux).
            val cp = event.getUnicodeChar(0)
            if (cp != 0 && (cp and KeyCharacterMap.COMBINING_ACCENT) == 0) Native.chord(cp, meta)
            return true
        }
        if (code == KeyEvent.KEYCODE_SPACE) {
            Native.text(" "); return true
        }
        val cp = event.getUnicodeChar(meta)
        if (cp != 0 && (cp and KeyCharacterMap.COMBINING_ACCENT) == 0) {
            Native.text(String(Character.toChars(cp)))
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    companion object {
        const val DEFAULT_URL = "wss://100.64.0.1:7420"
        const val DEFAULT_FONT_SP = 14f
    }
}
