package app.sandio

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.media.*
import android.view.Surface
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread
import org.json.JSONObject

/** Shows the screen that someone shares. H.264 goes to a video surface, JPEG tiles to a bitmap. */
object Screen {
    private const val TILE = 256
    @Volatile var watching: Link? = null
        private set
    @Volatile private var viewer: Viewer? = null
    private val frames = AtomicInteger()
    private val bytes = AtomicLong()
    private var since = System.nanoTime()

    var size by mutableStateOf<Pair<Int, Int>?>(null)
        private set
    /** The first picture is on screen. */
    var started by mutableStateOf(false)
        private set
    var picture by mutableStateOf<Bitmap?>(null)
        private set
    /** Counts drawn tile pictures, because the bitmap is reused. */
    var drawn by mutableStateOf(0)
        private set
    var pointer by mutableStateOf<Pair<Float, Float>?>(null)
        private set
    var paused by mutableStateOf(false)
        private set
    var muted by mutableStateOf(false)
        private set
    @Volatile private var silent = false
    /** Set while this phone may work the other PC. Everything that is sent carries it. */
    var control by mutableStateOf<String?>(null)
        private set
    /** In the small window on top of other apps. */
    var small by mutableStateOf(false)

    /** Main thread. The surface belongs to the open viewing page. */
    fun open(link: Link, surface: Surface) {
        close()
        size = null; started = false; picture = null; pointer = null; paused = false; control = null
        val v = Viewer(link, surface)
        viewer = v
        watching = link
        frames.set(0); bytes.set(0)
        v.start()
        link.tell(Control.packet("Watch", true))
    }

    fun close() {
        val link = watching ?: return
        watching = null
        control = null
        Sandio.main.post { Sandio.attach() }
        link.tell(Control.packet("Watch", false))
        viewer?.stop()
        viewer = null
    }

    fun mute(on: Boolean) { muted = on; silent = on }

    // From the link's thread.
    fun push(link: Link, data: ByteArray) {
        bytes.addAndGet(data.size.toLong())
        val v = viewer
        if (v == null || v.link !== link || !v.frames.offer(data)) link.acknowledge()
    }
    fun sound(data: ByteArray) { if (!silent && data.size == 1 + 480 * 4) viewer?.sound(data) }
    fun cursor(d: ByteArray) {
        fun at(i: Int) = ((d[i].toInt() and 255) or (d[i + 1].toInt() and 255 shl 8)) / 65535f
        val p = if (d[1].toInt() == 1) at(2) to at(4) else null
        Sandio.main.post { if (watching != null) pointer = p }
    }
    fun pause(on: Boolean) { Sandio.main.post { if (watching != null) { paused = on; if (on) { pointer = null; control = null } } } }
    fun allow(serial: String?) { Sandio.main.post { if (watching != null) control = serial } }

    // Main thread, like all touches.
    private fun input(json: String) {
        val serial = control ?: return
        watching?.tell(Control.packet("{\"Input\":[$serial,$json]}"))
    }
    /** 0..1 across the picture. */
    fun move(x: Float, y: Float) = input("{\"Move\":[${(x * 65535).toInt().coerceIn(0, 65535)},${(y * 65535).toInt().coerceIn(0, 65535)}]}")
    fun button(id: Int, down: Boolean) = input("{\"Button\":[$id,$down]}")
    fun wheel(up: Boolean) = input("{\"Wheel\":$up}")
    fun key(code: Int, ctrl: Boolean = false, shift: Boolean = false) = input("{\"Key\":[$code,$ctrl,$shift]}")
    fun type(c: Int) { if (!Character.isISOControl(c)) input("{\"Text\":${JSONObject.quote(String(Character.toChars(c)))}}") }

    fun report(): ByteArray {
        val now = System.nanoTime()
        val secs = (now - since).coerceAtLeast(1) / 1e9
        since = now
        val o = JSONObject().put("fps", frames.getAndSet(0) / secs)
            .put("mbps", bytes.getAndSet(0) * 8 / 1e6 / secs).put("dropped", 0)
        return Control.packet("Report", o)
    }

    private class Viewer(val link: Link, private val surface: Surface) {
        val frames = LinkedBlockingQueue<ByteArray>(64)
        private val audio = ArrayBlockingQueue<ByteArray>(10)
        @Volatile private var running = true
        private var codec: MediaCodec? = null
        private var coded: Pair<Int, Int>? = null
        private var asked = false
        private var first = true
        private var waiting = 0
        private var adapts = false
        private var canvas: Bitmap? = null

        fun start() {
            thread(name = "screen") {
                while (running) {
                    // A picture that is still in the decoder goes on screen as soon as it is ready.
                    val f = frames.poll(if (waiting > 0) 3 else 300, TimeUnit.MILLISECONDS)
                    if (f == null) { drain(0); continue }
                    try {
                        if (f[0].toInt() == 2) video(f) else tiles(f)
                    } catch (e: Exception) {
                        // Some phones reject a video format. The PC can send pictures instead.
                        release()
                        if (!asked && f[0].toInt() == 2) { asked = true; link.tell(Control.packet("\"PreferJpeg\"")) }
                    }
                    link.acknowledge()
                }
                release()
            }
            thread(name = "screen-sound") { play() }
        }

        fun stop() { running = false }

        private fun show(w: Int, h: Int, tiled: Bitmap?) {
            Sandio.main.post {
                if (watching !== link) return@post
                size = w to h
                picture = tiled
                if (tiled != null) started = true
                drawn++
            }
        }

