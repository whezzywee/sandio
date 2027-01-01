package app.sandio

import kotlinx.coroutines.launch
import kotlin.math.roundToInt
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.Orientation
import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/** What covers everything else. */
sealed interface Page {
    data class Watch(val link: Link) : Page
    data class Look(val media: Media, val author: String) : Page
}

@Composable
fun Main() {
    Box(Modifier.fillMaxSize().background(Base)) {
        AnimatedContent(Sandio.phase, transitionSpec = { fadeIn(tween(350)) togetherWith fadeOut(tween(200)) }, label = "phase") {
            when (it) {
                Phase.Starting -> Box(Modifier.fillMaxSize())
                Phase.Broken -> Broken()
                Phase.Link -> Linking()
                Phase.Ready -> Home()
            }
        }
        Notice(Modifier.align(Alignment.TopCenter))
    }
}

@Composable
private fun Notice(modifier: Modifier) {
    val text = Sandio.notice
    var last by remember { mutableStateOf("") }
    LaunchedEffect(text) {
        if (text == null) return@LaunchedEffect
        last = text
        delay(5000)
        if (Sandio.notice == text) Sandio.notice = null
    }
    AnimatedVisibility(
        text != null, modifier, slideInVertically(spring(0.75f, 400f)) { -it } + fadeIn(), slideOutVertically { -it } + fadeOut()
    ) {
        Box(
            Modifier.statusBarsPadding().padding(16.dp, 8.dp).clip(RoundedCornerShape(18.dp)).background(Raised)
                .border(1.dp, Color(0xff3a3a48), RoundedCornerShape(18.dp)).clickable { Sandio.notice = null }.padding(18.dp, 13.dp)
        ) { Label(text ?: last, 14.sp, Ink) }
    }
}

@Composable
private fun Broken() = Column(
    Modifier.fillMaxSize().safeDrawingPadding().padding(28.dp), Arrangement.spacedBy(14.dp, Alignment.CenterVertically)
) {
    Badge("wifi", 60.dp)
    Title("Sandio’s saved data can’t be read", 24.sp)
    Label("Starting over erases this phone’s account, rooms and messages. If another device holds your account, you can link this phone again.", 15.sp)
    Push("Start over", color = Accent) { Sandio.startOver() }
}

// Linking

/** Seconds since [from], counting on screen. */
@Composable
fun seconds(from: Long): Long {
    var now by remember(from) { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    LaunchedEffect(from) { while (true) { delay(1000); now = SystemClock.elapsedRealtime() } }
    return if (from == 0L) 0 else (now - from).coerceAtLeast(0) / 1000
}
fun clock(s: Long) = if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)

@Composable
fun CodeEntry(code: String, hint: String, change: (String) -> Unit) {
    Entry(code, { change(Code.tidy(it)) }, hint, Modifier.fillMaxWidth(),
        style = TextStyle(Sand, 21.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold),
        keys = KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false), visual = Grouped)
    if (code.length >= 16 && Code.parse(code) == null) Label("Check the code. It should have 16 letters and numbers.", 14.sp, Rose)
}

@Composable
private fun Linking(close: (() -> Unit)? = null) {
    val primary = close != null
    var step by rememberSaveable { mutableIntStateOf(if (primary) 2 else 0) }
    val pair = Sandio.pairing
    val at = if (pair != null) 4 else if (Sandio.linking) 3 else step
    fun back() {
        if (Sandio.linking) Sandio.cancelLink() else if (close != null) close() else step = 0
    }
    BackHandler(at != 0) { back() }
    Column(Modifier.fillMaxSize().background(Base).imePadding().verticalScroll(rememberScrollState())) {
        Box {
            Dusk(Modifier.fillMaxWidth().height(if (at == 0) 270.dp else 125.dp).animateContentSize())
            Box(Modifier.matchParentSize().background(Brush.verticalGradient(0.6f to Color.Transparent, 1f to Base)))
            Row(Modifier.statusBarsPadding().padding(24.dp, 18.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                if (at == 0) Image(painterResource(R.drawable.mark), null, Modifier.size(34.dp))
                else Tap("left", "Back", onClick = ::back)
                Title("Sandio", 21.sp)
            }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = 24.dp).navigationBarsPadding().padding(bottom = 28.dp), Arrangement.spacedBy(16.dp)) {
            when (at) {
                0 -> {
                    Title("Welcome to Sandio", 32.sp)
                    Label("Talk and share with your friends directly. Your account stays on your own devices.", 15.sp)
                    Push("Create an account", Modifier.fillMaxWidth(), "plus", Accent) { step = 1 }
                    Push("I have Sandio on my PC", Modifier.fillMaxWidth(), "screen") { step = 2 }
                    RestoreBackup()
                }
                1 -> {
                    Title("Create an account", 28.sp)
                    Label("Choose the name people see in your rooms. You can add a picture later under You.", 15.sp)
                    NameEntry("", "Your name", "Create an account", Sandio::createAccount)
                }
                2 -> SignIn(primary)
                3 -> {
                    val waited = seconds(Sandio.since)
                    Title("Looking for your PC…", 26.sp)
                    Label(if (waited < 20) "Keep the code open on your PC." else "Check the code and make sure both devices are online.", 15.sp)
                    Steps(listOf("Connect to the network", "Find your PC", "Compare the numbers", "Link devices"), if (Sandio.connected) 1 else 0, waited)
                    Push("Cancel", Modifier.fillMaxWidth()) { back() }
                }
                else -> if (pair != null) {
                    Title(if (primary) "Sign in on ${pair.name}?" else "Same numbers on your PC?", 26.sp)
                    Label(if (primary) "This device will have access to all your rooms. Continue only if it shows these numbers."
                        else "Check that ${pair.name} shows exactly these numbers.", 15.sp)
                    Digits(pair.numbers)
                    if (pair.accepted) {
                        Label(if (primary) "Waiting for your PC…" else "Now confirm on your PC.", 15.sp, Sand)
                        Push("Cancel", Modifier.fillMaxWidth()) { back() }
                    } else {
                        Push("Numbers match", Modifier.fillMaxWidth(), "check", Accent) { Sandio.answerPair(true) }
                        Push("They don’t match", Modifier.fillMaxWidth()) { Sandio.answerPair(false) }
                    }
                }
            }
        }
    }
}

