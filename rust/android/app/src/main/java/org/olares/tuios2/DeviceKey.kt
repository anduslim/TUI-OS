package org.olares.tuios2

import android.app.Activity
import android.content.SharedPreferences
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_WEAK
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Log
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.Signature
import java.security.spec.ECGenParameterSpec

/**
 * The Boox's device key: EC P-256 in the Android Keystore, so the private key
 * never leaves the secure hardware. tuiosd knows its public half from pairing.
 *
 * Modes, picked once when the key is made:
 *  - "strong": the key only signs after a Class 3 fingerprint touch; the
 *    Keystore itself enforces it.
 *  - "gate": the fingerprint sensor isn't Class 3, so the prompt (fingerprint
 *    or screen-lock PIN) gates an ordinary Keystore key.
 *  - "none": no fingerprint or screen lock is set up; it signs without asking.
 */
class DeviceKey(private val activity: Activity, private val prefs: SharedPreferences) {

    private val keyStore = KeyStore.getInstance(STORE).apply { load(null) }

    val mode: String get() = prefs.getString(PREF_MODE, "") ?: ""

    /** SubjectPublicKeyInfo DER, making the key on first use. */
    fun publicKey(): ByteArray {
        if (!keyStore.containsAlias(ALIAS)) generate()
        return keyStore.getCertificate(ALIAS).publicKey.encoded
    }

    /** Forget the key (it must be paired again). */
    fun reset() {
        if (keyStore.containsAlias(ALIAS)) keyStore.deleteEntry(ALIAS)
        prefs.edit().remove(PREF_MODE).apply()
    }

    private fun generate() {
        val bm = activity.getSystemService(BiometricManager::class.java)
        val strong = bm.canAuthenticate(BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS
        val gate = bm.canAuthenticate(BIOMETRIC_WEAK or DEVICE_CREDENTIAL) == BiometricManager.BIOMETRIC_SUCCESS
        fun make(bound: Boolean) {
            val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
                .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                .setDigests(KeyProperties.DIGEST_SHA256)
            if (bound) {
                spec.setUserAuthenticationRequired(true)
                    .setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
            }
            KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, STORE).apply {
                initialize(spec.build())
                generateKeyPair()
            }
        }
        val mode = if (strong) {
            try {
                make(bound = true); "strong"
            } catch (e: Exception) {
                Log.w(TAG, "fingerprint-bound key failed, using a gated key", e)
                make(bound = false); if (gate) "gate" else "none"
            }
        } else {
            make(bound = false); if (gate) "gate" else "none"
        }
        Log.i(TAG, "made device key, mode $mode")
        prefs.edit().putString(PREF_MODE, mode).apply()
    }

    /**
     * Asks for the fingerprint and signs [payload] (SHA256withECDSA, DER).
     * [result] gets null if the user cancelled. [invalid] runs when the key
     * can no longer be used (fingerprints were re-enrolled): pair again.
     * Call on the UI thread.
     */
    fun sign(payload: ByteArray, result: (ByteArray?) -> Unit, invalid: () -> Unit) {
        val key = try {
            keyStore.getKey(ALIAS, null) as? PrivateKey
        } catch (e: Exception) {
            null
        }
        if (key == null) {
            invalid(); return
        }
        val sig = Signature.getInstance("SHA256withECDSA")
        try {
            sig.initSign(key)
        } catch (e: KeyPermanentlyInvalidatedException) {
            invalid(); return
        }
        fun finish(s: Signature) = try {
            s.update(payload)
            result(s.sign())
        } catch (e: Exception) {
            Log.w(TAG, "signing failed", e)
            result(null)
        }
        when (mode) {
            "strong" -> prompt(BIOMETRIC_STRONG, sig) { ok, crypto ->
                if (ok) finish(crypto?.signature ?: sig) else result(null)
            }
            "gate" -> prompt(BIOMETRIC_WEAK or DEVICE_CREDENTIAL, null) { ok, _ ->
                if (ok) finish(sig) else result(null)
            }
            else -> finish(sig)
        }
    }

    private fun prompt(
        authenticators: Int,
        sig: Signature?,
        done: (Boolean, BiometricPrompt.CryptoObject?) -> Unit,
    ) {
        val executor = activity.mainExecutor
        val builder = BiometricPrompt.Builder(activity)
            .setTitle("Unlock TUI OS")
            .setSubtitle("Touch the fingerprint sensor")
            .setAllowedAuthenticators(authenticators)
        // A cancel button is required unless the PIN is offered (which has its own).
        if ((authenticators and DEVICE_CREDENTIAL) == 0) {
            builder.setNegativeButton("Cancel", executor) { _, _ -> }
        }
        var answered = false
        val callback = object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(r: BiometricPrompt.AuthenticationResult) {
                if (!answered) { answered = true; done(true, r.cryptoObject) }
            }

            override fun onAuthenticationError(code: Int, msg: CharSequence) {
                Log.i(TAG, "prompt ended: $code $msg")
                if (!answered) { answered = true; done(false, null) }
            }
        }
        val cancel = CancellationSignal()
        val p = builder.build()
        if (sig != null) {
            p.authenticate(BiometricPrompt.CryptoObject(sig), cancel, executor, callback)
        } else {
            p.authenticate(cancel, executor, callback)
        }
    }

    companion object {
        private const val TAG = "tuios"
        private const val STORE = "AndroidKeyStore"
        private const val ALIAS = "tuios2-device"
        private const val PREF_MODE = "keyMode"
    }
}
