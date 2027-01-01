package app.sandio

import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.sin

// The same dusk as on the PC: deep ink with warm sand.
val Base = Color(0xff0c0c11)
val Side = Color(0xff14141b)
val Panel = Color(0xff1c1c25)
val Raised = Color(0xff2a2a36)
val Line = Color(0xff262631)
val Ink = Color(0xfff7f4ef)
val Gray = Color(0xffa29daa)
val Accent = Color(0xffffab6e)
val Dark = Color(0xff2b1406)
val Sand = Color(0xffffc79b)
val Green = Color(0xff5fdcaa)
val Red = Color(0xffd93d5a)
val Rose = Color(0xffff9fae)
val Muted = Color(0xff4a202c)

private fun on(fill: Color) = when (fill) { Accent -> Dark; Green -> Color(0xff06281c); Red -> Color.White; Muted -> Rose; else -> Ink }

@Composable
fun Look(content: @Composable () -> Unit) = MaterialTheme(
    darkColorScheme(
        primary = Accent, onPrimary = Dark, background = Base, onBackground = Ink, surface = Panel, onSurface = Ink,
        surfaceContainerHigh = Panel, surfaceContainerLow = Panel, surfaceContainer = Panel, onSurfaceVariant = Gray, error = Red
    ), content = content
)

/** Sinks a little under the finger. */
@Composable
fun Modifier.press(shape: Shape, fill: Color = Color.Transparent, enabled: Boolean = true, onClick: () -> Unit): Modifier {
    val touch = remember { MutableInteractionSource() }
    val down by touch.collectIsPressedAsState()
    val size by animateFloatAsState(if (down) 0.95f else 1f, spring(0.55f, 700f), label = "press")
    return graphicsLayer { scaleX = size; scaleY = size }.clip(shape).background(fill)
        .clickable(touch, ripple(), enabled, role = Role.Button, onClick = onClick)
}

private val vectors = HashMap<String, ImageVector>()
private fun vector(name: String) = vectors.getOrPut(name) {
    ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f).addPath(
        addPathNodes(ICONS.getValue(name)), stroke = SolidColor(Color.White), strokeLineWidth = 1.9f,
        strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round
    ).build()
}

@Composable
fun Sym(name: String, size: Dp = 20.dp, color: Color = Ink) = Icon(vector(name), null, Modifier.size(size), color)

@Composable
fun Label(
    text: String, size: TextUnit = 14.sp, color: Color = Gray, modifier: Modifier = Modifier,
    weight: FontWeight = FontWeight.Normal, lines: Int = Int.MAX_VALUE
) = Text(text, modifier, color, fontSize = size, fontWeight = weight, maxLines = lines, overflow = TextOverflow.Ellipsis, lineHeight = size * 1.4, letterSpacing = 0.sp)

@Composable
fun Title(text: String, size: TextUnit = 15.sp, modifier: Modifier = Modifier, color: Color = Ink, lines: Int = Int.MAX_VALUE) =
    Label(text, size, color, modifier, FontWeight.SemiBold, lines)

