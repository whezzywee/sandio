package app.sandio

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.SurfaceTexture
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.*
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.opengl.*
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.view.Surface
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlin.math.ceil
import kotlin.math.roundToInt

/** What the person who shares has chosen. It can change at any time. */
data class Clarity(val lines: Int = 1080, val fps: Int = 60) {
    /** Older PCs only know these two names. */
    val label get() = if (lines == 720) "P720" else "P1080"
    /** Bits per second that a moving picture of this size can use well. */
    val bits get() = when (lines) { 720 -> 12; 1080 -> 25; else -> 40 } * 1_000_000 / if (fps > 30) 1 else 2

    /** Sharp along the short side. Never larger than the screen, or than what every viewer can show. */
    fun fit(w: Int, h: Int, level: Int): Pair<Int, Int> {
        val short = when (lines) { 720 -> listOf(720, 540, 400); 1080 -> listOf(1080, 720, 540); else -> listOf(1440, 1080, 720) }[level]
        val scale = minOf(1f, short.toFloat() / minOf(w, h), 3840f / w, 2160f / h)
        // Encoders want whole blocks.
        fun block(n: Int) = maxOf(64, (n * scale).roundToInt() / 16 * 16)
        return block(w) to block(h)
    }
    companion object {
        val SIZES = listOf(720, 1080, 1440)
    }
}

/** Pictures on their way to one viewer. Bounds how many, including those that are being shown there. */
class Slot(private val time: () -> Long = System::nanoTime) {
    private val waiting = ArrayDeque<ByteArray>()
    private val outstanding = ArrayDeque<LongArray>()
    private var at = 0
    /** The quickest answers of the last seconds, in two halves: what this link needs without a queue. */
    private val quickest = longArrayOf(Long.MAX_VALUE, Long.MAX_VALUE)
    private var half = 0L
    private var latency = 0L
    private var answered = 0L
    var delivered = 0L
        private set
    var offered = 0L
        private set
    /** Has every picture since a whole one. Only the sharing thread uses it. */
    var synced = false
    var counted = 0L to 0L

    private fun base() = minOf(quickest[0], quickest[1]).let { if (it == Long.MAX_VALUE) 0 else it }
    @Synchronized fun free() = waiting.size < 2 && outstanding.size < if (base() == 0L) 5 else (ceil(base() * 60 / 1e9).toInt() + 4).coerceIn(5, 30)
    /** Takes a few more than it asked for, because the encoder may still hold some. */
    @Synchronized fun offer(data: ByteArray): Boolean {
        if (waiting.size >= 4) return false
        waiting.addLast(data)
        outstanding.addLast(longArrayOf(time(), data.size.toLong()))
        offered += data.size
        return true
    }
    /** The next piece to send, like on a PC: 2 marks a new picture and 1 its end. */
    @Synchronized fun next(): ByteArray? {
        val data = waiting.firstOrNull() ?: return null
        val end = minOf(at + BLOCK, data.size)
        val piece = ByteArray(2 + end - at)
        piece[0] = 3
        piece[1] = ((if (end == data.size) 1 else 0) or (if (at == 0) 2 else 0)).toByte()
        data.copyInto(piece, 2, at, end)
        at = end
        if (end == data.size) { waiting.removeFirst(); at = 0 }
        return piece
    }
    @Synchronized fun size() = waiting.firstOrNull()?.let { 2 + minOf(BLOCK, it.size - at) } ?: 0
    @Synchronized fun received() {
        val (start, size) = outstanding.removeFirstOrNull() ?: return
        val now = time()
        val took = now - start
        delivered += size
        if (now - half > 10_000_000_000) { quickest[1] = quickest[0]; quickest[0] = Long.MAX_VALUE; half = now }
        quickest[0] = minOf(quickest[0], took)
        latency = if (now - answered < 1_000_000_000) (latency * 3 + took) / 4 else took
        answered = now
    }
    /** How long pictures wait on top of this link's normal round trip, in milliseconds. */
    @Synchronized fun queue(): Long {
        val now = time()
        val recent = if (now - answered < 1_000_000_000) latency else 0
        return maxOf(0, maxOf(recent, outstanding.firstOrNull()?.let { now - it[0] } ?: 0) - base()) / 1_000_000
    }
}

/** Finds what the link can carry. The same rules as on a PC, see src/screen.rs. */
class Pace(var bits: Int = 8_000_000) {
    var level = 0
        private set
    private var full = 0
    private var wait = 0
    private var calm = 0
    private var votes = 0

