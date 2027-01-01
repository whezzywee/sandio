package app.sandio

import android.content.Context
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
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
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.io.File
import kotlinx.coroutines.delay

/** Pinch to zoom and drag. Double tap goes back to the whole picture. */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
private fun Zoom(tap: () -> Unit, grown: (Boolean) -> Unit = {}, content: @Composable BoxScope.() -> Unit) {
    var scale by remember { mutableFloatStateOf(1f) }
    LaunchedEffect(scale > 1f) { grown(scale > 1f) }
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
            Modifier.fillMaxSize().transformable(state, canPan = { scale > 1f })
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { if (scale > 1f) { scale = 1f; shift = Offset.Zero } else scale = 2.5f }) { tap() } }
                .graphicsLayer { scaleX = scale; scaleY = scale; translationX = shift.x; translationY = shift.y },
            Alignment.Center, content = content
        )
    }
}

@Composable
internal fun Fullscreen(awake: Boolean) {
    val activity = LocalActivity.current ?: return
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
        Zoom({ controls = !controls }, {}) {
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
        val name = who(link.peer)
        if (!Screen.started || Screen.paused) Column(Modifier.align(Alignment.Center), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally) {
            if (Screen.paused) Badge("lock", 72.dp) else Waves(180.dp, 72.dp) { Badge("screen", 72.dp) }
            Title(if (Screen.paused) "Sharing is paused" else "Connecting to $name’s screen…", 19.sp)
            Label(if (Screen.paused) "The picture returns by itself." else "The picture usually starts within a few seconds.", 14.sp)
        }
        LaunchedEffect(controls, Screen.started) { if (controls && Screen.started) { delay(4000); controls = false } }
        AnimatedVisibility(controls || !Screen.started, enter = fadeIn() + slideInVertically { -it }, exit = fadeOut() + slideOutVertically { -it }) {
            Row(
                Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color(0xcc000000), Color.Transparent))).safeDrawingPadding().padding(10.dp, 8.dp, 10.dp, 24.dp),
                Arrangement.spacedBy(10.dp), Alignment.CenterVertically
            ) {
                Tap("close", "Stop watching", fill = Panel, size = 44.dp, onClick = close)
                Column(Modifier.weight(1f)) {
                    Title("$name’s screen", 16.sp, lines = 1)
                    Label("Pinch to zoom, tap to hide this", 12.sp, lines = 1)
                }
                Tap(if (Screen.muted) "silent" else "voice", if (Screen.muted) "Turn sound on" else "Turn sound off", fill = if (Screen.muted) Muted else Panel, size = 44.dp) { Screen.mute(!Screen.muted) }
            }
        }
    }
}

/** Someone's picture, as large as the screen. */
@Composable
fun Portrait(id: String?, name: String, change: (() -> Unit)? = null, close: () -> Unit) = Dialog(close, DialogProperties(usePlatformDefaultWidth = false)) {
    Column(
        Modifier.fillMaxSize().background(Color(0xf20c0c11)).clickable(remember { MutableInteractionSource() }, null, onClick = close).safeDrawingPadding().padding(28.dp),
        Arrangement.spacedBy(22.dp, Alignment.CenterVertically), Alignment.CenterHorizontally
    ) {
        BoxWithConstraints(contentAlignment = Alignment.Center) {
            // Speaking is what makes a GIF face move everywhere else.
            val size = minOf(maxWidth, 340.dp)
            val key = if (id == null || Sandio.room?.me == id) "me" else id
            val film = Sandio.films[key]?.let { f -> remember(f) { runCatching { drawable(f) }.getOrNull() } }
            if (film != null) Moving(film, Modifier.size(size).clip(CircleShape)) else Avatar(id, size)
        }
        Title(name, 24.sp, lines = 1)
        if (change != null) Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if ("me" in Sandio.avatars) Push("Remove", icon = "trash") { Sandio.changePicture("avatar", ""); close() }
            Push("Change", icon = "image", color = Accent) { close(); change() }
        }
    }
}

