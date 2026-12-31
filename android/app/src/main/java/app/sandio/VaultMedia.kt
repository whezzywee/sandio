package app.sandio

import android.graphics.ImageDecoder
import android.graphics.SurfaceTexture
import android.media.MediaDataSource
import android.media.MediaPlayer
import android.os.Handler
import android.os.HandlerThread
import android.view.Surface
import android.view.TextureView
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Slider
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.nio.channels.FileChannel

private fun reader(engine: Engine, room: String, media: Media): VaultReader {
    lateinit var reader: VaultReader
    reader = VaultReader(media.size) { at, n ->
        check(!Thread.currentThread().isInterrupted)
        val request = vaultCommand(room, "read").put("id", media.id).put("offset", at).put("length", n)
        engine.request(request) { reader.pending = it }.getString("data")
    }
    return reader
}

// ImageDecoder needs the encoded picture for the lifetime of an animation.
// An unlinked mapping keeps it off the Java heap and leaves no saved copy.
internal fun streamPicture(source: VaultReader, progress: (Float) -> Unit): ImageDecoder.Source {
    val dir = Sandio.app.cacheDir
    require(source.size <= 64L shl 20 && dir.usableSpace > source.size + (64L shl 20))
    val file = File.createTempFile("view", null, dir)
    try {
        RandomAccessFile(file, "rw").use { out ->
            check(file.delete())
            val bytes = ByteArray(256 * 1024)
            var at = 0L
            while (at < source.size) {
                val n = source.readAt(at, bytes, 0, bytes.size)
                check(n > 0)
                out.write(bytes, 0, n)
                at += n
                progress(at.toFloat() / source.size)
            }
            val data = out.channel.map(FileChannel.MapMode.READ_ONLY, 0, source.size)
            return ImageDecoder.createSource(data)
        }
    } finally {
        file.delete()
    }
}

private class Movie(private val reader: VaultReader) : MediaDataSource() {
    @Volatile private var closed = false
    override fun getSize() = reader.size
    override fun close() {
        closed = true
        reader.cancel()
    }

    override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        if (closed) return -1
        return try {
            reader.readRange(position, buffer, offset, size)
        } catch (e: Exception) {
            throw IOException("Couldn’t read the video", e)
        }
    }
}

