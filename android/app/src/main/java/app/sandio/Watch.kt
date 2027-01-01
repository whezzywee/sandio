package app.sandio

import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.SurfaceTexture
import android.view.Surface
import android.view.TextureView
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.delay
import org.json.JSONObject

/** Where the picture is inside its space, and how far it is zoomed in. */
class Zooming {
    var scale by mutableFloatStateOf(1f)
        private set
    var shift by mutableStateOf(Offset.Zero)
        private set
    var space = IntSize.Zero
    var aspect = 16f / 9

    val picture: Pair<Float, Float> get() {
        val (w, h) = space.width.toFloat() to space.height.toFloat()
        return if (w <= 0 || h <= 0) 1f to 1f else if (w / h > aspect) h * aspect to h else w to w / aspect
    }
    /** What lies under the fingers stays under them. */
    fun change(at: Offset, factor: Float, pan: Offset) {
        val next = (scale * factor).coerceIn(1f, 8f)
        val from = at - Offset(space.width / 2f, space.height / 2f)
        val moved = from - (from - shift) * (next / scale) + pan
        scale = next
        val (w, h) = picture
        val x = ((w * next - space.width) / 2).coerceAtLeast(0f)
        val y = ((h * next - space.height) / 2).coerceAtLeast(0f)
        shift = Offset(moved.x.coerceIn(-x, x), moved.y.coerceIn(-y, y))
    }
    fun reset() { scale = 1f; shift = Offset.Zero }

    /** From a place in the space to 0..1 on the picture. Null outside it. */
    fun place(at: Offset): Offset? {
        val (w, h) = picture
        val p = (at - Offset(space.width / 2f, space.height / 2f) - shift) / scale
        val x = p.x / w + 0.5f
        val y = p.y / h + 0.5f
        return if (x in 0f..1f && y in 0f..1f) Offset(x, y) else null
    }
}

/**
 * Two fingers zoom and move the picture. One finger moves it while it is zoomed in, or works the other PC:
 * a tap clicks, holding is a right click, holding and then moving drags, and moving turns the wheel.
 */
private fun Modifier.touches(z: Zooming, control: Boolean, tap: () -> Unit, buzz: () -> Unit) = pointerInput(control) {
    var tapped = 0L
    var where = Offset.Zero
    val notch = 26.dp.toPx()
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        var last = down.position
        var moved = false
        var many = false
        var held = false
        var dragging = false
        var wheel = 0f
        fun point(at: Offset) = z.place(at)?.also { Screen.move(it.x, it.y) } != null
        while (true) {
            val waits = control && !moved && !many && !held
            val e = if (waits) withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) { awaitPointerEvent() } else awaitPointerEvent()
            if (e == null) { held = true; buzz(); continue }
            val fingers = e.changes.filter { it.pressed }
            if (fingers.isEmpty()) { e.changes.forEach { it.consume() }; break }
            if (fingers.size > 1) {
                if (dragging) { Screen.button(1, false); dragging = false }
                many = true
                z.change(e.calculateCentroid(), e.calculateZoom(), e.calculatePan())
            } else if (!many) {
                val now = fingers[0].position
                if (!moved && (now - down.position).getDistance() > viewConfiguration.touchSlop) {
                    moved = true
                    if (control && point(down.position) && held) { Screen.button(1, true); dragging = true }
                }
                if (moved) {
                    if (dragging) point(now)
                    else if (!control) z.change(now, 1f, now - last)
                    else if (!held) {
                        wheel += now.y - last.y
                        while (kotlin.math.abs(wheel) >= notch) { Screen.wheel(wheel > 0); wheel -= if (wheel > 0) notch else -notch }
                    }
                }
                last = now
            }
            e.changes.forEach { it.consume() }
        }
        if (dragging) Screen.button(1, false)
        else if (!moved && !many) {
            if (control) {
                if (point(down.position)) { val b = if (held) 3 else 1; Screen.button(b, true); Screen.button(b, false) }
            } else if (down.uptimeMillis - tapped < 300 && (down.position - where).getDistance() < 48.dp.toPx()) {
                tapped = 0
                if (z.scale > 1.01f) z.reset() else z.change(down.position, 2.5f, Offset.Zero)
                tap()
            } else {
                tapped = down.uptimeMillis
                where = down.position
                tap()
            }
        }
    }
}

/** What changed at the end of a text: how many characters to take away, and what to add. */
internal fun typed(before: String, after: String): Pair<Int, String> {
    var same = before.commonPrefixWith(after).length
    if (same > 0 && before[same - 1].isHighSurrogate()) same--
    return before.codePointCount(same, before.length) to after.substring(same)
}

