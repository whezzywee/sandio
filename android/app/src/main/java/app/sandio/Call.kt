package app.sandio

import android.Manifest
import android.content.pm.PackageManager
import android.media.RingtoneManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Asks for the microphone the first time, then runs what was asked for. */
@Composable
fun rememberVoice(): (() -> Unit) -> Unit {
    val app = LocalContext.current
    var next by remember { mutableStateOf<(() -> Unit)?>(null) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        if (it) next?.invoke() else Sandio.notice = "Allow the microphone for Sandio in Android’s settings to talk."
        next = null
    }
    return { then ->
        if (app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) then()
        else { next = then; ask.launch(Manifest.permission.RECORD_AUDIO) }
    }
}

/** Android asks what to share every time. */
@Composable
fun rememberShare(): () -> Unit {
    val app = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { Share.start(it.resultCode, it.data) }
    return {
        try { ask.launch(Share.manager(app).createScreenCaptureIntent()) }
        catch (_: android.content.ActivityNotFoundException) { Sandio.notice = "This phone can’t share its screen." }
    }
}

/** While the phone's screen is shared. */
@Composable
private fun Shared(room: Room) {
    var open by remember { mutableStateOf(false) }
    AnimatedVisibility(Share.wanted, enter = expandVertically(spring(0.8f, 400f)) + fadeIn(), exit = shrinkVertically() + fadeOut()) {
        Row(
            Modifier.fillMaxWidth().padding(12.dp, 4.dp).clip(RoundedCornerShape(22.dp)).background(Panel).border(1.dp, Accent.copy(alpha = 0.35f), RoundedCornerShape(22.dp))
                .clickable(onClickLabel = "Sharing options") { open = true }.padding(14.dp, 8.dp, 8.dp, 8.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically
        ) {
            if (Share.starting) Spin(20.dp) else Sym("screen", 22.dp, Accent)
            Column(Modifier.weight(1f)) {
                Title(if (Share.starting) "Starting…" else if (Share.paused) "Sharing is paused" else "You’re sharing your screen", 15.sp, lines = 1)
                val who = Share.viewers.map { if (Sandio.isMine(it)) "your PC" else room.person(it)?.name ?: who(it) }.distinct()
                Label(if (who.isEmpty()) "Nobody is watching yet" else "Watched by " + who.joinToString(", "), 13.sp, lines = 1)
            }
            Tap(if (Share.paused) "play" else "pause", if (Share.paused) "Continue sharing" else "Pause sharing", fill = Raised, size = 44.dp) { Share.pause(!Share.paused) }
            Tap("gear", "Sharing options", fill = Raised, size = 44.dp) { open = true }
        }
    }
    if (open && Share.on) Menu({ open = false }) {
        Title("Sharing your screen", 22.sp)
        Share.stats?.let { (size, fps, mbps) -> Label("Now ${size.first} × ${size.second}, $fps pictures a second, ${"%.1f".format(mbps)} Mbps for each person", 14.sp) }
        Title("Sharpness", 15.sp)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (n in Clarity.SIZES) Push("${n}p", Modifier.weight(1f), color = if (Share.clarity.lines == n) Accent else Raised) { Share.choose(Share.clarity.copy(lines = n)) }
        }
        Title("Motion", 15.sp)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (n in listOf(30, 60)) Push(if (n == 30) "Normal" else "Smooth", Modifier.weight(1f), color = if (Share.clarity.fps == n) Accent else Raised) { Share.choose(Share.clarity.copy(fps = n)) }
        }
        Label("Sandio lowers this by itself when a connection is slow. Sharing uses a lot of mobile data.", 13.sp)
        Push(if (Share.sound) "Don’t share the phone’s sound" else "Share the phone’s sound", Modifier.fillMaxWidth(), if (Share.sound) "voice" else "mute") { Share.hear(!Share.sound) }
        Push("Stop sharing", Modifier.fillMaxWidth(), "close", Red) { Share.stop() }
    }
}

private fun inside(id: String) = Sandio.peers.values.filter { it.voice == id }

