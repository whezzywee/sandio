package app.sandio

import android.util.Base64
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.security.SecureRandom
import org.json.JSONArray
import org.json.JSONObject

/** A role a room made up itself. It only looks nice; what someone may do comes from owner, admin, moderator and member. */
data class Role(val id: String, val name: String, val color: Long, val icon: String, val at: Long) {
    val ink get() = Color(0xff000000 or color)
}
/** What a room keeps beside its log: see peer/lib/extras.js, which checks it all. */
data class Extras(
    val roles: List<Role> = emptyList(), val given: Map<String, List<String>> = emptyMap(),
    val voice: Map<String, String> = emptyMap(), val status: Map<String, String> = emptyMap()
) {
    fun of(person: String) = given[person]?.let { ids -> roles.filter { it.id in ids } } ?: emptyList()

    companion object {
        const val MOST = 25
        fun read(o: JSONObject): Extras {
            fun <T> map(name: String, value: (JSONObject, String) -> T?) = HashMap<String, T>().also { out ->
                o.optJSONObject(name)?.let { m -> m.keys().forEach { k -> value(m, k)?.let { out[k] = it } } }
            }
            val words = { m: JSONObject, k: String -> brief(m.optString(k)).ifEmpty { null } }
            val roles = o.optJSONArray("roles") ?: JSONArray()
            return Extras(
                (0 until minOf(roles.length(), MOST)).map { roles.getJSONObject(it) }.map {
                    Role(it.getString("id"), cleanName(it.optString("name"), "Role"), it.optLong("color") and 0xffffff, it.optString("icon"), it.optLong("at"))
                },
                map("given") { m, k -> m.optJSONArray(k)?.let { a -> (0 until a.length()).map(a::getString) } }, map("voice", words), map("status", words)
            )
        }
    }
}
/** The engine takes up to 80 letters. */
fun brief(s: String): String {
    val clean = s.filter { !Character.isISOControl(it) && it !in '\u202a'..'\u202e' && it !in '\u2066'..'\u2069' }.trim()
    return if (clean.codePointCount(0, clean.length) <= 80) clean else clean.substring(0, clean.offsetByCodePoints(0, 80)).trimEnd()
}

private val COLORS = listOf(0xffab6eL, 0xff7a82L, 0xff8fd0L, 0xc79bffL, 0x8f9dffL, 0x6fc3ffL, 0x5fe0d0L, 0x6fe08fL, 0xc4e36aL, 0xffd75eL, 0xd9b38cL, 0xc9ccd8L)
/** Quick icons. Any other emoji can be typed, and any picture chosen. */
private val ICONS_OF_ROLES = listOf("⭐", "👑", "🔥", "🎮", "🎧", "🎨", "🛠️", "💻", "📚", "🎬", "⚽", "🚀", "🌙", "☕", "🍕", "🐱")

/** A role's small icon: a letter, an emoji or a picture. */
@Composable
fun Sign(icon: String, size: Dp) {
    if (icon.isEmpty()) return
    if (!icon.startsWith("b64:")) return Label(icon, (size.value * 0.86f).sp, Ink, lines = 1)
    val art = remember(icon) { runCatching { drawable(Base64.decode(icon.substring(4), Base64.DEFAULT)) }.getOrNull() }
    if (art != null) Moving(art, Modifier.size(size).clip(RoundedCornerShape(size / 5)))
}

/** A name in the color of their first role, with its icon. */
@Composable
fun Named(person: String?, name: String, size: TextUnit, modifier: Modifier = Modifier, color: Color = Ink) {
    val role = person?.let { Sandio.extras[Sandio.active]?.of(it)?.firstOrNull() }
    Row(modifier, Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
        Title(name, size, Modifier.weight(1f, false), role?.ink?.copy(alpha = color.alpha) ?: color, 1)
        if (role != null) Sign(role.icon, (size.value + 2).dp)
    }
}

@Composable
private fun Pill(color: Color, content: @Composable RowScope.() -> Unit) = Row(
    Modifier.background(Color(0x990c0a14), CircleShape).border(1.dp, color.copy(alpha = 0.45f), CircleShape).padding(10.dp, 4.dp),
    Arrangement.spacedBy(5.dp), Alignment.CenterVertically, content
)
/** What someone is in this room. */
@Composable
fun Chips(room: Room?, person: String?, rank: String?) {
    val roles = person?.let { Sandio.extras[room?.id]?.of(it) }.orEmpty()
    if (rank(rank) >= 2) Pill(Sand) { Sym(if (rank == "owner") "crown" else "shield", 13.dp, Sand); Title(title(rank!!)!!, 12.sp, color = Sand) }
    for (r in roles) Pill(r.ink) { Sign(r.icon, 15.dp); Title(r.name, 12.sp, color = r.ink, lines = 1) }
}