@Composable
private fun SignIn(primary: Boolean) {
    var code by remember { mutableStateOf("") }
    var device by rememberSaveable { mutableStateOf(cleanName(Build.MODEL ?: "", "Phone")) }
    var problem by remember { mutableStateOf<String?>(null) }
    val focus = LocalFocusManager.current
    Title(if (primary) "Sign in on a PC" else "Link this phone", 28.sp)
    if (primary) Step("1", "Open Sandio on your PC and choose Sign in.")
    else {
        Step("1", "In Sandio on your PC, open Settings, then Your devices, then Link a phone.")
        Entry(device, { device = it.take(64) }, "Name of this phone", Modifier.fillMaxWidth())
    }
    Step("2", "Scan the QR code or type the code shown on your PC.")
    ScanCode { text ->
        val ticket = Ticket.parse(text)
        problem = when {
            ticket == null -> "That isn’t a Sandio sign-in code."
            primary && !ticket.joining -> "This code would link your phone to another account. Choose Sign in on the new PC instead."
            !primary && ticket.joining -> "This PC needs a phone with its own account. To use your PC’s account here, choose Link a phone on your main PC."
            else -> {
                focus.clearFocus()
                Sandio.link(ticket.code, device, ticket)
                null
            }
        }
    }
    problem?.let { Label(it, 15.sp, Rose) }
    CodeEntry(code, "Code from your PC") { code = it }
    val bytes = Code.parse(code)
    Push("Use typed code", Modifier.fillMaxWidth(), enabled = bytes != null) {
        focus.clearFocus()
        bytes?.let { Sandio.link(it.hex(), device) }
    }
}

/** What has happened, what is happening now, and what comes after it. */
@Composable
private fun Steps(names: List<String>, at: Int, waited: Long) = Column(
    Modifier.fillMaxWidth().background(Panel, RoundedCornerShape(20.dp)).padding(18.dp), Arrangement.spacedBy(14.dp)
) {
    names.forEachIndexed { i, name ->
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(22.dp), Alignment.Center) {
                if (i < at) Box(Modifier.fillMaxSize().background(Green, CircleShape), Alignment.Center) { Sym("check", 14.dp, Color(0xff06281c)) }
                else if (i == at) Spin(19.dp) else Dot(Raised)
            }
            Label(name, 15.sp, if (i <= at) Ink else Gray, Modifier.weight(1f).padding(start = 14.dp))
            if (i == at && waited >= 4) Label(clock(waited), 13.sp)
        }
    }
}

@Composable
private fun Step(n: String, text: String) = Row(verticalAlignment = Alignment.CenterVertically) {
    Box(Modifier.size(34.dp).background(Accent.copy(alpha = 0.15f), CircleShape), Alignment.Center) { Title(n, 15.sp, color = Sand) }
    Label(text, 15.sp, Ink, Modifier.padding(start = 14.dp))
}

@Composable
fun Digits(text: String) = Box(
    Modifier.fillMaxWidth().background(Base, RoundedCornerShape(18.dp)).border(1.dp, Line, RoundedCornerShape(18.dp)).padding(8.dp, 18.dp), Alignment.Center
) { Text(text, color = Sand, fontSize = 25.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center) }

// Home

