package app.sandio

import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import org.json.JSONArray

private class Browse(val at: Folder) {
    var page by mutableStateOf<VaultPageData?>(null)
    var loading by mutableStateOf(true)
    var failed by mutableStateOf(false)
    var more by mutableStateOf(false)

    suspend fun load(engine: Engine, append: Boolean) {
        val previous = page
        val goal = if (append) VAULT_PAGE else maxOf(VAULT_PAGE, previous?.items?.size ?: 0)
        loading = true
        failed = false
        try {
            page = runInterruptible(Dispatchers.IO) {
                var after = if (append) previous?.next else null
                val items = ArrayList<VaultItem>()
                var part: VaultPageData
                do {
                    part = at.read(engine.request(at.command(after)), after)
                    items.addAll(part.items)
                    after = part.next
                } while (items.size < goal && after != null)
                val all = if (append && previous != null) previous.items + items else items
                val unique = all.distinctBy { it.id }.take(VAULT_CAPACITY)
                part.copy(items = unique, next = after.takeIf { unique.size < VAULT_CAPACITY })
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            failed = true
        } finally {
            loading = false
        }
    }
}

@Composable
private fun rememberBrowse(at: Folder): Browse {
    val view = remember(at) { Browse(at) }
    val engine = Sandio.engine.takeIf { Sandio.connected }
    LaunchedEffect(view, engine) {
        if (engine == null) {
            view.loading = false
            return@LaunchedEffect
        }
        if (at.query.isNotEmpty()) delay(300)
        var last: Long? = null
        // A change during a refresh gets another pass, without interrupting this one.
        snapshotFlow { (Vaults.changes[at.room to at.vault] ?: 0L) to view.more }.collect { (revision, more) ->
            if (last != revision || more) {
                view.more = false
                view.load(engine, last == revision)
                last = revision
            }
        }
    }
    return view
}

private enum class Sheet { Add, Folder, Item, Rename, Remove }

@Composable
fun VaultPage(room: Room, channel: Channel, stage: () -> Unit, close: () -> Unit) {
    var folder by rememberSaveable { mutableStateOf<String?>(null) }
    var grid by rememberSaveable { mutableStateOf(true) }
    var search by rememberSaveable { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
    var moving by remember { mutableStateOf<VaultItem?>(null) }
    var selected by remember { mutableStateOf<String?>(null) }
    var sheet by remember { mutableStateOf<Sheet?>(null) }
    var watching by remember { mutableStateOf<VaultItem?>(null) }
    val at = Folder(room.id, channel.id, folder, query.trim())
    val view = rememberBrowse(at)
    val page = view.page
    val writable = room.open && rank(room.role) >= (if (channel.locked) 1 else 0)
    val change = writable && Sandio.connected
    val move = moving
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) {
        if (change) Vaults.add(at, it)
    }
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) {
        if (change) Vaults.add(at, it)
    }