/** A voice channel in the list: who is in it, and one tap to join. */
@Composable
fun VoiceCard(room: Room, c: Channel, modifier: Modifier, click: () -> Unit) {
    val mine = Sandio.voice == c.id
    val others = inside(c.id)
    val busy = mine || others.isNotEmpty()
    val fill by animateColorAsStateOf(if (busy) Color(0xff16231f) else Side)
    Column(
        modifier.fillMaxWidth().padding(12.dp, 4.dp).press(RoundedCornerShape(22.dp), fill, onClick = click).animateContentSize(spring(0.85f, 420f)).padding(12.dp),
        Arrangement.spacedBy(12.dp)
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
            Badge("voice", 46.dp, if (busy) Green else Sand)
            Column(Modifier.weight(1f)) {
                Title(c.name, 16.sp, lines = 1)
                Sandio.extras[room.id]?.voice?.get(c.id)?.takeIf { busy }?.let { Label(it, 14.sp, Ink, lines = 1) }
                val n = others.size + if (mine) 1 else 0
                Label(if (n == 0) "Nobody here yet" else "$n in voice", 13.sp, if (n == 0) Gray else Green)
            }
            Box(Modifier.background(if (mine) Raised else if (busy) Green else Raised, CircleShape).padding(16.dp, 9.dp)) {
                Title(if (mine) "Open" else "Join", 14.sp, color = if (!mine && busy) Color(0xff06281c) else Ink)
            }
        }
        if (busy) Row(verticalAlignment = Alignment.CenterVertically) {
            val all = (if (mine) listOf(null to Sandio.talking) else emptyList()) + others.map { (room.person(it.key)?.key ?: it.key) to it.speaking }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { all.take(6).forEach { (id, speaking) -> Avatar(id, 30.dp, speaking) } }
            Label("  " + ((if (mine) listOf("You") else emptyList()) + others.map { if (Sandio.isMine(it.key)) "You, on your PC" else who(it.key) }).distinct().joinToString(", "), 13.sp, lines = 1)
        }
    }
}

/** The microphone and the way out of the call, for the top of a page. */
@Composable
fun CallKeys(size: androidx.compose.ui.unit.Dp) {
    val off = Voice.muted || Voice.deaf
    Tap(if (off) "mute" else "mic", if (off) "Unmute" else "Mute", fill = if (off) Muted else Color(0xff24382f), size = size) { Sandio.mute() }
    Tap("hangup", "Leave voice", fill = Red, size = size) { Sandio.leaveVoice(null) }
}

/** The same in the top row of a chat. */
@Composable
fun CallPill(open: () -> Unit) = Row(
    Modifier.padding(end = 6.dp).clip(CircleShape).background(Color(0xff16231f)).border(1.dp, Green.copy(alpha = 0.35f), CircleShape).clickable(onClickLabel = "Open the call", onClick = open).padding(4.dp),
    Arrangement.spacedBy(5.dp), Alignment.CenterVertically
) {
    Box(Modifier.size(34.dp, 40.dp), Alignment.Center) { Bars(size = 18.dp) }
    CallKeys(40.dp)
}

