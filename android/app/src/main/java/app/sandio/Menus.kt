package app.sandio

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.foundation.Image
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.SecureFlagPolicy

@OptIn(ExperimentalMaterial3Api::class)
@Composable
/** [secure]: never in screenshots or a shared screen. */
fun Menu(close: () -> Unit, secure: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
    val policy = if (secure) SecureFlagPolicy.SecureOn else SecureFlagPolicy.Inherit
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Panel,
        properties = ModalBottomSheetProperties(securePolicy = policy)) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding().imePadding().verticalScroll(rememberScrollState())
            .padding(20.dp, 0.dp, 20.dp, 24.dp), Arrangement.spacedBy(12.dp), content = content)
    }
}

@Composable
fun NameEntry(initial: String, hint: String, action: String, submit: (String) -> Unit) {
    var name by remember(initial) { mutableStateOf(initial) }
    Entry(name, { name = it.take(64) }, hint, Modifier.fillMaxWidth())
    val valid = validName(name.trim())
    if (!valid && name.isNotBlank()) Label("Use up to 32 characters without control marks.", 14.sp, Rose)
    Push(action, Modifier.fillMaxWidth(), color = Accent, enabled = valid) { submit(name.trim()) }
}

/** The PCs that use this account. */
@Composable
fun Devices(signIn: () -> Unit, close: () -> Unit) = Menu(close) {
    Title("Your devices", 22.sp)
    Label("Use this account on your PC too. Rooms and chats stay the same on all of them.", 15.sp)
    for (device in Sandio.linked) key(device.key) {
        var sure by remember { mutableStateOf(false) }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Badge("screen", 42.dp)
            Column(Modifier.weight(1f)) {
                Title(device.name, 16.sp, lines = 1)
                Label(if (sure) "It loses access to your rooms." else "Linked", 13.sp, lines = 1)
            }
            Push(if (sure) "Unlink it?" else "Unlink", color = if (sure) Red else Raised) { if (sure) Sandio.unlink(device) else sure = true }
        }
    }
    if (Sandio.linked.size < 4) Push("Sign in on a PC", Modifier.fillMaxWidth(), "screen", Accent) { close(); signIn() }
    else Label("Unlink a device before adding another.", 14.sp)
}

/** Every account on this phone. One is open at a time. */
@Composable
fun AccountList(close: () -> Unit) = Menu(close) {
    var all by remember { mutableStateOf<List<Saved>?>(null) }
    LaunchedEffect(Unit) { Sandio.work.execute { val list = Sandio.accounts.list(); Sandio.main.post { all = list } } }
    Title("Accounts on this phone", 22.sp)
    for (a in all.orEmpty()) {
        val on = a.id == Sandio.accounts.active
        Row(
            Modifier.fillMaxWidth().press(RoundedCornerShape(18.dp), Side, !on) { close(); Sandio.switchAccount(a.id) }.padding(12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically
        ) {
            if (a.picture != null) Image(remember(a) { a.picture.asImageBitmap() }, null, Modifier.size(46.dp).clip(CircleShape), contentScale = ContentScale.Crop)
            else Image(painterResource(R.drawable.face0), null, Modifier.size(46.dp).clip(CircleShape))
            Column(Modifier.weight(1f)) {
                Title(if (on) Sandio.name else a.name, 16.sp, lines = 1)
                Label(if (a.rooms == 1) "1 room" else "${a.rooms} rooms", 13.sp)
            }
            if (on) Chip("Open now", Green) else { Label("Switch", 14.sp, Sand); Sym("swap", 18.dp, Sand) }
        }
    }
    if (all != null && all!!.size < Accounts.MOST) Push("Add an account", Modifier.fillMaxWidth(), "plus", Accent) { close(); Sandio.switchAccount(null) }
    Label(if (Sandio.voice != null) "Switching ends your call. Only the open account gets messages and calls." else "Only the open account gets messages and calls.", 14.sp)
}

@Composable
fun DeleteAccount(close: () -> Unit) = Menu(close) {
    val rooms = Sandio.order.size
    Title(if (Sandio.primary) "Delete this account?" else "Unlink this phone?", 22.sp)
    if (Sandio.primary) {
        Point("leave", if (rooms == 1) "You leave ${Sandio.rooms[Sandio.order[0]]?.name ?: "your room"}." else "You leave all $rooms rooms.")
        Point("crown", "A room you own goes to the member with the highest role. Do this while your friends are online, so they get it.")
        Point("trash", "Your profile, chats and keys are erased from this phone. Nobody can bring them back, unless you have a backup.")
    } else Point("trash", "Your rooms and messages are erased from this phone. They stay on your main device.")
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Push("Keep it", Modifier.weight(1f), onClick = close)
        Push(if (Sandio.deleting) "Deleting…" else if (Sandio.primary) "Delete" else "Unlink", Modifier.weight(1f), color = Red, enabled = !Sandio.deleting) { Sandio.deleteAccount() }
    }
}
@Composable
private fun Point(icon: String, text: String) = Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) { Sym(icon, 20.dp, Rose); Label(text, 15.sp, Ink, Modifier.weight(1f)) }

private enum class Action { Add, Create, Join, Room, Invite, Rename, Picture, Banner, Channel, Emojis, Roles, Leave }