    fun changed() { level = 0; votes = 0 }
    fun update(top: Int, queue: Long, blocked: Int, got: Double, sent: Double, interval: Long) {
        val late = maxOf(interval * 2, 45)
        if (queue > late || blocked >= 4) {
            calm = 0
            // The last step needs a moment before it shows.
            if (wait > 0 && queue < late * 5) { wait--; return }
            // Hardly anything moves, so a hiccup of the network isn't caused by this stream.
            if (blocked < 4 && sent * 3 < bits) return
            bits = (got * 0.88).coerceIn(bits * 0.5, bits * 0.88).toInt()
            full = bits
            wait = 2
        } else {
            wait = 0
            if (++calm > 50) full = 0
            // A still screen says nothing about what the link can carry.
            if (blocked == 0 && queue < late / 2 && got * 3 > bits) {
                bits += maxOf(50_000, if (full == 0) bits / 4 else if (bits < full / 10 * 9) bits / 7 else bits / 50)
            }
        }
        bits = bits.coerceIn(minOf(600_000, top), top)
    }
    /** A smaller sharp picture beats a large smeared one. */
    fun resize(w: Int, h: Int, clarity: Clarity) {
        fun need(l: Int) = clarity.fit(w, h, l).let { (a, b) -> a.toDouble() * b * clarity.fps * 0.045 }
        votes = if (level < 2 && bits < need(level)) maxOf(votes, 0) + 1
            else if (level > 0 && bits > need(level - 1) * 1.4) minOf(votes, 0) - 1 else 0
        if (votes >= 3) { level++; votes = 0 } else if (votes <= -5) { level--; votes = 0 }
    }
}

/** Shows this phone's screen to the others in the call. Nothing leaves the phone before someone watches. */
object Share {
    var on by mutableStateOf(false)
        private set
    /** Android has agreed, and the picture is about to start. */
    var starting by mutableStateOf(false)
        private set
    var paused by mutableStateOf(false)
        private set
    var clarity by mutableStateOf(Clarity())
        private set
    var sound by mutableStateOf(true)
        private set
    /** The devices that are watching. */
    var viewers by mutableStateOf<List<String>>(emptyList())
        private set
    /** What goes out now: size, pictures and megabits per second. */
    var stats by mutableStateOf<Triple<Pair<Int, Int>, Int, Float>?>(null)
        private set

    private var permit: Intent? = null
    @Volatile private var host: Host? = null
    val wanted get() = on || starting
    /** For people who connect now. */
    @Volatile var label: String? = null
        private set

    fun manager(app: Context): MediaProjectionManager = app.getSystemService(MediaProjectionManager::class.java)

    /** Main thread. The service has to say what it does before Android gives out the screen. */
    fun start(code: Int, data: Intent?) {
        if (code != Activity.RESULT_OK || data == null || wanted || Sandio.voice == null) return
        permit = data
        starting = true
        Sandio.update()
        Sandio.main.postDelayed({ if (starting) { starting = false; permit = null; Sandio.notice = "Android didn’t allow sharing. Try again."; Sandio.update() } }, 8000)
    }

    /** The service is ready. */
    fun begin(app: Context) {
        val data = permit ?: return
        permit = null
        try {
            val p = checkNotNull(manager(app).getMediaProjection(Activity.RESULT_OK, data))
            val h = Host(app, p)
            host = h
            h.start()
        } catch (e: Exception) {
            if (BuildConfig.DEBUG) android.util.Log.w(Engine.TAG, "Share", e)
            host = null
            starting = false
            Sandio.notice = "This phone can’t share its screen right now."
            Sandio.update()
            return
        }
        starting = false
        on = true; paused = false; viewers = emptyList(); stats = null
        label = clarity.label
        tell(Control.packet("Live", label))
    }

    fun stop(why: String? = null) {
        permit = null
        starting = false
        val h = host ?: return
        host = null
        label = null
        on = false; paused = false; viewers = emptyList(); stats = null
        h.stop()
        tell(Control.packet("Live", null))
        if (why != null) Sandio.notice = why
        Sandio.attach()
        Sandio.update()
    }

    private fun tell(packet: ByteArray) = Sandio.links.values.filter { it.room == Sandio.live }.forEach { it.tell(packet) }

