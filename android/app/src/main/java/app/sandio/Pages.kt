package app.sandio

import android.app.Activity
import android.content.Context
import android.content.pm.ActivityInfo
import android.graphics.ImageDecoder
import android.graphics.SurfaceTexture
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.view.Surface
import android.view.TextureView
import android.view.WindowManager
import android.widget.ImageView
import android.widget.MediaController
import android.widget.VideoView
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.io.File

/** Pinch to zoom and drag. Double tap goes back to the whole picture. */
@Composable
private fun Zoom(tap: () -> Unit, content: @Composable BoxScope.() -> Unit) {
    var scale by remember { mutableFloatStateOf(1f) }
    var shift by remember { mutableStateOf(Offset.Zero) }
    BoxWithConstraints(Modifier.fillMaxSize(), Alignment.Center) {
        val w = constraints.maxWidth
        val h = constraints.maxHeight
        val state = rememberTransformableState { zoom, pan, _ ->
            scale = (scale * zoom).coerceIn(1f, 6f)
            val x = w * (scale - 1) / 2
            val y = h * (scale - 1) / 2
            shift = Offset((shift.x + pan.x).coerceIn(-x, x), (shift.y + pan.y).coerceIn(-y, y))
        }
        Box(
            Modifier.fillMaxSize().transformable(state)
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { if (scale > 1f) { scale = 1f; shift = Offset.Zero } else scale = 2.5f }) { tap() } }
                .graphicsLayer { scaleX = scale; scaleY = scale; translationX = shift.x; translationY = shift.y },
            Alignment.Center, content = content
        )
    }
}

@Composable
private fun Fullscreen(awake: Boolean) {
    val activity = LocalContext.current as Activity
    DisposableEffect(Unit) {
        activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_FULL_SENSOR
        if (awake) activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }
}

@Composable
fun WatchPage(link: Link, close: () -> Unit) {
    BackHandler(onBack = close)
    Fullscreen(true)
    val live = Sandio.peers[link.peer]?.live == true
    LaunchedEffect(live) { if (!live) close() }
    var controls by remember { mutableStateOf(true) }
    var surface by remember { mutableStateOf<Surface?>(null) }
    var front by remember { mutableStateOf(true) }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner) {
        val seen = LifecycleEventObserver { _, e ->
            if (e == Lifecycle.Event.ON_START) front = true
            if (e == Lifecycle.Event.ON_STOP) front = false
        }
        owner.lifecycle.addObserver(seen)
        onDispose { owner.lifecycle.removeObserver(seen) }
    }
    // Watching only runs while there is something to draw on and someone to see it.
    DisposableEffect(surface, front, link) {
        val s = surface
        if (s != null && front) Screen.open(link, s)
        onDispose { if (Screen.watching === link) Screen.close() }
    }
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        Zoom({ controls = !controls }) {
            val size = Screen.size
            Box(if (size == null) Modifier.fillMaxSize() else Modifier.aspectRatio(size.first.toFloat() / size.second)) {
                AndroidView({ context ->
                    TextureView(context).apply {
                        surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                            override fun onSurfaceTextureAvailable(t: SurfaceTexture, w: Int, h: Int) { surface = Surface(t) }
                            override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) {}
                            override fun onSurfaceTextureUpdated(t: SurfaceTexture) {}
                            override fun onSurfaceTextureDestroyed(t: SurfaceTexture): Boolean {
                                if (Screen.watching === link) Screen.close()
                                surface = null
                                return true
                            }
                        }
                    }
                }, Modifier.fillMaxSize())
                Screen.picture?.let { p ->
                    val n = Screen.drawn
                    Image(remember(p, n) { p.asImageBitmap() }, null, Modifier.fillMaxSize())
                }
                Screen.pointer?.let { (x, y) ->
                    Canvas(Modifier.fillMaxSize()) {
                        val at = Offset(x * this.size.width, y * this.size.height)
                        drawCircle(Color.Black, 5.dp.toPx(), at)
                        drawCircle(Color.White, 3.5.dp.toPx(), at)
                    }
                }
            }
        }
        if (Screen.size == null || Screen.paused) Title(
            if (Screen.paused) "Paused" else "Waiting for the picture…", 17.sp, Modifier.align(Alignment.Center)
        )
        if (controls) Row(Modifier.fillMaxWidth().background(Color(0x99000000)).safeDrawingPadding().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
            Tap("close", "Stop watching", onClick = close)
            Title("${Sandio.room?.person(link.peer)?.name ?: "Someone"}’s screen", 15.sp, Modifier.weight(1f), lines = 1)
            Tap(if (Screen.muted) "silent" else "voice", if (Screen.muted) "Turn sound on" else "Turn sound off") { Screen.mute(!Screen.muted) }
        }
    }
}

