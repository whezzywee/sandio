package app.sandio

import android.annotation.SuppressLint
import android.content.Context
import android.media.*
import android.os.Build
import android.os.PowerManager
import android.os.Process
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread

/** Mixes what people say. Packets are 20 ms of 16 kHz mono sound, the same as on the PC. */
class Mixer {
    private class Queue { val frames = ArrayDeque<ShortArray>(); var primed = false }
    private val queues = HashMap<String, Queue>()

    @Synchronized fun push(id: String, frame: ShortArray) {
        val q = queues.getOrPut(id) { Queue() }
        q.frames.addLast(frame)
        while (q.frames.size > 6) q.frames.removeFirst()
    }
    @Synchronized fun remove(id: String) { queues.remove(id) }
    @Synchronized fun clear() = queues.clear()
    /** Returns false when nobody is speaking. */
    @Synchronized fun mix(out: ShortArray): Boolean {
        val sum = IntArray(SAMPLES)
        var any = false
        for (q in queues.values) {
            if (q.frames.size >= 2) q.primed = true
            if (!q.primed) continue
            val f = q.frames.removeFirstOrNull()
            if (f == null) { q.primed = false; continue }
            any = true
            for (i in sum.indices) sum[i] += f[i]
        }
        for (i in out.indices) out[i] = sum[i].coerceIn(-32768, 32767).toShort()
        return any
    }

    companion object {
        const val SAMPLES = 320
        fun decode(p: ByteArray): ShortArray? {
            if (p.size != 1 + SAMPLES * 2 || p[0].toInt() != 1) return null
            val out = ShortArray(SAMPLES)
            ByteBuffer.wrap(p, 1, SAMPLES * 2).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer().get(out)
            return out
        }
        fun encode(f: ShortArray): ByteArray {
            val b = ByteBuffer.allocate(1 + SAMPLES * 2).order(ByteOrder.LITTLE_ENDIAN).put(1)
            f.forEach(b::putShort)
            return b.array()
        }
        fun loud(f: ShortArray) = kotlin.math.sqrt(f.sumOf { it.toDouble() * it } / f.size) > 700
    }
}

object Voice {
    private const val RATE = 16000
    private val mixer = Mixer()
    @Volatile var room: String? = null
        private set
    @Volatile var channel: String? = null
        private set
    @Volatile private var session: Session? = null
    // Compose reads these. The audio threads read the volatile copies.
    var muted by mutableStateOf(false)
        private set
    var deaf by mutableStateOf(false)
        private set
    var speaker by mutableStateOf(true)
        private set
    @Volatile private var quiet = false
    @Volatile private var deafened = false
    val silent get() = quiet || deafened

    /** How loud someone is for this phone only, 0 to 200 percent. By person, whatever device they use. */
    val levels = mutableStateMapOf<String, Int>()
    @Volatile private var gains = emptyMap<String, Int>()
    fun open(app: Context) {
        val all = app.getSharedPreferences("voice", Context.MODE_PRIVATE).all
        for ((k, v) in all) if (v is Int) levels[k] = v.coerceIn(0, 200)
        gains = levels.toMap()
    }
    fun level(app: Context, person: String, percent: Int) {
        val p = percent.coerceIn(0, 200)
        if (p == 100) levels.remove(person) else levels[person] = p
        gains = levels.toMap()
        app.getSharedPreferences("voice", Context.MODE_PRIVATE).edit().run { if (p == 100) remove(person) else putInt(person, p) }.apply()
    }

    fun receive(peer: String, data: ByteArray): Boolean? {
        val f = Mixer.decode(data) ?: return null
        val loud = Mixer.loud(f)
        val set = gains
        val gain = if (set.isEmpty()) 100 else set[Sandio.liveRoom?.person(peer)?.key ?: peer] ?: 100
        if (gain != 100) for (i in f.indices) f[i] = (f[i] * gain / 100).coerceIn(-32768, 32767).toShort()
        if (!deafened && gain > 0) mixer.push(peer, f)
        return loud
    }
    fun remove(peer: String) = mixer.remove(peer)

    /** Needs the microphone permission. Returns false when the phone's sound is not available. */
    fun join(app: Context, inRoom: String, to: String): Boolean {
        if (channel == to && room == inRoom) return true
        mixer.clear()
        if (session == null) {
            session = try { Session(app).also { it.start() } } catch (_: Exception) { return false }
        }
        room = inRoom
        channel = to
        return true
    }

    fun leave() {
        channel = null
        room = null
        session?.stop()
        session = null
        mixer.clear()
    }

    fun mute(on: Boolean) { muted = on; quiet = on }
    fun deafen(on: Boolean) { deaf = on; deafened = on; if (on) mixer.clear() }
    fun loud(on: Boolean) { speaker = on; session?.route() }