    fun pause(off: Boolean) {
        val h = host ?: return
        paused = off
        h.paused = off
        h.slots.keys.forEach { it.tell(Control.packet("Paused", off)) }
    }
    fun choose(next: Clarity) {
        clarity = next
        if (host == null) return
        host?.clarity = next
        label = next.label
        tell(Control.packet("Live", label))
    }
    fun hear(yes: Boolean) { sound = yes; host?.sound = yes }

    // From a link's thread.
    /** False without anything to watch. */
    fun watch(link: Link, yes: Boolean): Boolean {
        val h = host ?: return false
        if (yes) {
            val s = Slot()
            h.slots[link] = s
            link.slot = s
            if (h.paused) link.tell(Control.packet("Paused", true))
        } else { h.slots.remove(link); link.slot = null }
        count(h)
        return true
    }
    fun gone(link: Link) { val h = host ?: return; if (h.slots.remove(link) != null) count(h) }
    private fun count(h: Host) = Sandio.main.post { if (host === h) viewers = h.slots.keys.map { it.peer } }

    private class Host(private val app: Context, private val projection: MediaProjection) {
        val slots = ConcurrentHashMap<Link, Slot>()
        @Volatile var paused = false
        @Volatile var clarity = Share.clarity
        @Volatile var sound = Share.sound
        @Volatile private var running = true
        @Volatile private var content = measure()
        private val fresh = AtomicBoolean()
        private val frames = HandlerThread("share-frames").apply { start() }
        private val displays = app.getSystemService(DisplayManager::class.java)
        private val turned = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(id: Int) {}
            override fun onDisplayRemoved(id: Int) {}
            // A single shared app reports its own size instead.
            override fun onDisplayChanged(id: Int) { if (id == 0 && Build.VERSION.SDK_INT < 34) content = measure() }
        }
        private val ends = object : MediaProjection.Callback() {
            override fun onStop() { if (Share.host === this@Host) Share.stop("You stopped sharing your screen.") }
            override fun onCapturedContentResize(width: Int, height: Int) { if (width > 0 && height > 0) content = width to height }
        }

        private fun measure(): Pair<Int, Int> {
            val windows = app.getSystemService(android.view.WindowManager::class.java)
            if (Build.VERSION.SDK_INT >= 30) return windows.maximumWindowMetrics.bounds.let { it.width() to it.height() }
            val p = android.graphics.Point()
            @Suppress("DEPRECATION") windows.defaultDisplay.getRealSize(p)
            return p.x to p.y
        }

        fun start() {
            projection.registerCallback(ends, Sandio.main)
            displays.registerDisplayListener(turned, Sandio.main)
            thread(name = "share", priority = Thread.MAX_PRIORITY - 2) {
                try { run() } catch (e: Exception) {
                    if (BuildConfig.DEBUG) android.util.Log.w(Engine.TAG, "Share ended", e)
                    if (running) Sandio.main.post { if (Share.host === this) Share.stop("This phone had a problem sharing its screen. Try a lower quality.") }
                }
                frames.quitSafely()
            }
            thread(name = "share-sound") { listen() }
        }
        fun stop() {
            running = false
            displays.unregisterDisplayListener(turned)
            projection.unregisterCallback(ends)
            slots.keys.forEach { it.slot = null }
            slots.clear()
            projection.stop()
        }