/**
 * Typing for the other PC. The field keeps what was typed, because a fast keyboard sends the next letter before it
 * notices an emptied field. The marks in front are there so that a deletion can always be seen.
 */
@Composable
private fun Typing(close: () -> Unit) {
    val marks = "\u200b".repeat(64)
    val empty = TextFieldValue(marks, TextRange(marks.length))
    var value by remember { mutableStateOf(empty) }
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(Unit) { focus.requestFocus(); delay(60); keyboard?.show() }
    DisposableEffect(Unit) { onDispose { keyboard?.hide() } }
    BackHandler(onBack = close)
    Column(Modifier.fillMaxWidth().background(Color(0xee14141b))) {
        BasicTextField(
            value, { next ->
                val (gone, more) = typed(value.text, next.text)
                repeat(gone) { Screen.key(8) }
                more.codePoints().forEach { c -> if (c == '\n'.code) Screen.key(13) else Screen.type(c) }
                value = if (next.text.length in 16..600) next.copy(selection = TextRange(next.text.length)) else empty
            }, Modifier.size(1.dp).focusRequester(focus),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions(onSend = { Screen.key(13) })
        )
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(10.dp, 8.dp), Arrangement.spacedBy(7.dp)) {
            val keys = listOf(
                "Tab" to { Screen.key(9) }, "←" to { Screen.key(37) }, "↑" to { Screen.key(38) }, "↓" to { Screen.key(40) }, "→" to { Screen.key(39) },
                "Copy" to { Screen.key(67, true) }, "Paste" to { Screen.key(86, true) }, "Undo" to { Screen.key(90, true) }, "Select all" to { Screen.key(65, true) },
                "Del" to { Screen.key(46) }, "Home" to { Screen.key(36) }, "End" to { Screen.key(35) }
            )
            for ((name, act) in keys) Box(Modifier.press(RoundedCornerShape(12.dp), Raised) { act() }.padding(15.dp, 10.dp)) { Title(name, 14.sp) }
        }
    }
}

/**
 * Someone's screen. Upright, the room's chat continues below it. Sideways or in full screen there is only the picture.
 * Everything stays in one place of the layout, because moving the surface would start the picture over.
 */