/** Switches the roles of one person on and off. */
@Composable
fun GiveRoles(room: Room, m: Member, edit: () -> Unit) {
    val extras = Sandio.extras[room.id] ?: Extras()
    val mine = extras.given[m.key].orEmpty()
    Title("Roles of ${m.name}", 22.sp, lines = 2)
    if (extras.roles.isEmpty()) Label("This room has no roles of its own yet. Make one with any name, color and icon.", 15.sp)
    for (r in extras.roles) {
        val on = r.id in mine
        Row(
            Modifier.fillMaxWidth().press(RoundedCornerShape(16.dp), if (on) r.ink.copy(alpha = 0.16f) else Side) {
                val next = if (on) mine - r.id else mine + r.id
                if (next.size > 10) Sandio.notice = "One person can have 10 roles." else Sandio.extra("member:" + m.key, JSONArray(next))
            }.semantics { contentDescription = r.name + if (on) ", given" else "" }.padding(14.dp, 12.dp),
            Arrangement.spacedBy(10.dp), Alignment.CenterVertically
        ) {
            Box(Modifier.size(12.dp).background(r.ink, CircleShape))
            Title(r.name, 16.sp, Modifier.weight(1f), r.ink, 1)
            Sign(r.icon, 20.dp)
            if (on) Sym("check", 20.dp, r.ink)
        }
    }
    Push("Make or change roles", Modifier.fillMaxWidth(), "tag", onClick = edit)
}

/** All roles of a room, and one of them while it is changed. */
@Composable
fun RoleList(room: Room) {
    val roles = Sandio.extras[room.id]?.roles.orEmpty()
    var open by remember { mutableStateOf<Role?>(null) }
    val now = open
    if (now != null) return RoleForm(now, roles.any { it.id == now.id }) { open = null }
    Label("A role gives people a color and a small icon. What they may do here stays the same.", 15.sp)
    for (r in roles) Row(
        Modifier.fillMaxWidth().press(RoundedCornerShape(16.dp), Side) { open = r }.padding(14.dp, 12.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically
    ) {
        Box(Modifier.size(12.dp).background(r.ink, CircleShape))
        Title(r.name, 16.sp, Modifier.weight(1f), r.ink, 1)
        Sign(r.icon, 20.dp)
        Sym("pencil", 18.dp, Gray)
    }
    if (roles.size < Extras.MOST) Push("Make a role", Modifier.fillMaxWidth(), "plus", Accent) {
        open = Role(ByteArray(8).also(SecureRandom()::nextBytes).hex(), "", COLORS[roles.size % COLORS.size], "", System.currentTimeMillis())
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RoleForm(from: Role, known: Boolean, close: () -> Unit) {
    var name by remember { mutableStateOf(from.name) }
    var color by remember { mutableLongStateOf(from.color) }
    var icon by remember { mutableStateOf(from.icon) }
    var sure by remember { mutableStateOf(false) }
    val pick = rememberArt("role") { data, _ -> icon = "b64:$data" }
    val ink = Color(0xff000000 or color)
    Row(Modifier.fillMaxWidth().background(Side, RoundedCornerShape(18.dp)).padding(14.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Avatar(null, 42.dp)
        Title(Sandio.name, 16.sp, Modifier.weight(1f, false), ink, 1)
        Sign(icon, 20.dp)
    }
    Entry(name, { name = it.take(32) }, "Name, like Movie club", Modifier.fillMaxWidth())
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (c in COLORS) Box(
            Modifier.size(44.dp).press(CircleShape) { color = c }.border(2.dp, if (c == color) Ink else Color.Transparent, CircleShape).padding(5.dp).background(Color(0xff000000 or c), CircleShape)
        )
    }
    Title("Icon", 15.sp)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (i in ICONS_OF_ROLES) Box(Modifier.size(44.dp).press(RoundedCornerShape(14.dp), if (i == icon) Raised else Side) { icon = if (i == icon) "" else i }, Alignment.Center) { Sign(i, 22.dp) }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Entry(if (icon.startsWith("b64:")) "" else icon, { if (it.length <= 24) icon = it.trim() }, "Or type any emoji", Modifier.weight(1f))
        Push("Picture", icon = "image") { pick() }
    }
    val clean = name.trim()
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Push("Back", Modifier.weight(1f), onClick = close)
        Push("Save", Modifier.weight(1f), "check", Accent, validName(clean)) {
            Sandio.extra("role:" + from.id, JSONObject().put("name", clean).put("color", color).put("icon", icon).put("at", from.at))
            close()
        }
    }
    if (known) Push(if (sure) "Remove it for everyone?" else "Remove this role", Modifier.fillMaxWidth(), "trash", if (sure) Red else Raised) {
        if (sure) { Sandio.extra("role:" + from.id, null); close() } else sure = true
    }
}