    private class Session(app: Context) {
        private val audio = app.getSystemService(AudioManager::class.java)
        private val wake = app.getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "sandio:voice")
        @Volatile private var running = true
        private lateinit var mic: AudioRecord
        private lateinit var out: AudioTrack
        private var echo: android.media.audiofx.AcousticEchoCanceler? = null
        private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(attributes())
            // Videos, music and games take this from us. People talk over them, and share them.
            .setOnAudioFocusChangeListener { }.build()
        // A phone call takes the microphone. Leave instead of listening in.
        private val calls = object : Runnable {
            override fun run() {
                if (!running) return
                if (audio.mode == AudioManager.MODE_IN_CALL) Sandio.leaveVoice("You took a phone call, so you left the voice channel.")
                else Sandio.main.postDelayed(this, 500)
            }
        }
        private val devices = object : AudioDeviceCallback() {
            override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>?) = route()
            override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>?) = route()
        }

        private fun attributes() = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()

        @SuppressLint("MissingPermission")
        fun start() {
            val size = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            check(size > 0)
            mic = AudioRecord(
                MediaRecorder.AudioSource.VOICE_COMMUNICATION, RATE, AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT, maxOf(size, Mixer.SAMPLES * 2 * 4)
            )
            if (mic.state != AudioRecord.STATE_INITIALIZED) { mic.release(); error("Microphone") }
            val format = AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build()
            val room = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT)
            out = try {
                AudioTrack.Builder().setAudioAttributes(attributes()).setAudioFormat(format)
                    .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                    .setBufferSizeInBytes(maxOf(room, Mixer.SAMPLES * 2 * 2)).build()
            } catch (e: Exception) { mic.release(); throw e }
            if (android.media.audiofx.AcousticEchoCanceler.isAvailable()) {
                echo = android.media.audiofx.AcousticEchoCanceler.create(mic.audioSessionId)?.apply { enabled = true }
            }
            audio.requestAudioFocus(focus)
            audio.mode = AudioManager.MODE_IN_COMMUNICATION
            audio.registerAudioDeviceCallback(devices, Sandio.main)
            route()
            wake.acquire(12 * 3600 * 1000L)
            mic.startRecording()
            out.play()
            Sandio.main.postDelayed(calls, 500)
            thread(name = "voice-in") { capture() }
            thread(name = "voice-out") { play() }
        }

        private fun capture() {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val frame = ShortArray(Mixer.SAMPLES)
            var loudAt = 0L
            var speaking = false
            while (running) {
                var n = 0
                while (n < frame.size && running) {
                    val r = mic.read(frame, n, frame.size - n)
                    if (r <= 0) {
                        if (running) Sandio.main.post { Sandio.leaveVoice("The microphone stopped working.") }
                        return finish()
                    }
                    n += r
                }
                val here = channel
                val now = System.nanoTime()
                if (!silent && here != null) {
                    val packet = Mixer.encode(frame)
                    for (link in Sandio.links.values) if (link.room == room && link.voiceChannel == here) link.voice(packet)
                    if (Mixer.loud(frame)) loudAt = now
                }
                val on = !silent && loudAt != 0L && now - loudAt < 350_000_000
                if (on != speaking) { speaking = on; Sandio.speaking(null, on) }
            }
            finish()
        }

        private fun finish() {
            Sandio.speaking(null, false)
            runCatching { mic.stop() }
            echo?.release()
            mic.release()
        }

        private fun play() {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val frame = ShortArray(Mixer.SAMPLES)
            // The blocking write keeps the pace. Silence is written too, so the delay never grows.
            while (running) {
                mixer.mix(frame)
                if (out.write(frame, 0, frame.size) < 0) break
            }
            runCatching { out.stop() }
            out.release()
        }

        fun route() {
            val headset = setOf(
                AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_USB_HEADSET,
                AudioDeviceInfo.TYPE_BLUETOOTH_SCO, 26 /* TYPE_BLE_HEADSET */
            )
            if (Build.VERSION.SDK_INT >= 31) {
                val all = audio.availableCommunicationDevices
                val pick = all.firstOrNull { it.type in headset }
                    ?: all.firstOrNull {
                        it.type == if (speaker) AudioDeviceInfo.TYPE_BUILTIN_SPEAKER else AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
                    }
                if (pick != null) audio.setCommunicationDevice(pick)
            } else {
                val plugged = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).any { it.type in headset }
                @Suppress("DEPRECATION")
                audio.isSpeakerphoneOn = speaker && !plugged
            }
        }

        fun stop() {
            running = false
            Sandio.main.removeCallbacks(calls)
            audio.unregisterAudioDeviceCallback(devices)
            if (Build.VERSION.SDK_INT >= 31) audio.clearCommunicationDevice()
            else @Suppress("DEPRECATION") { audio.isSpeakerphoneOn = false }
            audio.mode = AudioManager.MODE_NORMAL
            audio.abandonAudioFocusRequest(focus)
            if (wake.isHeld) wake.release()
        }
    }
}
