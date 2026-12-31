package app.sandio

import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

/** What covers the chat. */
sealed interface Page {
    data object Settings : Page
    data class Watch(val link: Link) : Page
    data class Look(val media: Media, val author: String) : Page
}

@Composable
fun Main() {
    Box(Modifier.fillMaxSize().background(Base)) {
        when (Sandio.phase) {
            Phase.Starting -> {}
            Phase.Broken -> Broken()
            Phase.Link -> Linking()
            Phase.Ready -> Home()
        }
        Notice(Modifier.align(Alignment.BottomCenter))
    }
}

@Composable
private fun Notice(modifier: Modifier) {
    val text = Sandio.notice ?: return
    LaunchedEffect(text) { delay(5000); if (Sandio.notice == text) Sandio.notice = null }
    Box(
        modifier.safeDrawingPadding().padding(start = 16.dp, end = 16.dp, bottom = if (Sandio.voice != null) 152.dp else 76.dp).clip(RoundedCornerShape(12.dp))
            .background(Raised).clickable { Sandio.notice = null }.padding(16.dp, 12.dp)
    ) { Label(text, 14.sp, Ink) }
}

@Composable
private fun Broken() = Column(
    Modifier.fillMaxSize().safeDrawingPadding().padding(28.dp), Arrangement.spacedBy(14.dp, Alignment.CenterVertically)
) {
    Title("Sandio’s saved data can’t be read", 22.sp)
    Label("Your rooms and messages are still on your PC. Start over here, then link this phone again. Unlink the old one on your PC.")
    Push("Start over", color = Blue) { Sandio.startOver() }
}

// Linking

@Composable
private fun Linking() {
    var code by rememberSaveable { mutableStateOf("") }
    var device by rememberSaveable { mutableStateOf(cleanName(Build.MODEL ?: "", "Phone")) }
    val focus = LocalFocusManager.current
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(28.dp),
        Arrangement.spacedBy(16.dp)
    ) {
        Spacer(Modifier.height(24.dp))
        Image(painterResource(R.drawable.mark), null, Modifier.size(52.dp))
        val pair = Sandio.pairing
        if (pair != null) {
            Title("Same numbers on your PC?", 26.sp)
            Label("Continue only if “${pair.name}” shows exactly these numbers.")
            Digits(pair.numbers)
            if (pair.accepted) Label("Now confirm on your PC.", 15.sp, Green) else {
                Push("Numbers match", Modifier.fillMaxWidth(), "check", Blue) { Sandio.answerPair(true) }
                Push("They don’t match", Modifier.fillMaxWidth()) { Sandio.answerPair(false) }
            }
        } else if (Sandio.linking) {
            Title("Looking for your PC…", 26.sp)
            Label("Keep the code open in Sandio on your PC. Both devices need a network connection.")
            LinearProgressIndicator(Modifier.fillMaxWidth(), Blue, Raised)
            Push("Cancel", Modifier.fillMaxWidth()) { Sandio.cancelLink() }
        } else {
            Title("Be yourself on this phone", 26.sp)
            Label("Link it to Sandio on your PC. You’ll have the same name, rooms and messages on both.")
            Step("1", "On your PC, open Settings, then Your phone.")
            Step("2", "Choose Link a phone and type the code here.")
            Entry(
                code, { code = Code.tidy(it) }, "Code from your PC", Modifier.fillMaxWidth(),
                style = TextStyle(Ink, 20.sp, fontFamily = FontFamily.Monospace),
                keys = KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false), visual = Grouped
            )
            Entry(device, { device = it.take(32) }, "Name of this phone", Modifier.fillMaxWidth())
            val bytes = Code.parse(code)
            Push("Link this phone", Modifier.fillMaxWidth(), color = Blue, enabled = bytes != null) {
                focus.clearFocus()
                Sandio.link(bytes!!, device)
            }
        }
    }
}

