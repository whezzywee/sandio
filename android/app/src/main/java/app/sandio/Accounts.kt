package app.sandio

import android.content.Context
import android.graphics.Bitmap
import android.util.AtomicFile
import java.io.File
import java.security.SecureRandom
import org.json.JSONObject

/** What the list of accounts shows. */
data class Saved(val id: String, val name: String, val rooms: Int, val picture: Bitmap?)

/**
 * More than one account on this phone, one of them open at a time. The first lives where the only one always was,
 * the others in folders below it. Every folder with a saved state is an account.
 */
class Accounts(private val app: Context) {
    private val root = app.noBackupFilesDir
    private val below = File(root, "accounts")
    private val open = AtomicFile(File(root, "open"))
    /** Empty for the first account. */
    var active = ""
        private set

    private fun saved(id: String) = File(folder(id), "state").let { it.exists() || File(it.path + ".bak").exists() || File(it.path + ".new").exists() }
    fun folder(id: String) = if (id.isEmpty()) root else File(below, id)
    val home get() = folder(active)
    val ids: List<String> get() = (listOf("") + below.list().orEmpty().filter { it.unhex(4) != null }.sortedBy { folder(it).lastModified() }).filter(::saved)

    init {
        active = runCatching { String(open.readFully()) }.getOrDefault("")
        if (!saved(active)) active = ids.firstOrNull() ?: ""
        // What was left when deleting one didn't get to its end.
        below.listFiles()?.filter { !saved(it.name) }?.forEach { it.deleteRecursively() }
    }

    fun select(id: String) {
        active = id
        val out = open.startWrite()
        try { out.write(id.toByteArray()); open.finishWrite(out) } catch (e: Exception) { open.failWrite(out); throw e }
    }
    fun add() {
        val id = if (!saved("")) "" else ByteArray(4).also(SecureRandom()::nextBytes).hex()
        check(folder(id).let { it.isDirectory || it.mkdirs() })
        select(id)
    }
    /** Takes the open account off this phone. Another one opens next, or an empty one. */
    fun remove() {
        val dir = home
        AtomicFile(File(dir, "state")).delete()
        if (active.isNotEmpty()) dir.deleteRecursively()
        else for (name in listOf("peer", "profile", "faces", "restored")) File(dir, name).deleteRecursively()
        shared().deleteRecursively()
        File(app.cacheDir, "media").deleteRecursively()
        val next = ids.firstOrNull()
        if (next == null) File(app.filesDir, "Sandio").deleteRecursively()
        select(next ?: "")
    }
    /** Pictures that were sent from the open account. */
    fun shared() = if (active.isEmpty()) File(app.filesDir, "shared") else File(home, "shared")

    fun list(): List<Saved> = ids.mapNotNull { id ->
        runCatching {
            val store = Store(app, folder(id)).apply { open() }
            val data = File(folder(id), "profile").takeIf { it.isFile }?.let { JSONObject(it.readText()) }
            val picture = (data?.opt("avatar") as? String)?.takeIf { it.length in 1..2_000_000 }?.let { previewOf(it, 192) }
            Saved(id, store.name.ifEmpty { "New account" }, store.rooms.length(), picture)
        }.getOrNull()
    }
    companion object { const val MOST = 8 }
}
