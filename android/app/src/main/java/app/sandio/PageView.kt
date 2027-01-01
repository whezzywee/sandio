package app.sandio

import android.graphics.Paint
import android.graphics.Typeface
import androidx.compose.animation.core.*
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin

// Draws the page of a profile, see Markup.kt for what it can have.

/** From red, green, blue, opacity. */
fun tint(c: Long) = Color(((c and 255) shl 24 or (c ushr 8 and 0xffffff)).toInt())

private class Sweep(val fill: Markup.Fill) : ShaderBrush() {
    override fun createShader(size: Size): Shader {
        val stops = (fill as? Markup.Linear)?.stops ?: (fill as Markup.Radial).stops
        val colors = stops.map { tint(it.second) }
        val places = stops.map { it.first }
        val middle = Offset(size.width / 2, size.height / 2)
        if (fill !is Markup.Linear) return RadialGradientShader(middle, maxOf(1f, hypot(size.width, size.height) / 2), colors, places)
        val a = Math.toRadians(fill.angle.toDouble())
        val (x, y) = sin(a).toFloat() to -cos(a).toFloat()
        val half = (abs(size.width * x) + abs(size.height * y)) / 2
        return LinearGradientShader(middle - Offset(x * half, y * half), middle + Offset(x * half, y * half), colors, places)
    }
    override fun equals(other: Any?) = other is Sweep && other.fill == fill
    override fun hashCode() = fill.hashCode()
}
fun paint(fill: Markup.Fill): Brush = if (fill is Markup.Plain) SolidColor(tint(fill.color)) else Sweep(fill)

private fun family(name: String?) = when (name) {
    "serif", "Georgia", "Times New Roman" -> FontFamily.Serif
    "monospace", "Consolas", "Courier New" -> FontFamily.Monospace
    "cursive", "Comic Sans MS", "Segoe Script", "Segoe Print" -> FontFamily.Cursive
    "Impact" -> FontFamily(Typeface.create("sans-serif-condensed", Typeface.BOLD))
    else -> FontFamily.SansSerif
}
fun lettering(f: Markup.Font, ink: Color = Ink) = TextStyle(
    f.color?.let(::tint) ?: ink, f.size.sp, if (f.bold) FontWeight.Bold else FontWeight.Normal, if (f.italic) FontStyle.Italic else FontStyle.Normal,
    fontFamily = family(f.family), lineHeight = f.line.em,
    textAlign = when (f.place) { Markup.Place.Center -> TextAlign.Center; Markup.Place.End -> TextAlign.End; else -> TextAlign.Start }
)

private fun sides(v: List<Float>) = PaddingValues(v[3].dp, v[0].dp, v[1].dp, v[2].dp)

/** Shadow, background and edges of a box. Its space inside is for [pad]. */
fun Modifier.dressed(f: Markup.Frame, round: Dp = f.round.dp): Modifier {
    val shape = RoundedCornerShape(round)
    var m = this
    f.opacity?.let { m = m.graphicsLayer { alpha = it } }
    f.shadow?.let { s ->
        m = m.drawBehind {
            val c = tint(s.color)
            val glow = Paint().apply {
                color = 0
                isAntiAlias = true
                // A solid shadow would take the strength of this invisible shape.
                setShadowLayer(maxOf(0.5f, s.blur.dp.toPx() / 2), s.x.dp.toPx(), s.y.dp.toPx(), c.copy(alpha = minOf(c.alpha, 0.99f)).toArgb())
            }
            val outline = Path().apply { addOutline(shape.createOutline(size, layoutDirection, this@drawBehind)) }
            drawContext.canvas.save()
            drawContext.canvas.clipPath(outline, ClipOp.Difference)
            drawContext.canvas.nativeCanvas.drawPath(outline.asAndroidPath(), glow)
            drawContext.canvas.restore()
        }
    }
    if (f.bg != null || round > 0.dp) m = m.clip(shape)
    f.bg?.let { m = m.background(paint(it)) }
    val (t, r, b, l) = f.edge
    val color = tint(f.edgeColor ?: 0xffffff40L)
    if (t > 0 && t == r && r == b && b == l) m = m.border(t.dp, color, shape)
    else if (f.edge.any { it > 0 }) m = m.drawWithContent {
        drawContent()
        if (t > 0) drawRect(color, size = Size(size.width, t.dp.toPx()))
        if (b > 0) drawRect(color, Offset(0f, size.height - b.dp.toPx()), Size(size.width, b.dp.toPx()))
        if (l > 0) drawRect(color, size = Size(l.dp.toPx(), size.height))
        if (r > 0) drawRect(color, Offset(size.width - r.dp.toPx(), 0f), Size(r.dp.toPx(), size.height))
    }
    return m
}
fun Modifier.pad(f: Markup.Frame) = padding(sides(List(4) { f.pad[it] + f.edge[it] }))

