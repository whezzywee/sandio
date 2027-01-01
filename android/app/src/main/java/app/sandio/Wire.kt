package app.sandio

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.bouncycastle.crypto.digests.Blake2sDigest
import org.json.JSONArray
import org.json.JSONObject

/** Formats shared with the PC app. See docs/p2p/CONTRACTS.md and src/mesh.rs. */
const val BLOCK = 48 * 1024
const val PART = 32 * 1024
const val WINDOW = 256 * 1024
/** What the engine lets one person have on the way here. */
const val RECEIVE = 4 * WINDOW

private val HEX = "0123456789abcdef".toCharArray()

fun ByteArray.hex(): String {
    val out = CharArray(size * 2)
    forEachIndexed { i, b ->
        out[i * 2] = HEX[b.toInt() shr 4 and 15]
        out[i * 2 + 1] = HEX[b.toInt() and 15]
    }
    return String(out)
}

/** Lowercase hexadecimal of exactly [size] bytes, or null. */
fun String.unhex(size: Int): ByteArray? {
    if (length != size * 2) return null
    val out = ByteArray(size)
    for (i in out.indices) {
        val hi = HEX.indexOf(this[i * 2])
        val lo = HEX.indexOf(this[i * 2 + 1])
        if (hi < 0 || lo < 0) return null
        out[i] = (hi shl 4 or lo).toByte()
    }
    return out
}

/** Ten bytes as sixteen letters and digits. The same alphabet as a room code. */
object Code {
    private const val LETTERS = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"

    fun format(secret: ByteArray): String {
        require(secret.size == 10)
        var bits = 0
        var count = 0
        return buildString {
            for (b in secret) {
                bits = (bits shl 8) or (b.toInt() and 255)
                count += 8
                while (count >= 5) {
                    count -= 5
                    append(LETTERS[(bits ushr count) and 31])
                }
            }
        }.chunked(4).joinToString("-")
    }

    fun parse(text: String): ByteArray? {
        val out = ByteArray(10)
        var n = 0
        for (ch in text) {
            if (ch == '-' || ch == ' ') continue
            if (ch.code > 127) return null
            val c = ch.uppercaseChar()
            val v = LETTERS.indexOf(if (c == 'O') '0' else if (c == 'I' || c == 'L') '1' else c)
            if (v < 0 || n >= 16) return null
            for (bit in 0 until 5) {
                if (v shr (4 - bit) and 1 == 1) {
                    val at = n * 5 + bit
                    out[at / 8] = (out[at / 8].toInt() or (128 shr at % 8)).toByte()
                }
            }
            n++
        }
        return out.takeIf { n == 16 }
    }

    /** Keep an extra character so pasting a longer code cannot silently select another room. */
    fun tidy(text: String) = text.filter { it != ' ' && it != '-' }.take(17)
        .map { if (it in 'a'..'z') it.uppercaseChar() else it }.joinToString("")
}

fun roomId(secret: ByteArray): String {
    require(secret.size == 10)
    val input = "sandio/beacon/v3".toByteArray() + secret
    val digest = Blake2sDigest(256)
    digest.update(input, 0, input.size)
    return ByteArray(32).also { digest.doFinal(it, 0) }.copyOf(8).hex()
}

data class Ticket(val code: String, val peer: String, val joining: Boolean) {
    companion object {
        private val pattern = Regex("SANDIO:1:([A-F0-9]{20}):([A-F0-9]{64}):([JI])")

        fun parse(text: String): Ticket? {
            val (code, peer, kind) = pattern.matchEntire(text)?.destructured ?: return null
            return Ticket(code.lowercase(), peer.lowercase(), kind == "J")
        }
    }
}

/** Only a scan pins the other key. Only a joining phone can skip its own confirmation. */
fun deviceRequest(primary: Boolean, code: String, device: String, ticket: Ticket?): JSONObject? {
    if (code.unhex(10) == null) return null
    if (ticket != null && (ticket.joining != primary || ticket.code != code || ticket.peer.unhex(32) == null)) return null
    val request = JSONObject().put("c", if (primary) "device.invite" else "device.join").put("code", code)
    if (!primary) request.put("name", cleanName(device, "Phone"))
    if (ticket != null) {
        request.put("peer", ticket.peer)
        if (!primary) request.put("auto", true)
    }
    return request
}

/** The twelve digits that people compare on two screens. */
fun numbers(check: ByteArray): String {
    var v = 0L
    for (b in check) v = v shl 8 or (b.toLong() and 255)
    val d = (v % 1_000_000_000_000).toString().padStart(12, '0')
    return d.chunked(4).joinToString("  ")
}