        private fun video(p: ByteArray) {
            require(p.size in 7..(4 shl 20) + 6 && p[1] in 0..1)
            val b = ByteBuffer.wrap(p).order(ByteOrder.LITTLE_ENDIAN)
            val w = b.getShort(2).toInt() and 0xffff
            val h = b.getShort(4).toInt() and 0xffff
            require(w in 2..3840 && h in 2..2160 && w % 2 == 0 && h % 2 == 0)
            if (coded != w to h) {
                if (p[1].toInt() == 0) return
            }
            if (coded != w to h && adapts) {
                // The decoder follows a new size by itself, without a black moment.
                coded = w to h
                show(w, h, null)
            } else if (coded != w to h) {
                release()
                val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h)
                format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, minOf(4 shl 20, w * h * 3 / 2 + 1024))
                format.setInteger(MediaFormat.KEY_PRIORITY, 0)
                if (android.os.Build.VERSION.SDK_INT >= 30) format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                val c = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
                codec = c
                val can = c.codecInfo.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC)
                val (most, least) = maxOf(w, h, 1920) to maxOf(minOf(w, h), 1080)
                adapts = can.isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_AdaptivePlayback) &&
                    can.videoCapabilities?.isSizeSupported(if (w >= h) most else least, if (w >= h) least else most) == true
                if (adapts) {
                    format.setInteger(MediaFormat.KEY_MAX_WIDTH, if (w >= h) most else least)
                    format.setInteger(MediaFormat.KEY_MAX_HEIGHT, if (w >= h) least else most)
                    format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 4 shl 20)
                }
                c.configure(format, surface, null, 0)
                c.start()
                coded = w to h
                show(w, h, null)
            }
            val c = codec!!
            var at = -1
            // Free a slot by showing what is ready. A stuck decoder falls back to pictures.
            for (i in 0 until 50) {
                at = c.dequeueInputBuffer(10_000)
                drain(0)
                if (at >= 0 || !running) break
            }
            if (!running) return
            check(at >= 0) { "Decoder is stuck" }
            val input = c.getInputBuffer(at)!!
            require(input.capacity() >= p.size - 6)
            input.clear()
            input.put(p, 6, p.size - 6)
            c.queueInputBuffer(at, 0, p.size - 6, System.nanoTime() / 1000, 0)
            waiting++
            drain(4_000)
        }

        private fun drain(wait: Long) {
            val c = codec ?: return
            val info = MediaCodec.BufferInfo()
            var last = -1
            var head = true
            try {
                while (true) {
                    val i = c.dequeueOutputBuffer(info, if (head) wait else 0)
                    head = false
                    if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue
                    if (i < 0) break
                    waiting = maxOf(0, waiting - 1)
                    if (last >= 0) c.releaseOutputBuffer(last, false)
                    last = i
                }
                if (last >= 0) {
                    c.releaseOutputBuffer(last, true)
                    Screen.frames.incrementAndGet()
                    if (first) { first = false; Sandio.main.post { if (watching === link) started = true } }
                }
            } catch (e: IllegalStateException) {
                if (running) throw e
            }
        }

        private fun tiles(f: ByteArray) {
            val b = ByteBuffer.wrap(f).order(ByteOrder.LITTLE_ENDIAN)
            fun u16() = b.getShort().toInt() and 0xffff
            require(b.get().toInt() == 1)
            val (w, h) = u16() to u16()
            require(u16() == TILE && w in 1..3840 && h in 1..2160)
            val n = u16()
            val cols = (w + TILE - 1) / TILE
            val rows = (h + TILE - 1) / TILE
            var c = canvas
            if (c == null || c.width != w || c.height != h) {
                release()
                c = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
                canvas = c
            }
            val draw = Canvas(c)
            repeat(n) {
                val i = u16()
                val size = b.getInt()
                require(i < cols * rows && size in 1..b.remaining())
                val (x, y) = i % cols * TILE to i / cols * TILE
                val limit = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeByteArray(f, b.position(), size, limit)
                require(limit.outMimeType == "image/jpeg" && limit.outWidth == minOf(TILE, w - x) && limit.outHeight == minOf(TILE, h - y))
                val tile = requireNotNull(BitmapFactory.decodeByteArray(f, b.position(), size))
                draw.drawBitmap(tile, x.toFloat(), y.toFloat(), null)
                tile.recycle()
                b.position(b.position() + size)
            }
            Screen.frames.incrementAndGet()
            show(w, h, c)
        }

        private fun release() {
            codec?.let { runCatching { it.stop() }; it.release() }
            codec = null
            coded = null
            adapts = false
            waiting = 0
        }

        fun sound(p: ByteArray) { while (!audio.offer(p)) audio.poll() }

        private fun play() {
            var track: AudioTrack? = null
            try {
                while (running) {
                    val p = audio.poll(300, TimeUnit.MILLISECONDS) ?: continue
                    val t = track ?: AudioTrack.Builder()
                        .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                            .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build())
                        .setAudioFormat(AudioFormat.Builder().setSampleRate(48000)
                            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                            .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build())
                        .setBufferSizeInBytes(48000 * 4 / 10).build().also { track = it; it.play() }
                    if (silent) t.pause() else {
                        if (t.playState != AudioTrack.PLAYSTATE_PLAYING) t.play()
                        t.write(p, 1, p.size - 1)
                    }
                }
            } catch (_: Exception) {
                if (running) Sandio.note("The shared sound can’t play on this phone.")
            } finally {
                track?.release()
            }
        }
    }
}
