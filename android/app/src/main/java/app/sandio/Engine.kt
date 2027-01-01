package app.sandio

import android.content.Context
import android.util.Log
import java.io.BufferedInputStream
import java.io.DataInputStream
import java.io.File
import java.io.InputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Future
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import org.json.JSONObject

/** Runs Sandio-Peer, the same engine as on the PC, and talks to it over its own stdin and stdout. */
class Engine(private val app: Context, private val events: (Engine, JSONObject) -> Unit, private val ended: (Engine) -> Unit) {
    private val out = LinkedBlockingQueue<ByteArray>(1024)
    private val serial = AtomicInteger()
    private val replies = ConcurrentHashMap<Int, (JSONObject) -> Unit>()
    private val waiting = ConcurrentHashMap.newKeySet<CompletableFuture<JSONObject>>()
    private val links = HashMap<Int, Link>()
    private lateinit var process: Process
    private var writer: Thread? = null
    @Volatile var stopped = false
        private set

    fun start(home: File, init: JSONObject?) {
        home.mkdirs()
        val lib = app.applicationInfo.nativeLibraryDir
        process = ProcessBuilder(File(lib, "libsandio-peer.so").path).apply {
            environment()["TMPDIR"] = app.cacheDir.path
            environment()["HOME"] = home.path
            environment()["LD_LIBRARY_PATH"] = lib
        }.start()
        thread(name = "engine-errors") {
            // The engine's own messages may name peers. Only say that there was one.
            runCatching { process.errorStream.bufferedReader().forEachLine { if (BuildConfig.DEBUG) Log.w(TAG, it) } }
        }
        writer = thread(name = "engine-out") { write() }
        thread(name = "engine-in") { read(process.inputStream) }
        init?.let { command(it) }
    }

    private fun write() {
        try {
            val stream = process.outputStream
            while (true) {
                stream.write(out.take())
                if (out.isEmpty()) stream.flush()
            }
        } catch (_: Exception) {
        }
    }

    private fun read(stream: InputStream) {
        try {
            val input = DataInputStream(BufferedInputStream(stream, 128 shl 10))
            while (true) {
                val size = Integer.reverseBytes(input.readInt())
                require(size in 1..(1 shl 20))
                val data = ByteArray(size).also(input::readFully)
                if (data[0].toInt() == 0) control(JSONObject(String(data, 1, size - 1))) else {
                    require(size > 5)
                    links[int(data, 1)]?.receive(data[0].toInt(), data.copyOfRange(5, size))
                }
            }
        } catch (e: Exception) {
            if (!stopped) Log.w(TAG, "Engine connection ended: ${e.javaClass.simpleName}")
        }
        stopped = true
        writer?.interrupt()
        waiting.forEach { it.cancel(false) }
        links.values.toList().forEach(Link::disconnect)
        links.clear()
        process.destroy()
        if (!process.waitFor(3, TimeUnit.SECONDS)) process.destroyForcibly().waitFor()
        ended(this)
    }

    private fun control(o: JSONObject) {
        when (o.getString("e")) {
            "reply" -> replies.remove(o.getInt("n"))?.invoke(o)
            "link.open" -> {
                val link = Link.open(this, o)
                links[link.number] = link
                link.start()
            }
            "link.close" -> links.remove(o.getInt("link"))?.disconnect()
            else -> events(this, o)
        }
    }

    fun command(o: JSONObject, reply: ((JSONObject) -> Unit)? = null) {
        val n = serial.incrementAndGet()
        if (reply != null) replies[n] = reply
        val sent = try {
            !stopped && send(frame(0, null, o.put("n", n).toString().toByteArray()), 6000)
        } catch (_: InterruptedException) { false }
        if (!sent && reply != null && replies.remove(n) != null) {
            reply(JSONObject().put("ok", false).put("error", "Sandio isn’t connected"))
        }
    }

    /** Only for worker threads. A read may wait for a device to come online. */
    fun request(o: JSONObject, started: (Future<*>) -> Unit = {}): JSONObject {
        val answer = CompletableFuture<JSONObject>()
        started(answer)
        waiting.add(answer)
        try {
            command(o) { answer.complete(it) }
            return answer.get(45, TimeUnit.SECONDS).also { check(it.optBoolean("ok")) }
        } finally {
            waiting.remove(answer)
            replies.remove(o.optInt("n"))
        }
    }

    fun send(frame: ByteArray, wait: Long): Boolean = out.offer(frame, wait, TimeUnit.MILLISECONDS)

    /** Spoken frames are dropped when the engine is behind. */
    fun offer(frame: ByteArray) { if (out.size < 128) out.offer(frame) }

    fun stop() {
        if (stopped) return
        command(JSONObject().put("c", "quit"))
        stopped = true
        thread(name = "engine-stop") {
            if (!process.waitFor(4, TimeUnit.SECONDS)) process.destroyForcibly()
        }
    }

    companion object {
        const val TAG = "Sandio"
        fun int(b: ByteArray, at: Int) = (b[at].toInt() and 255) or (b[at + 1].toInt() and 255 shl 8) or
            (b[at + 2].toInt() and 255 shl 16) or (b[at + 3].toInt() and 255 shl 24)
    }
}
