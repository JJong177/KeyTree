package com.keytree.androidplugin

import android.app.Activity
import android.app.Application
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.provider.OpenableColumns
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.security.KeyStore
import java.security.MessageDigest
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicLong
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val ANDROID_KEYSTORE = "AndroidKeyStore"
private const val AES_GCM_TRANSFORMATION = "AES/GCM/NoPadding"
private const val GCM_IV_LEN = 12
private const val GCM_TAG_BITS = 128

@InvokeArg
class KeystoreEncryptArgs {
    lateinit var alias: String
    lateinit var plaintextB64: String
}

@InvokeArg
class KeystoreDecryptArgs {
    lateinit var alias: String
    lateinit var ciphertextB64: String
}

@InvokeArg
class KeystoreDeleteArgs {
    lateinit var alias: String
}

@InvokeArg
class BiometricVerifyArgs {
    var title: String = "验证身份以解锁"
    var subtitle: String? = null
}

@InvokeArg
class CopySecretArgs {
    lateinit var text: String
    var clearAfterMs: Long? = null
}

@InvokeArg
class ScreenshotProtectionArgs {
    var enable: Boolean = true
}

@InvokeArg
class OpenUrlArgs {
    lateinit var url: String
}

@InvokeArg
class PickFileToPathArgs {
    lateinit var destPath: String
    var maxBytes: Long = 67_108_864L
}

@InvokeArg
class ExportFileFromPathArgs {
    lateinit var srcPath: String
    var fileName: String = "vault.kdbx"
    var mimeType: String = "application/octet-stream"
}

@TauriPlugin
class KeyTreeAndroidPlugin(private val activity: Activity) : Plugin(activity) {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val ioExecutor = Executors.newSingleThreadExecutor()
    private val copyGeneration = AtomicLong(0L)
    @Volatile
    private var ownedClipboardHash: ByteArray? = null
    @Volatile
    private var pendingPickDestPath: String? = null
    @Volatile
    private var pendingPickMaxBytes: Long = 67_108_864L
    @Volatile
    private var pendingExportSrcPath: String? = null
    private var lifecycleRegistered = false