@Composable
private fun Modifier.moving(motion: Markup.Motion?): Modifier {
    if (motion == null) return this
    val time = rememberInfiniteTransition(label = "page")
    val (long, turn) = when (motion) { Markup.Motion.Drift -> 3200 to 6.2832f; Markup.Motion.Pulse -> 2000 to 6.2832f; Markup.Motion.Blink -> 1100 to 1f }
    val t = time.animateFloat(0f, turn, infiniteRepeatable(tween(long, easing = LinearEasing)), "motion")
    return graphicsLayer {
        when (motion) {
            Markup.Motion.Drift -> translationY = -4.dp.toPx() * sin(t.value)
            Markup.Motion.Pulse -> alpha = 0.78f + 0.22f * cos(t.value)
            Markup.Motion.Blink -> alpha = if (t.value < 0.5f) 1f else 0.15f
        }
    }
}

@Composable
private fun Written(runs: List<Markup.Run>, ink: Color, modifier: Modifier) {
    val base = runs.firstOrNull()?.font ?: return
    val text = remember(runs, ink) {
        buildAnnotatedString {
            for (r in runs) {
                val f = r.font
                val lines = listOfNotNull(TextDecoration.Underline.takeIf { f.under }, TextDecoration.LineThrough.takeIf { f.strike })
                withStyle(SpanStyle(
                    f.color?.let(::tint) ?: ink, f.size.sp, if (f.bold) FontWeight.Bold else FontWeight.Normal, if (f.italic) FontStyle.Italic else FontStyle.Normal,
                    fontFamily = family(f.family), background = f.back?.let(::tint) ?: Color.Unspecified,
                    textDecoration = if (lines.isEmpty()) null else TextDecoration.combine(lines)
                )) { append(r.text) }
            }
        }
    }
    Text(text, modifier, style = lettering(base, ink))
}

private fun across(gap: Dp, place: Markup.Place?): Arrangement.Horizontal = when (place) {
    Markup.Place.Center -> Arrangement.spacedBy(gap, Alignment.CenterHorizontally)
    Markup.Place.End -> Arrangement.spacedBy(gap, Alignment.End)
    Markup.Place.Between -> Arrangement.SpaceBetween
    else -> Arrangement.spacedBy(gap)
}
private fun upright(place: Markup.Place?) = when (place) {
    Markup.Place.Center -> Alignment.CenterVertically
    Markup.Place.End -> Alignment.Bottom
    else -> Alignment.Top
}

