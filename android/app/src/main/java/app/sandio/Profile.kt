package app.sandio

import android.content.ClipData
import android.content.ClipboardManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

private val Plain = Markup.Page()

/** A person's card: their pictures, name, status, roles and page. Null is this person. The same one as on the PC. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ProfileCard(
    id: String?, name: String, real: String?, here: Boolean, status: String?, modifier: Modifier = Modifier,
    page: Markup.Page = Sandio.pages[if (id == null || Sandio.room?.me == id) "me" else id] ?: Plain,
    face: (() -> Unit)? = null, chips: @Composable () -> Unit = {}
) {
    val dress = page.profile.frame
    val ink = page.profile.font.color?.let(::tint) ?: Ink
    Column(
        modifier.fillMaxWidth().dressed(dress, if (dress.round == 0f) 24.dp else dress.round.dp)
            .then(if (dress.bg == null) Modifier.background(Brush.verticalGradient(0f to Color(0xff332745), 0.8f to Side)) else Modifier)
    ) {
        Box {
            Cover(id, Modifier.fillMaxWidth().height(136.dp))
            Row(Modifier.padding(start = 16.dp, end = 16.dp, top = 84.dp), Arrangement.spacedBy(10.dp), Alignment.Bottom) {
                Box {
                    val ring = page.avatar
                    val own = ring != Markup.Frame()
                    Box((if (own) Modifier.dressed(ring, 60.dp).pad(ring) else Modifier.background(Color(0xff241c33), CircleShape).padding(5.dp))) {
                        Avatar(id, 92.dp, modifier = if (face != null) Modifier.clickable(onClickLabel = "Look at the picture", onClick = face) else Modifier)
                    }
                    Box(Modifier.align(Alignment.BottomEnd).padding(3.dp).background(Color(0xff1b1626), CircleShape).padding(4.dp)) { Dot(if (here) Green else Color(0xff6a6576), 15.dp) }
                }
                if (!status.isNullOrEmpty()) {
                    val f = page.status.frame
                    val shape = RoundedCornerShape(16.dp, 16.dp, 16.dp, 5.dp)
                    Box(
                        Modifier.padding(bottom = 10.dp).weight(1f, false).then(if (f.bg != null) Modifier.dressed(f) else Modifier.clip(shape).background(Color(0xd80c0a14)).border(1.dp, Color(0x1fffffff), shape))
                            .padding(13.dp, 8.dp)
                    ) { Text(status, style = lettering(page.status.font), maxLines = 3, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis) }
                }
            }
        }
        Column(Modifier.padding(18.dp, 8.dp, 18.dp, 18.dp), Arrangement.spacedBy(3.dp)) {
            Text(name, Modifier.dressed(page.name.frame).pad(page.name.frame), style = lettering(page.name.font, ink), maxLines = 2)
            if (real != null) Label("Goes by $real", 13.sp, ink.copy(alpha = 0.68f), lines = 1)
            FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) { chips() }
            if (!page.empty) PageBody(page, ink, Modifier.padding(top = 10.dp))
        }
    }
}

@Composable
private fun RowScope.Act(icon: String, name: String, color: Color = Sand, click: () -> Unit) = Column(
    Modifier.weight(1f).press(RoundedCornerShape(18.dp), Raised, onClick = click).padding(4.dp, 12.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally
) {
    Sym(icon, 22.dp, color)
    Label(name, 13.sp, Ink, lines = 1)
}

private enum class Part { Card, Rename, Roles, Edit, Manage }

/** What opens when someone's picture is tapped. [manage]: from the list of people, where admins look after the room. */
@Composable
fun PersonSheet(room: Room, m: Member, manage: Boolean, call: () -> Unit, join: (String) -> Unit, write: () -> Unit, edit: () -> Unit, page: (Page) -> Unit, close: () -> Unit) {
    var part by remember { mutableStateOf(Part.Card) }
    var face by remember { mutableStateOf(false) }
    val me = m.key == room.me
    LaunchedEffect(m.key) { if (!me) Sandio.recallCover(m.key) }
    if (face) Portrait(if (me) null else m.key, m.name) { face = false }
    val admin = room.open && rank(room.role) >= 2
    Menu(close) {
        BackHandler(part != Part.Card) { part = if (part == Part.Edit) Part.Roles else Part.Card }
        when (part) {
            Part.Rename -> {
                Title("Rename ${m.real}", 22.sp, lines = 2)
                Label("Only you see this name. Leave it empty to go back to their own.", 15.sp)
                var name by remember { mutableStateOf(Sandio.nickname(m.key) ?: "") }
                val clean = name.trim()
                Entry(name, { name = it.take(64) }, m.real, Modifier.fillMaxWidth())
                Push("Save", Modifier.fillMaxWidth(), "check", Accent, clean.isEmpty() || validName(clean)) { Sandio.nickname(m.key, clean); part = Part.Card }
            }
            Part.Roles -> GiveRoles(room, m) { part = Part.Edit }
            Part.Edit -> { Title("Roles", 22.sp); RoleList(room) }
            Part.Manage -> Manage(room, m, close)
            Part.Card -> {
                val here = me || m.keys.any { if (Sandio.apart) it in Sandio.here else it in Sandio.peers }
                ProfileCard(if (me) null else m.key, m.name, m.real.takeIf { it != m.name }, here, Sandio.statusOf(m.key), face = { face = true }) { Chips(room, m.key, m.role) }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (me) {
                        Act("pencil", "Edit profile") { close(); edit() }
                        if (admin) Act("tag", "Roles") { part = Part.Roles }
                    } else {
                        if (room.writes == null) Act("at", "Mention") { Sandio.mention = m.real; close(); write() }
                        val there = if (Sandio.apart) null else m.keys.firstNotNullOfOrNull { Sandio.peers[it]?.voice }
                        if (there != null && there != Sandio.voice) Act("headphones", "Join them", Green) { close(); join(there) }
                        else if (there == null) {
                            val why = Sandio.whyNot(m)
                            Act("phone", "Call", if (why == null) Green else Gray) { if (why == null) { close(); call() } else Sandio.notice = why }
                        }
                        if (!Sandio.apart) m.keys.firstOrNull { Sandio.peers[it]?.live == true }?.let { k -> Act("screen", "Watch") { Sandio.links[k]?.let { close(); page(Page.Watch(it)) } } }
                        Act("pencil", "Rename") { part = Part.Rename }
                    }
                }
                if (me && Sandio.callable(m).isNotEmpty()) Push("Call my other device", Modifier.fillMaxWidth(), "phone", Green) { close(); call() }
                if (!me && !Sandio.apart && m.keys.any { Sandio.peers[it]?.voice != null }) Loudness(m)
                if (!me && admin) Choice("tag", "Roles") { part = Part.Roles }
                if (manage && !me && room.open && rank(room.role) >= 1 && rank(room.role) > rank(m.role)) Choice("shield", "Manage in this room") { part = Part.Manage }
                for (d in m.devices) Row(Modifier.padding(horizontal = 6.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) { Sym("mobile", 17.dp, Gray); Label("Also uses ${d.name}", 13.sp, lines = 1) }
            }
        }
    }
}