@Composable
fun WatchPage(link: Link, room: Room?, close: () -> Unit) {
    val activity = LocalActivity.current ?: return
    val live = Sandio.peers[link.peer]?.live == true
    LaunchedEffect(live) { if (!live) close() }
    var full by remember { mutableStateOf(false) }
    var controls by remember { mutableStateOf(true) }
    var typing by remember { mutableStateOf(false) }
    var look by remember { mutableStateOf<Media?>(null) }
    val zoom = remember { Zooming() }
    val small = Screen.small
    val sideways = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    val only = full || sideways || small
    val size = Screen.size
    val upright = size != null && size.first < size.second
    LaunchedEffect(size, only) { zoom.aspect = if (size == null) 16f / 9 else size.first.toFloat() / size.second; zoom.reset() }
    LaunchedEffect(full, upright) {
        activity.requestedOrientation = if (!full) ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            else if (upright) ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT else ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
    }
    DisposableEffect(Unit) {
        activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }
    DisposableEffect(only) {
        val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        if (only) {
            bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            bars.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { bars.show(WindowInsetsCompat.Type.systemBars()) }
    }
    val control = Screen.control != null
    LaunchedEffect(control) { if (!control) typing = false }
    BackHandler { if (full) full = false else close() }

    val name = who(link.peer)
    val sound: @Composable (Color) -> Unit = { fill ->
        Tap(if (Screen.muted) "silent" else "voice", if (Screen.muted) "Turn sound on" else "Turn sound off", fill = if (Screen.muted) Muted else fill, size = 44.dp) { Screen.mute(!Screen.muted) }
    }
    val keys: @Composable (Color) -> Unit = { fill ->
        if (control) Tap("keyboard", "Keyboard", fill = if (typing) Accent else fill, size = 44.dp) { typing = !typing }
    }
    BoxWithConstraints(Modifier.fillMaxSize().background(if (only) Color.Black else Base).pointerInput(Unit) {}.then(if (only) Modifier else Modifier.statusBarsPadding())) {
        val head = if (only) 0.dp else 60.dp
        val tall = if (only) maxHeight else minOf(maxWidth / zoom.aspect, maxHeight * 0.55f).coerceAtLeast(150.dp)
        Box(Modifier.padding(top = head).fillMaxWidth().height(tall).background(Color.Black).clipToBounds()) {
            Picture(link, zoom, control && !small, { controls = !controls })
            if (!Screen.started || Screen.paused) Column(Modifier.align(Alignment.Center).padding(12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
                if (Screen.paused) Badge("lock", 54.dp) else Waves(110.dp, 54.dp) { Badge("screen", 54.dp) }
                if (!small) {
                    Title(if (Screen.paused) "Sharing is paused" else "Connecting to $name’s screen…", 17.sp)
                    Label(if (Screen.paused) "The picture returns by itself." else "The picture usually starts within a few seconds.", 13.sp)
                }
            }
        }
        if (small) return@BoxWithConstraints
        var hint by remember { mutableStateOf(false) }
        LaunchedEffect(control) { hint = control; if (control) { delay(7000); hint = false } }
        AnimatedVisibility(hint, Modifier.align(Alignment.TopCenter).padding(top = head + tall.coerceAtMost(maxHeight) - if (only) 130.dp else 92.dp), enter = fadeIn(), exit = fadeOut()) {
            Row(Modifier.padding(16.dp).background(Color(0xee14141b), RoundedCornerShape(18.dp)).padding(14.dp, 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                Sym("mouse", 18.dp, Sand)
                Label("You can control this screen. Tap to click, hold for a right click, move to scroll.", 13.sp, Ink, Modifier.widthIn(max = 420.dp))
            }
        }
        if (only) {
            LaunchedEffect(controls, Screen.started, control) { if (controls && Screen.started && !control) { delay(3500); controls = false } }
            AnimatedVisibility(controls || control || !Screen.started, enter = fadeIn(), exit = fadeOut()) {
                Row(
                    Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color(0xb0000000), Color.Transparent))).safeDrawingPadding().padding(10.dp, 8.dp, 10.dp, 26.dp),
                    Arrangement.spacedBy(10.dp), Alignment.CenterVertically
                ) {
                    Tap("left", if (full) "Leave full screen" else "Stop watching", fill = Panel.copy(alpha = 0.8f), size = 44.dp) { if (full) full = false else close() }
                    Column(Modifier.weight(1f)) {
                        Title("$name’s screen", 15.sp, lines = 1)
                        if (size != null) Label("${size.second}p", 12.sp, lines = 1)
                    }
                    keys(Panel.copy(alpha = 0.8f))
                    sound(Panel.copy(alpha = 0.8f))
                }
            }
        } else {
            Row(Modifier.fillMaxWidth().height(head).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Tap("chevron", "Stop watching", onClick = close)
                Column(Modifier.weight(1f).padding(horizontal = 6.dp)) {
                    Title("$name’s screen", 17.sp, lines = 1)
                    Label(if (size == null) "Connecting…" else if (control) "You have control" else "${size.second}p · pinch to zoom", 12.sp, if (control) Sand else Gray, lines = 1)
                }
                Row(Modifier.padding(end = 6.dp), Arrangement.spacedBy(8.dp)) {
                    keys(Panel)
                    sound(Panel)
                    Tap("expand", "Full screen", fill = Accent, size = 44.dp) { full = true }
                }
            }
            if (room?.open == true && !Sandio.apart && !typing) Conversation(room, Modifier.padding(top = head + tall).fillMaxSize()) { look = (it as? Page.Look)?.media }
        }
        if (typing) Box(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().imePadding()) { Typing { typing = false } }
    }
    look?.let { Viewer(it) { look = null } }
}

@Composable
private fun Picture(link: Link, zoom: Zooming, control: Boolean, tap: () -> Unit) {
    var surface by remember { mutableStateOf<Surface?>(null) }
    var front by remember { mutableStateOf(true) }
    val owner = LocalLifecycleOwner.current
    val touch = LocalHapticFeedback.current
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
    BoxWithConstraints(
        Modifier.fillMaxSize().touches(zoom, control, tap) { touch.performHapticFeedback(HapticFeedbackType.LongPress) }, Alignment.Center
    ) {
        zoom.space = IntSize(constraints.maxWidth, constraints.maxHeight)
        val aspect = Screen.size?.let { it.first.toFloat() / it.second } ?: (16f / 9)
        val wide = maxWidth / maxHeight > aspect
        Box(
            Modifier.graphicsLayer { scaleX = zoom.scale; scaleY = zoom.scale; translationX = zoom.shift.x; translationY = zoom.shift.y }
                .then(if (wide) Modifier.fillMaxHeight().aspectRatio(aspect, true) else Modifier.fillMaxWidth().aspectRatio(aspect))
        ) {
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
                    drawCircle(Color.Black, 5.dp.toPx() / zoom.scale, at)
                    drawCircle(Color.White, 3.5.dp.toPx() / zoom.scale, at)
                }
            }
        }
    }
}