/** [rows]: how many rows are around this, because only the outer ones make their parts equally tall. [fill]: as wide as there is space. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Piece(item: Markup.Item, ink: Color, modifier: Modifier, rows: Int, fill: Boolean) {
    when (item) {
        is Markup.Words -> Written(item.runs, ink, modifier)
        is Markup.Line -> FlowRow(modifier, across(5.dp, item.place), Arrangement.spacedBy(5.dp)) {
            for (i in item.items) Piece(i, ink, Modifier.align(Alignment.CenterVertically), rows, false)
        }
        is Markup.Block -> Boxed(item, ink, modifier, rows, fill)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Boxed(b: Markup.Block, ink: Color, outer: Modifier, rows: Int, fill: Boolean) {
    val f = b.frame
    val gap = (f.gap ?: if (b.items.size > 1) 6f else 0f).dp
    var m = outer.padding(sides(f.margin))
    when (val n = f.most) { is Markup.Px -> m = m.widthIn(max = n.n.dp); is Markup.Part -> m = m.fillMaxWidth(n.n); null -> {} }
    when (val n = f.width) { is Markup.Px -> m = m.width(n.n.dp); is Markup.Part -> m = m.fillMaxWidth(n.n); null -> {} }
    f.height?.let { m = m.height(it.dp) } ?: f.least?.let { m = m.heightIn(min = it.dp) }
    m = m.moving(f.motion).dressed(f).pad(f)
    when (f.flow) {
        Markup.Flow.Column -> Column(
            m, when (f.justify) {
                Markup.Place.Center -> Arrangement.spacedBy(gap, Alignment.CenterVertically)
                Markup.Place.End -> Arrangement.spacedBy(gap, Alignment.Bottom)
                Markup.Place.Between -> Arrangement.SpaceBetween
                else -> Arrangement.spacedBy(gap)
            }
        ) {
            val side = when (f.align) { Markup.Place.Center -> Alignment.CenterHorizontally; Markup.Place.End -> Alignment.End; else -> Alignment.Start }
            for (i in b.items) {
                val own = (i as? Markup.Block)?.frame
                val free = own?.autoLeft == true || own?.autoRight == true
                // A box is as wide as what is around it, unless something says otherwise.
                val wide = (fill || f.width != null) && own?.width == null && !free && (f.align == null || f.align == Markup.Place.Stretch)
                val at = if (!free) side else if (own!!.autoLeft && own.autoRight) Alignment.CenterHorizontally else if (own.autoLeft) Alignment.End else Alignment.Start
                Piece(i, ink, Modifier.align(at).then((own?.most as? Markup.Px)?.let { Modifier.widthIn(max = it.n.dp) } ?: Modifier).then(if (wide && own?.most !is Markup.Part) Modifier.fillMaxWidth() else Modifier), rows, wide)
            }
        }
        Markup.Flow.Row -> {
            val even = rows < 2 && f.height == null && (f.align == null || f.align == Markup.Place.Stretch)
            Row(if (even) m.height(IntrinsicSize.Min) else m, across(gap, f.justify), upright(f.align)) {
                for (i in b.items) {
                    val own = (i as? Markup.Block)?.frame
                    // The parts of a plain row share its width, like the tiles of a shelf.
                    val share = own?.grow ?: (own != null && own.stands && own.width == null && f.justify == null)
                    Piece(i, ink, (if (share) Modifier.weight(1f) else if (own == null) Modifier.weight(1f, false) else Modifier).then(if (even && own != null) Modifier.fillMaxHeight() else Modifier), rows + 1, share)
                }
            }
        }
        Markup.Flow.Wrap -> FlowRow(m, across(gap, f.justify), Arrangement.spacedBy(gap)) { for (i in b.items) Piece(i, ink, Modifier, rows, false) }
        Markup.Flow.Grid -> Column(m, Arrangement.spacedBy(gap)) {
            val even = rows < 2
            for (line in b.items.chunked(f.columns)) Row(if (even) Modifier.height(IntrinsicSize.Min) else Modifier, Arrangement.spacedBy(gap), upright(f.align)) {
                for (i in line) Piece(i, ink, Modifier.weight(1f).then(if (even && i is Markup.Block) Modifier.fillMaxHeight() else Modifier), rows + 1, true)
                repeat(f.columns - line.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

@Composable
fun PageBody(page: Markup.Page, ink: Color, modifier: Modifier = Modifier) = Boxed(page.body, ink, modifier.fillMaxWidth(), 0, true)