private val TABS = listOf("chat" to "Chats", "users" to "People", "gear" to "You")

/** A screen reader must not find what lies under another page. */
private fun Modifier.covered(on: Boolean) = if (on) clearAndSetSemantics {} else this

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Home() {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var chat by rememberSaveable { mutableStateOf(false) }
    var vault by rememberSaveable(Sandio.active) { mutableStateOf<String?>(null) }
    var stage by rememberSaveable { mutableStateOf(false) }
    var page by remember { mutableStateOf<Page?>(null) }
    var person by remember { mutableStateOf<Member?>(null) }
    val app = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= 33 && app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            ask.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
    var signIn by rememberSaveable { mutableStateOf(false) }
    val room = Sandio.room
    val live = Sandio.liveRoom
    val stageCall = {
        if (Sandio.apart) {
            chat = false
            tab = 0
            Sandio.returnToCall()
        }
        stage = true
    }
    val ready = room?.open == true && Sandio.channel != null
    val folder = room?.takeIf { it.open }?.channels?.firstOrNull { it.kind == "vault" && it.id == vault }
    LaunchedEffect(folder, vault) { if (folder == null) vault = null }
    // The open channel or vault is a page on top of the list. Sideways swipes move it.
    val can = ready || folder != null
    val open = chat && can
    val slide = remember { Animatable(if (open) 0f else 1f) }
    val scope = rememberCoroutineScope()
    var wide by remember { mutableIntStateOf(1) }
    LaunchedEffect(open) { if (slide.targetValue != if (open) 0f else 1f) slide.animateTo(if (open) 0f else 1f, spring(0.95f, 460f)) }
    val swipe = rememberDraggableState { d -> scope.launch { slide.snapTo((slide.value + d / wide).coerceIn(0f, 1f)) } }
    val settle: (Float) -> Unit = { speed ->
        val show = if (kotlin.math.abs(speed) > 900) speed < 0 else slide.value < 0.55f
        chat = show
        scope.launch { slide.animateTo(if (show) 0f else 1f, spring(0.95f, 460f)) }
    }
    LaunchedEffect(Sandio.voice) { stage = Sandio.voice != null }
    LaunchedEffect(can, Sandio.active) { if (!can) chat = false }
    val join = rememberVoice()
    val push = spring<IntOffset>(0.9f, 420f)

    val calling = Sandio.incoming != null
    val top = calling || page != null || signIn || Sandio.linking
    Column(Modifier.fillMaxSize().onSizeChanged { wide = maxOf(1, it.width) }.covered(top || open || stage).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))) {
        BackHandler(tab != 0) { tab = 0 }
        AnimatedContent(tab, Modifier.weight(1f).draggable(swipe, Orientation.Horizontal, tab == 0 && can && !open, onDragStopped = { settle(it) }), {
            val way = if (targetState > initialState) 1 else -1
            (slideInHorizontally(spring(0.9f, 500f)) { way * it / 8 } + fadeIn(tween(200))) togetherWith fadeOut(tween(110))
        }, label = "tab") {
            when (it) {
                0 -> Chats(room, { id -> vault = null; Sandio.channel = id; chat = true }, { vault = it; chat = true },
                    { id -> if (Sandio.voice == id) stage = true else join { Sandio.joinVoice(id) } }, { m -> person = m }) { p -> page = p }
                1 -> People(room, { m -> join { Sandio.call(m) } }) { m -> person = m }
                else -> You { signIn = true }
            }
        }
        VoiceBar(live, stageCall)
        Bar(tab) { tab = it }
    }
    val shown by remember { derivedStateOf { slide.value < 1f } }
    if (can && (open || shown)) Box(
        Modifier.fillMaxSize().offset { IntOffset((slide.value * wide).roundToInt(), 0) }
            .draggable(swipe, Orientation.Horizontal, onDragStopped = { settle(it) }).covered(top || stage || !open)
    ) {
        BackHandler(open) { chat = false }
        if (room != null && folder != null) key(room.id, folder.id) { VaultPage(room, folder, stageCall) { chat = false } }
        else if (room != null) ChatPage(room, { chat = false }, stageCall, { id -> join { Sandio.joinVoice(id) } }, { m -> join { Sandio.call(m) } }) { page = it }
    }
    AnimatedVisibility(stage && Sandio.voice != null && live != null, Modifier.covered(top), enter = slideInVertically(push) { it } + fadeIn(), exit = slideOutVertically(tween(230)) { it } + fadeOut()) {
        BackHandler { stage = false }
        if (live != null) Stage(live, { stage = false }, { Sandio.call(null) }, { stage = false; vault = null; if (ready) chat = true }, { m -> person = m }) { page = it }
    }
    AnimatedContent(page, Modifier.covered(calling), transitionSpec = {
        (fadeIn(tween(200)) + scaleIn(spring(0.85f, 420f), 0.92f)) togetherWith (fadeOut(tween(160)) + scaleOut(tween(160), 0.95f)) using null
    }, label = "page") {
        when (it) {
            is Page.Watch -> WatchPage(it.link, live) { page = null }
            is Page.Look -> Viewer(it.media) { page = null }
            null -> Box(Modifier)
        }
    }
    val m = person
    val its = if (stage) live else room
    if (m != null && its != null) ModalBottomSheet({ person = null }, containerColor = Panel, dragHandle = null) {
        Card(its, m, { person = null; join { Sandio.call(m) } }) { person = null; page = it }
    }
    if (!calling && Sandio.primary && (signIn || Sandio.linking)) {
        LaunchedEffect(Sandio.linking) { if (Sandio.linking) signIn = false }
        Linking { signIn = false }
    }
    Incoming { join { Sandio.hangUp(true) } }
}