@Composable
private fun Step(n: String, text: String) = Row(verticalAlignment = Alignment.CenterVertically) {
    Box(Modifier.size(30.dp).background(Raised, RoundedCornerShape(9.dp)), Alignment.Center) { Title(n, 14.sp, color = Lilac) }
    Label(text, 15.sp, Ink, Modifier.padding(start = 12.dp))
}

@Composable
private fun Digits(text: String) = Box(
    Modifier.fillMaxWidth().background(Side, RoundedCornerShape(14.dp)).padding(8.dp, 20.dp), Alignment.Center
) { Text(text, color = Ink, fontSize = 25.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Bold, maxLines = 1) }

// Home

@Composable
private fun Home() {
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    var page by remember { mutableStateOf<Page?>(null) }
    val focus = LocalFocusManager.current
    val app = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= 33 && app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            ask.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
    LaunchedEffect(drawer.isOpen) { if (drawer.isOpen) focus.clearFocus() }
    BackHandler(drawer.isOpen) { scope.launch { drawer.close() } }
    ModalNavigationDrawer(
        drawerState = drawer, gesturesEnabled = page == null,
        drawerContent = {
            ModalDrawerSheet(Modifier.widthIn(max = 320.dp), drawerContainerColor = Side, windowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical + WindowInsetsSides.Start)) {
                Sidebar({ scope.launch { drawer.close() } }) { page = it; scope.launch { drawer.close() } }
            }
        }
    ) {
        Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding()) {
            TopBar { scope.launch { drawer.open() } }
            Banners { page = it }
            val room = Sandio.room
            if (room?.open == true && Sandio.channel != null) {
                Chat(room, Modifier.weight(1f)) { page = it }
                VoiceBar(room)
                Composer(room)
            } else {
                Status(room, Modifier.weight(1f))
                VoiceBar(room)
            }
        }
    }
    when (val p = page) {
        Page.Settings -> SettingsPage { page = null }
        is Page.Watch -> WatchPage(p.link) { page = null }
        is Page.Look -> MediaPage(p.media, p.author) { page = null }
        null -> {}
    }
}

@Composable
private fun TopBar(menu: () -> Unit) {
    val room = Sandio.room
    val channel = room?.channels?.firstOrNull { it.id == Sandio.channel }
    val unread = Sandio.feeds.any { it.value.unread }
    Row(Modifier.fillMaxWidth().height(58.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box {
            Tap("chat", if (unread) "Rooms and people, unread messages" else "Rooms and people", onClick = menu)
            if (unread) Box(Modifier.align(Alignment.TopEnd).padding(10.dp)) { Dot(Red) }
        }
        Column(Modifier.weight(1f).clickable(onClick = menu).padding(6.dp, 4.dp)) {
            Title(channel?.name ?: room?.name ?: "Sandio", 17.sp, lines = 1)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Dot(if (Sandio.connected) Green else Red)
                Label("  " + listOfNotNull(room?.name?.takeIf { channel != null }, here(room)).joinToString(" · "), 12.sp, lines = 1)
            }
        }
    }
}

/** People with this room open. A person with two devices counts once. */
private fun present(room: Room): List<Member> =
    room.members.filter { m -> m.key != room.me && m.keys.any { it in Sandio.peers } }

private fun here(room: Room?): String {
    if (!Sandio.connected) return "Connecting…"
    val n = room?.takeIf { it.open }?.let { present(it).size } ?: return "Connected"
    return when (n) { 0 -> "Nobody else here"; 1 -> "1 other here"; else -> "$n others here" }
}