/** The call while you do something else. */
@Composable
fun VoiceBar(room: Room?, open: () -> Unit) {
    val id = Sandio.voice
    AnimatedVisibility(id != null, enter = expandVertically(spring(0.8f, 400f)) + fadeIn(), exit = shrinkVertically() + fadeOut()) {
        val others = inside(id ?: "")
        Row(
            Modifier.fillMaxWidth().padding(10.dp, 6.dp).clip(RoundedCornerShape(22.dp)).background(Color(0xff16231f))
                .border(1.dp, Green.copy(alpha = 0.28f), RoundedCornerShape(22.dp)).clickable(onClick = open).padding(14.dp, 5.dp, 5.dp, 5.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically
        ) {
            Bars()
            Column(Modifier.weight(1f)) {
                val place = if (Sandio.apart) "Return to ${room?.name ?: "call"}"
                    else room?.channels?.firstOrNull { it.id == id }?.name ?: "Voice"
                Title(if (Share.on) "$place · sharing your screen" else place, 14.sp, lines = 1)
                val speaking = others.filter { it.speaking }.map { who(it.key) } + if (Sandio.talking) listOf("You") else emptyList()
                Label(
                    if (Sandio.ringing.isNotEmpty()) "Ringing " + Sandio.ringing.map { who(it.peer) }.distinct().joinToString(", ") + "…"
                    else if (speaking.isNotEmpty()) speaking.distinct().joinToString(", ") + if (speaking.distinct() == listOf("You")) " are speaking" else " speaking"
                    else if (others.isEmpty()) "Just you so far" else "With " + others.map { who(it.key) }.distinct().joinToString(", "),
                    12.sp, Green, lines = 1
                )
            }
            CallKeys(44.dp)
        }
    }
}

private class Seat(val id: String?, val name: String, val note: String?, val muted: Boolean, val speaking: Boolean, val live: Link?, val rings: Boolean = false)

/** What you hear until someone answers. */
@Composable
private fun Ringback(on: Boolean) = DisposableEffect(on) {
    val tone = if (!on) null else runCatching {
        android.media.ToneGenerator(android.media.AudioManager.STREAM_VOICE_CALL, 55).apply { startTone(android.media.ToneGenerator.TONE_SUP_RINGTONE) }
    }.getOrNull()
    onDispose { runCatching { tone?.stopTone(); tone?.release() } }
}

/** The call itself. */
@Composable
fun Stage(room: Room, close: () -> Unit, ring: () -> Unit, reveal: () -> Unit, show: (Member) -> Unit, page: (Page) -> Unit) {
    val id = Sandio.voice
    val others = inside(id ?: "")
    val seats = listOf(Seat(null, Sandio.name, "You", Voice.muted || Voice.deaf, Sandio.talking, null)) + others.map {
        val mine = Sandio.isMine(it.key)
        Seat(room.person(it.key)?.key ?: it.key, who(it.key), if (mine) "On your PC" else null, it.muted, it.speaking, if (it.live) Sandio.links[it.key] else null)
    } + Sandio.ringing.map { room.person(it.peer)?.key ?: it.peer }.distinct().map { Seat(it, who(it), "Ringing…", false, false, null, true) }
    Ringback(Sandio.ringing.isNotEmpty())
    // Pulling the call down leads to the room's channels. The call goes on at the top there.
    var pull by remember { mutableFloatStateOf(0f) }
    var held by remember { mutableStateOf(false) }
    val down by animateFloatAsState(pull, if (held) snap() else spring(0.8f, 400f), label = "pull")
    val list = rememberScrollState()
    val far = with(androidx.compose.ui.platform.LocalDensity.current) { 130.dp.toPx() }
    var status by remember { mutableStateOf(false) }
    val place = room.channels.firstOrNull { it.id == id }
    if (status && place != null) StatusSheet(place) { status = false }
    Column(
        Modifier.fillMaxSize().offset { androidx.compose.ui.unit.IntOffset(0, down.toInt()) }
            .draggable(rememberDraggableState { pull = (pull + it).coerceAtLeast(0f) }, Orientation.Vertical,
                onDragStarted = { held = true; reveal() }, onDragStopped = { speed -> held = false; if (pull > far || speed > 1400) close() else pull = 0f })
            .clip(RoundedCornerShape(if (down > 1f) 30.dp else 0.dp))
            .background(Brush.verticalGradient(listOf(Color(0xff1d1a33), Base, Base))).pointerInput(Unit) {}.safeDrawingPadding(),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Box(Modifier.padding(top = 6.dp).size(40.dp, 4.dp).background(Color(0x55ffffff), CircleShape))
        Row(Modifier.fillMaxWidth().padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Tap("chevron", "Keep talking and go back", onClick = close)
            Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                Title(room.channels.firstOrNull { it.id == id }?.name ?: "Voice", 17.sp, lines = 1)
                Label((if (others.isEmpty()) "Just you" else "${others.size + 1} in voice") + " · " + clock(seconds(Sandio.voiceSince)), 13.sp, Green)
            }
            Tap("phone", "Call someone", onClick = ring)
        }
        val says = Sandio.extras[room.id]?.voice?.get(id)
        Row(Modifier.press(CircleShape, Color(0x22ffffff)) { status = true }.padding(14.dp, 7.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
            Sym("pencil", 14.dp, Gray)
            Label(says ?: "Set a status", 14.sp, if (says != null) Ink else Gray, lines = 1)
        }
        val columns = if (seats.size <= 2) 1 else 2
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            val wide = maxWidth > maxHeight
            val across = if (wide) minOf(seats.size, 4) else columns
            val rows = (seats.size + across - 1) / across
            val high = maxOf(150.dp, (maxHeight - 24.dp - 10.dp * (rows - 1)) / rows)
            Column(Modifier.fillMaxSize().verticalScroll(list, list.maxValue in 24..<Int.MAX_VALUE).padding(12.dp), Arrangement.spacedBy(10.dp)) {
                seats.chunked(across).forEach { line ->
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        line.forEach { s -> key(s.id) { Tile(s, Modifier.weight(1f).height(high), if (rows <= 2 && across == 1) 104 else 74, room.person(s.id ?: "")?.takeIf { it.key != room.me && !s.rings }?.let { m -> { show(m) } }, page) } }
                    }
                }
            }
        }
        if (seats.size == 1) {
            Label("Friends see that you’re here and can join any time.", 14.sp, modifier = Modifier.padding(20.dp, 4.dp))
            if (room.members.any { it.key != room.me && Sandio.callable(it).isNotEmpty() }) Push("Call someone", Modifier.padding(6.dp), "phone", Green, onClick = ring)
        }
        Shared(room)
        val share = rememberShare()
        Row(
            Modifier.padding(12.dp, 10.dp).background(Panel, RoundedCornerShape(32.dp)).border(1.dp, Line, RoundedCornerShape(32.dp)).padding(12.dp, 14.dp, 12.dp, 10.dp),
            Arrangement.spacedBy(4.dp)
        ) {
            val touch = LocalHapticFeedback.current
            val off = Voice.muted || Voice.deaf
            Knob(if (off) "mute" else "mic", if (off) "Unmute" else "Mute", if (off) Muted else Raised) { touch.performHapticFeedback(HapticFeedbackType.LongPress); Sandio.mute() }
            Knob(if (Voice.deaf) "deaf" else "headphones", if (Voice.deaf) "Listen" else "Deafen", if (Voice.deaf) Muted else Raised) { Sandio.deafen() }
            Knob(if (Voice.speaker) "voice" else "phone", if (Voice.speaker) "Speaker" else "Earpiece", if (Voice.speaker) Accent else Raised) { Voice.loud(!Voice.speaker) }
            Knob("screen", if (Share.wanted) "Stop" else "Share", if (Share.wanted) Accent else Raised) { if (Share.wanted) Share.stop() else share() }
            Knob("hangup", "Leave", Red) { touch.performHapticFeedback(HapticFeedbackType.LongPress); Sandio.leaveVoice(null) }
        }
    }
}