@Composable
fun AddRoom(first: Boolean = false) {
    var action by remember { mutableStateOf<Action?>(null) }
    if (first) {
        Push("Create a room", Modifier.fillMaxWidth(), "plus", Accent) { action = Action.Create }
        Push("Join with a code", Modifier.fillMaxWidth(), "invite") { action = Action.Join }
    } else Tap("plus", "Add a room", fill = Side) { action = Action.Add }
    if (action == null) return
    Menu({ action = null }) {
        when (action) {
            Action.Create -> {
                Title("Create a room", 22.sp)
                NameEntry("", "Room name", "Create") { Sandio.addRoom(it); action = null }
            }
            Action.Join -> {
                var code by remember { mutableStateOf("") }
                Title("Join a room", 22.sp)
                CodeEntry(code, "Room code") { code = it }
                val bytes = Code.parse(code)
                Push("Join", Modifier.fillMaxWidth(), color = Accent, enabled = bytes != null) {
                    bytes?.let { Sandio.addRoom("", it) }
                    action = null
                }
            }
            else -> {
                Choice("plus", "Create a room") { action = Action.Create }
                Choice("invite", "Join with a code") { action = Action.Join }
            }
        }
    }
}

@Composable
fun RoomMenu(room: Room, showing: Boolean, close: () -> Unit) {
    val pick = rememberPicture(room.id)
    if (!showing) return
    var action by remember { mutableStateOf(Action.Room) }
    val admin = room.open && rank(room.role) >= 2
    Menu(close) {
        val title = when (action) {
            Action.Roles -> "Roles"
            Action.Emojis -> "Emojis and stickers"
            else -> room.name
        }
        Title(title, 22.sp, lines = 2)
        when {
            action == Action.Leave && Sandio.primary -> Leave(room, close)
            action == Action.Emojis && room.open -> EmojiList(room)
            action == Action.Roles && admin -> RoleList(room)
            action == Action.Invite && room.open -> Invite(room, close)
            action == Action.Rename && admin -> NameEntry(room.name, "Room name", "Rename") {
                Sandio.renameRoom(room.id, it)
                close()
            }
            action == Action.Channel && admin -> {
                var kind by remember { mutableStateOf("text") }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (label in listOf("Text", "Voice", "Vault")) {
                        val value = label.lowercase()
                        Push(label, Modifier.weight(1f), color = if (kind == value) Accent else Raised) { kind = value }
                    }
                }
                if (kind == "vault") Label("A shared folder for everyone in the room.")
                NameEntry("", "Channel name", "Add channel") { Sandio.addChannel(room.id, it, kind); close() }
            }
            (action == Action.Picture || action == Action.Banner) && admin -> {
                val banner = action == Action.Banner
                val kind = if (banner) "banner" else "icon"
                val look = Sandio.looks[room.id]
                val file = if (banner) look?.banner else look?.icon
                Label(if (banner) "Banners are cropped to 960 × 400." else "Pictures are cropped to 256 × 256.", 15.sp)
                Choice("image", "Choose a picture") { pick(kind); close() }
                if (file != null) Choice("trash", "Remove", Rose) { Sandio.setLook(room.id, kind, null); close() }
            }
            else -> {
                if (room.open) {
                    Choice("invite", "Invite") { action = Action.Invite }
                    Choice("smile", "Emojis") { action = Action.Emojis }
                }
                if (admin) {
                    Choice("pencil", "Rename") { action = Action.Rename }
                    Choice("tag", "Roles") { action = Action.Roles }
                    Choice("image", "Room picture") { action = Action.Picture }
                    Choice("image", "Banner") { action = Action.Banner }
                    if (room.channels.size < 50) Choice("plus", "Add channel") { action = Action.Channel }
                }
                if (Sandio.primary) Choice("leave", "Leave room", Rose) { action = Action.Leave }
                else Label("Leave this room on your main device.", 14.sp)
            }
        }
    }
}

@Composable
private fun Invite(room: Room, close: () -> Unit) {
    val app = LocalContext.current
    val code = Sandio.invite(room)
    if (code == null) return Label("The invite code isn’t available yet.", 15.sp)
    val pending = Sandio.requests.any { it.link.room == room.id }
    LaunchedEffect(pending) { if (pending) close() }
    Label("Share this code privately. A moderator needs to have the room open to compare numbers.", 15.sp)
    Text(code, color = Sand, fontSize = 20.sp, fontFamily = FontFamily.Monospace)
    Push("Copy code", Modifier.fillMaxWidth(), "copy", Accent) {
        app.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Room code", code))
        close()
    }
}

@Composable
private fun Leave(room: Room, close: () -> Unit) {
    if (room.role == "owner" && room.members.size > 1) {
        var next by remember { mutableStateOf<Member?>(null) }
        val owner = next?.let { selected -> room.members.find { it.key == selected.key } }
        if (owner == null) {
            Label("Choose a new owner before you leave.", 15.sp)
            for (m in room.members.filter { it.key != room.me }) Choice("users", m.name) { next = m }
        } else {
            Label("Give ${owner.name} ownership? You’ll become an admin and can then leave the room.", 15.sp)
            Push("Give ownership", Modifier.fillMaxWidth(), color = Red) { Sandio.handOver(room.id, owner); close() }
        }
    } else {
        val warning = when {
            room.state == "joining" || room.state == "pending" -> "Stop trying to join this room?"
            room.role == "owner" -> "You’re the only member. Leaving removes this room from all your devices."
            else -> "Leave this room on all your devices? You’ll need an invite to join again."
        }
        Label(warning, 15.sp)
        Push("Leave room", Modifier.fillMaxWidth(), color = Red) { Sandio.leaveRoom(room.id); close() }
    }
    Push("Cancel", Modifier.fillMaxWidth(), onClick = close)
}

@Composable
fun EmojiMenu(room: Room, close: () -> Unit) = Menu(close) {
    Title("${room.name}’s emojis", 22.sp, lines = 2)
    EmojiList(room)
}
