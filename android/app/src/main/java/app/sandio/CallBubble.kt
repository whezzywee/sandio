package app.sandio

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.*
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

private val SIDE = 148.dp
private val EDGE = 10.dp

/** Where the square comes to rest: the side it was thrown to, and how far down between [top] and [bottom]. */
fun rest(x: Float, y: Float, speedX: Float, speedY: Float, wide: Float, top: Float, bottom: Float): Pair<Boolean, Float> {
    val right = x + speedX * 0.12f > wide / 2
    val room = bottom - top
    return right to if (room <= 0f) 0f else ((y + speedY * 0.12f - top) / room).coerceIn(0f, 1f)
}

/**
 * The call while you do something else: one square above every page. It can be dragged, rests at the
 * nearest side and moves up for the keyboard. Touching it opens the call.
 */
@Composable
fun CallBubble(shown: Boolean, room: Room?, open: () -> Unit) {
    var right by rememberSaveable { mutableStateOf(true) }
    var down by rememberSaveable { mutableFloatStateOf(0f) }
    val scope = rememberCoroutineScope()
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = AbsoluteAlignment.TopLeft) {
        val density = LocalDensity.current
        val pad = WindowInsets.safeDrawing.asPaddingValues()
        fun Dp.px() = with(density) { toPx() }
        val side = SIDE.px()
        val near = EDGE.px() + pad.calculateLeftPadding(androidx.compose.ui.unit.LayoutDirection.Ltr).px()
        val far = (maxWidth.px() - side - EDGE.px() - pad.calculateRightPadding(androidx.compose.ui.unit.LayoutDirection.Ltr).px()).coerceAtLeast(near)
        // Below the title row, and above the line to write in or the tabs.
        val top = (pad.calculateTopPadding() + 62.dp).px()
        val bottom = (maxHeight.px() - side - (pad.calculateBottomPadding() + 74.dp).px()).coerceAtLeast(top)
        val goal = Offset(if (right) far else near, top + (bottom - top) * down)
        val at = remember { Animatable(goal, Offset.VectorConverter) }
        var held by remember { mutableStateOf(false) }
        LaunchedEffect(goal, held) { if (!held && at.targetValue != goal) at.animateTo(goal, spring(0.72f, 380f)) }
        val limits by rememberUpdatedState(listOf(near, far, top, bottom))
        val lift by animateFloatAsState(if (held) 1.05f else 1f, spring(0.6f, 500f), label = "lift")
        AnimatedVisibility(
            shown, Modifier.absoluteOffset { IntOffset(at.value.x.roundToInt(), at.value.y.roundToInt()) },
            enter = scaleIn(spring(0.7f, 420f), 0.5f) + fadeIn(), exit = scaleOut(targetScale = 0.6f) + fadeOut(tween(140))
        ) {
            Face(room, open, Modifier.graphicsLayer { scaleX = lift; scaleY = lift }.pointerInput(Unit) {
                val track = VelocityTracker()
                var hand = Offset.Zero
                fun settle(speedX: Float, speedY: Float) {
                    val (l, r, t, b) = limits
                    val (toRight, share) = rest(hand.x - l, hand.y, speedX, speedY, r - l, t, b)
                    right = toRight
                    down = share
                    held = false
                }
                detectDragGestures(
                    onDragStart = { track.resetTracking(); hand = at.value; held = true },
                    onDragEnd = { track.calculateVelocity().let { settle(it.x, it.y) } },
                    onDragCancel = { settle(0f, 0f) }
                ) { change, by ->
                    change.consume()
                    // Followed on the page, because the square itself moves under the finger.
                    hand += by
                    track.addPosition(change.uptimeMillis, hand)
                    val (l, r, t, b) = limits
                    val to = Offset(hand.x.coerceIn(l, r), hand.y.coerceIn(t, b))
                    scope.launch { at.snapTo(to) }
                }
            })
        }
    }
}

@Composable
private fun Face(room: Room?, open: () -> Unit, modifier: Modifier) {
    val others = Sandio.peers.values.filter { it.voice != null && it.voice == Sandio.voice }
    val rung = Sandio.ringing.firstOrNull()?.peer
    // Whoever spoke last, then anyone who is here, then you.
    var last by remember { mutableStateOf<String?>(null) }
    val speaker = others.firstOrNull { it.speaking }?.key
    LaunchedEffect(speaker) { if (speaker != null) last = speaker }
    val device = speaker ?: last?.takeIf { l -> others.any { it.key == l } } ?: others.firstOrNull { !Sandio.isMine(it.key) }?.key ?: rung
    val mine = speaker == null && Sandio.talking || device == null || Sandio.isMine(device)
    val face = if (mine) null else room?.person(device!!)?.key ?: device
    val talks = if (mine) Sandio.talking else speaker == device
    val waits = others.isEmpty() && rung != null
    val edge by animateColorAsState(if (talks) Green else Color(0xff3a3a48), label = "edge")
    val shape = RoundedCornerShape(34.dp)
    val place = room?.channels?.firstOrNull { it.id == Sandio.voice }?.name ?: "Voice"
    Box(
        modifier.size(SIDE).shadow(14.dp, shape).clip(shape).background(Panel).border(if (talks) 2.5.dp else 1.dp, edge, shape)
            .clickable(onClickLabel = "Open the call", onClick = open).semantics { contentDescription = "In $place" }
    ) {
        Cover(face, Modifier.matchParentSize())
        Box(Modifier.matchParentSize().background(Base.copy(alpha = 0.5f)))
        Box(Modifier.align(Alignment.TopCenter).padding(top = 8.dp).size(88.dp), Alignment.Center) {
            if (waits && !talks) Waves(88.dp, 62.dp, Sand) { Avatar(face, 62.dp) } else Avatar(face, 66.dp, talks)
        }
        val share = rememberShare()
        val off = Voice.muted || Voice.deaf
        Row(Modifier.align(Alignment.BottomCenter).padding(bottom = 8.dp), Arrangement.spacedBy(5.dp)) {
            val plain = Color(0xd92a2a36)
            Tap("share", if (Share.wanted) "Stop sharing your screen" else "Share your screen", fill = if (Share.wanted) Accent else plain, size = 42.dp) { if (Share.wanted) Share.stop() else share() }
            Tap(if (off) "mute" else "mic", if (off) "Unmute" else "Mute", fill = if (off) Muted else plain, size = 42.dp) { Sandio.mute() }
            Tap("hangup", "Leave voice", fill = Red, size = 42.dp) { Sandio.leaveVoice(null) }
        }
    }
}