@Composable
private fun Tile(s: Seat, modifier: Modifier, face: Int, show: (() -> Unit)?, page: (Page) -> Unit) {
    val edge by animateColorAsStateOf(if (s.speaking) Green else Line)
    val grow by animateFloatAsState(if (s.speaking) 1.05f else 1f, spring(0.5f, 300f), label = "grow")
    Box(modifier.clip(RoundedCornerShape(28.dp)).border(if (s.speaking) 2.5.dp else 1.dp, edge, RoundedCornerShape(28.dp))
        .then(if (show != null) Modifier.clickable(onClickLabel = "Loudness and profile", onClick = show) else Modifier), Alignment.Center) {
        if ((s.id ?: "me") in Sandio.covers) Cover(s.id, Modifier.fillMaxSize()) else Dusk(Modifier.fillMaxSize(), Offset(0.84f, 0.4f))
        Box(Modifier.fillMaxSize().background(Base.copy(alpha = 0.55f)))
        if (s.speaking || s.rings) Waves((face * 1.8f).dp, face.dp, if (s.rings) Sand else Green) { Avatar(s.id, (face * grow).dp, s.speaking) }
        else Avatar(s.id, (face * grow).dp)
        Row(
            Modifier.align(Alignment.BottomStart).padding(10.dp).background(Base.copy(alpha = 0.8f), CircleShape).padding(12.dp, 7.dp),
            Arrangement.spacedBy(7.dp), Alignment.CenterVertically
        ) {
            if (s.rings) Spin(14.dp, Sand) else if (s.muted) Sym("mute", 15.dp, Rose) else if (s.speaking) Bars(size = 14.dp) else Sym("mic", 15.dp, Gray)
            Title(s.name, 14.sp, Modifier.weight(1f, false), lines = 1)
            if (s.note != null) Label(s.note, 12.sp, lines = 1)
        }
        s.live?.let { link ->
            Row(Modifier.align(Alignment.TopEnd).padding(10.dp).press(CircleShape, Accent) { page(Page.Watch(link)) }.padding(14.dp, 9.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
                Sym("screen", 16.dp, Dark)
                Title("Watch", 14.sp, color = Dark)
            }
        }
    }
}

/** Someone is calling. Takes the whole screen, like any call on a phone. */
@Composable
fun Incoming(join: () -> Unit) {
    val link = Sandio.incoming
    var last by remember { mutableStateOf<Link?>(null) }
    if (link != null) last = link
    AnimatedVisibility(link != null, enter = fadeIn() + scaleIn(spring(0.8f, 350f), 1.12f), exit = fadeOut() + slideOutVertically { -it / 6 }) {
        val caller = link ?: last ?: return@AnimatedVisibility
        val touch = LocalHapticFeedback.current
        val app = LocalContext.current
        DisposableEffect(link) {
            val sound = if (link == null) null else runCatching {
                RingtoneManager.getRingtone(app, RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE))?.apply { isLooping = true; play() }
            }.getOrNull()
            if (link != null) touch.performHapticFeedback(HapticFeedbackType.LongPress)
            onDispose { runCatching { sound?.stop() } }
        }
        Box(Modifier.fillMaxSize().pointerInput(Unit) {}) {
            Dusk(Modifier.fillMaxSize(), Offset(0.8f, 0.17f))
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Base.copy(alpha = 0.25f), Base.copy(alpha = 0.9f)))))
            Column(
                Modifier.fillMaxSize().safeDrawingPadding().padding(28.dp).semantics { contentDescription = "Incoming call" },
                Arrangement.SpaceBetween, Alignment.CenterHorizontally
            ) {
                Label("Sandio · ${Sandio.room?.name ?: ""}", 14.sp, Ink, Modifier.padding(top = 16.dp))
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Waves(270.dp, 124.dp, Green) { Avatar(Sandio.room?.person(caller.peer)?.key ?: caller.peer, 124.dp) }
                    Title(who(caller.peer), 32.sp, lines = 1)
                    val place = Sandio.peers[caller.peer]?.voice?.let { v -> Sandio.room?.channels?.firstOrNull { it.id == v }?.name }
                    Label(if (place != null) "is calling you to $place" else "is calling you", 16.sp)
                }
                Row(Modifier.padding(bottom = 24.dp), Arrangement.spacedBy(72.dp)) {
                    Knob("hangup", "Decline", Red, 74.dp) { Sandio.hangUp(false) }
                    Knob("phone", "Join voice", Green, 74.dp, join)
                }
            }
        }
    }
}

/** Everyone who can ring now, and why the others can't. */
@Composable
fun CallSheet(room: Room, call: (Member?) -> Unit, close: () -> Unit) = Menu(close) {
    Title("Call someone", 22.sp)
    val others = room.members.filter { it.key != room.me }.sortedBy { if (Sandio.callable(it).isNotEmpty()) 0 else if (Sandio.whyNot(it)?.startsWith("Already") == true) 1 else 2 }
    val can = others.filter { Sandio.callable(it).isNotEmpty() }
    if (others.isEmpty()) Label("Nobody else is in this room yet. Invite them from the room’s menu.", 15.sp)
    for (m in others) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        val why = Sandio.whyNot(m)
        Avatar(m.key, 44.dp, dim = why != null)
        Column(Modifier.weight(1f)) {
            Named(m.key, m.name, 16.sp)
            Label(if (why == null) "Online" else if (why.startsWith("Already")) why else "Not online", 13.sp, lines = 1)
        }
        if (why == null) Push("Call", icon = "phone", color = Green) { call(m); close() }
    }
    if (can.size > 1) Push("Call everyone", Modifier.fillMaxWidth(), "phone") { call(null); close() }
}