@Composable
private fun Loudness(m: Member) {
    val app = LocalContext.current
    val level = Voice.levels[m.key] ?: 100
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Tap(if (level == 0) "silent" else "voice", if (level == 0) "Hear them again" else "Mute for me", fill = if (level == 0) Muted else Raised, size = 44.dp) { Voice.level(app, m.key, if (level == 0) 100 else 0) }
        Slider(level / 200f, { Voice.level(app, m.key, (it * 40).roundToInt() * 5) }, Modifier.weight(1f), colors = SliderDefaults.colors(thumbColor = Ink, activeTrackColor = Accent, inactiveTrackColor = Raised))
        Label(if (level == 0) "Muted" else "$level%", 13.sp, Sand, Modifier.width(50.dp))
    }
}

/** What someone may do in the room, and letting them go. */
@Composable
private fun Manage(room: Room, m: Member, close: () -> Unit) {
    var sure by remember { mutableStateOf("") }
    Title(m.name, 22.sp, lines = 2)
    if (rank(room.role) >= 2) {
        Label("What they may do", 14.sp)
        val may = listOf("member" to "Member", "moderator" to "Moderator") + if (room.role == "owner") listOf("admin" to "Admin") else emptyList()
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((role, name) in may) Push(name, Modifier.weight(1f), color = if (m.role == role) Accent else Raised) { if (m.role != role) Sandio.setRank(m, role) }
        }
    }
    if (room.role == "owner") Push(if (sure == "owner") "Make ${m.name} the owner?" else "Make owner", Modifier.fillMaxWidth(), "crown", if (sure == "owner") Red else Raised) {
        if (sure == "owner") { Sandio.handOver(room.id, m); close() } else sure = "owner"
    }
    Push(if (sure == "remove") "Remove ${m.name}?" else "Remove from this room", Modifier.fillMaxWidth(), "leave", if (sure == "remove") Red else Raised) {
        if (sure == "remove") { Sandio.remove(m); close() } else sure = "remove"
    }
    if (sure == "owner") Label("You become an admin. Only they can give it back.", 14.sp)
}

