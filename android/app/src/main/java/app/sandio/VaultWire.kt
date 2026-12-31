package app.sandio

import java.io.InputStream
import java.io.OutputStream
import java.util.Base64
import java.util.concurrent.Future
import org.json.JSONArray
import org.json.JSONObject

const val VAULT_LIMIT = 128L shl 30
const val VAULT_CAPACITY = 50_000
const val VAULT_PAGE = 200
private const val READ = 256 * 1024

fun vaultName(name: String) = name.length <= 210 && name == name.trim().trim('\uFEFF') && safeName(name)

fun vaultKind(name: String) = when (name.substringAfterLast('.', "").lowercase()) {
    "heic", "heif", "avif" -> Kind.Image
    else -> kindOf(name)
}

/** Providers can omit the size. Check actual bytes and remaining space as we go. */
fun copyVaultFile(
    input: InputStream, output: OutputStream, expected: Long, space: (Long) -> Unit,
    stopped: () -> Boolean, progress: (Long) -> Unit
) {
    check(expected <= VAULT_LIMIT) { "This file is too large." }
    val buffer = ByteArray(128 * 1024)
    var done = 0L
    var checked = 0L
    while (true) {
        check(!stopped())
        val n = input.read(buffer)
        if (n == -1) break
        check(n > 0 && done + n <= VAULT_LIMIT) { "This file is too large." }
        check(expected < 0 || done + n <= expected) { "This file changed while it was being copied." }
        if (done >= checked) {
            space(maxOf(n.toLong(), expected - done))
            checked = done + (4 shl 20)
        }
        output.write(buffer, 0, n)
        done += n
        progress(done)
    }
    check(done > 0) { "This file is empty." }
    check(expected < 0 || done == expected) { "This file changed while it was being copied." }
}

fun vaultCommand(room: String, action: String) = JSONObject().put("c", "vault.$action").put("room", room)

data class VaultItem(
    val id: String, val name: String, val parent: String?, val author: String, val by: String,
    val size: Long, val hash: String?, val thumb: String?, val path: String?, val saving: Long?
) {
    val folder get() = hash == null
    val media get() = if (folder) null else vaultKind(name)

    fun removable(room: Room): Boolean {
        val level = rank(room.role)
        val authorLevel = rank(room.members.firstOrNull { it.key == author }?.role)
        return author == room.me || level >= 1 && level > authorLevel
    }

    fun canMoveTo(target: String?, trail: List<Crumb>) =
        target != parent && target != id && trail.none { it.id == id } && (!folder || trail.size < 32)

    companion object {
        fun read(o: JSONObject, vault: String): VaultItem {
            require(o.opt("vault") == vault)
            val id = o.hexId("id")
            val name = o.fileName()
            val parent = if (o.isNull("parent")) null else o.hexId("parent")
            val author = o.hexId("author", 32)
            val by = cleanName(o.opt("by") as? String ?: "", "Guest")
            if (o.opt("kind") == "folder") return VaultItem(id, name, parent, author, by, 0, null, null, null, null)
            require(o.opt("kind") == "file")
            val size = o.bytes("size", 1..VAULT_LIMIT)
            val hash = o.hexId("hash", 32)
            val thumb = if (o.isNull("thumb")) null else {
                o.bytes("thumbSize", 1L..65536)
                o.hexId("thumb", 32)
            }
            val saving = if (o.isNull("saving")) null else o.bytes("saving", 0..size)
            val path = (o.opt("path") as? String)?.takeIf { it.startsWith('/') && it.length <= 4096 }
            return VaultItem(id, name, parent, author, by, size, hash, thumb, path, saving)
        }
    }
}

private fun JSONObject.hexId(field: String, size: Int = 16) =
    requireNotNull((opt(field) as? String)?.takeIf { it.unhex(size) != null })

// Other devices may share names such as .gitignore which our download rules reject.
fun vaultEntryName(name: String) = name.length in 1..210 && name.toByteArray().size <= 210 &&
    name == name.trim().trim('\uFEFF') && !name.endsWith('.') && name.none { it in "/\\:*?\"<>|" } &&
    name.codePoints().noneMatch(::unsafe)

