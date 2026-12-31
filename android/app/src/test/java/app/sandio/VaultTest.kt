package app.sandio

import java.util.Base64
import java.io.ByteArrayOutputStream
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class VaultTest {
    private val room = "01".repeat(8)
    private val id = "02".repeat(16)
    private val parent = "03".repeat(16)
    private val hash = "04".repeat(32)
    private val author = "05".repeat(32)
    private val vault = "photos"

    private fun file() = JSONObject().put("vault", vault).put("id", id).put("name", "From Jo.MP4")
        .put("kind", "file").put("size", VAULT_LIMIT).put("hash", hash).put("by", "Jo").put("author", author)

    @Test fun fileDetails() {
        val item = VaultItem.read(file().put("thumb", hash).put("thumbSize", 65536)
            .put("path", JSONObject.NULL).put("saving", 0), vault)
        assertEquals(Kind.Video, item.media)
        assertNull(item.path)
        assertEquals(0L, item.saving)
        assertEquals(VAULT_LIMIT, item.size)
        assertEquals(hash, item.thumb)
        assertEquals(Kind.Gif, VaultItem.read(file().put("name", "dance.Gif"), vault).media)
        assertNull(VaultItem.read(file().put("name", "notes.pdf"), vault).media)
        val folder = VaultItem.read(file().put("kind", "folder"), vault)
        assertTrue(folder.folder)
        assertNull(folder.media)
    }

    @Test fun rejectsUnsafeNamesAndSizes() {
        for (bad in listOf("", " ../x", "a/b", "a\\b", "a\u202eb", "a\u0000", ".", "..", "a.", "b ", "é".repeat(106))) {
            assertFalse(vaultName(bad))
            assertThrows(IllegalArgumentException::class.java) { VaultItem.read(file().put("name", bad), vault) }
        }
        assertFalse(vaultName("CON.txt"))
        assertTrue(vaultName("Photo 📸.jpg"))
        assertTrue(vaultName("é".repeat(105)))
        for ((key, bad) in listOf("size" to 0, "size" to VAULT_LIMIT + 1, "size" to -1, "size" to 3.5,
            "size" to "42", "id" to "../oops", "vault" to "another", "kind" to "other", "hash" to id,
            "parent" to hash, "saving" to -1, "author" to id)) {
            assertThrows(IllegalArgumentException::class.java) { VaultItem.read(file().put(key, bad), vault) }
        }
        assertThrows(IllegalArgumentException::class.java) {
            VaultItem.read(file().put("thumb", hash).put("thumbSize", 65537), vault)
        }
    }

    @Test fun trailAndPaging() {
        val root = Folder(room, vault)
        assertTrue(root.command(null).isNull("folder"))
        val at = root.copy(parent = parent)
        val cursor = "file!$vault!$parent!1!photo!$id"
        val trail = JSONArray().put(JSONObject().put("id", parent).put("name", "Photos"))
        val reply = JSONObject().put("items", JSONArray().put(file().put("parent", parent)))
            .put("next", cursor).put("trail", trail)
        val page = at.read(reply, null)
        assertEquals("Photos", page.trail.single().name)
        assertEquals(id, page.items.single().id)
        val request = at.command(page.next)
        assertEquals("vault.list", request.getString("c"))
        assertEquals(room, request.getString("room"))
        assertEquals(parent, request.getString("folder"))
        assertEquals(cursor, request.getString("after"))
        assertThrows(IllegalArgumentException::class.java) { root.read(reply, null) }
        assertThrows(IllegalArgumentException::class.java) { at.read(reply, cursor) }
        assertThrows(IllegalArgumentException::class.java) { at.read(reply.put("next", "file!other!root!1!x"), null) }
        repeat(32) { trail.put(trail.get(0)) }
        assertThrows(IllegalArgumentException::class.java) { at.read(reply.put("next", JSONObject.NULL), null) }
    }

    @Test fun searchAcrossFolders() {
        val at = Folder(room, vault, parent, "photo")
        assertEquals("vault.find", at.command(null).getString("c"))
        assertEquals("photo", at.command(null).getString("text"))
        val reply = JSONObject().put("items", JSONArray().put(file())).put("more", true)
        val page = at.read(reply, null)
        assertTrue(page.more)
        assertNull(page.next)
        assertThrows(IllegalArgumentException::class.java) { at.copy(query = "a".repeat(101)) }
        assertThrows(IllegalArgumentException::class.java) { at.copy(room = "../another") }
    }

    @Test fun removalAndMoves() {
        val item = VaultItem.read(file().put("kind", "folder"), vault)
        fun asRole(role: String, by: String, me: String = hash) = Room(room, "Home", "open", role, me,
            listOf(Member(author, "Jo", by, emptyList())), emptyList(), null)
        assertTrue(item.removable(asRole("member", "member", author)))
        assertFalse(item.removable(asRole("member", "member")))
        assertTrue(item.removable(asRole("moderator", "member")))
        assertFalse(item.removable(asRole("moderator", "moderator")))
        assertFalse(item.removable(asRole("admin", "owner")))
        assertFalse(item.canMoveTo(null, emptyList()))
        assertFalse(item.canMoveTo(parent, listOf(Crumb(id, "Ancestor"))))
        assertFalse(item.canMoveTo(id, emptyList()))
        assertTrue(item.canMoveTo(parent, listOf(Crumb(parent, "Target"))))
    }

    @Test fun countsUseHashesAndHaveBounds() {
        val list = JSONArray().put(JSONArray().put(hash).put(4)).put(JSONArray().put(id).put(1))
            .put(JSONArray().put(author).put(-1)).put(JSONArray().put(author).put(1281))
        assertEquals(mapOf(hash to 4), vaultSources(list))
    }

    @Test fun seeksAndShortReads() {
        val requests = mutableListOf<Long>()
        val reader = VaultReader(VAULT_LIMIT) { position, length ->
            assertTrue(length in 1..262144)
            assertTrue(position + length <= VAULT_LIMIT)
            requests.add(position)
            Base64.getEncoder().encodeToString(ByteArray(minOf(3, length)) { (position + it).toByte() })
        }
        val buffer = ByteArray(7)
        assertEquals(3, reader.readAt(10, buffer, 2, 5))
        assertArrayEquals(byteArrayOf(0, 0, 10, 11, 12, 0, 0), buffer)
        assertEquals(1, reader.readAt(12, buffer, 0, 1))
        assertEquals(2, reader.readAt(VAULT_LIMIT - 2, buffer, 0, 7))
        assertEquals(-1, reader.readAt(VAULT_LIMIT, buffer, 0, 7))
        assertEquals(0, reader.readAt(2, buffer, 0, 0))
        assertEquals(3, reader.readAt(0, buffer, 0, 7))
        assertEquals(listOf(10L, VAULT_LIMIT - 2, 0L), requests)
        assertEquals(7, reader.readRange(5, buffer, 0, 7))
        assertArrayEquals(byteArrayOf(5, 6, 7, 8, 9, 10, 11), buffer)
        assertEquals(1, reader.readRange(VAULT_LIMIT - 1, buffer, 0, 7))
    }

    @Test fun rejectsBadReadReplies() {
        for (data in listOf("", "?", "AAAA", "AQIDBA==")) {
            val reader = VaultReader(2) { _, _ -> data }
            assertThrows(IllegalArgumentException::class.java) { reader.readAt(0, ByteArray(2), 0, 2) }
        }
        val reader = VaultReader(1) { _, _ -> error("No read expected") }
        assertThrows(IllegalArgumentException::class.java) { reader.readAt(-1, ByteArray(2), 0, 1) }
        assertThrows(IllegalArgumentException::class.java) { reader.readAt(0, ByteArray(2), 1, Int.MAX_VALUE) }
    }

    @Test fun copiesUnknownSizesAndChecksSpaceAgain() {
        val bytes = ByteArray((4 shl 20) + 3) { it.toByte() }
        val out = ByteArrayOutputStream()
        val checks = mutableListOf<Long>()
        var done = 0L
        copyVaultFile(bytes.inputStream(), out, -1, { checks.add(it) }, { false }) { done = it }
        assertArrayEquals(bytes, out.toByteArray())
        assertEquals(bytes.size.toLong(), done)
        assertEquals(listOf(131072L, 3L), checks)
    }

    @Test fun stopsBeforeWritingAndRejectsChangedOrEmptyFiles() {
        val data = ByteArray(10)
        val out = ByteArrayOutputStream()
        for (size in listOf(9L, 11L, VAULT_LIMIT + 1)) {
            assertThrows(IllegalStateException::class.java) {
                copyVaultFile(data.inputStream(), out, size, {}, { false }) {}
            }
        }
        out.reset()
        assertThrows(IllegalStateException::class.java) {
            copyVaultFile(data.inputStream(), out, 10, {}, { true }) {}
        }
        assertThrows(IllegalStateException::class.java) {
            copyVaultFile(data.inputStream(), out, 10, { error("No space") }, { false }) {}
        }
        assertThrows(IllegalStateException::class.java) {
            copyVaultFile(ByteArray(0).inputStream(), out, -1, {}, { false }) {}
        }
        assertEquals(0, out.size())
    }
}