@Composable
fun VaultViewer(at: Folder, item: VaultItem, close: () -> Unit) {
    BackHandler(onBack = close)
    Fullscreen(item.media == Kind.Video)
    var controls by remember { mutableStateOf(true) }
    val engine = Sandio.engine.takeIf { Sandio.connected }
    val job = Vaults.jobs[at.room to item.id]
    Box(Modifier.fillMaxSize().background(Color.Black).pointerInput(Unit) {}, Alignment.Center) {
        if (engine != null) key(engine, item.name) {
            val media = Media(item.id, item.name, item.size, "")
            val source = remember { reader(engine, at.room, media) }
            val before = if (media.kind == Kind.Video) null else rememberThumb(at.room, item, engine)
            MediaView(at.room, media, item.author, true, { controls = !controls }, source = source, preview = before)
        } else Label("Reconnecting…")
        if (controls || engine == null) Row(
            Modifier.align(Alignment.TopCenter).fillMaxWidth().background(Color.Black.copy(alpha = 0.7f))
                .safeDrawingPadding().padding(8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically
        ) {
            Tap("close", "Close", onClick = close)
            Column(Modifier.weight(1f)) {
                Title(item.name, 16.sp, lines = 1)
                Label(if (job != null) "Saving ${(job.progress * 100).toInt()}%" else pretty(item.size), 12.sp, lines = 1)
            }
            when {
                job != null -> Tap("stop", "Stop saving") { Vaults.stop(at.room, item.id) }
                item.path != null -> Sym("check", 22.dp, Green)
                engine != null -> Tap("download", "Save to this phone") { Vaults.save(at, item) }
            }
        }
    }
}

// Setting a media source and releasing it can both wait for a remote read.
private class Playback(val movie: MediaDataSource, private val failed: () -> Unit) {
    private val thread = HandlerThread("vault-video").apply { start() }
    private val handler = Handler(thread.looper)
    private lateinit var player: MediaPlayer
    private var ready = false
    private var paused = false
    @Volatile private var closed = false
    var ratio by mutableFloatStateOf(16f / 9)
    var duration by mutableIntStateOf(0)
    var position by mutableIntStateOf(0)
    var playing by mutableStateOf(false)

    private fun post(action: () -> Unit) {
        handler.post {
            if (!closed) runCatching(action).onFailure { error() }
        }
    }

    private fun error() {
        Sandio.main.post { if (!closed) failed() }
    }

    fun start(surface: Surface) = post {
        player = MediaPlayer()
        player.setOnErrorListener { _, _, _ -> error(); true }
        player.setOnPreparedListener {
            if (closed) return@setOnPreparedListener
            post {
                val w = it.videoWidth
                val h = it.videoHeight
                val length = it.duration
                require(w in 1..8192 && h in 1..8192 && length > 0)
                ready = true
                if (!paused) it.start()
                Sandio.main.post { ratio = w.toFloat() / h; duration = length }
                tick()
            }
        }
        player.setSurface(surface)
        player.setDataSource(movie)
        player.prepareAsync()
    }

    private fun tick() {
        if (closed) return
        post {
            val at = player.currentPosition.coerceAtLeast(0)
            val on = player.isPlaying
            Sandio.main.post { position = at; playing = on }
            handler.postDelayed(::tick, 300)
        }
    }

    fun pause() = post {
        paused = true
        if (ready && player.isPlaying) player.pause()
    }
    fun toggle() = post { if (ready) { if (player.isPlaying) player.pause() else player.start() } }
    fun seek(ms: Int) = post { if (ready) player.seekTo(ms.toLong(), MediaPlayer.SEEK_CLOSEST_SYNC) }

    fun close() {
        closed = true
        movie.close()
        handler.post {
            if (::player.isInitialized) player.release()
            thread.quitSafely()
        }
    }
}

@Composable
internal fun StreamVideo(source: VaultReader, tap: () -> Unit, failed: () -> Unit) {
    var surface by remember { mutableStateOf<Surface?>(null) }
    var playback by remember { mutableStateOf<Playback?>(null) }
    var controls by remember { mutableStateOf(true) }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(surface, owner) {
        val target = surface
        val player = target?.let { Playback(Movie(source), failed).also { it.start(target) } }
        playback = player
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) player?.pause() }
        owner.lifecycle.addObserver(observer)
        onDispose {
            owner.lifecycle.removeObserver(observer)
            player?.close()
            target?.release()
        }
    }
    val p = playback
    Box(Modifier.fillMaxSize().clickable { controls = !controls; tap() }, Alignment.Center) {
        AndroidView({ context ->
            TextureView(context).apply {
                surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                    override fun onSurfaceTextureAvailable(t: SurfaceTexture, w: Int, h: Int) { surface = Surface(t) }
                    override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) {}
                    override fun onSurfaceTextureUpdated(t: SurfaceTexture) {}
                    override fun onSurfaceTextureDestroyed(t: SurfaceTexture): Boolean { surface = null; return true }
                }
            }
        }, Modifier.aspectRatio(p?.ratio ?: 16f / 9))
        if (p == null || p.duration == 0) Spin(34.dp)
        else if (controls) Row(
            Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(12.dp)
                .background(Panel.copy(alpha = 0.9f), RoundedCornerShape(22.dp)).padding(horizontal = 8.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically
        ) {
            var drag by remember(p) { mutableStateOf<Float?>(null) }
            Tap(if (p.playing) "pause" else "play", if (p.playing) "Pause" else "Play") { p.toggle() }
            val ms = drag ?: p.position.toFloat()
            Label(clock(ms.toLong() / 1000), 12.sp)
            Slider(ms, { drag = it }, Modifier.weight(1f), valueRange = 0f..p.duration.toFloat(),
                onValueChangeFinished = { drag?.let { p.seek(it.toInt()) }; drag = null })
            Label(clock(p.duration / 1000L), 12.sp)
        }
    }
}