@Composable
private fun Banners(open: (Page) -> Unit) {
    Sandio.requests.firstOrNull { it.link.room == Sandio.active }?.let { r ->
        Banner {
            Title("Someone wants to join", 15.sp)
            Label("Compare these numbers with theirs before approving.", 13.sp)
            Digits(r.numbers)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Push("Block", Modifier.weight(1f)) { Sandio.answer(r, false) }
                Push("Numbers match", Modifier.weight(1.6f), color = Blue) { Sandio.answer(r, true) }
            }
        }
    }
    Sandio.incoming?.let { link ->
        val join = rememberVoice { Sandio.hangUp(true) }
        Banner {
            Title("${who(link.peer)} is calling", 15.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Push("Decline", Modifier.weight(1f)) { Sandio.hangUp(false) }
                Push("Join voice", Modifier.weight(1f), "phone", Blue, onClick = join)
            }
        }
    }
    Sandio.offers.entries.firstOrNull()?.let { (link, o) ->
        Banner {
            Title("${who(link.peer)} wants to send you a file", 15.sp)
            Label("${o.name}  ·  ${pretty(o.size)}", 13.sp, lines = 2)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Push("Decline", Modifier.weight(1f)) { link.answerOffer(false) }
                Push("Save", Modifier.weight(1f), "download", Blue) { link.answerOffer(true) }
            }
        }
    }
    for (t in Sandio.transfers.toList()) Banner {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Label(when {
                    !t.sending -> "Receiving ${t.name}"
                    t.progress <= 0f -> "Waiting for ${if (Sandio.isMine(t.link.peer)) "your PC" else who(t.link.peer)} to accept ${t.name}"
                    else -> "Sending ${t.name}"
                }, 13.sp, Ink, lines = 1)
                LinearProgressIndicator({ t.progress }, Modifier.fillMaxWidth().padding(top = 8.dp), Blue, Raised, drawStopIndicator = {})
            }
            Tap("close", "Cancel transfer") { t.link.cancelTransfer(t.sending) }
        }
    }
    Sandio.peers.values.firstOrNull { it.live }?.let { p ->
        Banner {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Sym("screen", 20.dp, Lilac)
                Label("${who(p.key)} is sharing a screen", 14.sp, Ink, Modifier.weight(1f), lines = 2)
                Push("Watch", color = Blue) { Sandio.links[p.key]?.let { open(Page.Watch(it)) } }
            }
        }
    }
}

@Composable
private fun Banner(content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier.fillMaxWidth().padding(10.dp, 4.dp).clip(RoundedCornerShape(14.dp)).background(Panel).padding(14.dp),
    Arrangement.spacedBy(10.dp), content = content
)

private fun who(device: String) = Sandio.room?.person(device)?.name ?: Sandio.peers[device]?.name ?: "Someone"