/** The pages. The light behind the icon slides to where you go. */
@Composable
private fun Bar(tab: Int, go: (Int) -> Unit) {
    val place by animateFloatAsState(tab.toFloat(), spring(0.7f, 420f), label = "place")
    val unread = Sandio.feeds.any { it.value.unread }
    BoxWithConstraints(Modifier.fillMaxWidth().background(Side).navigationBarsPadding().height(68.dp)) {
        val each = maxWidth / TABS.size
        Box(Modifier.offset(each * place + (each - 62.dp) / 2, 8.dp).size(62.dp, 32.dp).background(Accent.copy(alpha = 0.18f), CircleShape))
        Row(Modifier.fillMaxSize()) {
            TABS.forEachIndexed { i, (icon, name) ->
                val color by animateColorAsStateOf(if (i == tab) Sand else Gray)
                val lift by animateFloatAsState(if (i == tab) 1.08f else 1f, spring(0.5f, 500f), label = "lift")
                Column(
                    Modifier.weight(1f).fillMaxHeight().clickable(remember { MutableInteractionSource() }, null, role = Role.Tab) { go(i) }.semantics { selected = i == tab }.padding(top = 11.dp),
                    Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally
                ) {
                    Box(Modifier.height(26.dp).graphicsLayer { scaleX = lift; scaleY = lift }, Alignment.Center) {
                        if (i == 2) Box(Modifier.border(1.5.dp, color, CircleShape).padding(3.dp)) { Avatar(null, 20.dp) } else Sym(icon, 22.dp, color)
                        if (i == 0 && (unread || Sandio.requests.isNotEmpty())) Box(Modifier.align(Alignment.TopEnd).offset(5.dp, (-3).dp).semantics { contentDescription = "Something new" }) { Dot(Accent, 9.dp) }
                    }
                    Label(name, 12.sp, color, weight = FontWeight.SemiBold)
                }
            }
        }
    }
}

/** People with this room open. A person with two devices counts once. */
fun present(room: Room): List<Member> = room.members.filter { m ->
    m.key != room.me && m.keys.any { if (Sandio.apart) it in Sandio.here else it in Sandio.peers }
}

/** Looking for people takes a few seconds. After that, nobody is likely to be there. */
@Composable
fun searching(): Boolean {
    var on by remember { mutableStateOf(false) }
    LaunchedEffect(Sandio.since) {
        val left = Sandio.since + 25_000 - SystemClock.elapsedRealtime()
        on = Sandio.since > 0 && left > 0
        if (on) { delay(left); on = false }
    }
    return on
}

/** How the room is doing, with something that moves while it is still connecting. */
@Composable
fun Presence(room: Room?) {
    val n = room?.takeIf { it.open }?.let { present(it).size } ?: 0
    val looking = searching() && n == 0 && (room?.members?.size ?: 0) > 1
    val (text, color, busy) = when {
        !Sandio.connected -> Triple("Connecting…", Sand, true)
        room == null || !room.open -> Triple("Opening…", Sand, true)
        room.writes == "replaced" -> Triple("Moved to another device", Gray, false)
        looking -> Triple("Finding your friends…", Sand, true)
        n == 0 -> Triple("Only you online", Gray, false)
        else -> Triple("${n + 1} online", Green, false)
    }
    AnimatedContent(text, transitionSpec = { (fadeIn() + slideInVertically { it / 2 }) togetherWith fadeOut(tween(90)) }, label = "presence") {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            if (busy) Spin(12.dp, color) else Dot(color)
            Label(it, 13.sp, color, lines = 1)
        }
    }
}

fun who(device: String) = Sandio.liveRoom?.person(device)?.name ?: Sandio.peers[device]?.name ?: "Someone"

