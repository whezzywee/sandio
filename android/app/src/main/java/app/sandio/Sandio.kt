package app.sandio

import android.content.Context
import android.graphics.Bitmap
import android.net.ConnectivityManager
import android.net.Network
import android.os.SystemClock
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.security.SecureRandom
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import org.json.JSONArray
import org.json.JSONObject

data class Device(val key: String, val name: String)
data class Member(val key: String, val name: String, val role: String, val devices: List<Device>) {
    val keys get() = listOf(key) + devices.map { it.key }
}
data class Channel(val id: String, val name: String, val voice: Boolean, val locked: Boolean)
data class Room(
    val id: String, val name: String, val state: String, val role: String?, val me: String?,
    val members: List<Member>, val channels: List<Channel>, val error: String?
) {
    val open get() = state == "open"
    fun person(device: String) = members.firstOrNull { device in it.keys }
}
data class Message(
    val id: String, val author: String, val name: String, val body: String, val ts: Long,
    val edited: Boolean, val deleted: Boolean, val media: Media?,
    /** Null once the message is in the log. */
    val sending: Sending? = null
)
enum class Sending { Waiting, Failed }
data class Feed(
    val lines: List<Message> = emptyList(), val tail: List<String> = emptyList(), val more: Boolean = false,
    val loaded: Boolean = false, val loading: Boolean = false, val unread: Boolean = false
)
/** A device with an open connection to this phone. */
data class Peer(
    val key: String, val name: String, val voice: String?, val muted: Boolean, val live: Boolean,
    val route: String, val speaking: Boolean = false
)
data class Transfer(val link: Link, val sending: Boolean, val name: String, val progress: Float)
data class Check(val name: String, val numbers: String, val accepted: Boolean)
enum class Phase { Starting, Link, Ready, Broken }

fun rank(role: String?) = listOf("member", "moderator", "admin", "owner").indexOf(role)

/** Everything the screens show. State changes on the main thread. Links and sound call in from theirs. */
object Sandio {
    val main = Handler(Looper.getMainLooper())
    val work = Executors.newCachedThreadPool { Thread(it, "work").apply { isDaemon = true } }
    lateinit var app: Context
        private set
    lateinit var store: Store
        private set

    var phase by mutableStateOf(Phase.Starting)
    var pairing by mutableStateOf<Check?>(null)
    var linking by mutableStateOf(false)
    var connected by mutableStateOf(false)
    var online by mutableStateOf(false)
    var notice by mutableStateOf<String?>(null)
    val rooms = mutableStateMapOf<String, Room>()
    var order by mutableStateOf(listOf<String>())
    var active by mutableStateOf<String?>(null)
    var channel by mutableStateOf<String?>(null)
    val feeds = mutableStateMapOf<Pair<String, String>, Feed>()
    val peers = mutableStateMapOf<String, Peer>()
    val requests = mutableStateListOf<Request>()
    val offers = mutableStateMapOf<Link, Control.Offer>()
    val transfers = mutableStateListOf<Transfer>()
    val faces = mutableStateMapOf<String, Int>()
    val avatars = mutableStateMapOf<String, Bitmap>()
    var voice by mutableStateOf<String?>(null)
    var talking by mutableStateOf(false)
    var incoming by mutableStateOf<Link?>(null)
    var background by mutableStateOf(true)
    /** When this phone began to look for the others in the room. */
    var since by mutableLongStateOf(0)
    var voiceSince = 0L
        private set
    /** A picked picture is being copied and made ready. */
    var preparing by mutableStateOf(false)
        private set
    /** The chat is on screen, so what arrives counts as read. */
    var reading = false
    var visible = false
        private set

    val links = ConcurrentHashMap<String, Link>()
    @Volatile var name = ""
        private set
    @Volatile var key = ""
        private set
    @Volatile var profile: ByteArray? = null
        private set
    @Volatile private var blocked = setOf<String>()