    override fun load(webView: WebView) {
        super.load(webView)
        // Default to screenshot protection enabled until JS syncs user preference.
        activity.runOnUiThread {
            activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
        registerLifecycleWatcher()
    }

    private fun registerLifecycleWatcher() {
        if (lifecycleRegistered) return
        lifecycleRegistered = true
        activity.application.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(a: Activity, savedInstanceState: Bundle?) {}
            override fun onActivityStarted(a: Activity) {
                if (a === activity && !a.isChangingConfigurations) {
                    val payload = JSObject()
                    payload.put("state", "foreground")
                    payload.put("at", System.currentTimeMillis())
                    trigger("lifecycle", payload)
                }
            }

            override fun onActivityResumed(a: Activity) {}
            override fun onActivityPaused(a: Activity) {}
            override fun onActivityStopped(a: Activity) {
                if (a === activity && !a.isChangingConfigurations) {
                    val payload = JSObject()
                    payload.put("state", "background")
                    payload.put("at", System.currentTimeMillis())
                    trigger("lifecycle", payload)
                }
            }

            override fun onActivitySaveInstanceState(a: Activity, outState: Bundle) {}
            override fun onActivityDestroyed(a: Activity) {}
        })
    }

    private fun getOrCreateKey(alias: String): SecretKey {
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE)
        keyStore.load(null)
        val existing = keyStore.getKey(alias, null) as? SecretKey
        if (existing != null) return existing

        val keyGenerator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            alias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)
            .build()
        keyGenerator.init(spec)
        return keyGenerator.generateKey()
    }

    @Command
    fun keystoreEncrypt(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(KeystoreEncryptArgs::class.java)
            val plaintext = Base64.decode(args.plaintextB64, Base64.DEFAULT)
            val key = getOrCreateKey(args.alias)
            val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, key)
            val iv = cipher.iv
            if (iv == null || iv.size != GCM_IV_LEN) {
                invoke.reject("Invalid GCM IV")
                return
            }
            val encrypted = cipher.doFinal(plaintext)
            val combined = ByteArray(iv.size + encrypted.size)
            System.arraycopy(iv, 0, combined, 0, iv.size)
            System.arraycopy(encrypted, 0, combined, iv.size, encrypted.size)
            val res = JSObject()
            res.put("ciphertextB64", Base64.encodeToString(combined, Base64.NO_WRAP))
            invoke.resolve(res)
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "Keystore encrypt failed")
        }
    }

    @Command
    fun keystoreDecrypt(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(KeystoreDecryptArgs::class.java)
            val combined = Base64.decode(args.ciphertextB64, Base64.DEFAULT)
            if (combined.size <= GCM_IV_LEN) {
                invoke.reject("Ciphertext too short")
                return
            }
            val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE)
            keyStore.load(null)
            val key = keyStore.getKey(args.alias, null) as? SecretKey
            if (key == null) {
                invoke.reject("Keystore key missing")
                return
            }
            val iv = combined.copyOfRange(0, GCM_IV_LEN)
            val payload = combined.copyOfRange(GCM_IV_LEN, combined.size)
            val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(GCM_TAG_BITS, iv))
            val plaintext = cipher.doFinal(payload)
            val res = JSObject()
            res.put("plaintextB64", Base64.encodeToString(plaintext, Base64.NO_WRAP))
            invoke.resolve(res)
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "Keystore decrypt failed")
        }
    }

    @Command
    fun keystoreDelete(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(KeystoreDeleteArgs::class.java)
            val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE)
            keyStore.load(null)
            if (keyStore.containsAlias(args.alias)) {
                keyStore.deleteEntry(args.alias)
            }
            invoke.resolve(JSObject())
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "Keystore delete failed")
        }
    }

    private fun allowedAuthenticators(): Int {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            BiometricManager.Authenticators.BIOMETRIC_STRONG or BiometricManager.Authenticators.DEVICE_CREDENTIAL
        } else {
            BiometricManager.Authenticators.BIOMETRIC_WEAK or BiometricManager.Authenticators.DEVICE_CREDENTIAL
        }
    }

    @Command
    fun biometricStatus(invoke: Invoke) {
        try {
            val bm = BiometricManager.from(activity)
            val status = when (bm.canAuthenticate(allowedAuthenticators())) {
                BiometricManager.BIOMETRIC_SUCCESS -> "available"
                else -> "unavailable"
            }
            val res = JSObject()
            res.put("status", status)
            invoke.resolve(res)
        } catch (_: Exception) {
            val res = JSObject()
            res.put("status", "error")
            invoke.resolve(res)
        }
    }

    @Command
    fun biometricVerify(invoke: Invoke) {
        val args = invoke.parseArgs(BiometricVerifyArgs::class.java)
        val fragmentActivity = activity as? FragmentActivity
        if (fragmentActivity == null) {
            val res = JSObject()
            res.put("verified", false)
            invoke.resolve(res)
            return
        }
        val authenticators = allowedAuthenticators()
        mainHandler.post {
            try {
                val executor = ContextCompat.getMainExecutor(fragmentActivity)
                var settled = false
                fun finish(verified: Boolean) {
                    if (settled) return
                    settled = true
                    val res = JSObject()
                    res.put("verified", verified)
                    invoke.resolve(res)
                }

                val prompt = BiometricPrompt(
                    fragmentActivity,
                    executor,
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                            finish(true)
                        }

                        override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                            finish(false)
                        }
                    }
                )
                val infoBuilder = BiometricPrompt.PromptInfo.Builder()
                    .setTitle(args.title.ifBlank { "验证身份以解锁" })
                    .setAllowedAuthenticators(authenticators)
                if (!args.subtitle.isNullOrBlank()) {
                    infoBuilder.setSubtitle(args.subtitle)
                }
                prompt.authenticate(infoBuilder.build())
            } catch (_: Exception) {
                val res = JSObject()
                res.put("verified", false)
                invoke.resolve(res)
            }
        }
    }

    private fun sha256(value: String): ByteArray {
        return MessageDigest.getInstance("SHA-256").digest(value.toByteArray(Charsets.UTF_8))
    }

    @Command
    fun copySecret(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(CopySecretArgs::class.java)
            if (args.text.length > 512 * 1024) {
                invoke.reject("CLIPBOARD_TEXT_INVALID")
                return
            }
            val delayMs = args.clearAfterMs
            if (delayMs != null && (delayMs < 0L || delayMs > 300_000L)) {
                invoke.reject("CLIPBOARD_CLEAR_DELAY_INVALID")
                return
            }

            mainHandler.post {
                try {
                    val cm = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                    val clip = ClipData.newPlainText("KeyTree", args.text)
                    val extras = PersistableBundle()
                    var privacyProtected = false
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        extras.putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
                        privacyProtected = true
                    } else {
                        extras.putBoolean("android.content.extra.IS_SENSITIVE", true)
                    }
                    clip.description.extras = extras
                    cm.setPrimaryClip(clip)

                    val gen = copyGeneration.incrementAndGet()
                    ownedClipboardHash = sha256(args.text)
                    val shouldSchedule = delayMs != null && delayMs > 0L
                    if (shouldSchedule) {
                        mainHandler.postDelayed({
                            clearIfOwned(gen)
                        }, delayMs!!)
                    }

                    val res = JSObject()
                    res.put("privacyProtected", privacyProtected)
                    res.put("clearScheduled", shouldSchedule)
                    invoke.resolve(res)
                } catch (ex: Exception) {
                    invoke.reject(ex.message ?: "CLIPBOARD_WRITE_FAILED")
                }
            }
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "CLIPBOARD_WRITE_FAILED")
        }
    }

    private fun clearIfOwned(expectedGen: Long?): Boolean {
        if (expectedGen != null && copyGeneration.get() != expectedGen) {
            return false
        }
        val expectedHash = ownedClipboardHash ?: return false
        val cm = activity.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return false
        try {
            val currentClip = cm.primaryClip
            val currentText = currentClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()
            if (currentText != null && !sha256(currentText).contentEquals(expectedHash)) {
                // User copied something else; do not clobber their clipboard.
                ownedClipboardHash = null
                return false
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                cm.clearPrimaryClip()
            } else {
                cm.setPrimaryClip(ClipData.newPlainText("", ""))
            }
            ownedClipboardHash = null
            return true
        } catch (_: Exception) {
            return false
        }
    }

    @Command
    fun clearSecretClipboard(invoke: Invoke) {
        copyGeneration.incrementAndGet()
        mainHandler.post {
            val cleared = clearIfOwned(null)
            val res = JSObject()
            res.put("cleared", cleared)
            invoke.resolve(res)
        }
    }

    @Command
    fun setScreenshotProtection(invoke: Invoke) {
        val args = invoke.parseArgs(ScreenshotProtectionArgs::class.java)
        activity.runOnUiThread {
            if (args.enable) {
                activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            } else {
                activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
            }
            invoke.resolve(JSObject())
        }
    }

    @Command
    fun openUrl(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(OpenUrlArgs::class.java)
            val uri = Uri.parse(args.url)
            val intent = Intent(Intent.ACTION_VIEW, uri).apply {
                addCategory(Intent.CATEGORY_BROWSABLE)
            }
            activity.runOnUiThread {
                try {
                    activity.startActivity(intent)
                    invoke.resolve(JSObject())
                } catch (ex: Exception) {
                    invoke.reject(ex.message ?: "Failed to open URL")
                }
            }
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "Invalid URL")
        }
    }

    private fun queryDisplayName(uri: Uri): String? {
        return try {
            activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (idx >= 0) cursor.getString(idx) else null
                } else null
            }
        } catch (_: Exception) {
            null
        }
    }

    @Command
    fun pickFileToPath(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(PickFileToPathArgs::class.java)
            pendingPickDestPath = args.destPath
            pendingPickMaxBytes = args.maxBytes.coerceIn(1024L, 67_108_864L)
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "*/*"
            }
            startActivityForResult(invoke, intent, "handlePickFileResult")
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "Failed to open file picker")
        }
    }

    @ActivityCallback
    fun handlePickFileResult(invoke: Invoke, result: ActivityResult) {
        val destPath = pendingPickDestPath
        val maxBytes = pendingPickMaxBytes
        pendingPickDestPath = null
        if (result.resultCode != Activity.RESULT_OK || result.data?.data == null) {
            val res = JSObject()
            res.put("cancelled", true)
            res.put("size", 0)
            invoke.resolve(res)
            return
        }
        val uri = result.data!!.data!!
        if (destPath.isNullOrBlank()) {
            invoke.reject("Missing destination path")
            return
        }
        ioExecutor.execute {
            val destFile = File(destPath)
            try {
                destFile.parentFile?.mkdirs()
                val input = activity.contentResolver.openInputStream(uri)
                    ?: throw IllegalStateException("Unable to read selected file")
                var total = 0L
                input.use { stream ->
                    FileOutputStream(destFile).use { out ->
                        val buf = ByteArray(16 * 1024)
                        while (true) {
                            val n = stream.read(buf)
                            if (n <= 0) break
                            total += n
                            if (total > maxBytes) {
                                throw IllegalStateException("File exceeds maximum allowed size")
                            }
                            out.write(buf, 0, n)
                        }
                        out.fd.sync()
                    }
                }
                val res = JSObject()
                res.put("cancelled", false)
                res.put("displayName", queryDisplayName(uri) ?: "vault.kdbx")
                res.put("size", total)
                invoke.resolve(res)
            } catch (ex: Exception) {
                destFile.delete()
                invoke.reject(ex.message ?: "Failed to copy selected file")
            }
        }
    }

    @Command
    fun exportFileFromPath(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(ExportFileFromPathArgs::class.java)
            pendingExportSrcPath = args.srcPath
            val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = args.mimeType.ifBlank { "application/octet-stream" }
                putExtra(Intent.EXTRA_TITLE, args.fileName.ifBlank { "vault.kdbx" })
            }
            startActivityForResult(invoke, intent, "handleExportFileResult")
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "Failed to open export picker")
        }
    }

    @ActivityCallback
    fun handleExportFileResult(invoke: Invoke, result: ActivityResult) {
        val srcPath = pendingExportSrcPath
        pendingExportSrcPath = null
        if (result.resultCode != Activity.RESULT_OK || result.data?.data == null) {
            val res = JSObject()
            res.put("cancelled", true)
            invoke.resolve(res)
            return
        }
        val uri = result.data!!.data!!
        if (srcPath.isNullOrBlank()) {
            invoke.reject("Missing source path")
            return
        }
        ioExecutor.execute {
            try {
                val srcFile = File(srcPath)
                val out = activity.contentResolver.openOutputStream(uri, "wt")
                    ?: throw IllegalStateException("Unable to open export destination")
                FileInputStream(srcFile).use { input ->
                    out.use { stream ->
                        val buf = ByteArray(16 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            stream.write(buf, 0, n)
                        }
                        stream.flush()
                    }
                }
                val res = JSObject()
                res.put("cancelled", false)
                res.put("displayName", queryDisplayName(uri) ?: srcFile.name)
                invoke.resolve(res)
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "Failed to export file")
            }
        }
    }
}