@Composable
private fun Chats(
    room: Room?, open: (String) -> Unit, vault: (String) -> Unit, talk: (String) -> Unit, show: (Member) -> Unit, page: (Page) -> Unit
) = LazyColumn(
    Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)),
    contentPadding = PaddingValues(bottom = 16.dp)
) {
    item(key = "head") {
        var menu by remember(room?.id) { mutableStateOf(false) }
        if (room != null) key(room.id) { RoomMenu(room, menu) { menu = false } }
        Box(Modifier.fillMaxWidth()) {
            Dusk(Modifier.matchParentSize())
            if (room != null) RoomPicture(room.id, true, Modifier.matchParentSize())
            Box(Modifier.matchParentSize().background(Brush.verticalGradient(listOf(Color.Transparent, Base.copy(alpha = 0.5f), Base))))
            Column(Modifier.statusBarsPadding().padding(bottom = 6.dp)) {
                if (Sandio.order.size > 1 || Sandio.primary && room != null) Rooms { menu = true }
                Column(Modifier.padding(20.dp, if (Sandio.order.size > 1) 22.dp else 58.dp, 20.dp, 8.dp), Arrangement.spacedBy(3.dp)) {
                    if (room == null) Title("Sandio", 32.sp) else Row(
                        Modifier.combinedClickable(onClick = { menu = true }, onLongClick = { menu = true }).padding(vertical = 4.dp),
                        Arrangement.spacedBy(10.dp), Alignment.CenterVertically
                    ) {
                        RoomTile(room.name, room.id, 44.dp)
                        Title(room.name, 28.sp, Modifier.weight(1f, false), lines = 1)
                        Sym("chevron", 20.dp, Ink)
                    }
                    if (Sandio.order.isNotEmpty()) Presence(room)
                }
            }
        }
    }
    item(key = "banners") { Banners(page) }
    if (room?.open != true) {
        item(key = "status") {
            Status(room, if (Sandio.primary) Modifier else Modifier.fillParentMaxHeight(0.62f))
        }
        return@LazyColumn
    }
    val here = present(room)
    if (here.isNotEmpty()) item(key = "here") {
        Row(Modifier.animateItem().fillMaxWidth().horizontalScroll(rememberScrollState()).padding(14.dp, 10.dp, 14.dp, 0.dp), Arrangement.spacedBy(4.dp)) {
            for (m in here) Column(
                Modifier.width(74.dp).press(RoundedCornerShape(20.dp)) { show(m) }.padding(4.dp, 8.dp), Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally
            ) {
                Box {
                    Avatar(m.key, 54.dp, !Sandio.apart && m.keys.any { Sandio.peers[it]?.speaking == true })
                    Box(Modifier.align(Alignment.BottomEnd).background(Base, CircleShape).padding(3.dp)) { Dot(Green, 10.dp) }
                }
                Label(m.name, 13.sp, Ink, lines = 1)
            }
        }
    }
    item(key = "chat") { Head("Chat") }
    items(room.channels.filter { it.kind == "text" }, { "#" + it.id }) { c ->
        val feed = Sandio.feeds[room.id to c.id]
        val last = feed?.lines?.lastOrNull { !it.deleted }
        val unread = feed?.unread == true
        Row(
            Modifier.animateItem().fillMaxWidth().padding(horizontal = 12.dp).press(RoundedCornerShape(20.dp)) { open(c.id) }.padding(10.dp),
            Arrangement.spacedBy(14.dp), Alignment.CenterVertically
        ) {
            Badge(if (c.locked) "lock" else "hash", 50.dp, if (unread) Accent else Sand)
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Title(c.name, 16.sp, lines = 1)
                val text = when {
                    last == null -> if (feed?.loaded == true) "Say hello" else "Loading…"
                    last.body.isNotEmpty() -> last.body.replace('\n', ' ')
                    last.media?.kind == Kind.Video -> "Sent a video"
                    else -> "Sent a picture"
                }
                val by = last?.let { m -> if (m.author == room.me) "You" else room.members.firstOrNull { it.key == m.author }?.name ?: m.name }
                Label(if (by != null) "$by: $text" else text, 14.sp, if (unread) Ink else Gray, weight = if (unread) FontWeight.SemiBold else FontWeight.Normal, lines = 1)
            }
            Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (last != null) Label(short(last.ts), 12.sp, if (unread) Sand else Gray)
                AnimatedVisibility(unread, enter = scaleIn(spring(0.5f, 500f)), exit = scaleOut()) { Dot(Accent, 10.dp) }
            }
        }
    }
    if (room.channels.any { it.kind == "vault" }) item(key = "vaults") { Head("Vaults") }
    items(room.channels.filter { it.kind == "vault" }, { "#" + it.id }) { c ->
        Row(Modifier.animateItem().fillMaxWidth().padding(horizontal = 12.dp).press(RoundedCornerShape(20.dp)) { vault(c.id) }
            .padding(10.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Badge("vault", 50.dp)
            Column(Modifier.weight(1f)) {
                Title(c.name, 16.sp, lines = 1)
                Label(Vaults.total(room.id, c.id) ?: "Shared files", lines = 1)
            }
            if (c.locked) Sym("lock", 18.dp, Gray)
            Sym("right", color = Gray)
        }
    }
    if (Sandio.apart) {
        item(key = "apart") { Head("Return to ${Sandio.liveRoom?.name ?: "your room"} for voice and direct files.") }
        return@LazyColumn
    }
    if (room.channels.any { it.voice }) item(key = "voice") { Head("Voice") }
    items(room.channels.filter { it.voice }, { "#" + it.id }) { c -> VoiceCard(room, c, Modifier.animateItem()) { talk(c.id) } }
}

