package app.sandio

import java.io.InputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.thread
import kotlin.concurrent.withLock
import org.bouncycastle.crypto.digests.Blake2sDigest
import org.bouncycastle.math.ec.rfc7748.X25519
import org.json.JSONArray
import org.json.JSONObject

/** A file on its way to one person. */
class Upload(val id: Long, val name: String, val size: Long, private val open: () -> InputStream) {
    var sent = 0L
    var acked = -1L
    var finished = false
    private var stream: InputStream? = null
    fun read(limit: Int): ByteArray {
        val input = stream ?: open().also { stream = it }
        val buf = ByteArray(minOf(limit.toLong(), size - sent).toInt())
        var n = 0
        while (n < buf.size) {
            val r = input.read(buf, n, buf.size - n)
            require(r > 0) { "File changed" }
            n += r
        }
        sent += n
        return buf
    }
    fun close() { runCatching { stream?.close() } }
}

/** One live connection to another device. Everything it receives is untrusted. */
class Link private constructor(
    val engine: Engine, val number: Int, val room: String, val peer: String, val member: Boolean,
    val route: String, private val initiator: Boolean, private val hash: ByteArray, private val check: ByteArray
) {
    private val inbox = LinkedBlockingQueue<Any>()
    private val lock = ReentrantLock()
    private val drained = lock.newCondition()
    private var credit = WINDOW
    private var delivered = 0
    @Volatile var closed = false
        private set
    @Volatile private var greeted = false
    @Volatile var voiceChannel: String? = null
        private set
    @Volatile private var loudAt = 0L
    private var speaking = false
    /** Set while this person watches the phone's screen. */
    @Volatile var slot: Slot? = null

    // Only used by this link's own thread.
    private val reads = LinkedHashMap<ULong, Pair<CompletableFuture<ByteArray>, Long>>()
    private var readSerial = 0UL
    private val chunks = Assembler()
    private var profile = ArrayList<ByteArray>()
    private var upload: Upload? = null
    private var offered: Control.Offer? = null
    private var download: Pair<String, Inbox.File>? = null
    private var shown = 0L

    fun start() { thread(name = "link-$number") { run() } }

    // From the engine's reader thread.
    fun receive(kind: Int, data: ByteArray) {
        if (closed) return
        val ok = when (kind) {
            1 -> lock.withLock { delivered += data.size; delivered <= RECEIVE } && data[0].toInt() != 1 && inbox.offer(data)
            2 -> { if (data.size <= 1100) spoken(data); true }
            3 -> data.size == 4 && lock.withLock {
                val n = Engine.int(data, 0)
                credit += n
                drained.signalAll()
                n > 0 && credit <= WINDOW
            }.also { if (slot != null) wake() }
            else -> false
        }
        if (!ok) close()
    }

    fun disconnect() {
        lock.withLock { closed = true; drained.signalAll() }
        inbox.offer(END)
    }

    fun close() {
        if (closed) return
        disconnect()
        engine.command(JSONObject().put("c", "link.close").put("link", number))
    }

    private fun send(packet: ByteArray) {
        lock.withLock {
            var left = TimeUnit.SECONDS.toNanos(10)
            while (!closed && credit < packet.size && left > 0) left = drained.awaitNanos(left)
            check(!closed && credit >= packet.size) { "Peer stopped reading" }
            credit -= packet.size
        }
        check(engine.send(frame(1, number, packet), 6000)) { "Engine stalled" }
    }

    private fun consumed(size: Int) {
        lock.withLock { delivered -= size }
        val n = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(size).array()
        check(engine.send(frame(3, number, n), 6000))
    }

    fun voice(packet: ByteArray) { if (!closed && greeted) engine.offer(frame(2, number, packet)) }

    /** Runs on this link's thread, in order with what it receives. */
    fun post(job: Link.() -> Unit) { if (!closed) inbox.offer(Job(job)) }
    fun tell(packet: ByteArray) = post { send(packet) }

    /** There may be room for the next piece of a picture. */
    fun wake() { if (!closed && inbox.isEmpty()) inbox.offer(WAKE) }
    fun calm() = inbox.size < 6

    private class Job(val run: Link.() -> Unit)

    private fun packet(millis: Long): ByteArray? {
        val end = System.nanoTime() + millis * 1_000_000
        while (true) {
            val item = inbox.poll(maxOf(0, end - System.nanoTime()), TimeUnit.NANOSECONDS) ?: return null
            check(item !== END && !closed)
            if (item === WAKE) return null
            when (item) {
                is Job -> item.run(this)
                is ByteArray -> { consumed(item.size); return item }
            }
        }
    }

    private fun run() {
        var joined = false
        try {
            if (!member) return candidate()
            // A better route may open before the old link has finished closing.
            val since = System.nanoTime()
            while (!Sandio.register(this)) {
                check(!closed && System.nanoTime() - since < 5_000_000_000)
                Thread.sleep(5)
            }
            joined = true
            session()
        } catch (_: InterruptedException) {
        } catch (e: Exception) {
            if (BuildConfig.DEBUG && !closed) android.util.Log.w(Engine.TAG, "Link ended", e)
        } finally {
            close()
            upload?.let { it.close(); Sandio.transfer(this, true, it.name, null, false) }
            download?.let { it.second.cancel(); Sandio.transfer(this, false, it.second.name, null, false) }
            reads.values.forEach { it.first.cancel(false) }
            if (joined) Sandio.unregister(this)
        }
    }

    // Someone who knows the code asks to join. Nothing else is sent before both people approve.
    private fun candidate() {
        if (Sandio.isBlocked(peer)) return
        proveOldKey()
        val answer = CompletableFuture<Boolean>()
        val request = Request(this, peer, route, numbers(check), answer)
        Sandio.asks(request, true)
        try {
            val end = System.nanoTime() + 115_000_000_000
            while (!answer.isDone) {
                check(System.nanoTime() < end && !closed)
                // The other side has nothing to say until it is admitted.
                check(packet(200) == null)
            }
            if (!answer.get()) return
            engine.command(JSONObject().put("c", "admit").put("link", number))
            val limit = System.nanoTime() + 120_000_000_000
            while (!closed && System.nanoTime() < limit) check(packet(200) == null)
        } finally {
            Sandio.asks(request, false)
        }
    }

    // PCs that were paired with 0.10 prove their old key here. This phone never had one that anyone knows.
    private fun proveOldKey() {
        val secret = Sandio.store.old
        val mine = ByteArray(32).also { X25519.scalarMultBase(secret, 0, it, 0) }
        send(byteArrayOf(8, 3) + mine)
        fun take(kind: Int): ByteArray {
            val p = checkNotNull(packet(8000))
            check(p.size == 34 && p[0].toInt() == 8 && p[1].toInt() == kind)
            return p.copyOfRange(2, 34)
        }
        val theirs = take(3)
        val shared = ByteArray(32)
        check(X25519.calculateAgreement(secret, 0, theirs, 0, shared, 0))
        val me = Sandio.key.unhex(32)!!
        val them = peer.unhex(32)!!
        send(byteArrayOf(8, 4) + oldPair(shared, initiator, hash, me, them))
        check(MessageDigest.isEqual(take(4), oldPair(shared, !initiator, hash, them, me)))
    }

    private fun session() {
        val hello = JSONObject().put("v", VERSION).put("instance", SecureRandom().nextLong() ushr 1)
            .put("media_v3", true).put("media_v4", true).put("video_feedback", true).put("extras", true)
            .put("release", JSONObject.NULL).put("name", Sandio.name).put("room", Sandio.roomName(room))
            .put("voice", Voice.channel.takeIf { room == Voice.room } ?: JSONObject.NULL).put("muted", Voice.silent).put("live", Share.label?.takeIf { room == Sandio.live } ?: JSONObject.NULL)
        send(Control.packet("Hello", hello))
        val first = checkNotNull(packet(6000))
        val h = Control.read(first.also { check(it[0].toInt() == 0) }) as Control.Hello
        voiceChannel = h.voice
        greeted = true
        Sandio.joined(this, h)
        sendProfile()
        val now = System.nanoTime()
        var beat = now
        var report = now
        while (true) {
            val time = System.nanoTime()
            if (time >= beat) { send(Control.packet("\"Ping\"")); beat = time + 2_000_000_000 }
            if (Screen.watching === this && time >= report) {
                send(Screen.report())
                report = time + 1_000_000_000
            }
            if (speaking && time - loudAt > 350_000_000) { speaking = false; Sandio.speaking(peer, false) }
            val up = upload
            val ready = up != null && !up.finished && up.acked >= 0 &&
                up.sent - up.acked < if (Voice.channel != null || Screen.watching != null) 16384 else 8 * BLOCK
            // Sound and answers go between the pieces of a picture.
            val picture = slot
            val piece = picture?.size() ?: 0
            val go = piece > 0 && lock.withLock { credit >= piece }
            val data = packet(if (ready || go) 0 else 150)
            if (data != null) handle(data) else if (go) picture?.next()?.let(::send) else if (ready) sendBlock(up!!)
        }
    }

    fun sendProfile() {
        // Someone new has the first picture, like on a PC.
        val bytes = Sandio.profile ?: if (Sandio.primary) "{}".toByteArray() else return
        var at = 0
        while (at < bytes.size) {
            val n = minOf(BLOCK, bytes.size - at)
            val last = at + n == bytes.size
            send(byteArrayOf(7, if (last) 1 else 0) + bytes.copyOfRange(at, at + n))
            at += n
        }
    }

    private fun spoken(data: ByteArray) {
        val here = Voice.channel
        if (room != Voice.room || !greeted || data[0].toInt() != 1 || here == null || here != voiceChannel) return
        val loud = Voice.receive(peer, data) ?: return
        if (loud) {
            loudAt = System.nanoTime()
            if (!speaking) { speaking = true; Sandio.speaking(peer, true) }
        }
    }

    private fun handle(data: ByteArray) {
        when (data[0].toInt()) {
            0 -> control(Control.read(data))
            2 -> block(data)
            3 -> {
                val last = data.size >= 2 && data[1].toInt() and 1 == 1
                val picture = chunks.push(data)
                // Every finished picture is acknowledged, also one that nobody watches any more.
                if (picture != null && Screen.watching === this) Screen.push(this, picture) else if (last) send(RECEIPT)
            }
            4 -> if (data.size == 6 && Screen.watching === this) Screen.cursor(data)
            6 -> if (Screen.watching === this) Screen.sound(data)
            7 -> {
                check(data.size > 2 && data[1] in 0..1 && profile.sumOf { it.size } + data.size <= PROFILE_LIMIT)
                profile.add(data.copyOfRange(2, data.size))
                if (data[1].toInt() == 1) {
                    val whole = ByteArray(profile.sumOf { it.size })
                    var at = 0
                    for (p in profile) { p.copyInto(whole, at); at += p.size }
                    profile = ArrayList()
                    Sandio.profileOf(peer, whole)
                }
            }
            12 -> if (data.size in 9..PART + 9) {
                val seq = ByteBuffer.wrap(data, 1, 8).order(ByteOrder.LITTLE_ENDIAN).long.toULong()
                reads.remove(seq)?.first?.complete(data.copyOfRange(9, data.size))
            }
            9 -> slot?.received()
            5, 8, 10, 11 -> {}
            else -> error("Unknown packet")
        }
    }

    fun acknowledge() = tell(RECEIPT)

    fun fetch(media: String, offset: Long): CompletableFuture<ByteArray> {
        val answer = CompletableFuture<ByteArray>()
        if (closed) answer.cancel(false)
        post {
            val now = System.nanoTime()
            reads.values.removeAll { now - it.second > 6_000_000_000 }
            if (reads.size >= 8) answer.cancel(false) else {
                readSerial++
                reads[readSerial] = answer to now
                send(Control.ids("Fetch", media, offset, readSerial))
            }
        }
        return answer
    }

    private fun control(c: Control) {
        when (c) {
            is Control.Fetch -> {
                val head = ByteBuffer.allocate(9).order(ByteOrder.LITTLE_ENDIAN).put(12).putLong(c.seq.toLong()).array()
                send(head + (Shared.read(room, c.key, c.offset) ?: ByteArray(0)))
            }
            is Control.ProbeEnd -> send(Control.id("ProbeAck", c.round))
            is Control.Name -> Sandio.renamed(peer, c.name)
            is Control.Calling -> Sandio.calling(this, c.signal)
            is Control.Voice -> {
                voiceChannel = c.channel
                if (c.channel == null || c.channel != Voice.channel) Voice.remove(peer)
                Sandio.voiceOf(peer, c.channel, c.muted)
            }
            is Control.Live -> Sandio.live(this, c.on)
            is Control.Watch -> if (!Share.watch(this, c.on) && c.on) send(Control.packet("Live", null))
            is Control.Unseen -> if (slot != null) {
                Share.watch(this, false)
                send(Control.packet("Live", null))
                Sandio.note("One device can’t show your screen, because it has no video decoder.")
            }
            is Control.Access -> if (Screen.watching === this) Screen.allow(c.serial)
            is Control.Paused -> if (Screen.watching === this) Screen.pause(c.on)
            is Control.Offer ->
                if (offered == null && download == null && c.size in 1..(1L shl 40) && safeName(c.name)) {
                    offered = c
                    Sandio.offer(this, c)
                } else send(Control.ids("Cancel", c.id, true))
            is Control.Accept -> upload?.let { if (it.id.toString() == c.id && it.acked < 0) it.acked = 0 }
            is Control.Ack -> upload?.let { if (it.id.toString() == c.id && c.bytes in it.acked..it.sent) it.acked = c.bytes }
            is Control.Done -> upload?.let {
                if (it.id.toString() == c.id && it.finished) { upload = null; it.close(); Sandio.transfer(this, true, it.name, null, true) }
            }
            is Control.Cancel -> if (c.receiver) upload?.let {
                if (it.id.toString() == c.id) { upload = null; it.close(); Sandio.transfer(this, true, it.name, null, false) }
            } else {
                if (offered?.id == c.id) { offered = null; Sandio.offer(this, null) }
                download?.let {
                    if (it.first == c.id) { download = null; it.second.cancel(); Sandio.transfer(this, false, it.second.name, null, false) }
                }
            }
            is Control.Hello, Control.Other -> {}
        }
    }

    // Files that someone sends directly, outside chat.
    fun answerOffer(yes: Boolean) = post {
        val o = offered ?: return@post
        offered = null
        Sandio.offer(this, null)
        val file = if (yes) runCatching { Inbox.create(o.name, o.size) }.getOrNull() else null
        if (file == null) {
            send(Control.ids("Cancel", o.id, true))
            if (yes) Sandio.note("Couldn’t save the file. Check your free space.")
        } else {
            download = o.id to file
            send(Control.id("Accept", o.id))
            Sandio.transfer(this, false, o.name, 0f, false)
        }
    }

    fun sendFile(name: String, size: Long, open: () -> InputStream) = post {
        if (upload != null) return@post Sandio.note("Wait for the current file to finish, then send again.")
        val up = Upload(uploads.incrementAndGet(), name, size, open)
        upload = up
        send(Control.packet("{\"Offer\":[${up.id},${JSONObject.quote(name)},$size]}"))
        Sandio.transfer(this, true, name, 0f, false)
    }

    fun cancelTransfer(sending: Boolean) = post {
        if (sending) upload?.let {
            upload = null
            it.close()
            send(Control.ids("Cancel", it.id, false))
            Sandio.transfer(this, true, it.name, null, false)
        } else download?.let {
            download = null
            it.second.cancel()
            send(Control.ids("Cancel", it.first, true))
            Sandio.transfer(this, false, it.second.name, null, false)
        }
    }

    private fun sendBlock(up: Upload) {
        val head = ByteBuffer.allocate(9).order(ByteOrder.LITTLE_ENDIAN).put(2).putLong(up.id).array()
        if (up.sent == up.size) {
            up.finished = true
            return send(head)
        }
        val data = try { up.read(BLOCK) } catch (_: Exception) { return cancelNow(up) }
        send(head + data)
        progress(true, up.name, up.sent, up.size)
    }

    private fun cancelNow(up: Upload) {
        upload = null
        up.close()
        send(Control.ids("Cancel", up.id, false))
        Sandio.transfer(this, true, up.name, null, false)
    }

    private fun block(data: ByteArray) {
        check(data.size in 9..BLOCK + 9)
        val id = ByteBuffer.wrap(data, 1, 8).order(ByteOrder.LITTLE_ENDIAN).long.toULong().toString()
        val (expected, file) = download ?: return
        if (id != expected) return
        val end = data.size == 9
        val ok = runCatching { if (end) file.finish() else file.append(data, 9) }.isSuccess
        if (!ok) {
            download = null
            file.cancel()
            send(Control.ids("Cancel", id, true))
            Sandio.transfer(this, false, file.name, null, false)
        } else if (end) {
            download = null
            send(Control.id("Done", id))
            Sandio.transfer(this, false, file.name, null, true)
        } else {
            send(Control.ids("Ack", id, file.done))
            progress(false, file.name, file.done, file.size)
        }
    }

    private fun progress(sending: Boolean, name: String, done: Long, size: Long) {
        val now = System.nanoTime()
        if (now - shown < 100_000_000) return
        shown = now
        Sandio.transfer(this, sending, name, done.toFloat() / size, false)
    }

    companion object {
        private val END = Any()
        private val WAKE = Any()
        private val RECEIPT = byteArrayOf(9)
        const val PROFILE_LIMIT = 7_600_000
        private val uploads = java.util.concurrent.atomic.AtomicLong()

        fun open(engine: Engine, o: JSONObject): Link {
            val hash = o.getString("hash")
            return Link(
                engine, o.getInt("link"), o.getString("room"),
                o.getString("peer").also { requireNotNull(it.unhex(32)) }, o.getBoolean("member"),
                o.getString("route"), o.getBoolean("initiator"),
                requireNotNull(hash.unhex(hash.length / 2)), requireNotNull(o.getString("check").unhex(6))
            )
        }

        fun oldPair(shared: ByteArray, side: Boolean, hash: ByteArray, sender: ByteArray, receiver: ByteArray): ByteArray {
            val d = Blake2sDigest(256)
            for (part in listOf("sandio/old-pair/v1".toByteArray(), shared, byteArrayOf(if (side) 1 else 0), hash, sender, receiver)) {
                d.update(part, 0, part.size)
            }
            return ByteArray(32).also { d.doFinal(it, 0) }
        }

        fun voicePacket(channel: String?, muted: Boolean) =
            Control.packet("Voice", JSONArray().put(channel ?: JSONObject.NULL).put(muted))
    }
}

/** Someone who wants to join a room, until a person decides. */
class Request(val link: Link, val peer: String, val route: String, val numbers: String, val answer: CompletableFuture<Boolean>)
