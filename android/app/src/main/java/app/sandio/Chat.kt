package app.sandio

import kotlinx.coroutines.flow.first
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.*
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.draw.drawBehind
import androidx.compose.foundation.clickable
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.text.appendInlineContent
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

private val clock: DateTimeFormatter = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)
private val calendar: DateTimeFormatter = DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)
private fun at(ts: Long) = Instant.ofEpochMilli(ts.coerceIn(0, 253402300799000)).atZone(ZoneId.systemDefault())
private fun day(ts: Long): LocalDate = at(ts).toLocalDate()
private fun time(ts: Long) = at(ts).format(clock)
private fun date(ts: Long): String = when (val d = day(ts)) {
    LocalDate.now() -> "Today"
    LocalDate.now().minusDays(1) -> "Yesterday"
    else -> d.format(calendar)
}
/** The time today, the date before that. */
fun short(ts: Long): String = if (day(ts) == LocalDate.now()) time(ts) else date(ts)

fun pretty(n: Long): String {
    for ((base, unit) in listOf((1L shl 30) to "GB", (1L shl 20) to "MB", (1L shl 10) to "KB")) {
        if (n >= base) return "%.1f %s".format(n.toDouble() / base, unit)
    }
    return "$n B"
}

private val LINK = Regex("https?://[^\\s<>\"]+")
/** Web addresses in a message, as ranges of its text. */
fun links(body: String): List<IntRange> = LINK.findAll(body).map { m ->
    m.range.first..<m.range.first + m.value.trimEnd('.', ',', ')', '!', '?', ';', ':', '\'').length
}.filter { it.last - it.first > 8 }.toList()

/** Every @name in a message. The longest name that fits wins. */
fun mentions(body: String, names: List<Pair<String, Boolean>>): List<Pair<IntRange, Boolean>> {
    val found = ArrayList<Pair<IntRange, Boolean>>()
    var i = body.indexOf('@')
    while (i >= 0) {
        val best = names.filter { (n, _) -> n.isNotEmpty() && body.startsWith(n, i + 1) && body.getOrNull(i + 1 + n.length)?.isLetterOrDigit() != true }
            .maxByOrNull { (n, own) -> n.length * 2 + if (own) 1 else 0 }
        if (best != null) found.add(i..i + best.first.length to best.second)
        i = body.indexOf('@', i + 1 + (best?.first?.length ?: 0))
    }
    return found
}

private fun styled(body: String, emojis: List<Pair<IntRange, String>>, called: List<Pair<IntRange, Boolean>>) = buildAnnotatedString {
    val look = TextLinkStyles(SpanStyle(Sand, textDecoration = TextDecoration.Underline))
    fun plain(from: Int, to: Int) {
        val at = length - from
        append(body, from, to)
        for ((r, own) in called) if (r.first >= from && r.last < to) addStyle(
            SpanStyle(if (own) Dark else Sand, fontWeight = FontWeight.SemiBold, background = if (own) Accent else Accent.copy(alpha = 0.18f)), at + r.first, at + r.last + 1)
        for (r in links(body.substring(from, to))) addLink(LinkAnnotation.Url(body.substring(from + r.first, from + r.last + 1), look), at + from + r.first, at + from + r.last + 1)
    }
    var at = 0
    for ((r, name) in emojis) {
        plain(at, r.first)
        appendInlineContent(name, ":$name:")
        at = r.last + 1
    }
    plain(at, body.length)
}

/** Up to eight emoji and nothing else. */
fun emoji(body: String): Boolean = body.length <= 24 && body.isNotBlank() && body.codePoints().allMatch {
    Character.isWhitespace(it) || it == 0x200d || it == 0xfe0f || it in 0x2600..0x27bf || it in 0x1f000..0x1faff
}