@Composable
private fun Status(room: Room?, modifier: Modifier) {
    val (icon, head, body) = when {
        Sandio.order.isEmpty() -> Triple("home", "No rooms yet", "Create or join a room on your PC. It appears here by itself while both are connected.")
        room == null || room.state == "joining" -> Triple("radar", "Getting your rooms…", "Keep Sandio open on your PC for a moment.")
        room.state == "removed" -> Triple("leave", "You’re no longer in this room", "Leave it on your PC, or ask for a new code there.")
        room.state == "failed" -> Triple("wifi", "This room couldn’t be opened", room.error ?: "Your other rooms are fine.")
        room.state == "legacy" -> Triple("home", "This room is from an older Sandio", "Upgrade it on your PC first.")
        else -> Triple("radar", "Opening room…", "")
    }
    Column(modifier.fillMaxWidth().padding(36.dp), Arrangement.spacedBy(12.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        Sym(icon, 34.dp, Lilac)
        Title(head, 21.sp)
        Text(body, color = Gray, fontSize = 15.sp, textAlign = TextAlign.Center, lineHeight = 21.sp)
    }
}

// Rooms, channels and people

@Composable
private fun Sidebar(close: () -> Unit, open: (Page) -> Unit) {
    val room = Sandio.room
    Column(Modifier.fillMaxHeight()) {
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(12.dp)) {
            item { Head("ROOMS") }
            items(Sandio.order) { id ->
                val r = Sandio.rooms[id]
                val on = id == Sandio.active
                Item(on, { Sandio.select(id) }) {
                    Sym("home", 18.dp, if (on) Lilac else Gray)
                    Title(r?.name ?: "Room", 15.sp, Modifier.weight(1f), if (on) Ink else Gray, 1)
                    if (!on && Sandio.feeds.any { it.key.first == id && it.value.unread }) Dot(Red)
                }
            }
            if (room?.open == true) {
                item { Head("CHANNELS") }
                items(room.channels.filter { !it.voice }) { c ->
                    val on = c.id == Sandio.channel
                    val unread = Sandio.feeds[room.id to c.id]?.unread == true
                    Item(on, { Sandio.channel = c.id; Sandio.read(); close() }) {
                        Sym(if (c.locked) "lock" else "hash", 18.dp, Gray)
                        Title(c.name, 15.sp, Modifier.weight(1f), if (on || unread) Ink else Gray, 1)
                        if (unread) Dot(Red)
                    }
                }
                items(room.channels.filter { it.voice }) { c -> VoiceChannel(room, c, close) }
                val here = present(room)
                item { Head("HERE NOW   ${here.size + 1}") }
                item { Person(room.members.first { it.key == room.me }, "You", true) }
                items(here) { m ->
                    val devices = m.keys.mapNotNull { Sandio.peers[it] }
                    val pc = devices.any { it.key == m.key }
                    Person(m, listOfNotNull(if (pc) "Online" else m.devices.firstOrNull { d -> devices.any { it.key == d.key } }?.name, title(m.role)).joinToString(" · "), true)
                }
                val away = room.members.filter { it.key != room.me && it !in here }
                if (away.isNotEmpty()) {
                    item { Head("OFFLINE   ${away.size}") }
                    items(away) { Person(it, title(it.role) ?: "", false) }
                }
            }
        }
        Item(false, { open(Page.Settings) }, Modifier.padding(12.dp)) {
            Avatar(null, 38.dp)
            Title(Sandio.name, 15.sp, Modifier.weight(1f), lines = 1)
            Box(Modifier.semantics { contentDescription = "Settings" }) { Sym("gear", 20.dp, Gray) }
        }
    }
}

private fun title(role: String) = when (role) { "owner" -> "Owner"; "admin" -> "Admin"; "moderator" -> "Moderator"; else -> null }

@Composable
private fun Head(text: String) = Label(text, 12.sp, modifier = Modifier.padding(8.dp, 18.dp, 8.dp, 6.dp), weight = FontWeight.Bold)

@Composable
private fun Item(on: Boolean, click: () -> Unit, modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) = Row(
    modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp)).background(if (on) Panel else Side)
        .clickable(onClick = click).padding(10.dp, 4.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically, content
)

@Composable
private fun Person(m: Member, state: String, here: Boolean) = Row(
    Modifier.fillMaxWidth().padding(8.dp, 6.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically
) {
    val me = Sandio.room?.me == m.key
    val speaking = if (me) Sandio.talking else m.keys.any { Sandio.peers[it]?.speaking == true }
    Avatar(m.key, 36.dp, speaking, !here)
    Column(Modifier.weight(1f)) {
        Title(m.name, 14.sp, color = if (here) Ink else Gray, lines = 1)
        if (state.isNotEmpty()) Label(state, 12.sp, lines = 1)
    }
}

/** Asks for the microphone the first time, then runs [then]. */
@Composable
private fun rememberVoice(then: () -> Unit): () -> Unit {
    val app = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        if (it) then() else Sandio.notice = "Allow the microphone for Sandio in Android’s settings to talk."
    }
    return {
        if (app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) then()
        else ask.launch(Manifest.permission.RECORD_AUDIO)
    }
}

