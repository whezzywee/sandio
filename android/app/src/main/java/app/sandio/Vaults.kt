package app.sandio

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.SystemClock
import android.webkit.MimeTypeMap
import androidx.compose.runtime.mutableStateMapOf
import androidx.core.content.FileProvider
import java.io.File
import java.io.InputStream
import java.security.SecureRandom
import java.util.concurrent.Executors
import org.json.JSONObject

private const val RESERVE = 64L shl 20
private val random = SecureRandom()
private fun newId() = ByteArray(16).also(random::nextBytes).hex()
private fun directory(room: String) = File(Sandio.store.peerDir, "vaults/$room")

@Suppress("DEPRECATION")
private fun downloads() = if (Build.VERSION.SDK_INT >= 30)
    File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Sandio")
else File(Sandio.app.filesDir, "Sandio")

private fun File.space(bytes: Long) {
    check(usableSpace >= bytes + RESERVE) { "There isn’t enough space on this phone." }
}

data class VaultJob(val vault: String, val name: String, val state: String, val size: Long, val done: Long) {
    val progress get() = if (size > 0) done.coerceIn(0, size).toFloat() / size else 0f
}

/** The engine can carry on saving even after the person has left the page. */
object Vaults {
    private val totals = mutableStateMapOf<Pair<String, String>, String>()
    val changes = mutableStateMapOf<Pair<String, String>, Long>()
    val online = mutableStateMapOf<String, Map<String, Int>>()
    val jobs = mutableStateMapOf<Pair<String, String>, VaultJob>()
    private val copies = mutableMapOf<Pair<String, String>, Copy>()
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "vault-copy").apply { isDaemon = true } }

    fun total(room: String, vault: String) = totals[room to vault]

    fun disconnected() {
        online.clear()
        copies.values.forEach { it.stop() }
        copies.clear()
        jobs.clear()
    }

    fun clear() {
        disconnected()
        totals.clear()
        changes.clear()
    }

    fun forget(room: String) {
        online.remove(room)
        totals.keys.filter { it.first == room }.forEach(totals::remove)
        changes.keys.filter { it.first == room }.forEach(changes::remove)
        jobs.keys.filter { it.first == room }.forEach {
            copies.remove(it)?.stop()
            jobs.remove(it)
        }
    }

    fun refresh(room: String, vault: String) {
        val at = room to vault
        changes[at] = (changes[at] ?: 0) + 1
    }

    fun event(o: JSONObject) {
        val room = o.optString("room").takeIf { it.unhex(8) != null } ?: return
        if (o.optString("e") == "vault.online") {
            online[room] = vaultSources(o.optJSONArray("files") ?: return)
            return
        }
        val vault = o.optString("vault").takeIf(::validChannel) ?: return
        val size = o.optLong("size")
        if (o.optString("e") == "vault") {
            val n = o.optLong("items", -1)
            if (n in 0..VAULT_CAPACITY.toLong() && size in 0..n * VAULT_LIMIT) {
                totals[room to vault] = "$n ${if (n == 1L) "item" else "items"} · ${pretty(size)}"
            }
            refresh(room, vault)
            return
        }
        val id = o.optString("id").takeIf { it.unhex(16) != null } ?: return
        val key = room to id
        when (val state = o.optString("state")) {
            "adding", "saving" -> {
                val name = o.optString("name").takeIf(::vaultName) ?: "File"
                if (size !in 1..VAULT_LIMIT) return
                jobs[key] = VaultJob(vault, name, state, size, o.optLong("done").coerceIn(0, size))
            }
            "failed", "added", "saved" -> {
                val job = jobs.remove(key)
                if (state == "failed") {
                    if (job?.state == "adding") worker.execute { File(directory(room), "files/$id").delete() }
                    errorText(o)?.let { Sandio.notice = it }
                }
                if (state == "saved") {
                    val path = o.opt("path") as? String
                    if (Build.VERSION.SDK_INT >= 30 && path != null && File(path).parentFile == downloads()) {
                        runCatching { MediaScannerConnection.scanFile(Sandio.app, arrayOf(path), null, null) }
                    }
                    Sandio.notice = if (Build.VERSION.SDK_INT >= 30) "Saved in Downloads, in the Sandio folder." else "Saved in Sandio."
                }
                if (state != "added") refresh(room, vault)
            }
        }
    }

    private fun errorText(reply: JSONObject) = (reply.opt("error") as? String)?.takeIf {
        it.length in 1..160 && it.codePoints().noneMatch(::unsafe) && '/' !in it
    }

    private fun send(o: JSONObject, reply: (Boolean, JSONObject) -> Unit = { _, _ -> }) {
        val engine = Sandio.engine
        if (engine == null) {
            Sandio.notice = "Sandio isn’t connected."
            reply(false, JSONObject())
            return
        }
        engine.command(o) { result ->
            Sandio.main.post {
                if (Sandio.engine !== engine) return@post
                val ok = result.optBoolean("ok")
                if (!ok) Sandio.notice = errorText(result) ?: "Couldn’t update the vault."
                reply(ok, result)
            }
        }
    }

    fun folder(at: Folder, name: String) {
        if (vaultName(name)) send(vaultCommand(at.room, "folder").put("vault", at.vault)
            .put("parent", at.parent ?: JSONObject.NULL).put("name", name).put("id", newId()))
    }

    fun edit(room: String, id: String, name: String, parent: String?) {
        if (vaultEntryName(name)) send(vaultCommand(room, "edit").put("id", id).put("name", name).put("parent", parent ?: JSONObject.NULL))
    }

    fun remove(room: String, id: String) = send(vaultCommand(room, "remove").put("id", id))

    fun stop(room: String, id: String) {
        val key = room to id
        val copy = copies.remove(key)
        if (copy != null || jobs[key]?.state == "preparing") {
            copy?.stop()
            jobs.remove(key)
        } else send(vaultCommand(room, "stop").put("id", id)) { ok, _ ->
            if (ok) jobs[key]?.let { refresh(room, it.vault) }
        }
    }

    fun save(at: Folder, item: VaultItem) {
        val key = at.room to item.id
        if (key in jobs || item.folder || item.path != null) return
        if (!vaultName(item.name)) {
            Sandio.notice = "Rename this file before saving it."
            return
        }
        val job = VaultJob(at.vault, item.name, "preparing", item.size, 0)
        jobs[key] = job
        Sandio.work.execute {
            val result = runCatching {
                val dir = downloads()
                check(dir.isDirectory || dir.mkdirs() || dir.isDirectory)
                dir.space(item.size)
                dir.path
            }
            Sandio.main.post {
                if (jobs[key] !== job) return@post
                val dir = result.getOrNull()
                if (dir == null) {
                    jobs.remove(key)
                    Sandio.notice = "Couldn’t save this file. Check your free space."
                    return@post
                }
                jobs[key] = job.copy(state = "requested")
                send(vaultCommand(at.room, "save").put("id", item.id).put("dir", dir)) { ok, r ->
                    // A new save emits 'saving' before the reply. A kept copy replies with just its path.
                    if (!ok || jobs[key]?.state == "requested" && !r.isNull("path")) {
                        jobs.remove(key)
                        refresh(at.room, at.vault)
                    }
                }
            }
        }
    }

    fun open(room: String, item: VaultItem) {
        val file = File(item.path ?: return)
        val app = Sandio.app
        runCatching {
            val upload = file.parentFile == File(directory(room), "files") && file.name.unhex(16) != null
            check(upload || file.parentFile == downloads() && vaultName(file.name))
            check(file.canonicalFile == File(file.parentFile!!.canonicalFile, file.name) && file.isFile && file.length() == item.size)
            val name = if (upload) item.name else file.name
            check(vaultName(name))
            val uri = FileProvider.getUriForFile(app, app.packageName + ".vault", file, name)
            val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
            val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type ?: "application/octet-stream")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            app.startActivity(Intent.createChooser(view, "Open with").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }.onFailure { Sandio.notice = "Couldn’t open this file on your phone." }
    }

    fun add(at: Folder, uris: List<Uri>) {
        val limit = (2000 - jobs.values.count { it.state == "adding" || it.state == "copying" }).coerceAtLeast(0)
        if (uris.size > limit) Sandio.notice = "There are too many files. Add the rest later."
        for (uri in uris.take(limit)) {
            val copy = Copy(at, newId(), uri)
            copies[copy.key] = copy
            jobs[copy.key] = VaultJob(at.vault, "File", "copying", 0, 0)
            worker.execute { copy.run() }
        }
    }

    private class Copy(val at: Folder, val id: String, val uri: Uri) {
        val key = at.room to id
        @Volatile private var stopped = false
        @Volatile private var stream: InputStream? = null
        val dir = File(directory(at.room), "files")
        val file = File(dir, id)

        fun stop() {
            stopped = true
            stream?.let { Sandio.work.execute { runCatching { it.close() } } }
        }

        fun run() {
            if (stopped) return
            val result = runCatching { prepare() }
            stream = null
            Sandio.main.post {
                val o = result.getOrNull()
                if (stopped || copies.remove(key) !== this || o == null) {
                    Sandio.work.execute { file.delete() }
                    if (!stopped) {
                        jobs.remove(key)
                        Sandio.notice = (result.exceptionOrNull() as? IllegalStateException)?.message
                            ?.takeIf { it.startsWith("This file") || it.startsWith("There isn’t") } ?: "Couldn’t copy this file. Check your free space."
                    }
                    return@post
                }
                jobs[key] = VaultJob(at.vault, o.getString("name"), "adding", file.length(), 0)
                send(o) { ok, _ ->
                    if (!ok) {
                        jobs.remove(key)
                        worker.execute { file.delete() }
                    }
                }
            }
        }

        private fun prepare(): JSONObject {
            val app = Sandio.app
            require(uri.scheme == "content" && uri.authority != app.packageName + ".vault")
            val (raw, expected) = Shared.nameOf(app, uri)
            val extension = runCatching { MimeTypeMap.getSingleton().getExtensionFromMimeType(app.contentResolver.getType(uri)) }.getOrNull()
            val given = raw.trim().ifEmpty { "File" }
            val label = if ('.' !in given && extension != null && vaultKind("file.$extension") != null) "$given.$extension" else given
            val name = label.takeIf(::vaultName) ?: repairName(label.take(512), "File").takeIf(::vaultName) ?: "File"
            check(expected <= VAULT_LIMIT) { "This file is too large." }
            dir.mkdirs()
            dir.space(expected.coerceAtLeast(0))
            check(!stopped && file.createNewFile())
            var told = 0L
            requireNotNull(app.contentResolver.openInputStream(uri)).use { input ->
                stream = input
                file.outputStream().use { out ->
                    copyVaultFile(input, out, expected, dir::space, { stopped }) { done ->
                        val now = SystemClock.elapsedRealtime()
                        if (now - told >= 200) {
                            told = now
                            val job = VaultJob(at.vault, name, "copying", expected, done)
                            Sandio.main.post { if (!stopped && copies[key] === this) jobs[key] = job }
                        }
                    }
                }
            }
            check(!stopped)
            val thumb = vaultKind(name)?.let { kind ->
                runCatching { Shared.poster(file, kind == Kind.Video, true) }.getOrNull()?.takeIf { it.isNotEmpty() }
            }
            return vaultCommand(at.room, "add").put("id", id).put("vault", at.vault).put("parent", at.parent ?: JSONObject.NULL)
                .put("name", name).put("path", file.path).put("thumb", thumb ?: JSONObject.NULL)
        }
    }
}

fun vaultThumbnail(engine: Engine, room: String, id: String, thumb: String): Bitmap? {
    val reply = engine.request(vaultCommand(room, "thumb").put("id", id))
    val file = File(directory(room), "thumbs/${thumb.take(32)}.jpg")
    val size = file.length()
    require(reply.opt("path") == file.path && size in 1..65536)
    val bytes = ByteArray(size.toInt())
    file.inputStream().buffered().use { input -> java.io.DataInputStream(input).readFully(bytes) }
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    require(bounds.outMimeType == "image/jpeg" && bounds.outWidth in 1..1024 && bounds.outHeight in 1..1024)
    val scale = if (maxOf(bounds.outWidth, bounds.outHeight) > 512) 2 else 1
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = scale })
}