/** Every picture of the channel. Swipe sideways for the next one, down to close. */
@Composable
fun Viewer(first: Media, close: () -> Unit) {
    BackHandler(onBack = close)
    val at = remember { (Sandio.active ?: "") to (Sandio.channel ?: "") }
    val lines = remember { Sandio.feeds[at]?.lines.orEmpty().filter { it.media != null && !it.deleted && it.sending == null } }
    val start = lines.indexOfFirst { it.media?.id == first.id }
    if (start < 0) return LaunchedEffect(Unit) { close() }
    val pager = rememberPagerState(start) { lines.size }
    val m = lines[pager.currentPage]
    val app = LocalContext.current
    var files by remember { mutableStateOf(mapOf<String, File>()) }
    var controls by remember { mutableStateOf(true) }
    var zoomed by remember { mutableStateOf(false) }
    var pull by remember { mutableFloatStateOf(0f) }
    val shown by animateFloatAsState(pull, if (pull == 0f) spring(0.7f, 500f) else snap(), label = "pull")
    Fullscreen(m.media!!.kind == Kind.Video)
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = (1f - kotlin.math.abs(shown) / 1400f).coerceIn(0.3f, 1f)))) {
        HorizontalPager(
            pager, Modifier.fillMaxSize().graphicsLayer { translationY = shown; val k = 1f - kotlin.math.abs(shown) / 4000f; scaleX = k; scaleY = k }
                .draggable(rememberDraggableState { pull += it }, Orientation.Vertical, !zoomed, onDragStopped = { if (kotlin.math.abs(pull) > 260f) close() else pull = 0f }),
            pageSpacing = 16.dp, userScrollEnabled = !zoomed, key = { lines[it].id }
        ) { i ->
            val line = lines[i]
            MediaView(at.first, line.media!!, line.author, i == pager.settledPage, { controls = !controls }, { zoomed = it }) { files = files + (line.id to it) }
        }
        AnimatedVisibility(controls && pull == 0f, enter = fadeIn(), exit = fadeOut()) {
            Row(
                Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color(0xcc000000), Color.Transparent))).safeDrawingPadding().padding(10.dp, 8.dp, 10.dp, 28.dp),
                Arrangement.spacedBy(11.dp), Alignment.CenterVertically
            ) {
                Tap("close", "Close", fill = Panel, size = 44.dp, onClick = close)
                Avatar(m.author, 36.dp)
                Column(Modifier.weight(1f)) {
                    Title(Sandio.room?.members?.firstOrNull { it.key == m.author }?.name ?: m.name, 15.sp, lines = 1)
                    Label("${short(m.ts)} · ${pretty(m.media.size)}", 12.sp, lines = 1)
                }
                files[m.id]?.let { f -> Tap("download", "Save to Downloads", fill = Panel, size = 44.dp) { save(app, m.media, f) } }
            }
        }
        if (lines.size > 1) AnimatedVisibility(controls && pull == 0f, Modifier.align(Alignment.BottomCenter), enter = fadeIn(), exit = fadeOut()) {
            Label("${pager.currentPage + 1} of ${lines.size}", 13.sp, Ink, Modifier.safeDrawingPadding().padding(bottom = if (m.media.kind == Kind.Video) 110.dp else 18.dp).background(Color(0xaa0c0c11), CircleShape).padding(14.dp, 6.dp))
        }
    }
}