    fun browse(id: String?) {
        search = false
        query = ""
        folder = id
        sheet = null
    }
    fun back() {
        when {
            search -> browse(folder)
            move != null -> { moving = null; browse(move.parent) }
            folder != null -> browse(page?.trail?.dropLast(1)?.lastOrNull()?.id)
            else -> close()
        }
    }
    BackHandler { back() }
    val item = if (sheet == null) null else selected?.let { id -> page?.items?.firstOrNull { it.id == id } }
    fun open(file: VaultItem) {
        when {
            file.folder -> browse(file.id)
            file.media != null -> watching = file
            file.path != null -> Vaults.open(room.id, file)
        }
        sheet = null
    }
    Column(Modifier.fillMaxSize().background(Base).pointerInput(Unit) {}.safeDrawingPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().padding(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Tap("left", "Back", onClick = ::back)
            if (search) {
                Entry(query, { if (it.length <= 100) query = it }, "Search this vault", Modifier.weight(1f))
                Tap("close", "Close search") { browse(folder) }
            } else {
                Column(Modifier.weight(1f).padding(horizontal = 6.dp)) {
                    Title(channel.name, 18.sp, lines = 1)
                    val subtitle = when {
                        !Sandio.connected -> "Offline · Reconnecting…"
                        !writable -> "Read only"
                        else -> Vaults.total(room.id, channel.id) ?: "Shared files"
                    }
                    Label(subtitle, 12.sp, lines = 1)
                }
                if (move == null) Tap("search", "Search this vault") { search = true }
                Tap(if (grid) "list" else "grid", if (grid) "List view" else "Grid view") { grid = !grid }
                if (move == null && change && page != null) Tap("plus", "Add", fill = Accent, size = 44.dp) { sheet = Sheet.Add }
            }
        }
        if (!search && (folder != null || move != null)) {
            Trail(channel.name, page?.trail.orEmpty(), ::browse)
        }
        if (move != null) {
            Row(Modifier.padding(horizontal = 12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                Label(move.name, 14.sp, Ink, Modifier.weight(1f), lines = 1)
                Push("Move here", color = Accent, enabled = change && page != null && move.canMoveTo(folder, page.trail)) {
                    Vaults.edit(room.id, move.id, move.name, folder)
                    moving = null
                }
                Tap("close", "Cancel move", onClick = ::back)
            }
        }
        VaultJobs(at)
        when {
            view.failed -> Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Label("Couldn’t load these files.", modifier = Modifier.weight(1f))
                Push("Try again") { Vaults.refresh(room.id, channel.id) }
            }
            page?.more == true -> Label("Showing 200 matches. Narrow your search.", 13.sp, Sand, Modifier.padding(horizontal = 16.dp))
            view.loading && page != null -> LinearProgressIndicator(Modifier.fillMaxWidth(), Accent, Raised)
        }
        Box(Modifier.weight(1f).fillMaxWidth(), Alignment.Center) {
            if (page == null || page.items.isEmpty()) {
                if (!view.failed) EmptyVault(view, move != null, change)
            } else key(at) {
                VaultGrid(view, page, grid, move, { open(it) }) {
                    selected = it.id
                    sheet = Sheet.Item
                }
            }
        }
        VoiceBar(Sandio.liveRoom, stage)
    }
    if (sheet != null) Menu({ sheet = null }) {
        when {
            (sheet == Sheet.Add || sheet == Sheet.Folder) && !change -> Label("This vault is read only.")
            sheet == Sheet.Add -> {
                Title("Add to ${page?.trail?.lastOrNull()?.name ?: channel.name}", 20.sp, lines = 2)
                if ((page?.trail?.size ?: 0) < 32) Choice("folder", "New folder") { sheet = Sheet.Folder }
                Choice("image", "Photos and videos") {
                    sheet = null
                    runCatching { photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) }
                        .onFailure { Sandio.notice = "Couldn’t open Photos. Try choosing Files." }
                }
                Choice("file", "Files") {
                    sheet = null
                    runCatching { files.launch(arrayOf("*/*")) }.onFailure { Sandio.notice = "Couldn’t open Files." }
                }
                Label("Everyone in the room can get the original files, including any location details.", 13.sp)
            }
            sheet == Sheet.Folder && change -> VaultName(null) { Vaults.folder(at, it); sheet = null }
            item == null -> Label("This item is no longer here.")
            sheet == Sheet.Rename && change -> VaultName(item.name) {
                Vaults.edit(room.id, item.id, it, item.parent)
                sheet = null
            }
            sheet == Sheet.Remove && change && item.removable(room) -> {
                Title("Remove ${item.name}?", 21.sp, lines = 3)
                Label(if (item.folder) "This removes the folder and its contents for everyone. Saved copies stay."
                    else "This removes the file for everyone. Saved copies stay.")
                Push("Remove for everyone", Modifier.fillMaxWidth(), color = Red) { Vaults.remove(room.id, item.id); sheet = null }
                Push("Cancel", Modifier.fillMaxWidth()) { sheet = null }
            }
            else -> FileActions(at, room, item, change, { open(item) }, { moving = item; browse(item.parent) }) { sheet = it }
        }
    }
    watching?.let { first ->
        val current = page?.items?.firstOrNull { it.id == first.id }
        if (current?.media != null) VaultViewer(at, current) { watching = null }
        else LaunchedEffect(first.id) { watching = null }
    }
}

