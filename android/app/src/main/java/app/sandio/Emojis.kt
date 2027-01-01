package app.sandio

import android.graphics.drawable.Drawable
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** A room's own emoji. Anyone in the room adds some. */
data class Emoji(val name: String, val by: String, val file: File) {
    companion object {
        private val TOKEN = Regex(":([a-z0-9_]{2,32}):")

        fun read(o: JSONObject): List<Emoji>? {
            val id = o.optString("room").takeIf { it.unhex(8) != null } ?: return null
            val dir = File(Sandio.store.peerDir, "emojis/$id")
            val list = o.getJSONArray("list")
            return (0 until list.length()).map { list.getJSONObject(it) }.mapNotNull {
                val f = File(it.getString("file"))
                val name = it.getString("name")
                if (valid(name) && f.parentFile == dir && f.name.matches(Regex("[a-f0-9]{40}"))) Emoji(name, it.getString("by"), f) else null
            }
        }
        fun valid(name: String) = name.matches(Regex("[a-z0-9_]{2,32}"))
        /** A file's name as an emoji's name. */
        fun tidy(name: String) = name.lowercase().replace(Regex("[^a-z0-9]+"), "_").trim('_').take(24).trim('_')

        /** Where the known emojis are in a message. */
        fun find(body: String, known: (String) -> Boolean): List<Pair<IntRange, String>> {
            val found = ArrayList<Pair<IntRange, String>>()
            var at = 0
            while (true) {
                val m = TOKEN.find(body, at) ?: return found
                // The second colon of something unknown can start a known one.
                if (known(m.groupValues[1])) { found.add(m.range to m.groupValues[1]); at = m.range.last + 1 } else at = m.range.first + 1
            }
        }
        /** The :na that is being typed, and what fits it. */
        fun hints(before: String, all: List<Emoji>): Pair<Int, List<Emoji>>? {
            val at = before.lastIndexOf(':')
            if (at < 0 || at > 0 && !before[at - 1].isWhitespace()) return null
            val name = before.substring(at + 1).lowercase()
            if (!name.matches(Regex("[a-z0-9_]+"))) return null
            val fits = all.filter { name in it.name }.sortedBy { !it.name.startsWith(name) }.take(8)
            return if (fits.isEmpty()) null else at to fits
        }
    }
}

private val pictures = HashMap<String, java.lang.ref.SoftReference<Drawable>>()

@Composable
fun EmojiArt(e: Emoji, modifier: Modifier) {
    val picture by produceState(synchronized(pictures) { pictures[e.file.name]?.get() }, e.file) {
        if (value == null) value = withContext(Dispatchers.IO) { readPicture(e.file) }?.also { synchronized(pictures) { pictures[e.file.name] = java.lang.ref.SoftReference(it) } }
    }
    // Every place needs a drawable of its own, so that one can stop while another still moves.
    val own = picture?.let { p -> remember(p) { p.constantState?.newDrawable() ?: p } }
    Box(modifier.semantics { contentDescription = ":${e.name}:" }) { own?.let { Moving(it, Modifier.matchParentSize()) } }
}

/** Puts the emojis of a message into its text. */
fun inline(names: Set<String>, all: List<Emoji>, size: TextUnit): Map<String, InlineTextContent> = names.associateWith { name ->
    InlineTextContent(Placeholder(size, size, PlaceholderVerticalAlign.TextCenter)) {
        all.firstOrNull { it.name == name }?.let { EmojiArt(it, Modifier.fillMaxSize()) }
    }
}

/** All of a room's emojis, above the keyboard. */
@Composable
fun EmojiTray(room: Room, pick: (String) -> Unit, manage: () -> Unit) {
    val all = Sandio.emojis[room.id].orEmpty()
    Column(Modifier.fillMaxWidth().padding(12.dp, 6.dp).background(Side, RoundedCornerShape(22.dp)).padding(12.dp), Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Title("${room.name}’s emojis", 15.sp, Modifier.weight(1f), lines = 1)
            Push(if (all.isEmpty()) "Add" else "Add or remove", icon = "plus", onClick = manage)
        }
        if (all.isEmpty()) Label("None yet. Add pictures or GIFs that everyone here can use.", 14.sp)
        else LazyVerticalGrid(GridCells.Adaptive(52.dp), Modifier.heightIn(max = 190.dp)) {
            items(all, { it.name }) { e ->
                Box(Modifier.clip(RoundedCornerShape(14.dp)).clickable { pick(e.name) }.padding(8.dp), Alignment.Center) { EmojiArt(e, Modifier.size(36.dp)) }
            }
        }
    }
}

@Composable
fun EmojiHints(fits: List<Emoji>, pick: (String) -> Unit) = Row(
    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(12.dp, 4.dp), Arrangement.spacedBy(7.dp)
) {
    for (e in fits) Row(Modifier.press(CircleShape, Panel) { pick(e.name) }.padding(11.dp, 7.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
        EmojiArt(e, Modifier.size(24.dp))
        Title(e.name, 14.sp, lines = 1)
    }
}

/** Adds and removes them. */
@Composable
fun EmojiList(room: Room) {
    val all = Sandio.emojis[room.id].orEmpty()
    var draft by remember { mutableStateOf<Pair<String, String>?>(null) }
    val pick = rememberEmoji { data, name -> draft = data to name }
    val new = draft
    if (new == null) {
        Label("Anyone in this room can add pictures and GIFs. Use them by typing :name: in a message.", 15.sp)
        Push("Choose a picture or GIF", Modifier.fillMaxWidth(), "image", Accent) { pick() }
    } else {
        var name by remember(new) { mutableStateOf(new.second) }
        val taken = all.any { it.name == name && it.by != room.me }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            val art = remember(new) { runCatching { drawable(if (new.first.startsWith("/")) File(new.first).readBytes() else android.util.Base64.decode(new.first, 0)) }.getOrNull() }
            Box(Modifier.size(56.dp)) { art?.let { Moving(it, Modifier.matchParentSize()) } }
            Entry(name, { name = it.lowercase().filter { c -> c in 'a'..'z' || c in '0'..'9' || c == '_' }.take(32) }, "Name, like party_cat", Modifier.weight(1f))
        }
        if (taken) Label("This room already has an emoji with this name.", 14.sp, Rose)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Push("Cancel", Modifier.weight(1f)) { draft = null }
            Push("Add", Modifier.weight(1f), color = Accent, enabled = Emoji.valid(name) && !taken) { Sandio.addEmoji(room.id, name, new.first); draft = null }
        }
    }
    var sure by remember { mutableStateOf<String?>(null) }
    Column(Modifier.heightIn(max = 340.dp).verticalScroll(rememberScrollState()), Arrangement.spacedBy(6.dp)) {
        for (e in all) key(e.name) {
            val by = room.members.firstOrNull { it.key == e.by }
            Row(Modifier.fillMaxWidth().background(Side, RoundedCornerShape(16.dp)).padding(10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                EmojiArt(e, Modifier.size(38.dp))
                Column(Modifier.weight(1f)) {
                    Title(":${e.name}:", 15.sp, lines = 1)
                    Label("Added by ${if (e.by == room.me) "you" else by?.name ?: "someone"}", 13.sp, lines = 1)
                }
                if (e.by == room.me || rank(room.role) >= 1 && rank(room.role) > rank(by?.role)) {
                    val asked = sure == e.name
                    Push(if (asked) "Remove it?" else "Remove", color = if (asked) Red else Raised) { if (asked) { Sandio.removeEmoji(room.id, e.name); sure = null } else sure = e.name }
                }
            }
        }
    }
}