@Composable
internal fun MediaView(
    room: String, media: Media, author: String, active: Boolean, tap: () -> Unit,
    grown: (Boolean) -> Unit = {}, source: VaultReader? = null, preview: Bitmap? = null, got: (File) -> Unit = {}
) {
    val app = LocalContext.current
    var progress by remember { mutableFloatStateOf(0f) }
    var file by remember { mutableStateOf<File?>(null) }
    var picture by remember { mutableStateOf<Drawable?>(null) }
    var failed by remember { mutableStateOf(false) }
    val stream = source != null && media.kind == Kind.Video
    DisposableEffect(media.id, source) {
        val f = if (source == null) Fetcher(room, media) { Sandio.holders(author) } else null
        val task = if (stream) null else Sandio.work.submit {
            fun report(p: Float) { Sandio.main.post { progress = p } }
            val data = runCatching { f?.load(app.applicationContext, ::report) }.getOrNull()
            val img = if (media.kind == Kind.Video) null else runCatching {
                val encoded = if (source != null) streamPicture(source, ::report)
                    else ImageDecoder.createSource(requireNotNull(data))
                ImageDecoder.decodeDrawable(encoded) { d, info, _ ->
                    if (source != null) checkPicture(info)
                    val scale = 2560f / maxOf(info.size.width, info.size.height)
                    if (scale < 1) d.setTargetSize(maxOf(1, (info.size.width * scale).toInt()), maxOf(1, (info.size.height * scale).toInt()))
                }
            }.getOrNull()
            Sandio.main.post {
                if (f?.cancelled == true) return@post
                file = data
                if (data != null) got(data)
                picture = img
                failed = if (media.kind == Kind.Video) data == null else img == null
            }
        }
        onDispose { f?.cancelled = true; task?.cancel(true) }
    }
    val before = preview ?: Stills.ready["$room-${media.id}"] ?: remember(media.id) { if (media.poster.isEmpty()) null else previewOf(media.poster, 320) }
    Box(Modifier.fillMaxSize()) {
        val f = file
        val still = @Composable {
            if (before != null) Image(remember(before) { before.asImageBitmap() }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        }
        when {
            picture != null -> Zoom(tap, grown) {
                AndroidView({ ImageView(it).apply { scaleType = ImageView.ScaleType.FIT_CENTER } }, Modifier.fillMaxSize()) {
                    it.setImageDrawable(picture)
                    (picture as? AnimatedImageDrawable)?.start()
                }
            }
            stream && active && !failed -> StreamVideo(source, tap) { failed = true }
            f != null && media.kind == Kind.Video && active && !failed -> AndroidView({ c ->
                VideoView(c).apply {
                    setMediaController(MediaController(c).also { it.setAnchorView(this) })
                    setOnErrorListener { _, _, _ -> failed = true; true }
                    setVideoPath(f.path)
                    start()
                }
            }, Modifier.align(Alignment.Center).safeDrawingPadding(), onRelease = { it.stopPlayback() })
            else -> {
                Box(Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, null, onClick = tap)) { still() }
                Row(
                    Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(24.dp, 64.dp).background(Color(0xdd14141b), RoundedCornerShape(24.dp)).padding(18.dp, 12.dp),
                    Arrangement.spacedBy(11.dp), Alignment.CenterVertically
                ) {
                    if (failed && source != null) Label("Couldn’t open this file. Try again when someone with a copy is online, or save it to your phone.", 14.sp, Ink)
                    else if (failed) Label("The full ${if (media.kind == Kind.Video) "video" else "picture"} is on the sender’s device. Try again when they’re online.", 14.sp, Ink)
                    else {
                        CircularProgressIndicator({ progress }, Modifier.size(20.dp), Accent, 2.5.dp, Raised)
                        Label("Getting the full ${if (media.kind == Kind.Video) "video" else "picture"}, ${pretty(media.size)}", 14.sp, Ink)
                    }
                }
            }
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

/** One choice: the whole row turns it on and off. */
@Composable
private fun Option(icon: String, name: String, hint: String, on: Boolean, change: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().press(RoundedCornerShape(20.dp), Side) { change(!on) }.padding(14.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically
) {
    Badge(icon)
    Column(Modifier.weight(1f)) {
        Title(name, 16.sp)
        Label(hint, 13.sp)
    }
    Switch(on, change, colors = SwitchDefaults.colors(checkedTrackColor = Accent, checkedThumbColor = Dark, uncheckedTrackColor = Raised, uncheckedThumbColor = Ink, uncheckedBorderColor = Raised))
}

@Composable
private fun Info(icon: String, name: String, hint: String, action: String, color: Color = Raised, click: () -> Unit) = Column(
    Modifier.fillMaxWidth().background(Side, RoundedCornerShape(20.dp)).padding(14.dp), Arrangement.spacedBy(12.dp)
) {
    Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
        Badge(icon)
        Column(Modifier.weight(1f)) {
            Title(name, 16.sp)
            Label(hint, 13.sp)
        }
    }
    Push(action, Modifier.fillMaxWidth(), color = color, onClick = click)
}

@Composable
fun You(signIn: () -> Unit) {
    var sure by remember { mutableStateOf(false) }
    var stored by remember { mutableLongStateOf(-1L) }
    var blocked by remember { mutableIntStateOf(Sandio.blockedCount) }
    LaunchedEffect(Unit) { Sandio.work.execute { val n = Shared.size(); Sandio.main.post { stored = n } } }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        Box {
            val pick = rememberPicture(null)
            var large by remember { mutableStateOf(false) }
            Cover(null, Modifier.fillMaxWidth().height(210.dp))
            Box(Modifier.matchParentSize().background(Brush.verticalGradient(0.55f to Color.Transparent, 1f to Base)))
            Row(Modifier.align(Alignment.TopEnd).statusBarsPadding().padding(10.dp), Arrangement.spacedBy(8.dp)) {
                if ("me" in Sandio.covers) Tap("trash", "Remove your banner", fill = Base.copy(alpha = 0.6f), size = 44.dp) { Sandio.changePicture("cover", "") }
                Tap("image", "Change your banner", fill = Base.copy(alpha = 0.6f), size = 44.dp) { pick("cover") }
            }
            Box(Modifier.padding(start = 18.dp, top = 142.dp).background(Base, CircleShape).padding(6.dp)) {
                Avatar(null, 96.dp, Sandio.talking, modifier = Modifier.clickable(onClickLabel = "Look at your picture") { large = true })
                Box(Modifier.align(Alignment.BottomEnd).background(Accent, CircleShape).border(4.dp, Base, CircleShape).clip(CircleShape).clickable(onClickLabel = "Change your picture") { pick("avatar") }.padding(9.dp)) { Sym("pencil", 15.dp, Dark) }
            }
            if (large) Portrait(null, Sandio.name, { pick("avatar") }) { large = false }
        }
        Column(Modifier.padding(16.dp, 8.dp).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)), Arrangement.spacedBy(10.dp)) {
            Column(Modifier.padding(8.dp, 0.dp, 8.dp, 8.dp)) {
                Title(Sandio.name, 28.sp, lines = 1)
                if (!Sandio.primary) Label("Change your name on your main device.", 14.sp)
            }
            if (Sandio.primary) Account(signIn)
            Option("wifi", "Stay connected", "For notifications while Sandio is closed. There’s no server that could wake your phone, so it uses some battery.", Sandio.background) { Sandio.keepRunning(it) }
            if (stored > 0) Info("image", "Pictures you sent", "${pretty(stored)} on this phone. Friends get the full picture from here. If you clear them, new friends only see small previews.", "Clear") { Shared.clear(); stored = 0 }
            if (blocked > 0) Info("lock", "Blocked join requests", "$blocked blocked on this phone.", "Unblock all") { Sandio.unblockAll(); blocked = 0 }
            if (!Sandio.primary) Info("leave", "Unlink this phone", "Removes your rooms and messages from this phone. They stay on your PC.", if (sure) "Unlink and erase?" else "Unlink", if (sure) Red else Raised) {
                if (sure) Sandio.unlink() else sure = true
            }
            Label("Sandio ${BuildConfig.VERSION_NAME}", 12.sp, modifier = Modifier.padding(8.dp))
        }
    }
}