@Composable
private fun Rooms(menu: () -> Unit) = Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(16.dp, 10.dp, 16.dp, 0.dp), Arrangement.spacedBy(8.dp)) {
    if (Sandio.primary) AddRoom()
    for (id in Sandio.order) {
        val on = id == Sandio.active
        val name = Sandio.rooms[id]?.name ?: "Room"
        val fill by animateColorAsStateOf(if (on) Raised else Side)
        val news = !on && (Sandio.feeds.any { it.key.first == id && it.value.unread } ||
            Sandio.requests.any { it.link.room == id } || Sandio.offers.keys.any { it.room == id })
        Row(
            Modifier.press(RoundedCornerShape(18.dp), fill) { if (on) menu() else Sandio.select(id) }.animateContentSize(spring(0.8f, 500f)).padding(7.dp),
            Arrangement.spacedBy(9.dp), Alignment.CenterVertically
        ) {
            RoomTile(name, id, 34.dp)
            if (on) Title(name, 14.sp, Modifier.widthIn(max = 160.dp).padding(end = 7.dp), lines = 1)
            if (news) Dot(Accent, 9.dp)
        }
    }
}

@Composable
private fun Status(room: Room?, modifier: Modifier) {
    val waited = seconds(Sandio.since)
    val none = Sandio.order.isEmpty()
    val (icon, head, body) = when {
        none && Sandio.primary -> Triple("home", "Your first room", "Start a room for your friends or enter a code to join theirs.")
        none && waited < 20 -> Triple("radar", "Getting your rooms…", "")
        none -> Triple("home", "No rooms yet", "Create or join a room on your PC. It appears here by itself while both are connected.")
        room?.state == "removed" && Sandio.primary -> Triple("leave", "You’re no longer in this room", "Tap the room name to leave, then ask for a new code.")
        room?.state == "removed" -> Triple("leave", "You’re no longer in this room", "Leave it on your PC, or ask for a new code there.")
        room?.state == "failed" -> Triple("wifi", "This room couldn’t be opened", room.error ?: "Your other rooms are fine.")
        room?.state == "legacy" -> Triple("home", "This room is from an older Sandio", "Upgrade it on your PC first.")
        room?.state == "joining" || room?.state == "pending" -> Triple("radar", "Joining your room…",
            if (Sandio.apart) "Finish your call to compare numbers." else "Ask a moderator to open the room. Compare numbers before you join.")
        room == null -> Triple("radar", "Getting your rooms…", "")
        else -> Triple("radar", "Opening your room…", "")
    }
    val busy = icon == "radar"
    Column(modifier.fillMaxWidth().padding(32.dp), Arrangement.spacedBy(12.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        if (busy) Waves(180.dp, 76.dp) { Badge(icon, 76.dp) } else Badge(icon, 76.dp)
        Title(head, 22.sp)
        val more = when {
            !busy || body.isNotEmpty() -> body
            waited < 15 -> "This usually takes a few seconds."
            Sandio.primary -> "Still opening the room. ${clock(waited)}"
            else -> "Keep Sandio open on your PC for a moment. ${clock(waited)}"
        }
        Text(more, color = Gray, fontSize = 15.sp, textAlign = TextAlign.Center, lineHeight = 21.sp)
        if (none && Sandio.primary) AddRoom(first = true)
    }
}

@Composable
fun Head(text: String) = Label(text, 13.sp, modifier = Modifier.padding(22.dp, 20.dp, 20.dp, 8.dp), weight = FontWeight.SemiBold)

@Composable
fun Banners(open: (Page) -> Unit) = Column(Modifier.fillMaxWidth().animateContentSize(spring(0.85f, 420f))) {
    Sandio.room?.let { room ->
        if (room.conflict) Label("Another community may use this code. The rooms stay separate.", 13.sp, modifier = Modifier.padding(22.dp, 5.dp))
        restoredText(room)?.let { why ->
            Banner {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Badge("lock", 42.dp)
                    Label(why, 14.sp, Ink, Modifier.weight(1f))
                }
                if (room.writes == "waiting" && room.members.size < 2) Push("Go on here", Modifier.fillMaxWidth()) { Sandio.resume(room) }
            }
        }
        if (room.dropped && room.open && Sandio.peers.isEmpty()) Banner {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Badge("leave", 42.dp)
                Label("It looks like you were removed from this room. New messages won’t reach anyone.", 14.sp, Ink)
            }
        }
    }
    Sandio.requests.firstOrNull { it.link.room == Sandio.active }?.let { r ->
        Banner {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Badge("invite", 42.dp)
                Column {
                    Title(if (Sandio.room?.open == true) "Someone wants to join" else "Join this room?", 16.sp)
                    Label("Approve only if they see these numbers too.", 13.sp)
                }
            }
            Digits(r.numbers)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Push(if (Sandio.room?.open == true) "Block" else "Decline", Modifier.weight(1f)) { Sandio.answer(r, false) }
                Push("Numbers match", Modifier.weight(1.7f), "check", Accent) { Sandio.answer(r, true) }
            }
        }
    }
    Sandio.offers.entries.firstOrNull { it.key.room == Sandio.active }?.let { (link, o) ->
        Banner {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Badge("file", 42.dp)
                Column {
                    Title("${who(link.peer)} wants to send you a file", 15.sp)
                    Label("${o.name}  ·  ${pretty(o.size)}", 13.sp, lines = 2)
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Push("Decline", Modifier.weight(1f)) { link.answerOffer(false) }
                Push("Save", Modifier.weight(1f), "download", Accent) { link.answerOffer(true) }
            }
        }
    }
    for (t in Sandio.transfers.toList()) Banner {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Badge(if (t.sending) "send" else "download", 42.dp)
            Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
                val waiting = t.sending && t.progress <= 0f
                Label(when {
                    !t.sending -> "Receiving ${t.name}"
                    waiting -> "Waiting for ${if (Sandio.isMine(t.link.peer)) "your PC" else who(t.link.peer)} to accept ${t.name}"
                    else -> "Sending ${t.name}"
                }, 14.sp, Ink, lines = 1)
                val done by animateFloatAsState(t.progress, label = "transfer")
                if (waiting) LinearProgressIndicator(Modifier.fillMaxWidth(), Accent, Raised)
                else LinearProgressIndicator({ done }, Modifier.fillMaxWidth(), Accent, Raised, drawStopIndicator = {})
            }
            Tap("close", "Cancel transfer", color = Gray) { t.link.cancelTransfer(t.sending) }
        }
    }
    if (!Sandio.apart) Sandio.peers.values.firstOrNull { it.live }?.let { p ->
        Banner {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Badge("screen", 42.dp)
                Column(Modifier.weight(1f)) {
                    Title(who(p.key), 15.sp, lines = 1)
                    Label("is sharing a screen", 13.sp, lines = 1)
                }
                Push("Watch", color = Accent) { Sandio.links[p.key]?.let { open(Page.Watch(it)) } }
            }
        }
    }
}