        private fun run() {
            val gl = Glass()
            var display: VirtualDisplay? = null
            var coder: Coder? = null
            val input = Surface(gl.source)
            try {
                gl.source.setOnFrameAvailableListener({ fresh.set(true) }, Handler(frames.looper))
                var size = content
                val density = app.resources.configuration.densityDpi
                fun attach(s: Surface?) {
                    val d = display
                    if (d != null) d.surface = s else if (s != null) {
                        gl.source.setDefaultBufferSize(size.first, size.second)
                        display = projection.createVirtualDisplay("Sandio", size.first, size.second, density, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, s, null, null)
                    }
                }
                var attached = false
                var have = false
                var chosen = clarity
                val pace = Pace()
                var next = System.nanoTime()
                var judged = next
                var keyed = 0L
                var blocked = 0
                var again = 0
                var moved = 0L
                var (window, count, bytes) = Triple(next, 0, 0L)
                while (running) {
                    if (slots.isEmpty() || paused) {
                        if (attached) { attach(null); attached = false; have = false }
                        // Android only tells about a new picture once the last one was taken.
                        if (fresh.getAndSet(false)) gl.source.updateTexImage()
                        coder?.close(); coder = null
                        slots.values.forEach { it.synced = false }
                        Thread.sleep(40)
                        continue
                    }
                    if (size != content) {
                        size = content
                        gl.source.setDefaultBufferSize(size.first, size.second)
                        display?.resize(size.first, size.second, density)
                    }
                    if (!attached) { attach(input); attached = true; judged = System.nanoTime(); blocked = 0 }
                    if (chosen != clarity) { chosen = clarity; pace.changed() }

                    val now = System.nanoTime()
                    val current = coder
                    // Also when drawing takes longer than a picture may: a full encoder would never take another one.
                    val early = now < next
                    val wait = if (early) minOf(next - now, 4_000_000) else 0
                    if (current == null) Thread.sleep(wait / 1_000_000) else current.drain(wait / 1000) { key, data ->
                        slots.values.forEach { s ->
                            if (key || s.synced) {
                                s.synced = s.offer(data)
                                if (s.synced) { count++; bytes += data.size }
                            }
                        }
                        slots.keys.forEach { it.wake() }
                    }
                    if (early) continue
                    val interval = 1_000_000_000L / chosen.fps
                    // Skip expired deadlines instead of sending a burst after a long frame.
                    next = maxOf(next + interval, now + interval / 2)
                    val ready = slots.values.count { it.free() }
                    if (ready < slots.size) blocked++
                    if (now - judged >= 600_000_000) {
                        val secs = (now - judged) / 1e9
                        var got = Double.MAX_VALUE
                        var sent = 0.0
                        for (s in slots.values) {
                            val total = s.delivered to s.offered
                            got = minOf(got, (total.first - s.counted.first) * 8 / secs)
                            sent = maxOf(sent, (total.second - s.counted.second) * 8 / secs)
                            s.counted = total
                        }
                        pace.update(chosen.bits, slots.values.maxOfOrNull { it.queue() } ?: 0, blocked, got, sent, interval / 1_000_000)
                        pace.resize(size.first, size.second, chosen)
                        current?.rate(pace.bits)
                        judged = now
                        blocked = 0
                    }
                    if (now - window >= 1_000_000_000) {
                        val secs = (now - window) / 1e9f
                        val n = maxOf(1, slots.size)
                        val shown = current?.let { Triple(it.size, (count / secs / n).roundToInt(), bytes * 8 / 1e6f / secs / n) }
                        Sandio.main.post { if (Share.host === this) stats = shown }
                        window = now; count = 0; bytes = 0
                    }
                    if (ready == 0) continue
                    val new = fresh.getAndSet(false)
                    if (new) { gl.source.updateTexImage(); have = true; moved = now; again = 4 }
                    if (!have) continue
                    val want = chosen.fit(size.first, size.second, pace.level)
                    val first = current == null || current.want != want || current.fps != chosen.fps
                    // Whole pictures are large. One slow viewer must not fill everyone's link with them.
                    val key = first || now - keyed > (if (slots.size > 1) 1_000_000_000 else 250_000_000) && slots.values.any { !it.synced && it.free() }
                    // Once it goes still, a few more make it sharp and push out what the encoder holds.
                    val rest = !new && again > 0 && now - moved > 60_000_000
                    if (!new && !key && !rest) continue
                    if (rest) { again--; moved = now }
                    if (first) {
                        coder?.close()
                        coder = null
                        pace.bits = minOf(pace.bits, chosen.bits)
                        coder = Coder(gl, want, chosen.fps, pace.bits)
                        // The encoder's first picture is a whole one.
                        slots.values.forEach { it.synced = false }
                    } else if (key) coder!!.key()
                    if (key) keyed = now
                    coder!!.draw(now)
                }
            } finally {
                coder?.close()
                display?.release()
                input.release()
                gl.close()
            }
        }