@Composable
fun Push(
    text: String, modifier: Modifier = Modifier, icon: String? = null, color: Color = Raised, enabled: Boolean = true, onClick: () -> Unit
) {
    val fill by animateColorAsStateOf(if (enabled) color else Raised)
    val ink = if (!enabled) Gray else on(color)
    Row(
        modifier.heightIn(min = 50.dp).press(RoundedCornerShape(16.dp), fill, enabled, onClick).padding(horizontal = 18.dp, vertical = 8.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically
    ) {
        if (icon != null) Sym(icon, 18.dp, ink)
        Label(text, 15.sp, ink, weight = FontWeight.SemiBold, lines = 1)
    }
}

@Composable
fun animateColorAsStateOf(target: Color) = androidx.compose.animation.animateColorAsState(target, tween(220), label = "color")

/** An icon button. [says] is what a screen reader announces. */
@Composable
fun Tap(icon: String, says: String, modifier: Modifier = Modifier, color: Color? = null, fill: Color = Color.Transparent, size: Dp = 48.dp, onClick: () -> Unit) {
    val back by animateColorAsStateOf(fill)
    Box(
        modifier.size(size).press(CircleShape, back, onClick = onClick).semantics { contentDescription = says }, Alignment.Center
    ) { Sym(icon, if (size > 52.dp) 25.dp else 22.dp, color ?: on(fill)) }
}

/** A round control with its name below, for calls. */
@Composable
fun Knob(icon: String, name: String, fill: Color = Raised, size: Dp = 56.dp, onClick: () -> Unit) =
    Column(Modifier.widthIn(min = 64.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
        Tap(icon, name, fill = fill, size = size, onClick = onClick)
        Label(name, 12.sp, lines = 1)
    }

/** An icon on a soft tile. */
@Composable
fun Badge(icon: String, size: Dp = 44.dp, color: Color = Sand) =
    Box(Modifier.size(size).background(color.copy(alpha = 0.15f), RoundedCornerShape(size / 3)), Alignment.Center) { Sym(icon, size * 0.48f, color) }

@Composable
fun Spin(size: Dp = 16.dp, color: Color = Sand) = CircularProgressIndicator(Modifier.size(size), color, size / 8, Color.Transparent, StrokeCap.Round)

/** Waves that spread from whatever is in the middle, for ringing and searching. */
@Composable
fun Waves(size: Dp, inner: Dp, color: Color = Accent, middle: @Composable () -> Unit) = Box(Modifier.size(size), Alignment.Center) {
    val time = rememberInfiniteTransition(label = "waves").animateFloat(0f, 1f, infiniteRepeatable(tween(2600, easing = LinearEasing)), "wave")
    Canvas(Modifier.fillMaxSize()) {
        for (i in 0..2) {
            val p = (time.value + i / 3f) % 1f
            val r = (inner.toPx() + (this.size.width - inner.toPx()) * (1 - (1 - p) * (1 - p))) / 2
            drawCircle(color.copy(alpha = 0.15f * (1 - p)), r)
            drawCircle(color.copy(alpha = 0.5f * (1 - p)), r, style = Stroke(1.dp.toPx()))
        }
    }
    middle()
}

/** Small moving bars: this voice is live. */
@Composable
fun Bars(color: Color = Green, size: Dp = 16.dp) {
    val time = rememberInfiniteTransition(label = "bars").animateFloat(0f, 6.283f, infiniteRepeatable(tween(900, easing = LinearEasing)), "bar")
    Canvas(Modifier.size(size)) {
        for (i in 0..2) {
            val h = this.size.height * (0.35f + 0.3f * (1 + sin(time.value + i * 1.9f)))
            val w = this.size.width / 5
            drawRoundRect(color, Offset(w * 2 * i, (this.size.height - h) / 2), Size(w, h), CornerRadius(w))
        }
    }
}

/** A lake at dusk, with drifting stars. The same place as on the PC's first page. */
@Composable
fun Dusk(modifier: Modifier, at: Offset = Offset(0.62f, 0.56f)) {
    val time = rememberInfiniteTransition(label = "dusk").animateFloat(0f, 6.283f, infiniteRepeatable(tween(9000, easing = LinearEasing)), "sky")
    val stars = remember { val r = java.util.Random(7); List(46) { Triple(r.nextFloat(), r.nextFloat() * 0.62f, r.nextFloat()) } }
    Canvas(modifier.clip(RectangleShape)) {
        val w = size.width
        val h = size.height
        drawRect(Brush.verticalGradient(listOf(Color(0xff14122a), Color(0xff352f63), Color(0xff8d6a92))))
        for ((x, y, k) in stars) drawCircle(Color.White.copy(alpha = 0.25f + 0.3f * (1 + sin(time.value * (1 + (k * 3).toInt()) + k * 9))), (0.6f + k).dp.toPx(), Offset(x * w, y * h))
        val rise = minOf(h, w * 0.9f)
        val sun = Offset(w * at.x, h * at.y)
        val glow = minOf(w, h * 1.6f) * 0.42f
        drawCircle(Brush.radialGradient(listOf(Color(0x99ffd9b0), Color.Transparent), sun, glow), glow, sun)
        drawCircle(Color(0xffffe9cf), glow * 0.24f, sun)
        fun hills(color: Color, base: Float, vararg tops: Float) = drawPath(Path().apply {
            moveTo(0f, h)
            tops.forEachIndexed { i, t -> lineTo(w * i / (tops.size - 1), h * base - rise * t) }
            lineTo(w, h)
            close()
        }, color)
        hills(Color(0xff7a689c), 0.78f, 0.05f, 0.2f, 0.1f, 0.25f, 0.06f, 0.16f, 0.12f)
        hills(Color(0xff4c4477), 0.84f, 0.16f, 0.06f, 0.18f, 0.05f, 0.14f, 0.04f, 0.17f)
        hills(Color(0xff27234a), 0.92f, 0.04f, 0.13f, 0.03f, 0.08f, 0.02f, 0.12f, 0.05f)
        for (i in 0..4) {
            val y = h * (0.93f + i * 0.015f)
            val len = w * (0.16f - i * 0.02f)
            drawLine(Color(0x55ffd9b0), Offset(sun.x - len + sin(time.value + i) * 5.dp.toPx(), y), Offset(sun.x + len + sin(time.value + i) * 5.dp.toPx(), y), 1.5.dp.toPx(), StrokeCap.Round)
        }
    }
}

/** A room's letter on its own colour, the same one as on the PC. */
@Composable
fun RoomTile(name: String, id: String, size: Dp) {
    val hues = listOf(0xffffb27a to 0xffd9634f, 0xfff3a7b8 to 0xffa8506f, 0xff9fb4f2 to 0xff5560a8, 0xff86dcc0 to 0xff2f8274, 0xfff0cf7c to 0xffb9803a, 0xffc9a6ee to 0xff7850a8)
    val (a, b) = hues[(id.take(2).toIntOrNull(16) ?: 0) % hues.size]
    Box(Modifier.size(size).background(Brush.linearGradient(listOf(Color(a), Color(b))), RoundedCornerShape(size / 3)), Alignment.Center) {
        Title(name.trim().take(1).uppercase(), (size.value * 0.42f).sp, color = Color.White)
        RoomPicture(id, false, Modifier.matchParentSize().clip(RoundedCornerShape(size / 3)))
    }
}

@Composable
fun Entry(
    value: String, onChange: (String) -> Unit, hint: String, modifier: Modifier = Modifier, single: Boolean = true,
    style: TextStyle = TextStyle(Ink, 16.sp), keys: KeyboardOptions = KeyboardOptions.Default,
    visual: VisualTransformation = VisualTransformation.None, most: Int = 6
) {
    val touch = remember { MutableInteractionSource() }
    val focused by touch.collectIsFocusedAsState()
    val edge by animateColorAsStateOf(if (focused) Accent else Line)
    BasicTextField(
        value, onChange, modifier.semantics { contentDescription = hint }, textStyle = style, singleLine = single, interactionSource = touch,
        maxLines = if (single) 1 else most, cursorBrush = SolidColor(Accent), keyboardOptions = keys, visualTransformation = visual
    ) { field ->
        Box(
            Modifier.heightIn(min = 54.dp).clip(RoundedCornerShape(16.dp)).background(Side).border(1.5.dp, edge, RoundedCornerShape(16.dp))
                .padding(horizontal = 16.dp, vertical = 14.dp), Alignment.CenterStart
        ) {
            if (value.isEmpty()) Label(hint, 16.sp, Gray, lines = 1)
            field()
        }
    }
}

/** Shows a code in groups of four. */
val Grouped = VisualTransformation { text ->
    TransformedText(AnnotatedString(text.text.chunked(4).joinToString("-")), object : OffsetMapping {
        override fun originalToTransformed(offset: Int) = offset + maxOf(0, offset - 1) / 4
        override fun transformedToOriginal(offset: Int) = offset - offset / 5
    })
}

@Composable
fun Avatar(id: String?, size: Dp, speaking: Boolean = false, dim: Boolean = false, modifier: Modifier = Modifier) {
    val key = id ?: "me"
    val mine = id == null || Sandio.room?.me == id
    val img = if (mine) Sandio.avatars["me"] else Sandio.avatars[key]
    val glow by animateFloatAsState(if (speaking) 1f else 0f, spring(0.6f, 400f), label = "speaking")
    val m = Modifier.size(size).drawBehind {
        if (glow > 0.01f) {
            drawCircle(Green.copy(alpha = 0.28f * glow), this.size.width / 2 + 6.dp.toPx() * glow)
            drawCircle(Green, this.size.width / 2 + 2.5.dp.toPx() * glow)
        }
    }.clip(CircleShape).then(modifier)
    val alpha = if (dim) 0.5f else 1f
    val film = if (speaking) Sandio.films[if (mine) "me" else key] else null
    val moving = film?.let { f -> remember(f) { runCatching { drawable(f) }.getOrNull() } }
    if (moving != null) Moving(moving, m) else if (img != null) {
        Image(remember(img) { img.asImageBitmap() }, null, m, contentScale = ContentScale.Crop, alpha = alpha)
    } else {
        val face = Sandio.faces[key] ?: (if (mine) Sandio.faces["me"] else null) ?: 0
        Image(painterResource(FACES[face]), null, m, alpha = alpha)
    }
}
private val FACES = intArrayOf(R.drawable.face0, R.drawable.face1, R.drawable.face2, R.drawable.face3, R.drawable.face4, R.drawable.face5)

/** Someone's banner, or the lake at dusk. */
@Composable
fun Cover(id: String?, modifier: Modifier) {
    val data = Sandio.covers[if (id == null || Sandio.room?.me == id) "me" else id]
    val picture by produceState<android.graphics.drawable.Drawable?>(null, data) {
        value = if (data == null) null else withContext(Dispatchers.IO) { runCatching { drawable(data) }.getOrNull() }
    }
    Box(modifier) { picture?.let { Moving(it, Modifier.matchParentSize()) } ?: Dusk(Modifier.matchParentSize()) }
}

@Composable
fun Dot(color: Color, size: Dp = 7.dp) = Box(Modifier.size(size).background(color, CircleShape))