@Composable
private fun FileActions(
    at: Folder, room: Room, item: VaultItem, change: Boolean, open: () -> Unit, move: () -> Unit, show: (Sheet?) -> Unit
) {
    Title(item.name, 20.sp)
    Label("${if (item.folder) "Folder" else pretty(item.size)} · Added by ${item.by}")
    if (item.folder || item.media != null || item.path != null) Choice("expand", "Open", click = open)
    if (!item.folder && item.path == null) {
        val saving = Vaults.jobs[room.id to item.id] != null || item.saving != null
        when {
            !Sandio.connected -> Label("You can save this file when Sandio reconnects.")
            saving -> Choice("stop", "Stop saving") { Vaults.stop(room.id, item.id); show(null) }
            else -> Choice("download", "Save to this phone") { Vaults.save(at, item); show(null) }
        }
        if (Vaults.online[room.id]?.get(item.hash) == 0) Label("Nobody with a copy is online. Saving will wait for someone to return.", 13.sp)
        if (item.media == null) Label("Once the file is saved, tap it to open it.", 13.sp)
    }
    if (change) {
        Choice("pencil", "Rename") { show(Sheet.Rename) }
        Choice("folder", "Move to another folder", click = move)
        if (item.removable(room)) Choice("trash", "Remove for everyone", Rose) { show(Sheet.Remove) }
    }
}

@Composable
private fun VaultName(initial: String?, submit: (String) -> Unit) {
    var name by remember { mutableStateOf(initial.orEmpty()) }
    val valid = vaultName(name.trim())
    Title(if (initial == null) "New folder" else "Rename", 22.sp)
    Entry(name, { name = it.take(210) }, "Name", Modifier.fillMaxWidth())
    if (!valid && name.isNotBlank()) Label("Choose a shorter name without special characters.", 14.sp, Rose)
    Push(if (initial == null) "Create" else "Rename", Modifier.fillMaxWidth(), color = Accent, enabled = valid) { submit(name.trim()) }
}

@Composable
private fun Trail(name: String, trail: List<Crumb>, browse: (String?) -> Unit) {
    val scroll = rememberScrollState()
    LaunchedEffect(trail) { scroll.scrollTo(Int.MAX_VALUE) }
    Row(Modifier.fillMaxWidth().horizontalScroll(scroll).padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        for (crumb in listOf(Crumb("", name)) + trail) {
            if (crumb.id.isNotEmpty()) Sym("right", 16.dp, Gray)
            Title(crumb.name, 14.sp, Modifier.widthIn(max = 190.dp).press(RoundedCornerShape(12.dp)) {
                browse(crumb.id.ifEmpty { null })
            }.padding(10.dp, 12.dp), Sand, lines = 1)
        }
    }
}

@Composable
private fun EmptyVault(view: Browse, moving: Boolean, change: Boolean) {
    Column(Modifier.padding(20.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
        if (view.loading) Spin(32.dp) else Badge("folder", 60.dp)
        val text = when {
            view.loading -> "Loading files…"
            !Sandio.connected -> "Your files will appear when Sandio reconnects."
            view.at.query.isNotEmpty() -> "No matches. Try a different name."
            moving -> "Choose Move here to use this folder."
            change -> "Tap + to add files or create a folder."
            else -> "This folder is empty."
        }
        Label(text, 15.sp)
    }
}

@Composable
private fun VaultJobs(at: Folder) {
    val jobs = Vaults.jobs.filter { it.key.first == at.room && it.value.vault == at.vault }.toList()
    if (jobs.isEmpty()) return
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 116.dp).background(Side).padding(horizontal = 12.dp)) {
        items(jobs, { it.first.second }) { (key, job) ->
            Row(Modifier.fillMaxWidth().padding(vertical = 5.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
                    val label = when (job.state) { "copying" -> "Copying"; "adding" -> "Adding"; else -> "Saving" }
                    Label("$label · ${job.name}", 13.sp, Ink, lines = 1)
                    if (job.size > 0) LinearProgressIndicator({ job.progress }, Modifier.fillMaxWidth(), Accent, Raised)
                    else LinearProgressIndicator(Modifier.fillMaxWidth(), Accent, Raised)
                }
                Label(if (job.size > 0) "${(job.progress * 100).toInt()}%" else pretty(job.done), 13.sp, Sand)
                Tap("stop", "Stop ${job.name}", size = 44.dp) { Vaults.stop(at.room, key.second) }
            }
        }
    }
}