private fun JSONObject.fileName() = requireNotNull((opt("name") as? String)?.takeIf(::vaultEntryName))

private fun JSONObject.bytes(field: String, range: LongRange): Long {
    val n = opt(field)
    require(n is Int || n is Long)
    return (n as Number).toLong().also { require(it in range) }
}

data class Crumb(val id: String, val name: String)
data class VaultPageData(
    val items: List<VaultItem>, val trail: List<Crumb>, val next: String?, val more: Boolean
)

data class Folder(val room: String, val vault: String, val parent: String? = null, val query: String = "") {
    init {
        require(room.unhex(8) != null && validChannel(vault) && (parent == null || parent.unhex(16) != null))
        require(query.length <= 100)
    }

    fun command(after: String?) = if (query.isEmpty()) {
        vaultCommand(room, "list").put("vault", vault).put("folder", parent ?: JSONObject.NULL)
            .put("after", after ?: JSONObject.NULL).put("limit", VAULT_PAGE)
    } else vaultCommand(room, "find").put("vault", vault).put("text", query)

    fun read(o: JSONObject, after: String?): VaultPageData {
        val list = o.getJSONArray("items")
        require(list.length() <= VAULT_PAGE)
        val items = List(list.length()) {
            VaultItem.read(list.getJSONObject(it), vault).also { item -> require(query.isNotEmpty() || item.parent == parent) }
        }
        if (query.isNotEmpty()) return VaultPageData(items, emptyList(), null, o.optBoolean("more"))
        val above = o.getJSONArray("trail")
        require(above.length() <= 32)
        val trail = List(above.length()) {
            val crumb = above.getJSONObject(it)
            Crumb(crumb.hexId("id"), crumb.fileName())
        }
        require(trail.lastOrNull()?.id == parent)
        require(trail.distinctBy { it.id }.size == trail.size)
        val next = o.opt("next") as? String
        if (next != null) {
            require(items.isNotEmpty() && next != after && next.length <= 400)
            require(next.startsWith("file!$vault!${parent ?: "root"}!"))
        }
        return VaultPageData(items, trail, next, false)
    }
}

fun vaultSources(list: JSONArray) = buildMap {
    for (i in 0 until minOf(list.length(), 500)) {
        val pair = list.optJSONArray(i) ?: continue
        val hash = pair.opt(0) as? String ?: continue
        val count = pair.opt(1) as? Int ?: continue
        if (hash.unhex(32) != null && count in 0..1280) put(hash, count)
    }
}

/** A decoder can ask for a few bytes at a time and jump in either direction. */
class VaultReader(val size: Long, private val fetch: (Long, Int) -> String) {
    init { require(size in 1..VAULT_LIMIT) }
    private var start = 0L
    private var part = ByteArray(0)
    @Volatile var pending: Future<*>? = null

    /** Lets go of a read that waits for a slow device. */
    fun cancel() { pending?.cancel(false) }

    fun readRange(position: Long, buffer: ByteArray, offset: Int, length: Int): Int {
        var got = readAt(position, buffer, offset, length)
        if (got <= 0) return got
        while (got < length && position + got < size) {
            got += readAt(position + got, buffer, offset + got, length - got)
        }
        return got
    }

    @Synchronized
    fun readAt(position: Long, buffer: ByteArray, offset: Int, length: Int): Int {
        require(position >= 0 && offset in 0..buffer.size && length in 0..buffer.size - offset)
        if (length == 0) return 0
        if (position >= size) return -1
        if (position < start || position >= start + part.size) {
            val limit = minOf(size - position, READ.toLong()).toInt()
            val data = fetch(position, limit)
            require(data.length in 1..((limit + 2) / 3 * 4))
            val bytes = Base64.getDecoder().decode(data)
            require(bytes.size in 1..limit)
            part = bytes
            start = position
        }
        // The engine stops at piece boundaries, even in the middle of a request.
        val from = (position - start).toInt()
        val n = minOf(length, part.size - from)
        part.copyInto(buffer, offset, from, from + n)
        return n
    }
}
