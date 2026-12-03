package org.olares.tuios2

import android.view.Surface

/** JNI bridge to the Rust core (rust/crates/tuios-android). */
object Native {
    init {
        System.loadLibrary("tuios_android")
    }

    // Key ids understood by the Rust side (crates/tuios-android/src/keys.rs).
    const val ENTER = 1
    const val TAB = 2
    const val BACKSPACE = 3
    const val ESCAPE = 4
    const val UP = 5
    const val DOWN = 6
    const val LEFT = 7
    const val RIGHT = 8
    const val HOME = 9
    const val END = 10
    const val PAGE_UP = 11
    const val PAGE_DOWN = 12
    const val INSERT = 13
    const val DELETE = 14
    const val F_BASE = 100

    // Event kinds for onEvent (crates/tuios-android/src/jni_api.rs, mod kind).
    const val EV_NEED_SIGNATURE = 1
    const val EV_PAIRED = 2
    const val EV_CLIPBOARD = 3
    const val EV_FATAL = 4
    const val EV_CONNECTED = 5
    const val EV_LOCKED = 6

    /** Receives events from the network thread (not the UI thread). */
    @Volatile var listener: ((kind: Int, text: String, data: ByteArray) -> Unit)? = null

    /** Called by Rust. */
    @JvmStatic fun onEvent(kind: Int, text: String, data: ByteArray) {
        listener?.invoke(kind, text, data)
    }

    /**
     * (Re)connect to tuiosd. [certHex] is the pinned server certificate
     * (empty while pairing with a typed code), [pairCode] is empty once
     * paired. With [locked], nothing connects until [unlock].
     */
    @JvmStatic external fun start(
        url: String, certHex: String, publicKey: ByteArray, pairCode: String, fontPx: Float, locked: Boolean,
    )
    @JvmStatic external fun lock()
    @JvmStatic external fun unlock()
    /** Answer to EV_NEED_SIGNATURE; null if the fingerprint prompt was cancelled. */
    @JvmStatic external fun signature(sig: ByteArray?)
    @JvmStatic external fun copyScreen()
    @JvmStatic external fun surfaceChanged(surface: Surface, width: Int, height: Int)
    @JvmStatic external fun surfaceDestroyed()
    /** Full clean repaint (after waking from sleep). */
    @JvmStatic external fun redrawAll()
    @JvmStatic external fun key(id: Int, meta: Int)
    /** A character typed with Ctrl/Alt held; [codepoint] is unshifted. */
    @JvmStatic external fun chord(codepoint: Int, meta: Int)
    @JvmStatic external fun text(text: String)
    @JvmStatic external fun paste(text: String)
    @JvmStatic external fun tap(x: Float, y: Float)
    @JvmStatic external fun swipe(dy: Float)
    @JvmStatic external fun swipeEnd()
}