        /** What plays on the phone, without Sandio's own voices. Some apps don't allow it. */
        private fun listen() {
            var mic: AudioRecord? = null
            try {
                val packet = ByteArray(1 + 480 * 4)
                packet[0] = 6
                while (running) {
                    if (!sound || paused || slots.isEmpty()) {
                        mic?.release(); mic = null
                        Thread.sleep(100)
                        continue
                    }
                    val m = mic ?: open().also { mic = it; it.startRecording() }
                    var at = 1
                    while (at < packet.size) {
                        val n = m.read(packet, at, packet.size - at)
                        check(n > 0)
                        at += n
                    }
                    // A busy link drops sound instead of collecting it.
                    for (l in slots.keys) if (l.calm()) l.tell(packet.copyOf())
                }
            } catch (_: Exception) {
                if (running) Sandio.main.post { if (Share.host === this) { Share.hear(false); Sandio.notice = "The phone’s sound can’t be shared." } }
            } finally { mic?.release() }
        }
        @android.annotation.SuppressLint("MissingPermission") // A call already needs the microphone.
        private fun open() = AudioRecord.Builder()
            .setAudioFormat(AudioFormat.Builder().setSampleRate(48000).setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_IN_STEREO).build())
            .setBufferSizeInBytes(48000 * 4 / 5)
            .setAudioPlaybackCaptureConfig(
                AudioPlaybackCaptureConfiguration.Builder(projection).addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                    .addMatchingUsage(AudioAttributes.USAGE_GAME).addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                    .build()
            ).build()
    }

    /** One H.264 encoder at one size. */
    private class Coder(private val gl: Glass, val want: Pair<Int, Int>, val fps: Int, private var bits: Int) {
        val size: Pair<Int, Int>
        private val codec: MediaCodec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        private val surface: Surface
        private val target: EGLSurface
        private var head = ByteArray(0)
        private val info = MediaCodec.BufferInfo()

        init {
            val can = codec.codecInfo.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC)
            val video = can.videoCapabilities!!
            var (w, h) = want
            // A weaker encoder gets a smaller picture.
            for (i in 0 until 6) if (!video.isSizeSupported(w, h)) { w = w * 3 / 4 / 16 * 16; h = h * 3 / 4 / 16 * 16 }
            size = w to h
            val most = runCatching { video.getSupportedFrameRatesFor(w, h).upper.toInt() }.getOrDefault(30)
            val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                setInteger(MediaFormat.KEY_BIT_RATE, video.bitrateRange.clamp(bits))
                setInteger(MediaFormat.KEY_FRAME_RATE, minOf(fps, maxOf(most, 15)))
                // Whole pictures only when a viewer needs one.
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 3600)
                setInteger(MediaFormat.KEY_PRIORITY, 0)
                setInteger(MediaFormat.KEY_LATENCY, 1)
                setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
                setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709)
                setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED)
                setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
                if (can.encoderCapabilities.isBitrateModeSupported(MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR)) {
                    setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR)
                }
            }
            try {
                codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                surface = codec.createInputSurface()
                codec.start()
                target = gl.target(surface)
            } catch (e: Exception) { codec.release(); throw e }
        }

        fun rate(next: Int) {
            if (next == bits) return
            bits = next
            codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, next) })
        }
        fun key() = codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
        fun draw(time: Long) = gl.draw(target, size, time)

        /** Waits this long for the first one, in microseconds. */
        fun drain(wait: Long, take: (Boolean, ByteArray) -> Unit) {
            var left = wait
            while (true) {
                val i = codec.dequeueOutputBuffer(info, left)
                if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue
                if (i < 0) return
                left = 0
                val b = codec.getOutputBuffer(i)!!
                b.position(info.offset)
                val config = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
                val key = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                if (config) head = ByteArray(info.size).also { b.get(it) } else if (info.size > 0) {
                    val before = if (key) head else ByteArray(0)
                    val out = ByteBuffer.allocate(6 + before.size + info.size).order(ByteOrder.LITTLE_ENDIAN)
                        .put(2).put(if (key) 1 else 0).putShort(size.first.toShort()).putShort(size.second.toShort()).put(before)
                    b.get(out.array(), out.position(), info.size)
                    if (out.capacity() <= (4 shl 20) + 6) take(key, out.array())
                }
                codec.releaseOutputBuffer(i, false)
            }
        }

        fun close() {
            gl.drop(target)
            runCatching { codec.stop() }
            codec.release()
            surface.release()
        }
    }

    /** Draws the newest picture of the screen at another size. */
    private class Glass {
        private val display: EGLDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        private val config: EGLConfig
        private val context: EGLContext
        private val idle: EGLSurface
        private val program: Int
        private val texture: Int
        val source: SurfaceTexture
        private val turn = FloatArray(16)
        private val corners = floats(-1f, -1f, 1f, -1f, -1f, 1f, 1f, 1f)
        private val places = floats(0f, 0f, 1f, 0f, 0f, 1f, 1f, 1f)

        private fun floats(vararg f: Float) = ByteBuffer.allocateDirect(f.size * 4).order(ByteOrder.nativeOrder()).asFloatBuffer().put(f).apply { position(0) }

        init {
            val version = IntArray(2)
            check(EGL14.eglInitialize(display, version, 0, version, 1))
            val found = arrayOfNulls<EGLConfig>(1)
            val n = IntArray(1)
            check(EGL14.eglChooseConfig(display, intArrayOf(
                EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8, EGL14.EGL_BLUE_SIZE, 8, EGL14.EGL_ALPHA_SIZE, 8,
                EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT, EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT or EGL14.EGL_PBUFFER_BIT,
                EGLExt.EGL_RECORDABLE_ANDROID, 1, EGL14.EGL_NONE
            ), 0, found, 0, 1, n, 0) && n[0] > 0)
            config = found[0]!!
            context = EGL14.eglCreateContext(display, config, EGL14.EGL_NO_CONTEXT, intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE), 0)
            idle = EGL14.eglCreatePbufferSurface(display, config, intArrayOf(EGL14.EGL_WIDTH, 1, EGL14.EGL_HEIGHT, 1, EGL14.EGL_NONE), 0)
            check(EGL14.eglMakeCurrent(display, idle, idle, context))
            fun shader(kind: Int, text: String): Int {
                val s = GLES20.glCreateShader(kind)
                GLES20.glShaderSource(s, text)
                GLES20.glCompileShader(s)
                GLES20.glGetShaderiv(s, GLES20.GL_COMPILE_STATUS, n, 0)
                check(n[0] != 0) { GLES20.glGetShaderInfoLog(s) }
                return s
            }
            program = GLES20.glCreateProgram()
            GLES20.glAttachShader(program, shader(GLES20.GL_VERTEX_SHADER,
                "attribute vec4 p; attribute vec4 t; uniform mat4 m; varying vec2 v; void main() { gl_Position = p; v = (m * t).xy; }"))
            GLES20.glAttachShader(program, shader(GLES20.GL_FRAGMENT_SHADER,
                "#extension GL_OES_EGL_image_external : require\nprecision highp float; varying vec2 v; uniform samplerExternalOES s; void main() { gl_FragColor = texture2D(s, v); }"))
            GLES20.glLinkProgram(program)
            GLES20.glGetProgramiv(program, GLES20.GL_LINK_STATUS, n, 0)
            check(n[0] != 0)
            GLES20.glGenTextures(1, n, 0)
            texture = n[0]
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, texture)
            for ((name, value) in listOf(GLES20.GL_TEXTURE_MIN_FILTER to GLES20.GL_LINEAR, GLES20.GL_TEXTURE_MAG_FILTER to GLES20.GL_LINEAR,
                GLES20.GL_TEXTURE_WRAP_S to GLES20.GL_CLAMP_TO_EDGE, GLES20.GL_TEXTURE_WRAP_T to GLES20.GL_CLAMP_TO_EDGE)) {
                GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, name, value)
            }
            source = SurfaceTexture(texture)
        }

        fun target(s: Surface): EGLSurface =
            EGL14.eglCreateWindowSurface(display, config, s, intArrayOf(EGL14.EGL_NONE), 0).also { check(it != EGL14.EGL_NO_SURFACE) }
        fun drop(s: EGLSurface) {
            EGL14.eglMakeCurrent(display, idle, idle, context)
            EGL14.eglDestroySurface(display, s)
        }

        fun draw(s: EGLSurface, size: Pair<Int, Int>, time: Long) {
            check(EGL14.eglMakeCurrent(display, s, s, context))
            GLES20.glViewport(0, 0, size.first, size.second)
            GLES20.glUseProgram(program)
            source.getTransformMatrix(turn)
            GLES20.glUniformMatrix4fv(GLES20.glGetUniformLocation(program, "m"), 1, false, turn, 0)
            for ((name, data) in listOf("p" to corners, "t" to places)) {
                val at = GLES20.glGetAttribLocation(program, name)
                GLES20.glEnableVertexAttribArray(at)
                GLES20.glVertexAttribPointer(at, 2, GLES20.GL_FLOAT, false, 0, data)
            }
            GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)
            EGLExt.eglPresentationTimeANDROID(display, s, time)
            check(EGL14.eglSwapBuffers(display, s))
        }

        fun close() {
            source.release()
            EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
            EGL14.eglDestroySurface(display, idle)
            EGL14.eglDestroyContext(display, context)
            EGL14.eglReleaseThread()
            EGL14.eglTerminate(display)
        }
    }
}