@Composable
private fun VaultGrid(
    view: Browse, page: VaultPageData, grid: Boolean, move: VaultItem?,
    open: (VaultItem) -> Unit, menu: (VaultItem) -> Unit
) {
    val state = rememberLazyGridState()
    val room = view.at.room
    val engine = Sandio.engine.takeIf { Sandio.connected }
    LaunchedEffect(state, view, engine) {
        if (engine == null) return@LaunchedEffect
        snapshotFlow {
            val items = view.page?.items.orEmpty()
            val visible = state.layoutInfo.visibleItemsInfo
            if (!view.loading && !view.failed && view.page?.next != null && (visible.lastOrNull()?.index ?: -1) >= items.size - 12)
                items.size else null
        }.collect { if (it != null) view.more = true }
    }
    LaunchedEffect(state, engine) {
        if (engine == null) return@LaunchedEffect
        snapshotFlow {
            val items = view.page?.items.orEmpty()
            state.layoutInfo.visibleItemsInfo.mapNotNull { items.getOrNull(it.index)?.takeUnless { f -> f.folder }?.id }.take(500)
        }.collectLatest { ids ->
            delay(120)
            withContext(Dispatchers.IO) {
                runCatching { engine.request(vaultCommand(room, "who").put("ids", JSONArray(ids))) }
            }
        }
    }
    LazyVerticalGrid(
        if (grid) GridCells.Adaptive(148.dp) else GridCells.Fixed(1), Modifier.fillMaxSize(), state,
        contentPadding = PaddingValues(12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        items(page.items, key = { it.id }) { item ->
            val enabled = move == null || item.folder && item.id != move.id
            val cell = Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.45f).press(RoundedCornerShape(18.dp), Panel, enabled) {
                if (item.folder || item.media != null || item.path != null) open(item) else menu(item)
            }.padding(9.dp)
            if (grid) Column(cell, Arrangement.spacedBy(6.dp)) {
                Box {
                    Art(room, item, engine, Modifier.fillMaxWidth().height(100.dp))
                    if (move == null) Tap("more", "Options for ${item.name}", Modifier.align(Alignment.TopEnd).padding(4.dp), fill = Base.copy(alpha = 0.6f), size = 36.dp) { menu(item) }
                }
                Details(room, item)
            } else Row(cell, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Art(room, item, engine, Modifier.size(58.dp))
                Box(Modifier.weight(1f)) { Details(room, item) }
                if (move == null) Tap("more", "Options for ${item.name}") { menu(item) }
            }
        }
    }
}

@Composable
private fun Details(room: String, item: VaultItem) {
    Column {
        Title(item.name, 15.sp, lines = 1)
        Label("${if (item.folder) "Folder" else pretty(item.size)} · ${item.by}", 12.sp, lines = 1)
        if (item.folder) Label("", 12.sp) else Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
            val count = Vaults.online[room]?.get(item.hash)
            val job = Vaults.jobs[room to item.id]
            if (item.path != null) {
                Sym("check", 14.dp, Green)
                Label("On phone", 12.sp, Green, lines = 1)
            }
            val status = when {
                job != null && count == 0 && job.done == 0L -> "Waiting for a sender"
                job != null -> "Saving ${(job.progress * 100).toInt()}%"
                count != null && count > 0 -> "$count online"
                item.path != null -> ""
                count == 0 || !Sandio.connected -> "Offline"
                else -> "Checking…"
            }
            Label(status, 12.sp, if (job == null) Gray else Sand, lines = 1)
        }
    }
}

private val thumbnails = Semaphore(3)

@Composable
internal fun rememberThumb(room: String, item: VaultItem, engine: Engine?): Bitmap? {
    val thumb = item.thumb
    val bitmap by produceState<Bitmap?>(null, engine, thumb) {
        if (engine == null || thumb == null) return@produceState
        while (value == null) {
            delay(100)
            value = thumbnails.withPermit {
                withContext(Dispatchers.IO) { runCatching { vaultThumbnail(engine, room, item.id, thumb) }.getOrNull() }
            }
            if (value == null) delay(20_000)
        }
    }
    return bitmap
}

@Composable
private fun Art(room: String, item: VaultItem, engine: Engine?, modifier: Modifier) {
    val bitmap = rememberThumb(room, item, engine)
    Box(modifier.clip(RoundedCornerShape(12.dp)).background(Side), Alignment.Center) {
        val image = bitmap
        if (image != null) Image(image.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        if (image == null || item.media == Kind.Video) {
            val icon = when {
                item.folder -> "folder"
                item.media == Kind.Video -> "play"
                item.media != null -> "image"
                else -> "file"
            }
            if (image == null) Sym(icon, 30.dp, if (item.folder) Sand else Gray)
            else Box(Modifier.background(Base.copy(alpha = 0.75f), RoundedCornerShape(18.dp)).padding(8.dp)) { Sym("play") }
        }
    }
}