@Composable
private fun Banner(content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier.fillMaxWidth().padding(12.dp, 5.dp).clip(RoundedCornerShape(22.dp)).background(Panel)
        .border(1.dp, Accent.copy(alpha = 0.22f), RoundedCornerShape(22.dp)).padding(14.dp),
    Arrangement.spacedBy(12.dp), content = content
)

// People

fun title(role: String) = when (role) { "owner" -> "Owner"; "admin" -> "Admin"; "moderator" -> "Moderator"; else -> null }

@Composable
fun Chip(text: String, color: Color = Sand) =
    Label(text, 11.sp, color, Modifier.background(color.copy(alpha = 0.15f), CircleShape).padding(8.dp, 2.dp), FontWeight.SemiBold, 1)

@Composable
private fun People(room: Room?, call: (Member) -> Unit, show: (Member) -> Unit) {
    LazyColumn(
        Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
        contentPadding = PaddingValues(bottom = 16.dp)
    ) {
        item(key = "head") {
            Column(Modifier.padding(20.dp, 14.dp, 20.dp, 0.dp), Arrangement.spacedBy(3.dp)) {
                Title("People", 29.sp)
                Presence(room)
            }
        }
        if (room?.open != true) return@LazyColumn
        val here = present(room)
        item(key = "on") { Head("Online · ${here.size + 1}") }
        room.members.firstOrNull { it.key == room.me }?.let { me -> item("@" + me.key) { Person(room, me, true, Modifier.animateItem(), null) { show(me) } } }
        items(here, { "@" + it.key }) { Person(room, it, true, Modifier.animateItem(), { call(it) }) { show(it) } }
        val away = room.members.filter { it.key != room.me && it !in here }
        if (away.isNotEmpty()) {
            item(key = "off") { Head("Offline · ${away.size}") }
            items(away, { "@" + it.key }) { Person(room, it, false, Modifier.animateItem(), null) { show(it) } }
        }
    }
}