@Composable
fun ChatPage(room: Room, close: () -> Unit, stage: () -> Unit, call: (Member) -> Unit, show: (Member) -> Unit, page: (Page) -> Unit) {
    val channel = room.channels.firstOrNull { it.id == Sandio.channel }
    DisposableEffect(Unit) {
        Sandio.reading = true
        Sandio.read()
        onDispose { Sandio.reading = false }
    }
    Column(Modifier.fillMaxSize().background(Base).pointerInput(Unit) {}.safeDrawingPadding()) {
        Row(Modifier.fillMaxWidth().padding(6.dp, 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Tap("left", "Back", onClick = close)
            Column(Modifier.weight(1f).padding(horizontal = 6.dp)) {
                Title(channel?.name ?: room.name, 18.sp, lines = 1)
                Presence(room)
            }
            if (Sandio.voice != null) CallPill(stage)
            // With two people, there is only one to call.
            else room.members.singleOrNull { it.key != room.me }?.takeIf { Sandio.callable(it).isNotEmpty() }?.let { other ->
                Tap("phone", "Call ${other.name}", Modifier.padding(end = 6.dp), fill = Panel, size = 44.dp) { call(other) }
            }
        }
        Banners(page)
        Messages(room, Modifier.weight(1f), show, page)
        Composer(room)
    }
}

/** Only the messages and the line to write in, for under something else. */
@Composable
fun Conversation(room: Room, modifier: Modifier, page: (Page) -> Unit) {
    if (room.channels.none { it.id == Sandio.channel }) return
    DisposableEffect(Unit) {
        Sandio.reading = true
        Sandio.read()
        onDispose { Sandio.reading = false }
    }
    Column(modifier.background(Base).navigationBarsPadding().imePadding()) {
        // The channel can be changed here too.
        val texts = room.channels.filter { it.kind == "text" }
        var choose by remember { mutableStateOf(false) }
        Row(Modifier.padding(10.dp, 6.dp).press(CircleShape, Side) { if (texts.size > 1) choose = true }.padding(14.dp, 8.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
            Sym("hash", 16.dp, Sand)
            Title(texts.firstOrNull { it.id == Sandio.channel }?.name ?: "", 15.sp, lines = 1)
            if (texts.size > 1) Sym("chevron", 16.dp, Gray)
        }
        if (choose) Menu({ choose = false }) {
            Title("Channels", 22.sp)
            for (c in texts) Choice(if (c.locked) "lock" else "hash", c.name, if (c.id == Sandio.channel) Accent else Ink) { Sandio.channel = c.id; Sandio.read(); choose = false }
        }
        Messages(room, Modifier.weight(1f), {}, page)
        Composer(room)
    }
}

/** Where messages will be, while they are on their way. */
@Composable
private fun Ghosts(modifier: Modifier) {
    val glow = rememberInfiniteTransition(label = "ghost").animateFloat(0.35f, 0.9f, infiniteRepeatable(tween(800), RepeatMode.Reverse), "glow")
    Column(modifier.fillMaxWidth().padding(16.dp).graphicsLayer { alpha = glow.value }, Arrangement.spacedBy(22.dp, Alignment.Bottom)) {
        for (w in listOf(0.7f, 0.45f, 0.85f, 0.55f, 0.65f)) Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Box(Modifier.size(40.dp).background(Panel, CircleShape))
            Column(Modifier.weight(1f).padding(top = 3.dp), Arrangement.spacedBy(9.dp)) {
                Box(Modifier.fillMaxWidth(0.24f).height(11.dp).background(Panel, CircleShape))
                Box(Modifier.fillMaxWidth(w).height(14.dp).background(Panel, CircleShape))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Messages(room: Room, modifier: Modifier, show: (Member) -> Unit, page: (Page) -> Unit) {
    val at = room.id to (Sandio.channel ?: return)
    val feed = Sandio.feeds[at] ?: Feed()
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    var menu by remember { mutableStateOf<Message?>(null) }
    var sticker by remember { mutableStateOf<Emoji?>(null) }
    sticker?.let { StickerPage(room, it) { sticker = null } }
    LaunchedEffect(at, feed.unread) { Sandio.read() }
    LaunchedEffect(at) { list.scrollToItem(0) }
    val newest = feed.lines.lastOrNull()
    LaunchedEffect(newest?.id) {
        if (newest != null && (newest.sending != null || list.firstVisibleItemIndex <= 2)) list.animateScrollToItem(0)
    }
    LaunchedEffect(at) {
        snapshotFlow { (list.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) to list.layoutInfo.totalItemsCount }
            .distinctUntilChanged().collect { (last, total) -> if (total > 1 && last >= total - 8) Sandio.older() }
    }
    if (feed.lines.isEmpty()) {
        if (!feed.loaded) return Ghosts(modifier)
        return Column(modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
            Badge("chat", 72.dp)
            Title("It’s quiet here", 22.sp)
            Label("Say hello or send a picture.", 15.sp)
        }
    }
    val lines = feed.lines.asReversed()
    val away by remember { derivedStateOf { list.firstVisibleItemIndex > 4 } }
    Box(modifier.fillMaxWidth()) {
        LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(vertical = 10.dp), reverseLayout = true) {
            items(lines.size, { "@" + lines[it].id }) { i ->
                val m = lines[i]
                val above = lines.getOrNull(i + 1)
                val newDay = above == null || day(above.ts) != day(m.ts)
                Column(Modifier.animateItem(fadeInSpec = tween(220), placementSpec = spring(0.85f, 500f))) {
                    if (newDay) Label(date(m.ts), 12.sp, modifier = Modifier.align(Alignment.CenterHorizontally).padding(12.dp).background(Panel, CircleShape).padding(12.dp, 4.dp), weight = FontWeight.SemiBold)
                    val joined = !newDay && above!!.author == m.author && m.ts - above.ts in 0..300_000
                    Line(room, m, joined, { menu = m }, show, { sticker = it }) { page(Page.Look(it, m.author)) }
                }
            }
            if (feed.loading) item("older") { Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.Center) { Spin(20.dp) } }
        }
        androidx.compose.animation.AnimatedVisibility(
            away, Modifier.align(Alignment.BottomEnd).padding(16.dp), scaleIn(spring(0.6f, 500f)) + fadeIn(), scaleOut() + fadeOut()
        ) { Tap("down", "Latest messages", Modifier.border(1.dp, Color(0xff3a3a48), CircleShape), fill = Raised) { scope.launch { list.animateScrollToItem(0) } } }
    }
    menu?.let { m ->
        ModalBottomSheet({ menu = null }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Panel) { Actions(room, m) { menu = null } }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Line(room: Room, m: Message, joined: Boolean, menu: () -> Unit, show: (Member) -> Unit, sticker: (Emoji) -> Unit, look: (Media) -> Unit) {
    val names = remember(room.members) { room.members.flatMap { p -> listOf(p.real, p.name).distinct().map { it to (p.key == room.me) } } }
    val called = remember(m.body, names) { mentions(m.body, names) }
    val mine = m.author != room.me && !m.deleted && called.any { it.second }
    val writer = room.members.firstOrNull { it.key == m.author }
    val touch = LocalHapticFeedback.current
    val hold = { touch.performHapticFeedback(HapticFeedbackType.LongPress); menu() }
    Row(
        Modifier.fillMaxWidth().combinedClickable(onLongClick = hold, onLongClickLabel = "Message options") {
            menu()
        }.then(if (mine) Modifier.background(Accent.copy(alpha = 0.1f)).drawBehind { drawRect(Accent, size = androidx.compose.ui.geometry.Size(3.dp.toPx(), size.height)) } else Modifier).padding(16.dp, if (joined) 2.dp else 10.dp, 16.dp, 2.dp)
    ) {
        val speaking = !Sandio.apart && room.members.firstOrNull { it.key == m.author }?.keys?.any { Sandio.peers[it]?.speaking == true } == true
        if (joined) Spacer(Modifier.width(40.dp)) else Avatar(m.author, 40.dp, speaking, modifier = if (writer != null) Modifier.clickable(onClickLabel = "Profile") { show(writer) } else Modifier)
        Column(Modifier.padding(start = 12.dp).weight(1f)) {
            if (!joined) Row(verticalAlignment = Alignment.CenterVertically) {
                Named(m.author, writer?.name ?: m.name, 15.sp, Modifier.weight(1f, false))
                Label("  " + time(m.ts), 12.sp)
            }
            if (m.deleted) Label("Message deleted", 15.sp)
            else {
                if (m.body.isNotEmpty()) {
                    val own = Sandio.emojis[room.id].orEmpty()
                    val found = remember(m.body, own) { if (own.isEmpty()) emptyList() else Emoji.find(m.body) { n -> own.any { it.name == n } } }
                    // A few emojis alone are shown large.
                    val alone = found.size in 1..8 && found.sumOf { it.first.count() } == m.body.count { !it.isWhitespace() }
                    val large = alone || emoji(m.body)
                    val used = remember(found) { found.map { it.second }.toSet() }
                    // One sticker alone is the message. A few share the line.
                    val tall = if (!alone) 24 else if (found.size == 1) 150 else if (found.size <= 3) 96 else 68
                    Text(
                        remember(m.body, found, called) { styled(m.body, found, called) }, color = if (m.sending != null) Gray else Ink, fontSize = if (large) 44.sp else 16.sp, lineHeight = if (alone) (tall + 6).sp else if (large) 56.sp else 23.sp,
                        inlineContent = remember(used, own, tall) { inline(used, own, tall.sp, hold, sticker) }
                    )
                }
                m.media?.let { Picture(room, it, m, hold, look) }
                if (m.edited) Label("Edited", 11.sp)
            }
            when (m.sending) {
                Sending.Waiting -> Row(Modifier.padding(top = 3.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) { Spin(11.dp, Gray); Label("Sending…", 12.sp) }
                Sending.Failed -> Label("Not sent. Tap for options.", 13.sp, Rose)
                null -> {}
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Picture(room: Room, media: Media, m: Message, hold: () -> Unit, look: (Media) -> Unit) {
    val app = LocalContext.current
    val small = remember(media.poster) { if (media.poster.isEmpty()) null else previewOf(media.poster, 320) }
    val key = "${room.id}-${media.id}"
    val sharp = Stills.ready[key]
    val busy = Stills.busy[key]
    val online = Sandio.holders(m.author).isNotEmpty() || m.author == room.me
    // Only leaving the screen stops it. Trying again waits until the last try is really over.
    LaunchedEffect(key, online) {
        while (key !in Stills.ready) {
            val stop = Stills.want(app, room.id, media, m.author)
            try { snapshotFlow { Stills.busy[key] == null }.first { it } } finally { stop() }
            delay(1500)
        }
    }
    val film = Stills.films[key]
    val shown by animateFloatAsState(busy ?: 0f, label = "loaded")
    val what = when (media.kind) { Kind.Image -> "Picture"; Kind.Gif -> "GIF"; Kind.Video -> "Video" }
    val from = sharp ?: small
    val ratio = if (from == null) 1.6f else (from.width.toFloat() / from.height).coerceIn(0.6f, 2.6f)
    BoxWithConstraints(Modifier.padding(top = 6.dp, bottom = 4.dp)) {
        val width = minOf(maxWidth, 360.dp, 380.dp * ratio)
        Box(
            Modifier.width(width).aspectRatio(ratio).clip(RoundedCornerShape(20.dp)).background(Panel)
                .combinedClickable(onLongClick = hold) { if (m.sending == null) look(media) }
                .semantics { contentDescription = "$what ${media.name}" }, Alignment.Center
        ) {
            if (small != null) Image(remember(small) { small.asImageBitmap() }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            else if (sharp == null) Sym(if (media.kind == Kind.Video) "play" else "image", 32.dp, Gray)
            androidx.compose.animation.AnimatedVisibility(sharp != null, enter = fadeIn(tween(300)), exit = fadeOut()) {
                sharp?.let { Image(remember(it) { it.asImageBitmap() }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
            }
            if (film != null) Moving(film, Modifier.fillMaxSize())
            if (media.kind == Kind.Video) Box(Modifier.size(62.dp).background(Base.copy(alpha = 0.78f), CircleShape).border(1.dp, Color(0x33ffffff), CircleShape), Alignment.Center) { Sym("play", 27.dp) }
            val note = when {
                media.kind == Kind.Video -> "Video · ${pretty(media.size)}"
                sharp == null && busy != null -> (if (media.kind == Kind.Gif) "GIF · " else "") + pretty(media.size)
                film != null -> null
                media.kind == Kind.Gif -> if (sharp == null && online) "GIF · ${pretty(media.size)} · Tap to play" else "GIF"
                sharp == null && !online -> "Preview only"
                else -> null
            }
            if (note != null) Row(
                Modifier.align(Alignment.BottomStart).padding(9.dp).background(Base.copy(alpha = 0.8f), CircleShape).padding(11.dp, 5.dp),
                Arrangement.spacedBy(7.dp), Alignment.CenterVertically
            ) {
                if (sharp == null && busy != null && media.kind != Kind.Video) CircularProgressIndicator({ shown }, Modifier.size(13.dp), Sand, 2.dp, Raised)
                Label(note, 12.sp, Ink, weight = FontWeight.SemiBold)
            }
        }
    }
}

private var editing by mutableStateOf<Message?>(null)

@Composable
fun Choice(icon: String, text: String, color: Color = Ink, click: () -> Unit) = Row(
    Modifier.fillMaxWidth().press(RoundedCornerShape(18.dp), onClick = click).padding(10.dp, 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically
) {
    Badge(icon, 42.dp, if (color == Ink) Sand else color)
    Title(text, 16.sp, color = color)
}

@Composable
private fun Actions(room: Room, m: Message, close: () -> Unit) {
    val app = LocalContext.current
    var sure by remember { mutableStateOf(false) }
    val mine = m.author == room.me
    val theirs = room.members.firstOrNull { it.key == m.author }?.role
    Column(Modifier.padding(horizontal = 14.dp).padding(bottom = 20.dp).navigationBarsPadding(), Arrangement.spacedBy(4.dp)) {
        Row(Modifier.fillMaxWidth().padding(8.dp, 0.dp, 8.dp, 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Avatar(m.author, 38.dp)
            Column(Modifier.weight(1f)) {
                Title(room.members.firstOrNull { it.key == m.author }?.name ?: m.name, 15.sp, lines = 1)
                Label(m.body.ifEmpty { "${date(m.ts)}, ${time(m.ts)}" }, 13.sp, lines = 1)
            }
        }
        if (m.sending == Sending.Failed) Choice("send", "Try again") { Sandio.retry(m.id); close() }
        if (m.body.isNotEmpty()) Choice("copy", "Copy text") {
            app.getSystemService(android.content.ClipboardManager::class.java)
                .setPrimaryClip(android.content.ClipData.newPlainText("Message", m.body))
            close()
        }
        if (mine && !m.deleted && m.sending == null) Choice("pencil", "Edit") { editing = m; close() }
        if (!m.deleted && m.sending == null && (mine || rank(room.role) >= 1 && rank(room.role) > rank(theirs))) {
            Choice("trash", if (sure) "Delete for everyone?" else "Delete", Rose) { if (sure) { Sandio.delete(m.id); close() } else sure = true }
        }
    }
}

@Composable
private fun RowScope.Way(icon: String, text: String, click: () -> Unit) = Column(
    Modifier.weight(1f).press(RoundedCornerShape(20.dp), Panel, onClick = click).padding(8.dp, 14.dp), Arrangement.spacedBy(9.dp), Alignment.CenterHorizontally
) {
    Badge(icon, 44.dp)
    Label(text, 13.sp, Ink, weight = FontWeight.SemiBold, lines = 1)
}

@Composable
private fun Composer(room: Room) {
    val channel = room.channels.firstOrNull { it.id == Sandio.channel } ?: return
    // The banner above says why.
    if (room.writes != null) return
    if (channel.locked && rank(room.role) < 1) {
        return Row(Modifier.fillMaxWidth().padding(20.dp), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
            Sym("lock", 15.dp, Gray)
            Label("Only moderators can write here.", 14.sp)
        }
    }
    val drafts = remember { mutableStateMapOf<String, TextFieldValue>() }
    val key = room.id + channel.id
    var attach by remember { mutableStateOf(false) }
    var edited by remember { mutableStateOf(TextFieldValue("")) }
    var focused by remember { mutableStateOf(false) }
    val change = editing
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(change?.id) {
        change?.let {
            edited = TextFieldValue(it.body, TextRange(it.body.length))
            delay(300) // The menu has to close before the keyboard can open.
            focus.requestFocus()
            keyboard?.show()
        }
    }
    var tray by remember { mutableStateOf(false) }
    var manage by remember { mutableStateOf(false) }
    if (manage) EmojiMenu(room) { manage = false }
    BackHandler(change != null || attach || tray) { editing = null; attach = false; tray = false }
    LaunchedEffect(key) { editing = null }
    val text = if (change != null) edited else drafts[key] ?: TextFieldValue("")
    // Where the person was when they opened the picker.
    var target by rememberSaveable { mutableStateOf("") }
    val picture = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        val (at, to) = target.split('/').takeIf { it.size == 2 } ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            Sandio.sendPicture(uri, (drafts[at + to]?.text ?: "").trim(), at to to)
            drafts.remove(at + to)
        }
    }
    var own by rememberSaveable { mutableStateOf(false) }
    val file = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { if (it != null) Sandio.sendFile(it, own, target) }
    Column(Modifier.animateContentSize(spring(0.85f, 500f))) {
        if (Sandio.preparing) Row(Modifier.padding(22.dp, 6.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
            Spin(14.dp)
            Label("Preparing your picture…", 13.sp, Sand)
        }
        if (change != null) Row(Modifier.padding(start = 22.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Sym("pencil", 16.dp, Sand)
            Label("Editing your message", 14.sp, Sand, Modifier.weight(1f).padding(start = 9.dp))
            Tap("close", "Stop editing", color = Gray) { editing = null }
        }
        fun write(v: TextFieldValue) { if (v.text.toByteArray().size <= 8192) { if (change != null) edited = v else drafts[key] = v } }
        /** Over the letters that were typed for it, or where the cursor is. */
        fun put(name: String, from: Int) {
            val end = text.selection.max.coerceAtMost(text.text.length)
            val start = from.coerceIn(0, end)
            write(TextFieldValue(text.text.substring(0, start) + ":$name: " + text.text.substring(end), TextRange(start + name.length + 3)))
        }
        // "Mention" on someone's card puts their name here.
        LaunchedEffect(Sandio.mention, key) {
            val name = Sandio.mention ?: return@LaunchedEffect
            Sandio.mention = null
            editing = null
            val now = drafts[key] ?: TextFieldValue("")
            val at = now.selection.max.coerceAtMost(now.text.length)
            val before = now.text.substring(0, at)
            val word = (if (before.isEmpty() || before.last().isWhitespace()) "" else " ") + "@$name "
            drafts[key] = TextFieldValue(before + word + now.text.substring(at), TextRange(at + word.length))
            delay(350) // The card has to close before the keyboard can open.
            focus.requestFocus()
            keyboard?.show()
        }
        val known = Sandio.emojis[room.id].orEmpty()
        val hints = remember(text, known) { if (known.isEmpty()) null else Emoji.hints(text.text.substring(0, text.selection.max.coerceAtMost(text.text.length)), known) }
        if (hints != null) EmojiHints(hints.second) { put(it, hints.first) }
        if (tray) EmojiTray(room, { put(it, text.selection.min) }) { manage = true }
        if (attach && change == null) Row(Modifier.padding(12.dp, 6.dp), Arrangement.spacedBy(8.dp)) {
            Way("image", "Photo or video") {
                attach = false
                target = room.id + '/' + channel.id
                picture.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
            }
            if (!Sandio.apart && Sandio.peers.keys.any(Sandio::isMine)) Way("screen", "File to my PC") { attach = false; own = true; target = room.id; file.launch(arrayOf("*/*")) }
            if (!Sandio.apart) Way("users", "File to all") { attach = false; own = false; target = room.id; file.launch(arrayOf("*/*")) }
        }
        val edge by animateColorAsStateOf(if (focused) Accent.copy(alpha = 0.6f) else Line)
        Row(
            Modifier.padding(12.dp, 6.dp, 12.dp, 10.dp).clip(RoundedCornerShape(28.dp)).background(Side).border(1.dp, edge, RoundedCornerShape(28.dp)).padding(5.dp),
            verticalAlignment = Alignment.Bottom
        ) {
            val turn by animateFloatAsState(if (attach) 45f else 0f, spring(0.5f, 500f), label = "turn")
            if (change == null) Tap("plus", if (attach) "Close attachments" else "Attach", Modifier.rotate(turn), fill = Panel, size = 46.dp) { attach = !attach; if (attach) tray = false }
            BasicTextField(
                text, ::write, Modifier.weight(1f).focusRequester(focus).onFocusChanged { focused = it.isFocused }.semantics { contentDescription = "Message" },
                textStyle = TextStyle(Ink, 16.sp, lineHeight = 22.sp), maxLines = 6, cursorBrush = SolidColor(Accent),
                keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences)
            ) { field ->
                Box(Modifier.heightIn(min = 46.dp).padding(14.dp, 12.dp), Alignment.CenterStart) {
                    if (text.text.isEmpty()) Label("Message ${channel.name}", 16.sp, lines = 1)
                    field()
                }
            }
            Tap("smile", if (tray) "Close emojis" else "Emojis", color = if (tray) Accent else Gray, size = 46.dp) { tray = !tray; if (tray) attach = false }
            val ready = text.text.isNotBlank()
            val size by animateFloatAsState(if (ready) 1f else 0.86f, spring(0.45f, 600f), label = "send")
            Tap(
                if (change != null) "check" else "send", if (change != null) "Save changes" else "Send", Modifier.graphicsLayer { scaleX = size; scaleY = size },
                if (ready) Dark else Gray, if (ready) Accent else Panel, 46.dp
            ) {
                if (!ready) return@Tap
                val body = text.text.trim().replace("\u0000", "")
                if (change != null) {
                    if (body != change.body) Sandio.edit(change.id, body)
                    editing = null
                } else {
                    Sandio.post(body)
                    drafts.remove(key)
                }
            }
        }
    }
}