@Composable
fun MediaPage(media: Media, author: String, close: () -> Unit) {
    BackHandler(onBack = close)
    Fullscreen(media.kind == Kind.Video)
    val app = LocalContext.current
    var progress by remember { mutableFloatStateOf(0f) }
    var file by remember { mutableStateOf<File?>(null) }
    var picture by remember { mutableStateOf<Drawable?>(null) }
    var failed by remember { mutableStateOf(false) }
    val room = remember { Sandio.active ?: "" }
    DisposableEffect(media.id) {
        val f = Fetcher(room, media) { Sandio.holders(author) }
        Sandio.work.execute {
            val got = runCatching { f.load(app.applicationContext) { p -> Sandio.main.post { progress = p } } }.getOrNull()
            val img = if (got == null || media.kind == Kind.Video) null else runCatching {
                ImageDecoder.decodeDrawable(ImageDecoder.createSource(got)) { d, info, _ ->
                    val scale = 2560f / maxOf(info.size.width, info.size.height)
                    if (scale < 1) d.setTargetSize(maxOf(1, (info.size.width * scale).toInt()), maxOf(1, (info.size.height * scale).toInt()))
                }
            }.getOrNull()
            Sandio.main.post {
                if (f.cancelled) return@post
                file = got
                picture = img
                failed = got == null || (img == null && media.kind != Kind.Video)
            }
        }
        onDispose { f.cancelled = true }
    }
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        val f = file
        when {
            failed -> Column(Modifier.align(Alignment.Center).padding(32.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
                Title("This can’t be opened now", 18.sp)
                Label("The file is on the sender’s device. Try again when they are online.")
            }
            picture != null -> Zoom({}) {
                AndroidView({ ImageView(it).apply { scaleType = ImageView.ScaleType.FIT_CENTER } }, Modifier.fillMaxSize()) {
                    it.setImageDrawable(picture)
                    (picture as? AnimatedImageDrawable)?.start()
                }
            }
            f != null && media.kind == Kind.Video -> AndroidView({ c ->
                VideoView(c).apply {
                    setMediaController(MediaController(c).also { it.setAnchorView(this) })
                    setOnErrorListener { _, _, _ -> failed = true; true }
                    setVideoPath(f.path)
                    start()
                }
            }, Modifier.align(Alignment.Center).safeDrawingPadding(), onRelease = { it.stopPlayback() })
            else -> Column(Modifier.align(Alignment.Center).width(220.dp), Arrangement.spacedBy(12.dp)) {
                Label("Getting ${pretty(media.size)}…", 14.sp, Ink)
                LinearProgressIndicator({ progress }, Modifier.fillMaxWidth(), Blue, Raised)
            }
        }
        Row(Modifier.fillMaxWidth().background(Color(0x99000000)).safeDrawingPadding().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
            Tap("close", "Close", onClick = close)
            Title(media.name, 15.sp, Modifier.weight(1f), lines = 1)
            if (f != null) Tap("download", "Save to Downloads") { save(app, media, f) }
        }
    }
}

private fun save(app: Context, media: Media, from: File) = Sandio.work.execute {
    val out = runCatching { Inbox.create(media.name, media.size) }.getOrNull()
    val ok = out != null && runCatching {
        from.inputStream().use { input ->
            val buf = ByteArray(1 shl 16)
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                out.append(if (n == buf.size) buf else buf.copyOf(n), 0)
            }
        }
        out.finish()
    }.isSuccess
    if (!ok) out?.cancel()
    Sandio.note(if (ok) "Saved in Downloads, in the Sandio folder." else "Couldn’t save it. Check your free space.")
}

@Composable
fun SettingsPage(close: () -> Unit) {
    BackHandler(onBack = close)
    var sure by remember { mutableStateOf(false) }
    var stored by remember { mutableLongStateOf(-1L) }
    var blocked by remember { mutableIntStateOf(Sandio.blockedCount) }
    LaunchedEffect(Unit) { Sandio.work.execute { val n = Shared.size(); Sandio.main.post { stored = n } } }
    Column(Modifier.fillMaxSize().background(Base).pointerInput(Unit) {}.safeDrawingPadding()) {
        Row(Modifier.padding(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Tap("close", "Close settings", onClick = close)
            Title("Settings", 19.sp)
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(20.dp, 8.dp), Arrangement.spacedBy(20.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Avatar(null, 56.dp)
                Column(Modifier.padding(start = 14.dp)) {
                    Title(Sandio.name, 19.sp)
                    Label("Change your name and picture on your PC.", 13.sp)
                }
            }
            Row(Modifier.clickable(role = Role.Switch) { Sandio.keepRunning(!Sandio.background) }, verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f).padding(end = 12.dp)) {
                    Title("Stay connected in the background")
                    Label("Needed for notifications, because Sandio has no server that could wake your phone. Uses some battery.", 13.sp)
                }
                Switch(Sandio.background, { Sandio.keepRunning(it) }, colors = SwitchDefaults.colors(checkedTrackColor = Blue, uncheckedTrackColor = Raised))
            }
            if (stored > 0) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Title("Pictures sent from this phone")
                Label("${pretty(stored)}. Friends get the full picture from here. If you clear them, only the small previews stay in chat.", 13.sp)
                Push("Clear") { Shared.clear(); stored = 0 }
            }
            if (blocked > 0) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Title("Blocked join requests")
                Label("$blocked blocked on this phone.", 13.sp)
                Push("Unblock all") { Sandio.unblockAll(); blocked = 0 }
            }
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Title("Unlink this phone")
                Label("Removes your rooms and messages from this phone. They stay on your PC.", 13.sp)
                Push(if (sure) "Unlink and erase?" else "Unlink", icon = "leave", color = if (sure) Red else Raised) {
                    if (sure) { close(); Sandio.unlink() } else sure = true
                }
            }
            Label("Sandio ${BuildConfig.VERSION_NAME}", 12.sp)
        }
    }
}