/** Their own status, or what a voice channel is about. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun StatusSheet(voice: Channel?, close: () -> Unit) = Menu(close) {
    val now = if (voice != null) Sandio.extras[Sandio.live]?.voice?.get(voice.id) else Sandio.statusOf(null)
    var text by remember { mutableStateOf(now ?: "") }
    fun send(s: String) { if (voice != null) Sandio.extra("voice:" + voice.id, brief(s)) else Sandio.setStatus(s); close() }
    Title(if (voice != null) "What are you up to in ${voice.name}?" else "Set a status", 22.sp, lines = 2)
    Label(if (voice != null) "Everyone sees it under the channel’s name until the last person leaves." else "Your friends see it next to your picture.", 15.sp)
    Entry(text, { text = it.take(100) }, if (voice != null) "Movie night, ranked, just talking…" else "What’s going on?", Modifier.fillMaxWidth(), keys = KeyboardOptions(KeyboardCapitalization.Sentences))
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (idea in if (voice != null) listOf("Movie night 🍿", "Ranked, be nice", "Just talking", "Music 🎧") else listOf("Playing 🎮", "Busy right now", "Listening to music 🎧", "Back in a bit"))
            Box(Modifier.press(CircleShape, Raised) { text = idea }.padding(14.dp, 9.dp)) { Label(idea, 14.sp, Ink) }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Push("Clear", Modifier.weight(1f)) { send("") }
        Push("Save", Modifier.weight(1f), "check", Accent) { send(text) }
    }
}

/** Everything others see of this person, with the card that they will see. */
@Composable
fun EditProfile(close: () -> Unit) {
    val (was, wasStyle) = remember { Sandio.source() }
    val first = remember { Markup.plain(was, wasStyle) }
    var code by rememberSaveable { mutableStateOf(first == null) }
    var html by rememberSaveable { mutableStateOf(was) }
    var css by rememberSaveable { mutableStateOf(wasStyle) }
    var words by rememberSaveable { mutableStateOf(first?.first ?: "") }
    var color by rememberSaveable { mutableIntStateOf(first?.second ?: 0) }
    var name by rememberSaveable { mutableStateOf(Sandio.name) }
    val before = remember { Sandio.statusOf(null) ?: "" }
    var status by rememberSaveable { mutableStateOf(before) }
    val pick = rememberPicture(null)
    val own = Markup.plain(html, css) == null
    fun write() { Markup.simple(words, color).let { html = it.first; css = it.second } }
    val page = remember(html, css) { Markup.parse(html, css) }
    val size = html.toByteArray().size + css.toByteArray().size
    val fits = size <= Markup.LIMIT
    val clean = name.trim()
    BackHandler(onBack = close)
    Column(Modifier.fillMaxSize().background(Base).pointerInput(Unit) {}.safeDrawingPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().padding(6.dp, 6.dp, 14.dp, 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Tap("left", "Back", onClick = close)
            Title("Edit profile", 20.sp, Modifier.weight(1f).padding(start = 6.dp), lines = 1)
            Push("Save", icon = "check", color = Accent, enabled = fits && validName(clean)) {
                if (Sandio.primary && clean != Sandio.name) Sandio.rename(clean)
                if (html != was || css != wasStyle) Sandio.changePage(html, css)
                if (brief(status) != before) Sandio.setStatus(status)
                close()
            }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp, 4.dp, 16.dp, 28.dp), Arrangement.spacedBy(14.dp)) {
            val room = Sandio.room
            ProfileCard(null, clean.ifEmpty { "You" }, null, true, brief(status), page = page) { Chips(room, room?.me, room?.role) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Act("users", "Picture") { pick("avatar") }
                if ("me" in Sandio.avatars) Act("trash", "No picture", Rose) { Sandio.changePicture("avatar", "") }
                Act("image", "Banner") { pick("cover") }
                if ("me" in Sandio.covers) Act("trash", "No banner", Rose) { Sandio.changePicture("cover", "") }
            }
            if (Sandio.primary) { Title("Name", 15.sp); Entry(name, { name = it.take(64) }, "Your name", Modifier.fillMaxWidth()) }
            Title("Status", 15.sp)
            Entry(status, { status = it.take(100) }, "What’s going on?", Modifier.fillMaxWidth(), keys = KeyboardOptions(KeyboardCapitalization.Sentences))
            Title("About you", 15.sp)
            Row(Modifier.background(Side, RoundedCornerShape(18.dp)).padding(4.dp), Arrangement.spacedBy(4.dp)) {
                Push("Simple", Modifier.weight(1f), color = if (!code) Raised else Side) { if (!own) Markup.plain(html, css)?.let { words = it.first; color = it.second }; code = false }
                Push("HTML & CSS", Modifier.weight(1f), color = if (code) Raised else Side) { code = true }
            }
            if (code) Code(html, css, { html = it }, { css = it }, page, size)
            else if (own) Column(Modifier.fillMaxWidth().background(Side, RoundedCornerShape(18.dp)).padding(16.dp), Arrangement.spacedBy(12.dp)) {
                Label("Your page is written in HTML. You can change it under HTML & CSS, or start over with plain words.", 15.sp)
                Push("Start over with words", Modifier.fillMaxWidth(), "pencil") { words = ""; color = 0; write() }
            } else {
                Entry(words, { words = it.take(1500); write() }, "A few words about you", Modifier.fillMaxWidth(), false, keys = KeyboardOptions(KeyboardCapitalization.Sentences))
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), Arrangement.spacedBy(9.dp)) {
                    Markup.COLORS.forEachIndexed { i, (a, b, _, ring) ->
                        fun c(s: String) = tint(Markup.color(s)!!)
                        Box(
                            Modifier.size(50.dp).press(CircleShape) { color = i; write() }.border(2.dp, if (i == color) Ink else Color.Transparent, CircleShape).padding(5.dp)
                                .background(Brush.linearGradient(listOf(c(a), c(b))), CircleShape).border(2.5.dp, c(ring), CircleShape)
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun Code(html: String, css: String, setHtml: (String) -> Unit, setCss: (String) -> Unit, page: Markup.Page, size: Int) {
    val app = LocalContext.current
    val style = TextStyle(Ink, 14.sp, fontFamily = FontFamily.Monospace, lineHeight = 20.sp)
    val keys = KeyboardOptions(autoCorrectEnabled = false)
    Entry(html, setHtml, "HTML", Modifier.fillMaxWidth(), false, style, keys, most = 14)
    Entry(css, setCss, "CSS", Modifier.fillMaxWidth(), false, style, keys, most = 14)
    Row(verticalAlignment = Alignment.CenterVertically) {
        Label("%.1f of 8 KB".format(size / 1024f), 13.sp, if (size > Markup.LIMIT) Rose else Gray, Modifier.weight(1f))
        Push("Copy page", icon = "copy") {
            app.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Page", "<style>$css</style>\n$html"))
        }
    }
    if (page.skipped.isNotEmpty()) Label("Left out, because Sandio doesn’t know it: " + page.skipped.take(4).joinToString("   ·   "), 13.sp, Sand)
    Title("Start from", 15.sp)
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
        for ((name, h, s) in Markup.SAMPLES) Push(name) {
            setHtml(h.replace("><", ">\n<"))
            setCss(s.replace("{", " {\n  ").replace(";", ";\n  ").replace("}", "\n}\n"))
        }
    }
    Label("Use .profile, .name, .avatar and .status to style the card itself.", 13.sp)
}

/** Just this person: the picture, a green dot and the name. */
@Composable
fun Me(click: () -> Unit) = Row(
    Modifier.fillMaxWidth().background(Side).padding(8.dp, 6.dp).press(RoundedCornerShape(16.dp), onClick = click).padding(10.dp, 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically
) {
    Box {
        Avatar(null, 38.dp, Sandio.talking)
        Box(Modifier.align(Alignment.BottomEnd).background(Side, CircleShape).padding(2.5.dp)) { Dot(if (Sandio.connected) Green else Gray, 9.dp) }
    }
    Title(Sandio.name, 16.sp, lines = 1)
}
