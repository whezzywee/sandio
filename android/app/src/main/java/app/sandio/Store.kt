package app.sandio

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONArray
import org.json.JSONObject

/** This phone's own identity, its owner and room keys. Encrypted by a key that never leaves Android's keystore. */
class Store(private val app: Context) {
    private val dir = app.noBackupFilesDir
    private val file = AtomicFile(File(dir, "state"))
    val peerDir = File(dir, "peer")
    var state = JSONObject()
        private set

    /** Throws when the saved state cannot be read. It is never replaced silently. */
    fun open() {
        if (!file.baseFile.exists()) return fresh()
        val data = file.readFully()
        require(data.size > 28)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, requireNotNull(key(false)), GCMParameterSpec(128, data, 0, 12))
        state = JSONObject(String(cipher.doFinal(data, 12, data.size - 12)))
        requireNotNull(state.getString("seed").unhex(32))
        requireNotNull(state.getString("old").unhex(32))
    }

    private fun fresh() {
        peerDir.deleteRecursively()
        val random = SecureRandom()
        fun secret() = ByteArray(32).also(random::nextBytes).hex()
        state = JSONObject().put("seed", secret()).put("old", secret()).put("name", "")
        save()
    }

    @Synchronized
    fun save() {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key(true))
        val sealed = cipher.iv + cipher.doFinal(state.toString().toByteArray())
        val out = file.startWrite()
        try {
            out.write(sealed)
            file.finishWrite(out)
        } catch (e: Exception) {
            file.failWrite(out)
            throw e
        }
    }

    /** The account of a backup, with its chats in [from], on a phone that has no account. */
    fun restore(next: JSONObject, from: File) {
        peerDir.deleteRecursively()
        check(from.renameTo(peerDir))
        val before = state
        state = next
        try { save() } catch (e: Exception) { state = before; throw e }
    }

    /** Forgets everything. The next start is a new device with a new identity. */
    fun erase() {
        file.delete()
        peerDir.deleteRecursively()
        File(app.filesDir, "shared").deleteRecursively()
        File(app.filesDir, "Sandio").deleteRecursively()
        File(app.cacheDir, "media").deleteRecursively()
        fresh()
    }

    private fun key(create: Boolean): SecretKey? {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey("sandio", null) as? SecretKey)?.let { return it }
        if (!create) return null
        val spec = KeyGenParameterSpec.Builder("sandio", KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256).build()
        return KeyGenerator.getInstance("AES", "AndroidKeyStore").apply { init(spec) }.generateKey()
    }

    val seed: String get() = state.getString("seed")
    val old: ByteArray get() = state.getString("old").unhex(32)!!
    val owner: JSONObject? get() = state.optJSONObject("owner")
    // A new phone has neither field. Even an empty list identifies a main device.
    var devices: JSONArray?
        get() = state.optJSONArray("devices")
        set(value) { state.put("devices", value) }
    val rooms: JSONArray get() = state.optJSONArray("rooms") ?: JSONArray()
    fun room(id: String): JSONObject? {
        val list = rooms
        for (i in 0 until list.length()) {
            val room = list.getJSONObject(i)
            if (room.optString("id") == id) return room
        }
        return null
    }

    var name: String
        get() = state.optString("name")
        set(v) { state.put("name", v) }
    var active: String?
        get() = state.optString("active").ifEmpty { null }
        set(v) { state.put("active", v ?: "") }
    var background: Boolean
        get() = state.optBoolean("background", true)
        set(v) { state.put("background", v) }
    val blocked: JSONArray get() = state.optJSONArray("blocked") ?: JSONArray().also { state.put("blocked", it) }
}

/** Keep the original secret and last good keys through invite changes and failed opens. */
fun updateRoom(saved: JSONObject, event: JSONObject): Boolean {
    if (event.optString("state") != "open" || saved.optString("id") != event.optString("room")) return false
    val key = event.optString("key").takeIf { it.unhex(32) != null } ?: return false
    val enc = event.optString("enc").takeIf { it.unhex(32) != null } ?: return false
    val name = cleanName(event.optString("name"), "Home")
    val invite = event.optString("invite").takeIf { it.unhex(10) != null }
    if (!saved.optBoolean("joining") && saved.optString("name") == name &&
        saved.optString("key") == key && saved.optString("enc") == enc && (saved.opt("invite") as? String) == invite) return false
    saved.put("name", name).put("key", key).put("enc", enc).put("joining", false).put("invite", invite)
    return true
}