@Composable
private fun VoiceChannel(room: Room, c: Channel, close: () -> Unit) {
    val join = rememberVoice { Sandio.joinVoice(c.id); close() }
    val inside = Sandio.voice == c.id
    Item(inside, { if (!inside) join() }) {
        Sym("voice", 18.dp, if (inside) Green else Gray)
        Title(c.name, 15.sp, Modifier.weight(1f), if (inside) Ink else Gray, 1)
        if (!inside) Label("Join", 13.sp, Lilac)
    }
    for (p in Sandio.peers.values.filter { it.voice == c.id }) Row(
        Modifier.padding(start = 38.dp, top = 3.dp, bottom = 3.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically
    ) {
        Avatar(room.person(p.key)?.key ?: p.key, 24.dp, p.speaking)
        Label(if (Sandio.isMine(p.key)) "You, on your PC" else who(p.key), 13.sp, if (p.speaking) Green else Gray, lines = 1)
        if (p.muted) Sym("mute", 14.dp, Gray)
    }
}

@Composable
private fun VoiceBar(room: Room?) {
    val id = Sandio.voice ?: return
    val others = Sandio.peers.values.filter { it.voice == id }
    Row(
        Modifier.fillMaxWidth().padding(10.dp, 4.dp).clip(RoundedCornerShape(14.dp)).background(Panel).padding(start = 14.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
            Title(room?.channels?.firstOrNull { it.id == id }?.name ?: "Voice", 14.sp, color = Green, lines = 1)
            val speaking = others.filter { it.speaking }.map { who(it.key) } + if (Sandio.talking) listOf("You") else emptyList()
            Label(
                if (speaking.isNotEmpty()) speaking.distinct().joinToString(", ") + " speaking"
                else if (others.isEmpty()) "Just you" else "With " + others.map { who(it.key) }.distinct().joinToString(", "),
                12.sp, lines = 1
            )
        }
        Tap(if (Voice.silent || Voice.muted) "mute" else "mic", if (Voice.muted) "Unmute" else "Mute", color = if (Voice.muted || Voice.deaf) Red else Ink) { Sandio.mute() }
        Tap(if (Voice.deaf) "deaf" else "headphones", if (Voice.deaf) "Hear others" else "Stop hearing others", color = if (Voice.deaf) Red else Ink) { Sandio.deafen() }
        Tap(if (Voice.speaker) "voice" else "phone", if (Voice.speaker) "Use the earpiece" else "Use the speaker") { Voice.loud(!Voice.speaker) }
        Tap("hangup", "Leave voice", color = Red) { Sandio.leaveVoice(null) }
    }
}

// Chat

private val clock: DateTimeFormatter = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)
private val calendar: DateTimeFormatter = DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)
private fun day(ts: Long): LocalDate = Instant.ofEpochMilli(ts.coerceIn(0, 253402300799000)).atZone(ZoneId.systemDefault()).toLocalDate()
private fun time(ts: Long) = Instant.ofEpochMilli(ts.coerceIn(0, 253402300799000)).atZone(ZoneId.systemDefault()).format(clock)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Chat(room: Room, modifier: Modifier, open: (Page) -> Unit) {
    val at = room.id to Sandio.channel!!
    val feed = Sandio.feeds[at] ?: Feed()
    val list = rememberLazyListState()
    var menu by remember { mutableStateOf<Message?>(null) }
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
        return Column(modifier.fillMaxWidth(), Arrangement.Center, Alignment.CenterHorizontally) {
            Title(if (feed.loaded) "No messages yet" else "Loading…", 18.sp)
        }
    }
    val lines = feed.lines.asReversed()
    LazyColumn(modifier.fillMaxWidth(), list, PaddingValues(vertical = 8.dp), reverseLayout = true) {
        items(lines.size, { lines[it].id }) { i ->
            val m = lines[i]
            val above = lines.getOrNull(i + 1)
            val newDay = above == null || day(above.ts) != day(m.ts)
            Column {
                if (newDay) Label(if (day(m.ts) == LocalDate.now()) "Today" else day(m.ts).format(calendar), 12.sp,
                    modifier = Modifier.align(Alignment.CenterHorizontally).padding(12.dp), weight = FontWeight.Bold)
                val joined = !newDay && above!!.author == m.author && m.ts - above.ts in 0..300_000
                Line(room, m, joined, { menu = m }) { open(Page.Look(it, m.author)) }
            }
        }
    }
    menu?.let { m ->
        ModalBottomSheet({ menu = null }, containerColor = Panel) { Actions(room, m) { menu = null } }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Line(room: Room, m: Message, joined: Boolean, menu: () -> Unit, look: (Media) -> Unit) = Row(
    Modifier.fillMaxWidth().combinedClickable(onLongClick = menu, onLongClickLabel = "Message options") {
        if (m.sending == Sending.Failed) Sandio.retry(m.id)
    }.padding(14.dp, if (joined) 2.dp else 8.dp, 14.dp, 2.dp)
) {
    if (joined) Spacer(Modifier.width(38.dp)) else Avatar(m.author, 38.dp)
    Column(Modifier.padding(start = 12.dp).weight(1f)) {
        if (!joined) Row(verticalAlignment = Alignment.Bottom) {
            Title(room.members.firstOrNull { it.key == m.author }?.name ?: m.name, 15.sp, Modifier.weight(1f, false), lines = 1)
            Label("  " + time(m.ts), 12.sp)
        }
        if (m.deleted) Label("Message deleted", 15.sp)
        else {
            if (m.body.isNotEmpty()) Label(m.body, 15.sp, if (m.sending != null) Gray else Ink)
            m.media?.let { Card(it, m, look) }
            if (m.edited) Label("Edited", 11.sp)
        }
        when (m.sending) {
            Sending.Waiting -> Label("Sending…", 12.sp)
            Sending.Failed -> Label("Not sent. Tap to try again.", 12.sp, Red)
            null -> {}
        }
    }
}

@Composable
private fun Card(media: Media, m: Message, look: (Media) -> Unit) {
    val img = remember(media.poster) { if (media.poster.isEmpty()) null else previewOf(media.poster, 320) }
    val what = when (media.kind) { Kind.Image -> "Picture"; Kind.Gif -> "GIF"; Kind.Video -> "Video" }
    Column(
        Modifier.padding(top = 6.dp).widthIn(max = 300.dp).clip(RoundedCornerShape(14.dp)).background(Panel)
            .clickable { if (m.sending == null) look(media) }.semantics { contentDescription = "$what ${media.name}" }
    ) {
        Box(contentAlignment = Alignment.Center) {
            if (img != null) Image(
                remember(img) { img.asImageBitmap() }, null,
                Modifier.fillMaxWidth().aspectRatio((img.width.toFloat() / img.height).coerceIn(0.6f, 2.5f)),
                contentScale = androidx.compose.ui.layout.ContentScale.Crop
            ) else Box(Modifier.fillMaxWidth().height(120.dp), Alignment.Center) { Sym("file", 30.dp, Gray) }
            if (media.kind != Kind.Image) Box(Modifier.background(Base.copy(alpha = 0.75f), RoundedCornerShape(12.dp)).padding(12.dp)) { Sym("play", 24.dp) }
        }
        Row(Modifier.padding(12.dp, 9.dp)) {
            Label(what, 12.sp, Ink, Modifier.weight(1f), FontWeight.SemiBold)
            Label(pretty(media.size), 12.sp)
        }
    }
}

fun pretty(n: Long): String {
    for ((base, unit) in listOf((1L shl 30) to "GB", (1L shl 20) to "MB", (1L shl 10) to "KB")) {
        if (n >= base) return "%.1f %s".format(n.toDouble() / base, unit)
    }
    return "$n B"
}

private var editing by mutableStateOf<Message?>(null)

@Composable
private fun Actions(room: Room, m: Message, close: () -> Unit) {
    val app = LocalContext.current
    var sure by remember { mutableStateOf(false) }
    val mine = m.author == room.me
    val theirs = room.members.firstOrNull { it.key == m.author }?.role
    Column(Modifier.padding(horizontal = 16.dp).padding(bottom = 24.dp).navigationBarsPadding(), Arrangement.spacedBy(8.dp)) {
        Label("${time(m.ts)}, ${day(m.ts).format(calendar)}", 13.sp)
        if (m.body.isNotEmpty()) Push("Copy text", Modifier.fillMaxWidth(), "copy") {
            app.getSystemService(android.content.ClipboardManager::class.java)
                .setPrimaryClip(android.content.ClipData.newPlainText("Message", m.body))
            close()
        }
        if (mine && !m.deleted && m.sending == null) Push("Edit", Modifier.fillMaxWidth(), "chat") { editing = m; close() }
        if (!m.deleted && m.sending == null && (mine || rank(room.role) >= 1 && rank(room.role) > rank(theirs))) {
            Push(if (sure) "Delete for everyone?" else "Delete", Modifier.fillMaxWidth(), "close", if (sure) Red else Raised) {
                if (sure) { Sandio.delete(m.id); close() } else sure = true
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Composer(room: Room) {
    val channel = room.channels.firstOrNull { it.id == Sandio.channel } ?: return
    if (channel.locked && rank(room.role) < 1) {
        return Label("Only moderators can write in this channel.", 14.sp, modifier = Modifier.padding(20.dp))
    }
    val drafts = remember { mutableStateMapOf<String, TextFieldValue>() }
    val key = room.id + channel.id
    var attach by remember { mutableStateOf(false) }
    var edited by remember { mutableStateOf(TextFieldValue("")) }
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
    BackHandler(change != null || attach) { editing = null; attach = false }
    LaunchedEffect(key) { editing = null }
    val text = if (change != null) edited else drafts[key] ?: TextFieldValue("")
    val picture = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            Sandio.sendPicture(uri, (drafts[key]?.text ?: "").trim())
            drafts.remove(key)
        }
    }
    var own by rememberSaveable { mutableStateOf(false) }
    val file = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { if (it != null) Sandio.sendFile(it, own) }
    Column {
        if (change != null) Row(Modifier.padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Label("Editing your message", 13.sp, Lilac, Modifier.weight(1f))
            Tap("close", "Stop editing") { editing = null }
        }
        if (attach && change == null) FlowRow(Modifier.padding(10.dp, 4.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
            Push("Picture or video", icon = "attach") {
                attach = false
                picture.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
            }
            if (Sandio.peers.keys.any(Sandio::isMine)) {
                Push("File to my PC", icon = "file") { attach = false; own = true; file.launch(arrayOf("*/*")) }
            }
            Push("File to everyone here", icon = "file") { attach = false; own = false; file.launch(arrayOf("*/*")) }
        }
        Row(Modifier.padding(6.dp), verticalAlignment = Alignment.Bottom) {
            if (change == null) Tap("plus", if (attach) "Close attachments" else "Attach", color = Gray) { attach = !attach }
            androidx.compose.foundation.text.BasicTextField(
                text, { v ->
                    if (v.text.toByteArray().size <= 8192) { if (change != null) edited = v else drafts[key] = v }
                }, Modifier.weight(1f).focusRequester(focus).semantics { contentDescription = "Message" }, textStyle = TextStyle(Ink, 16.sp), maxLines = 6,
                cursorBrush = androidx.compose.ui.graphics.SolidColor(Lilac),
                keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences)
            ) { field ->
                Box(Modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(16.dp)).background(Panel).padding(16.dp, 13.dp)) {
                    if (text.text.isEmpty()) Label("Message ${channel.name}", 16.sp, lines = 1)
                    field()
                }
            }
            val ready = text.text.isNotBlank()
            Tap("send", if (change != null) "Save changes" else "Send", color = if (ready) Lilac else Gray) {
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