    private var engine: Engine? = null
    private var stopping = false
    private var erasing = false
    private var failures = 0
    private var multicast: WifiManager.MulticastLock? = null
    private var network: Network? = null
    /** Tests may use their own network. Release builds never set this. */
    var testNetwork: JSONObject? = null

    fun open(context: Context) {
        app = context.applicationContext
        store = Store(app)
        Shared.open(app)
        Inbox.app = app
        Notices.create(app)
        multicast = app.getSystemService(WifiManager::class.java)?.createMulticastLock("sandio")
        app.getSystemService(ConnectivityManager::class.java)?.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(n: Network) {
                main.post {
                    // Sockets belong to one network. Start again on the new one, once.
                    val changed = network != null && network != n
                    network = n
                    if (changed) restart()
                }
            }
        })
        load()
    }

    private fun load() {
        try {
            store.open()
        } catch (e: Exception) {
            Log.w(Engine.TAG, "Saved state: ${e.javaClass.simpleName}")
            phase = Phase.Broken
            return
        }
        name = store.name
        background = store.background
        blocked = (0 until store.blocked.length()).map { store.blocked.getString(it) }.toSet()
        profile = File(app.noBackupFilesDir, "profile").takeIf { it.isFile }?.readBytes()
        profile?.let { look(null, it) }
        order = (0 until store.rooms.length()).map { store.rooms.getJSONObject(it).getString("id") }
        active = store.active?.takeIf { it in order } ?: order.firstOrNull()
        phase = if (store.owner == null) Phase.Link else Phase.Ready
        update()
    }

    /** Deletes a state that can't be read. The person links again from the PC. */
    fun startOver() {
        store.erase()
        File(app.noBackupFilesDir, "profile").delete()
        load()
    }

    // Engine

    private val wanted get() = !erasing && phase != Phase.Broken && phase != Phase.Starting &&
        if (store.owner == null) linking else visible || background || voice != null

    private var searched = 0L
    fun show(on: Boolean) {
        visible = on
        if (on) Notices.clearMessages(app)
        // A call that rings follows you out of the app and back in.
        incoming?.let { if (on) Notices.clear(app, Notices.CALL) else Notices.call(app, peers[it.peer]?.name ?: "Someone") }
        val now = SystemClock.elapsedRealtime()
        if (on && connected && now - searched > 15_000) {
            searched = now
            since = now
            command(cmd("search"))
        }
        // Turning the phone or picking a photo is not leaving.
        if (on) update() else main.postDelayed(::update, 60_000)
    }

    fun update() {
        val e = engine
        if (wanted && e == null && !stopping) start() else if (!wanted && e != null) stop()
        Background.update(app, store.owner != null && phase == Phase.Ready && (background || voice != null))
    }

    private fun start() {
        val rooms = JSONArray()
        for (i in 0 until store.rooms.length()) rooms.put(store.rooms.getJSONObject(i))
        val init = JSONObject().put("c", "init").put("v", 1).put("home", store.peerDir.path).put("seed", store.seed)
            .put("name", name.ifEmpty { "Phone" }).put("port", 42638).put("lan", true).put("relays", JSONArray())
            .put("rooms", rooms).put("active", active ?: JSONObject.NULL)
        store.owner?.let { init.put("owner", it) }
        testNetwork?.let { t -> t.keys().forEach { init.put(it, t.get(it)) } }
        multicast?.takeIf { !it.isHeld }?.acquire()
        val e = Engine(app, { from, o -> main.post { if (engine === from) event(o) } }, { main.post { ended(it) } })
        engine = e
        try {
            e.start(store.peerDir, init)
        } catch (x: Exception) {
            Log.w(Engine.TAG, "Engine: ${x.javaClass.simpleName}")
            engine = null
            retry()
        }
    }

    private fun stop() {
        stopping = true
        engine?.stop()
        engine = null
        multicast?.takeIf { it.isHeld }?.release()
    }

    private fun restart() { if (engine != null) stop() }

    private fun ended(e: Engine) {
        connected = false
        online = false
        peers.clear()
        requests.clear()
        offers.clear()
        incoming = null
        val planned = stopping
        stopping = false
        if (engine === e) engine = null
        if (erasing) {
            erasing = false
            startOver()
            notice = "This phone was unlinked."
            return
        }
        if (pairing != null || linking) { pairing = null; linking = false; notice = "Linking ended. Try again." }
        if (planned) update() else retry()
    }

    private fun retry() {
        failures++
        main.postDelayed(::update, minOf(30, failures * 2) * 1000L)
    }

    private fun command(o: JSONObject, done: ((Boolean, JSONObject) -> Unit)? = null) {
        val e = engine
        if (e == null) { done?.invoke(false, JSONObject()); return }
        e.command(o) { r ->
            main.post {
                val ok = r.optBoolean("ok")
                if (done != null) done(ok, r) else if (!ok) notice = r.optString("error").ifEmpty { "That didn’t work." }
            }
        }
    }
    private fun cmd(c: String) = JSONObject().put("c", c)

    private fun event(o: JSONObject) {
        when (o.getString("e")) {
            "ready" -> { key = o.getString("key"); connected = true; failures = 0; since = SystemClock.elapsedRealtime() }
            "net" -> online = o.optBoolean("dht")
            "note" -> notice = o.getString("text")
            "owner" -> {
                store.state.put("owner", JSONObject().put("key", o.getString("key")).put("topic", o.getString("topic")))
                name = cleanName(o.getString("name"), "Me")
                store.name = name
                store.save()
            }
            "rooms" -> saveRooms(o.getJSONArray("rooms"))
            "pair" -> pair(o)
            "unlinked" -> erase()
            "room" -> room(o)
            "messages" -> messages(o)
        }
    }

    // Linking

    fun link(code: ByteArray, device: String) {
        linking = true
        since = SystemClock.elapsedRealtime()
        update()
        command(cmd("device.join").put("code", code.hex()).put("name", cleanName(device, "Phone"))) { ok, r ->
            if (!ok) { linking = false; notice = r.optString("error").ifEmpty { "That didn’t work." }; update() }
        }
    }
    fun answerPair(yes: Boolean) {
        pairing = if (yes) pairing?.copy(accepted = true) else null
        command(cmd("device.answer").put("yes", yes))
    }
    fun cancelLink() {
        if (!linking) return
        linking = false
        pairing = null
        command(cmd("device.cancel")) { _, _ -> update() }
    }
    private fun pair(o: JSONObject) {
        when (o.getString("state")) {
            "check" -> o.getString("check").unhex(6)?.let { pairing = Check(o.optString("name"), numbers(it), false) }
            "done" -> {
                linking = false
                pairing = null
                phase = Phase.Ready
                since = SystemClock.elapsedRealtime()
                update()
            }
            else -> if (linking) {
                linking = false
                pairing = null
                notice = "That code has ended. Show a new one on your PC."
                update()
            }
        }
    }
    fun unlink() = command(cmd("device.unlink")) { _, _ -> erase() }

    private fun erase() {
        if (erasing) return
        erasing = true
        leaveVoice(null)
        Screen.close()
        rooms.clear(); feeds.clear(); order = emptyList(); active = null; channel = null
        avatars.clear(); faces.clear()
        Stills.clear()
        if (engine != null) stop() else if (!stopping) { erasing = false; startOver() }
        Background.update(app, false)
    }

    // Rooms

    private fun saveRooms(list: JSONArray) {
        store.state.put("rooms", list)
        order = (0 until list.length()).map { list.getJSONObject(it).getString("id") }
        rooms.keys.filter { it !in order }.forEach { id ->
            rooms.remove(id)
            feeds.keys.filter { it.first == id }.forEach(feeds::remove)
        }
        store.save()
        if (active !in order) select(order.firstOrNull())
    }

    fun select(id: String?) {
        if (active != id) {
            leaveVoice(null)
            Screen.close()
        }
        active = id
        since = SystemClock.elapsedRealtime()
        channel = id?.let(rooms::get)?.let(::firstChannel)
        store.active = id
        runCatching { store.save() }
        command(cmd("room.active").put("room", id ?: JSONObject.NULL))
        if (reading) read()
    }
    private fun firstChannel(r: Room) = r.channels.firstOrNull { !it.voice }?.id

    private fun room(o: JSONObject) {
        val id = o.getString("room")
        fun list(k: String) = o.optJSONArray(k)?.let { a -> (0 until a.length()).map(a::getJSONObject) } ?: emptyList()
        val r = Room(
            id, cleanName(o.optString("name"), "Home"), o.getString("state"),
            if (o.isNull("role")) null else o.getString("role"), if (o.isNull("me")) null else o.getString("me"),
            list("members").map { m ->
                val d = m.optJSONArray("devices") ?: JSONArray()
                Member(m.getString("key"), m.getString("name"), m.getString("role"),
                    (0 until d.length()).map(d::getJSONObject).map { Device(it.getString("key"), it.getString("name")) })
            },
            list("channels").map { Channel(it.getString("id"), it.getString("name"), it.getString("kind") == "voice", it.optBoolean("locked")) },
            o.optString("error").ifEmpty { null }
        )
        if (id !in order && phase != Phase.Ready) return
        rooms[id] = r
        r.person(key)?.let { mine ->
            if (mine.name != name) {
                name = mine.name
                store.name = name
                runCatching { store.save() }
                links.values.forEach { it.tell(Control.packet("Name", name)) }
            }
        }
        if (id == active) {
            if (r.channels.none { it.id == channel && !it.voice }) channel = firstChannel(r)
            if (voice != null && (!r.open || r.channels.none { it.id == voice && it.voice })) leaveVoice("That voice channel is gone.")
        }
    }
    fun roomName(id: String) = rooms[id]?.name ?: ""
    val room get() = active?.let(rooms::get)

    // Messages

    private fun message(o: JSONObject): Message? {
        val id = o.optString("id")
        val author = o.optString("author")
        val body = o.optString("body")
        if (id.unhex(16) == null || author.unhex(32) == null || body.length > 8192) return null
        val deleted = o.optBoolean("deleted")
        return Message(id, author, cleanName(o.optString("name"), "Guest"), if (deleted) "" else body, o.optLong("ts"),
            o.optBoolean("edited"), deleted, if (deleted) null else Media.read(o.optJSONObject("media")))
    }

    private fun messages(o: JSONObject) = merge(o.getString("room") to o.getString("channel"), o, false)

    private fun merge(at: Pair<String, String>, o: JSONObject, older: Boolean) {
        val feed = feeds[at] ?: Feed()
        val items = o.getJSONArray("items")
        val fresh = (0 until items.length()).mapNotNull { message(items.getJSONObject(it)) }.associateBy { it.id }
        val ids = o.getJSONArray("order").let { a -> (0 until a.length()).map(a::getString) }.distinct()
        val merged = combine(feed, fresh, ids, older, o.optBoolean("more"))
        val me = rooms[at.first]?.me
        val news = if (older || !feed.loaded) emptyList() else
            ids.filter { it !in feed.tail && feed.lines.none { l -> l.id == it && l.sending == null } }
                .mapNotNull { fresh[it] }.filter { it.author != me && !it.deleted }
        val seen = visible && reading && active == at.first && channel == at.second
        feeds[at] = merged.copy(unread = !seen && (feed.unread || news.isNotEmpty()))
        if (!visible) news.lastOrNull()?.let { Notices.message(app, rooms[at.first], at, it, news.size) }
    }

    fun read() {
        val at = (active ?: return) to (channel ?: return)
        feeds[at]?.let { if (it.unread) feeds[at] = it.copy(unread = false) }
    }

    fun older() {
        val at = (active ?: return) to (channel ?: return)
        val f = feeds[at] ?: return
        val first = f.lines.firstOrNull { it.sending == null } ?: return
        if (!f.more || f.loading) return
        feeds[at] = f.copy(loading = true)
        command(cmd("history").put("room", at.first).put("channel", at.second).put("before", first.id).put("limit", 50)) { ok, r ->
            if (ok) merge(at, r, true)
            feeds[at]?.let { feeds[at] = it.copy(loading = false) }
        }
    }

    fun post(body: String, media: Media? = null, at: Pair<String, String>? = null) {
        val to = at ?: ((active ?: return) to (channel ?: return))
        val me = rooms[to.first]?.me ?: return
        val id = ByteArray(16).also(SecureRandom()::nextBytes).hex()
        val f = feeds[to] ?: Feed()
        feeds[to] = f.copy(lines = f.lines + Message(id, me, name, body, System.currentTimeMillis(), false, false, media, Sending.Waiting))
        deliver(to, id, 1)
    }

    // The log ignores an id that it already has, so sending again never repeats a message.
    private fun deliver(at: Pair<String, String>, id: String, attempt: Int) {
        val m = feeds[at]?.lines?.firstOrNull { it.id == id && it.sending != null } ?: return
        command(cmd("post").put("room", at.first).put("channel", at.second).put("id", id).put("body", m.body)
            .put("media", m.media?.json() ?: JSONObject.NULL)) { ok, _ ->
            if (ok) return@command
            if (attempt < 3) main.postDelayed({ deliver(at, id, attempt + 1) }, 3000)
            else change(at, id) { it.copy(sending = Sending.Failed) }
        }
    }
    private fun change(at: Pair<String, String>, id: String, f: (Message) -> Message) {
        feeds[at]?.let { feed -> feeds[at] = feed.copy(lines = feed.lines.map { if (it.id == id && it.sending != null) f(it) else it }) }
    }
    fun retry(id: String) {
        val at = (active ?: return) to (channel ?: return)
        change(at, id) { it.copy(sending = Sending.Waiting) }
        deliver(at, id, 1)
    }
    fun edit(id: String, body: String) = command(cmd("edit").put("room", active).put("id", id).put("body", body))
    fun delete(id: String) = command(cmd("delete").put("room", active).put("id", id))

    fun sendPicture(uri: Uri, body: String) {
        val at = (active ?: return) to (channel ?: return)
        preparing = true
        work.execute {
            try {
                val (media, _) = Shared.add(app, at.first, uri)
                main.post { post(body, media, at) }
            } catch (e: Exception) {
                note(if (e is IllegalStateException && e.message?.startsWith("PCs") == true) e.message!! else "Couldn’t open that picture.")
            } finally {
                main.post { preparing = false }
            }
        }
    }

    /** The sender's connected devices. The picture is on one of them. */
    fun holders(author: String): List<Link> {
        val keys = room?.members?.firstOrNull { it.key == author }?.keys ?: return emptyList()
        return keys.mapNotNull { if (it in peers) links[it] else null }
    }

    // People

    /** Called from the link's thread. False while an older link to the same device is closing. */
    fun register(link: Link) = links.putIfAbsent(link.peer, link) == null
    fun unregister(link: Link) {
        links.remove(link.peer, link)
        Voice.remove(link.peer)
        main.post {
            if (links.containsKey(link.peer)) return@post
            peers.remove(link.peer)
            offers.remove(link)
            if (incoming === link) hangUp(null)
            if (Screen.watching === link) { Screen.close(); notice = "The shared screen has ended." }
        }
    }
    fun joined(link: Link, h: Control.Hello) = main.post {
        if (links[link.peer] === link) peers[link.peer] = Peer(link.peer, h.name, h.voice, h.muted, h.live, link.route)
    }
    private fun peer(key: String, f: (Peer) -> Peer) { main.post { peers[key]?.let { peers[key] = f(it) } } }
    fun renamed(key: String, name: String) = peer(key) { it.copy(name = name) }
    fun voiceOf(key: String, channel: String?, muted: Boolean) = peer(key) { it.copy(voice = channel, muted = muted, speaking = it.speaking && channel != null && !muted) }
    fun speaking(key: String?, on: Boolean) {
        if (key == null) main.post { talking = on } else peer(key) { it.copy(speaking = on) }
    }
    fun live(link: Link, on: Boolean) {
        peer(link.peer) { it.copy(live = on) }
        if (!on) main.post { if (Screen.watching === link) { Screen.close(); notice = "The shared screen has ended." } }
    }

    fun profileOf(peer: String, data: ByteArray) {
        val owner = store.owner?.optString("key") == peer
        // The same person looks the same on both devices.
        if (owner && !data.contentEquals(profile)) {
            profile = data
            runCatching { File(app.noBackupFilesDir, "profile").writeBytes(data) }
            links.values.filter { it.peer != peer }.forEach { it.post { sendProfile() } }
        }
        look(peer, data)
        if (owner) look(null, data)
    }
    private fun look(peer: String?, data: ByteArray) {
        val o = runCatching { JSONObject(String(data)) }.getOrNull() ?: return
        val img = o.optString("avatar").takeIf { it.isNotEmpty() }?.let { previewOf(it, 256) }
        val face = o.optInt("face").takeIf { it in 0..5 } ?: 0
        main.post {
            // Kept for the person, so their messages keep their face after they leave.
            val id = if (peer == null) "me" else room?.person(peer)?.key ?: peer
            faces[id] = face
            if (img != null) avatars[id] = img else avatars.remove(id)
        }
    }

    fun isBlocked(peer: String) = peer in blocked
    fun asks(r: Request, on: Boolean) = main.post {
        if (on) { requests.add(r); if (!visible) Notices.request(app, rooms[r.link.room]) }
        else { requests.remove(r); if (requests.isEmpty()) Notices.clear(app, Notices.REQUEST) }
    }
    fun answer(r: Request, yes: Boolean) {
        if (!yes) {
            blocked = blocked + r.peer
            store.blocked.put(r.peer)
            runCatching { store.save() }
        }
        requests.remove(r)
        r.answer.complete(yes)
        if (yes) notice = "Approved here. Now they confirm on their PC."
    }
    val blockedCount get() = blocked.size
    fun unblockAll() {
        blocked = emptySet()
        store.state.put("blocked", JSONArray())
        runCatching { store.save() }
    }

    // Files sent directly

    fun offer(link: Link, o: Control.Offer?) = main.post {
        if (o == null) offers.remove(link) else {
            offers[link] = o
            if (!visible) Notices.offer(app, peers[link.peer]?.name ?: "Someone", o.name)
        }
    }
    fun transfer(link: Link, sending: Boolean, name: String, progress: Float?, ok: Boolean) = main.post {
        val i = transfers.indexOfFirst { it.link === link && it.sending == sending }
        if (progress != null) {
            val t = Transfer(link, sending, name, progress)
            if (i < 0) transfers.add(t) else transfers[i] = t
        } else {
            if (i >= 0) transfers.removeAt(i)
            notice = when {
                ok && sending -> "$name was sent."
                ok -> "$name is in Downloads, in the Sandio folder."
                else -> "$name wasn’t transferred."
            }
        }
    }
    /** To this person's own PC, or to everyone else who has the room open. */
    fun sendFile(uri: Uri, own: Boolean) {
        val (raw, size) = Shared.nameOf(app, uri)
        val to = peers.keys.filter { isMine(it) == own }.mapNotNull { links[it] }
        if (size <= 0) { notice = "This file can’t be read."; return }
        if (to.isEmpty()) { notice = if (own) "Your PC isn’t here now." else "Nobody is here to receive it."; return }
        val name = repairName(raw, "File")
        to.forEach { l -> l.sendFile(name, size) { requireNotNull(app.contentResolver.openInputStream(uri)) } }
    }
    fun isMine(device: String) = room?.let { it.person(device)?.key == it.me } == true

    // Voice

    fun joinVoice(id: String) {
        val r = room ?: return
        if (!r.open || r.channels.none { it.id == id && it.voice }) return
        // Android only allows the microphone to a service that says so, and only from an open app.
        voice = id
        voiceSince = SystemClock.elapsedRealtime()
        Background.update(app, true)
        if (!Voice.join(app, id)) { voice = null; notice = "The microphone isn’t available."; update(); return }
        announce()
        Background.update(app, true)
        if (peers.values.any { it.voice == id && isMine(it.key) }) notice = "Your PC is in this channel too. Leave it there if you hear an echo."
    }
    fun leaveVoice(why: String?) {
        if (voice == null) return
        voice = null
        talking = false
        Voice.leave()
        announce()
        if (why != null) notice = why
        update()
    }
    fun announce() {
        val p = Link.voicePacket(Voice.channel, Voice.silent)
        links.values.forEach { it.tell(p) }
    }
    fun mute() { if (Voice.deaf) Voice.deafen(false).also { Voice.mute(false) } else Voice.mute(!Voice.muted); announce() }
    fun deafen() { Voice.deafen(!Voice.deaf); announce() }

    fun calling(link: Link, signal: String) = main.post {
        when (signal) {
            "Ring" -> if (voice != null || incoming != null) link.tell(Control.packet("Calling", "Decline")) else {
                incoming = link
                // On screen, the call page rings instead.
                if (!visible) Notices.call(app, peers[link.peer]?.name ?: "Someone")
                main.postDelayed({
                    if (incoming === link) { hangUp(null); notice = "Missed a call from ${peers[link.peer]?.name ?: "someone"}." }
                }, 30_000)
            }
            "Cancel" -> if (incoming === link) hangUp(null)
        }
    }
    /** True accepts, false declines, null only stops ringing. */
    fun hangUp(answer: Boolean?) {
        val link = incoming ?: return
        incoming = null
        Notices.clear(app, Notices.CALL)
        if (answer == false) link.tell(Control.packet("Calling", "Decline"))
        if (answer == true) (peers[link.peer]?.voice ?: room?.channels?.firstOrNull { it.voice }?.id)?.let(::joinVoice)
    }

    // Settings

    fun keepRunning(on: Boolean) {
        background = on
        store.background = on
        runCatching { store.save() }
        update()
    }
    fun note(text: String) { main.post { notice = text } }
}

/** Puts a page of the log and what is on screen together. */
fun combine(feed: Feed, fresh: Map<String, Message>, ids: List<String>, older: Boolean, more: Boolean): Feed {
    val known = feed.lines.associateBy { it.id }
    val rows = ids.mapNotNull { fresh[it] ?: known[it]?.takeIf { m -> m.sending == null } }
    val sending = feed.lines.filter { it.sending != null && it.id !in ids }
    val rest = feed.lines.filter { it.sending == null && it.id !in ids }
    if (older) return feed.copy(lines = rows + rest + sending, more = more)
    // Keep what was loaded above the newest page, but never leave a hole.
    val overlap = feed.tail.indexOfFirst { it in ids }
    val keep = if (!more || overlap < 0) emptyList() else {
        val gone = feed.tail.drop(overlap).toSet()
        rest.filter { it.id !in gone }
    }
    return feed.copy(lines = keep + rows + sending, tail = ids, loaded = true,
        more = if (!more || overlap < 0) more else feed.more)
}