internal fun unsafe(c: Int) = Character.isISOControl(c) || c in 0x202a..0x202e ||
    c in 0x2066..0x2069 || c in 0xd800..0xdfff

fun cleanName(text: String, fallback: String): String {
    val out = StringBuilder()
    text.codePoints().filter { !unsafe(it) }.limit(32).forEach { out.appendCodePoint(it) }
    // The engine also counts the byte order mark as a space.
    return out.toString().trim { it.isWhitespace() || it == '\uFEFF' }.ifEmpty { fallback }
}

fun validName(text: String) = text.isNotBlank() && cleanName(text, "") == text

fun validChannel(id: String) = id.length in 1..64 && id.all { it.isLetterOrDigit() && it.code < 128 || it in "_-" }

private val RESERVED = Regex("(CON|PRN|AUX|NUL|CONIN\\$|CONOUT\\$|COM[0-9¹²³]|LPT[0-9¹²³])")

/** Names must also be safe on the PCs that receive the file. */
fun safeName(name: String): Boolean {
    val stem = name.substringBefore('.').trim().uppercase()
    return stem.isNotEmpty() && name.toByteArray().size <= 210 && !name.endsWith(' ') && !name.endsWith('.') &&
        name.none { it in "/\\:*?\"<>|" } && name.codePoints().noneMatch(::unsafe) && !RESERVED.matches(stem)
}

fun repairName(name: String, fallback: String): String {
    val clean = StringBuilder()
    name.codePoints().filter { !unsafe(it) }.forEach { clean.appendCodePoint(it) }
    val dot = clean.lastIndexOf(".")
    val tail = if (dot > 0) clean.substring(dot).take(12) else ""
    val stem = (if (dot > 0) clean.substring(0, dot) else clean.toString())
        .replace(Regex("[/\\\\:*?\"<>|]"), "_").trim().take(60)
    val text = stem + tail.replace(Regex("[/\\\\:*?\"<>| ]"), "").trimEnd('.')
    return if (safeName(text)) text else fallback
}

enum class Kind { Image, Gif, Video }

fun kindOf(name: String): Kind? = when (name.substringAfterLast('.', "").lowercase()) {
    "png", "jpg", "jpeg", "webp" -> Kind.Image
    "gif" -> Kind.Gif
    "mp4", "m4v", "mov" -> Kind.Video
    else -> null
}

/** Pictures and clips in chat. The file itself stays on the device it was sent from. */
data class Media(val id: String, val name: String, val size: Long, val poster: String) {
    val kind get() = kindOf(name) ?: Kind.Image

    fun json(): JSONObject = JSONObject().put("id", id).put("name", name).put("size", size).put("poster", poster)

    companion object {
        fun read(o: JSONObject?): Media? {
            if (o == null) return null
            val id = o.opt("id")?.toString()?.toULongOrNull() ?: return null
            val m = Media(id.toString(), o.optString("name"), o.optLong("size"), o.optString("poster"))
            return m.takeIf { safeName(m.name) && kindOf(m.name) != null && m.size > 0 && m.poster.length <= 20000 }
        }
    }
}

/** One IPC frame: length, kind, optional link number, body. */
fun frame(kind: Int, link: Int?, body: ByteArray): ByteArray {
    val head = if (link == null) 1 else 5
    val b = ByteBuffer.allocate(4 + head + body.size).order(ByteOrder.LITTLE_ENDIAN)
    b.putInt(head + body.size).put(kind.toByte())
    if (link != null) b.putInt(link)
    return b.put(body).array()
}

/** Link messages. The PC writes Rust enums: a bare name, or an object with one key. */
sealed interface Control {
    data class Hello(val name: String, val voice: String?, val muted: Boolean, val live: Boolean) : Control
    data class Fetch(val key: String, val offset: Long, val seq: ULong) : Control
    data class ProbeEnd(val round: String) : Control
    data class Name(val name: String) : Control
    data class Calling(val signal: String) : Control
    data class Voice(val channel: String?, val muted: Boolean) : Control
    data class Live(val on: Boolean) : Control
    data class Watch(val on: Boolean) : Control
    /** That viewer can't show video. */
    data object Unseen : Control
    data class Paused(val on: Boolean) : Control
    data class Access(val serial: String?) : Control
    data class Offer(val id: String, val name: String, val size: Long) : Control
    data class Accept(val id: String) : Control
    data class Ack(val id: String, val bytes: Long) : Control
    data class Cancel(val id: String, val receiver: Boolean) : Control
    data class Done(val id: String) : Control
    data object Other : Control

