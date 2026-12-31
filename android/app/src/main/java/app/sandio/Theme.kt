package app.sandio

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// The PC app's colours.
val Base = Color(0xff15161c)
val Side = Color(0xff101116)
val Panel = Color(0xff1e2029)
val Raised = Color(0xff282b36)
val Line = Color(0xff30323e)
val Ink = Color(0xfff4f5fb)
val Gray = Color(0xffa1a5b7)
val Blue = Color(0xff5865ec)
val Lilac = Color(0xffadb5ff)
val Green = Color(0xff5dd4ab)
val Red = Color(0xffe34f62)

@Composable
fun Look(content: @Composable () -> Unit) = MaterialTheme(
    darkColorScheme(
        primary = Blue, onPrimary = Color.White, background = Base, onBackground = Ink, surface = Panel, onSurface = Ink,
        surfaceContainerHigh = Panel, surfaceContainerLow = Panel, surfaceContainer = Panel, onSurfaceVariant = Gray, error = Red
    ), content = content
)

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
    val ink = if (!enabled) Gray else if (color == Blue || color == Red) Color.White else Ink
    Row(
        modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp)).background(if (enabled) color else Raised)
            .clickable(enabled, role = Role.Button, onClick = onClick).padding(horizontal = 18.dp, vertical = 8.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically
    ) {
        if (icon != null) Sym(icon, 18.dp, ink)
        Label(text, 15.sp, ink, weight = FontWeight.SemiBold, lines = 1)
    }
}

/** An icon button. [says] is what a screen reader announces. */
@Composable
fun Tap(icon: String, says: String, modifier: Modifier = Modifier, color: Color = Ink, fill: Color = Color.Transparent, onClick: () -> Unit) =
    Box(
        modifier.size(48.dp).clip(CircleShape).background(fill).clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = says }, Alignment.Center
    ) { Sym(icon, 22.dp, color) }

@Composable
fun Entry(
    value: String, onChange: (String) -> Unit, hint: String, modifier: Modifier = Modifier, single: Boolean = true,
    style: TextStyle = TextStyle(Ink, 16.sp), keys: KeyboardOptions = KeyboardOptions.Default,
    visual: VisualTransformation = VisualTransformation.None
) = BasicTextField(
    value, onChange, modifier.semantics { contentDescription = hint }, textStyle = style, singleLine = single,
    maxLines = if (single) 1 else 6, cursorBrush = SolidColor(Lilac), keyboardOptions = keys, visualTransformation = visual
) { field ->
    Box(
        Modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(12.dp)).background(Side).border(1.dp, Line, RoundedCornerShape(12.dp))
            .padding(horizontal = 14.dp, vertical = 12.dp), Alignment.CenterStart
    ) {
        if (value.isEmpty()) Label(hint, style.fontSize, Gray, lines = 1)
        field()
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
fun Avatar(id: String?, size: Dp, speaking: Boolean = false, dim: Boolean = false) {
    val key = id ?: "me"
    val mine = id == null || Sandio.room?.me == id
    val img = Sandio.avatars[key] ?: if (mine) Sandio.avatars["me"] else null
    val shape = RoundedCornerShape(size / 3.2f)
    val m = Modifier.size(size).then(if (speaking) Modifier.border(2.dp, Green, shape) else Modifier).padding(if (speaking) 3.dp else 0.dp)
        .clip(shape)
    val alpha = if (dim) 0.5f else 1f
    if (img != null) {
        Image(remember(img) { img.asImageBitmap() }, null, m, contentScale = ContentScale.Crop, alpha = alpha)
    } else {
        val face = Sandio.faces[key] ?: (if (mine) Sandio.faces["me"] else null) ?: 0
        Image(painterResource(FACES[face]), null, m, alpha = alpha)
    }
}
private val FACES = intArrayOf(R.drawable.face0, R.drawable.face1, R.drawable.face2, R.drawable.face3, R.drawable.face4, R.drawable.face5)

@Composable
fun Dot(color: Color) = Box(Modifier.size(7.dp).background(color, CircleShape))