private fun state(room: Room, m: Member): String {
    if (Sandio.apart) return if (m.key == room.me || m.keys.any { it in Sandio.here }) "Online" else "Offline"
    if (m.key == room.me) return Sandio.voice?.let { id -> "In " + (room.channels.firstOrNull { it.id == id }?.name ?: "voice") } ?: "On this phone"
    val devices = m.keys.mapNotNull { Sandio.peers[it] }
    if (devices.isEmpty()) return "Offline"
    devices.firstOrNull { it.live }?.let { return "Sharing a screen" }
    devices.firstNotNullOfOrNull { it.voice }?.let { id -> return "In " + (room.channels.firstOrNull { it.id == id }?.name ?: "voice") }
    if (devices.none { it.key == m.key }) return "On " + (m.devices.firstOrNull { d -> devices.any { it.key == d.key } }?.name ?: "a phone")
    return "Online"
}

@Composable
private fun Person(room: Room, m: Member, here: Boolean, modifier: Modifier, call: (() -> Unit)?, click: () -> Unit) = Row(
    modifier.fillMaxWidth().padding(horizontal = 12.dp).press(RoundedCornerShape(18.dp), onClick = click).padding(10.dp, 8.dp),
    Arrangement.spacedBy(14.dp), Alignment.CenterVertically
) {
    val me = room.me == m.key
    val speaking = if (Sandio.apart) false else if (me) Sandio.talking else m.keys.any { Sandio.peers[it]?.speaking == true }
    Box {
        Avatar(m.key, 48.dp, speaking, !here)
        if (here) Box(Modifier.align(Alignment.BottomEnd).background(Base, CircleShape).padding(3.dp)) { Dot(Green, 9.dp) }
    }
    Column(Modifier.weight(1f)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Title(m.name, 16.sp, Modifier.weight(1f, false), if (here) Ink else Gray, 1)
            if (me) Chip("You", Gray)
            title(m.role)?.let { Chip(it) }
        }
        Label(state(room, m), 13.sp, lines = 1)
    }
    if (call != null && Sandio.callable(m).isNotEmpty()) Tap("phone", "Call ${m.name}", fill = Panel, size = 44.dp, onClick = call)
}

/** Someone's card, from the bottom of the screen. */
@Composable
private fun Card(room: Room, m: Member, call: () -> Unit, page: (Page) -> Unit) = Column(Modifier.navigationBarsPadding().padding(bottom = 24.dp)) {
    var face by remember { mutableStateOf(false) }
    if (face) Portrait(m.key, m.name) { face = false }
    Box {
        Cover(m.key, Modifier.fillMaxWidth().height(130.dp))
        Box(Modifier.padding(start = 20.dp, top = 84.dp).background(Panel, CircleShape).padding(5.dp)) { Avatar(m.key, 84.dp, modifier = Modifier.clickable(onClickLabel = "Look at the picture") { face = true }) }
    }
    Column(Modifier.padding(24.dp, 10.dp), Arrangement.spacedBy(8.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Title(m.name, 24.sp, Modifier.weight(1f, false), lines = 1)
            title(m.role)?.let { Chip(it) }
        }
        Label(state(room, m), 15.sp)
        for (d in m.devices) Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Sym("mobile", 17.dp, Gray)
            Label(d.name, 14.sp, lines = 1)
        }
        if (m.key != room.me && !Sandio.apart && m.keys.any { Sandio.peers[it]?.voice != null }) {
            val app = LocalContext.current
            val level = Voice.levels[m.key] ?: 100
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Tap(if (level == 0) "silent" else "voice", if (level == 0) "Hear them again" else "Mute for me", fill = if (level == 0) Muted else Raised, size = 44.dp) { Voice.level(app, m.key, if (level == 0) 100 else 0) }
                Slider(level / 200f, { Voice.level(app, m.key, (it * 40).roundToInt() * 5) }, Modifier.weight(1f), colors = SliderDefaults.colors(thumbColor = Ink, activeTrackColor = Accent, inactiveTrackColor = Raised))
                Label(if (level == 0) "Muted" else "$level%", 13.sp, Sand, Modifier.width(50.dp))
            }
        }
        if (Sandio.callable(m).isNotEmpty()) {
            Push(if (m.key == room.me) "Call my other device" else "Call", Modifier.fillMaxWidth(), "phone", Green, onClick = call)
        }
        if (!Sandio.apart) m.keys.firstOrNull { Sandio.peers[it]?.live == true }?.let { k ->
            Push("Watch their screen", Modifier.fillMaxWidth(), "screen", Accent) { Sandio.links[k]?.let { page(Page.Watch(it)) } }
        }
    }
}