    companion object {
        private val KNOWN = setOf("Report", "Ping", "ProbeAck", "Profile", "Input")

        private fun JSONArray.number(i: Int): ULong = requireNotNull(get(i).toString().toULongOrNull())
        private fun JSONArray.text(i: Int): String = get(i) as String
        private fun channel(v: Any?): String? {
            if (v == null || v == JSONObject.NULL) return null
            return (v as String).also { require(validChannel(it)) }
        }

        fun read(packet: ByteArray): Control {
            val text = String(packet, 1, packet.size - 1, Charsets.UTF_8).trim()
            if (text.startsWith('"')) {
                if (text == "\"PreferJpeg\"") return Unseen
                require(text.trim('"') in KNOWN)
                return Other
            }
            val o = JSONObject(big(text))
            require(o.length() == 1)
            val key = o.keys().next()
            val v = o.get(key)
            return when (key) {
                "Hello" -> {
                    v as JSONObject
                    require(v.getInt("v") == VERSION)
                    val name = v.getString("name")
                    require(validName(name))
                    Hello(name, channel(v.opt("voice")), v.getBoolean("muted"), !v.isNull("live"))
                }
                "Fetch" -> (v as JSONArray).let { Fetch(it.number(0).toString(), it.number(1).toLong(), it.number(2)) }
                "ProbeEnd" -> ProbeEnd(requireNotNull(v.toString().toULongOrNull()).toString())
                "Name" -> Name((v as String).also { require(validName(it)) })
                "Calling" -> Calling(v as String)
                "Voice" -> (v as JSONArray).let { Voice(channel(it.get(0)), it.getBoolean(1)) }
                "Live" -> Live(v != JSONObject.NULL)
                "Watch" -> Watch(v as Boolean)
                "Paused" -> Paused(v as Boolean)
                "Access" -> Access(if (v == JSONObject.NULL) null else requireNotNull(v.toString().toULongOrNull()).toString())
                "Offer" -> (v as JSONArray).let { Offer(it.number(0).toString(), it.text(1), it.number(2).toLong()) }
                "Accept" -> Accept(requireNotNull(v.toString().toULongOrNull()).toString())
                "Ack" -> (v as JSONArray).let { Ack(it.number(0).toString(), it.number(1).toLong()) }
                "Cancel" -> (v as JSONArray).let { Cancel(it.number(0).toString(), it.getBoolean(1)) }
                "Done" -> Done(requireNotNull(v.toString().toULongOrNull()).toString())
                else -> { require(key in KNOWN); Other }
            }
        }

        // org.json turns 64 bit numbers into doubles. Quote the long ones first.
        private fun big(text: String): String {
            val out = StringBuilder(text.length + 16)
            var i = 0
            var quoted = false
            while (i < text.length) {
                val c = text[i]
                if (quoted) {
                    out.append(c)
                    if (c == '\\' && i + 1 < text.length) out.append(text[++i])
                    if (c == '"') quoted = false
                    i++
                } else if (c in '0'..'9') {
                    val start = i
                    while (i < text.length && (text[i] in '0'..'9' || text[i] in ".eE+-")) i++
                    val n = text.substring(start, i)
                    if (n.length >= 18 && n.all { it in '0'..'9' }) out.append('"').append(n).append('"') else out.append(n)
                } else {
                    if (c == '"') quoted = true
                    out.append(c)
                    i++
                }
            }
            return out.toString()
        }

        fun packet(json: String): ByteArray = byteArrayOf(0) + json.toByteArray()
        fun packet(key: String, value: Any?): ByteArray =
            packet(JSONObject().put(key, value ?: JSONObject.NULL).toString())
        /** 64 bit numbers, written as they are. */
        fun ids(key: String, vararg values: Any): ByteArray = packet("{\"$key\":[${values.joinToString(",")}]}")
        fun id(key: String, value: String): ByteArray = packet("{\"$key\":$value}")
    }
}

const val VERSION = 4

/** Joins screen chunks. Flag 1 ends a picture and flag 2 starts over. */
class Assembler(private val limit: Int = 48 shl 20) {
    private val parts = ArrayList<ByteArray>()
    private var size = 0

    /** Returns the picture when this chunk completes one. [skipped] says that a tail was dropped. */
    fun push(packet: ByteArray): ByteArray? {
        require(packet.size >= 2 && packet[1] in 0..3)
        val flags = packet[1].toInt()
        if (flags and 2 != 0) reset() else if (parts.isEmpty()) return null
        size += packet.size - 2
        if (size > limit) { reset(); throw IllegalArgumentException("Picture too large") }
        parts.add(packet)
        if (flags and 1 == 0) return null
        val out = ByteArray(size)
        var at = 0
        for (p in parts) { System.arraycopy(p, 2, out, at, p.size - 2); at += p.size - 2 }
        reset()
        return out
    }

    fun reset() { parts.clear(); size = 0 }
}
