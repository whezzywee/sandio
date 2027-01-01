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
private fun devices(list: JSONArray?) = (0 until (list?.length() ?: 0)).mapNotNull { i ->
    val d = list?.optJSONObject(i) ?: return@mapNotNull null
    val key = d.optString("key").takeIf { it.unhex(32) != null } ?: return@mapNotNull null
    Device(key, cleanName(d.optString("name"), "Device"))
}

data class Member(val key: String, val name: String, val role: String, val devices: List<Device>) {
    val keys get() = listOf(key) + devices.map { it.key }
}
data class Channel(val id: String, val name: String, val kind: String, val locked: Boolean) {
    val voice get() = kind == "voice"
}
data class Room(
    val id: String, val name: String, val state: String, val role: String?, val me: String?,
    val members: List<Member>, val channels: List<Channel>, val error: String?, val invite: String? = null,
    /** Both are only warnings, since any device can claim them. */
    val conflict: Boolean = false, val dropped: Boolean = false,
    /** After a restore: "waiting" until someone confirmed this copy, "replaced" in the old one. */
    val writes: String? = null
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
        private set
    private var automatic = false
    var primary by mutableStateOf(false)
        private set
    var linked by mutableStateOf(emptyList<Device>())
        private set
    var connected by mutableStateOf(false)
    var online by mutableStateOf(false)
    var notice by mutableStateOf<String?>(null)
    val rooms = mutableStateMapOf<String, Room>()
    var order by mutableStateOf(listOf<String>())
    // Chat follows the selection. Live links stay with a call or transfer until it ends.
    var active by mutableStateOf<String?>(null)
        private set
    var live by mutableStateOf<String?>(null)
        private set
    val apart get() = live != active
    val liveRoom get() = live?.let(rooms::get)
    var here by mutableStateOf(emptySet<String>())
        private set
    val looks = mutableStateMapOf<String, RoomLook>()
    val emojis = mutableStateMapOf<String, List<Emoji>>()
    var channel by mutableStateOf<String?>(null)
    val feeds = mutableStateMapOf<Pair<String, String>, Feed>()
    val peers = mutableStateMapOf<String, Peer>()
    val requests = mutableStateListOf<Request>()
    val offers = mutableStateMapOf<Link, Control.Offer>()
    val transfers = mutableStateListOf<Transfer>()
    val faces = mutableStateMapOf<String, Int>()
    val avatars = mutableStateMapOf<String, Bitmap>()
    /** Moving faces, and banners, as they arrived. */
    val films = mutableStateMapOf<String, ByteArray>()
    val covers = mutableStateMapOf<String, ByteArray>()
    var voice by mutableStateOf<String?>(null)
    var talking by mutableStateOf(false)
    var incoming by mutableStateOf<Link?>(null)
    /** Devices that ring because this phone called them. */
    var ringing by mutableStateOf(emptySet<Link>())
        private set
    /** Nobody else was in the voice channel, so a call that nobody answers ends. */
    private var waiting = false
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
    var name by mutableStateOf("")
        private set
    @Volatile var key = ""
        private set
    @Volatile var profile: ByteArray? = null
        private set
    @Volatile private var blocked = setOf<String>()

    @Volatile var engine: Engine? = null
        private set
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
        Voice.open(app)
        profile = File(app.noBackupFilesDir, "profile").takeIf { it.isFile }?.readBytes()
        profile?.let { look(null, it) }
        order = (0 until store.rooms.length()).map { store.rooms.getJSONObject(it).getString("id") }
        active = store.active?.takeIf { it in order } ?: order.firstOrNull()
        live = active
        primary = store.owner == null && store.devices != null
        linked = devices(store.devices)
        phase = if (primary || store.owner != null) Phase.Ready else Phase.Link
        update()
    }

    fun createAccount(display: String) {
        if (phase != Phase.Link || linking || !validName(display)) return
        store.name = display
        store.devices = JSONArray()
        if (!save()) {
            store.devices = null
            store.name = ""
            return
        }
        name = display
        primary = true
        phase = Phase.Ready
        update()
    }

    /** A backup is being made or opened. */
    var packing by mutableStateOf(false)
        private set

    fun backup(to: Uri, password: String, done: () -> Unit) {
        if (packing || !primary) return
        packing = true
        val file = File(app.cacheDir, "backup.sandio")
        command(cmd("backup.create").put("file", file.path).put("password", password).put("state", accountState(store, active))
            .put("extra", JSONObject().put("profile", File(app.noBackupFilesDir, "profile").path))) { ok, r ->
            work.execute {
                val saved = ok && runCatching {
                    requireNotNull(app.contentResolver.openOutputStream(to, "wt")).use { out -> file.inputStream().use { it.copyTo(out) } }
                }.isSuccess
                file.delete()
                main.post {
                    packing = false
                    notice = when {
                        saved -> "Backup saved. Keep the password safe, nobody can reset it."
                        ok -> "Couldn’t save the backup there. Try another folder."
                        else -> r.optString("error").ifEmpty { "Couldn’t make the backup." }
                    }
                    if (saved) done()
                }
            }
        }
    }

    /** Only on the first screen. [failed] gets the reason in words. */
    fun restore(from: Uri, password: String, failed: (String) -> Unit) {
        if (packing || linking || phase != Phase.Link || engine != null) return
        packing = true
        val file = File(app.cacheDir, "restore.sandio")
        val into = File(app.noBackupFilesDir, "restored")
        work.execute {
            val answer = java.util.concurrent.CompletableFuture<JSONObject>()
            val lost = JSONObject().put("error", "Couldn’t open this file.")
            val peer = Engine(app, { _, _ -> }, { answer.complete(lost) })
            val problem = try {
                into.deleteRecursively()
                requireNotNull(app.contentResolver.openInputStream(from)).use { input -> file.outputStream().use { input.copyTo(it) } }
                peer.start(store.peerDir, null)
                peer.command(JSONObject().put("c", "backup.open").put("file", file.path).put("password", password).put("into", into.path)) { answer.complete(it) }
                val r = answer.get()
                if (!r.optBoolean("ok")) r.optString("error")
                else {
                    val next = restoredState(r.getJSONObject("state"))
                    val picture = File(into, "profile")
                    if (picture.isFile) picture.copyTo(File(app.noBackupFilesDir, "profile"), true)
                    picture.delete()
                    store.restore(next, into)
                    null
                }
            } catch (e: Exception) {
                Log.w(Engine.TAG, "Restore: ${e.javaClass.simpleName}")
                "Couldn’t read this backup."
            }
            runCatching { peer.stop() }
            file.delete()
            into.deleteRecursively()
            main.post {
                packing = false
                if (problem == null) load() else failed(problem)
            }
        }
    }

    /** Goes on in a restored room that has nobody else in it. */
    fun resume(room: Room) = command(cmd("room.resume").put("room", room.id))

    private val again = Runnable { save() }

    /** Tries again until it works, so a removed device can't come back after a restart. */
    private fun save(): Boolean {
        main.removeCallbacks(again)
        return runCatching { store.save() }.onFailure {
            notice = "Couldn’t save changes on this phone. Check your free space."
            main.postDelayed(again, 15000)
        }.isSuccess
    }

    fun startOver() {
        main.removeCallbacks(again)
        phase = Phase.Starting
        work.execute {
            store.erase()
            File(app.noBackupFilesDir, "profile").delete()
            main.post(::load)
        }
    }

    // Engine

    private val wanted get() = !erasing && phase != Phase.Broken && phase != Phase.Starting &&
        if (phase == Phase.Link) linking else visible || background || voice != null || linking

    private var searched = 0L

    // Some networks only let this phone call the others, so it looks again while nobody is here.
    private val seeking = object : Runnable {
        override fun run() {
            if (!visible) return
            if (connected && peers.isEmpty()) command(cmd("search")) { _, _ -> }
            main.postDelayed(this, if (SystemClock.elapsedRealtime() - since < 180_000) 15_000 else 60_000)
        }
    }

    fun show(on: Boolean) {
        visible = on
        main.removeCallbacks(seeking)
        if (on) main.postDelayed(seeking, 15_000)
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
        Background.update(app, !erasing && phase == Phase.Ready && (background || voice != null))
    }

    private fun start() {
        val rooms = JSONArray()
        for (i in 0 until store.rooms.length()) rooms.put(store.rooms.getJSONObject(i))
        val init = JSONObject().put("c", "init").put("v", 1).put("home", store.peerDir.path).put("seed", store.seed)
            .put("name", name.ifEmpty { "Phone" }).put("port", 42638).put("lan", true).put("relays", JSONArray())
            .put("rooms", rooms).put("active", live ?: JSONObject.NULL).put("cache", 536870912)
        if (primary) init.put("devices", store.devices) else store.owner?.let { init.put("owner", it) }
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
        Vaults.disconnected()
        connected = false
        online = false
        here = emptySet()
        adding.clear()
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
        if (e == null) {
            if (done == null) notice = "Sandio isn’t connected." else done(false, JSONObject())
            return
        }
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
            "ready" -> {
                key = o.getString("key")
                connected = true
                failures = 0
                since = SystemClock.elapsedRealtime()
                if (apart) view(active)
                shareProfile()
            }
            "profile" -> {
                val file = File(o.getString("file"))
                val theirs = runCatching { JSONObject(file.readText()) }.getOrNull()
                file.delete()
                // The newest change wins. This phone may have a newer one by now.
                if (theirs != null && (profile == null || o.optLong("changed") > changed(profile)))
                    adopt(theirs.put("changed", maxOf(theirs.optLong("changed"), o.optLong("changed"))).toString().toByteArray(), null)
            }
            "devices" -> if (primary) {
                store.devices = o.getJSONArray("devices")
                linked = devices(store.devices)
                save()
            }
            "emojis" -> Emoji.read(o)?.let { emojis[o.getString("room")] = it }
            "look" -> roomLook(o)?.let { looks[o.getString("room")] = it }
            "online" -> if (apart && active == o.optString("room")) {
                val a = o.getJSONArray("peers")
                here = (0 until a.length()).map { a.optString(it) }.filter { it.unhex(32) != null }.toSet()
            }
            "net" -> online = o.optBoolean("dht")
            "note" -> notice = o.getString("text")
            "owner" -> if (!primary) {
                store.state.put("owner", JSONObject().put("key", o.getString("key")).put("topic", o.getString("topic")))
                name = cleanName(o.getString("name"), "Me")
                store.name = name
                save()
            }
            "rooms" -> if (!primary) saveRooms(o.getJSONArray("rooms"))
            "pair" -> pair(o)
            "unlinked" -> if (!primary) erase()
            "room" -> room(o)
            "messages" -> messages(o)
            "vault", "vault.job", "vault.online" -> Vaults.event(o)
        }
    }

    // Linking

    fun link(code: String, device: String, ticket: Ticket? = null) {
        if (linking || store.owner != null) return
        val request = deviceRequest(primary, code, device, ticket) ?: return
        automatic = request.optBoolean("auto")
        linking = true
        since = SystemClock.elapsedRealtime()
        update()
        command(request) { ok, r ->
            if (!ok) {
                linking = false
                notice = r.optString("error").ifEmpty { "Couldn’t start linking. Try again." }
                update()
            }
        }
    }

    fun answerPair(yes: Boolean) {
        val check = pairing ?: return
        if (!linking || check.accepted) return
        pairing = check.copy(accepted = true)
        command(cmd("device.answer").put("yes", yes)) { ok, _ -> if (!ok) cancelLink() }
    }

    fun cancelLink() {
        if (!linking) return
        command(cmd("device.cancel")) { _, _ ->
            linking = false
            pairing = null
            update()
        }
    }

    private fun pair(o: JSONObject) {
        if (!linking) return
        when (o.getString("state")) {
            "check" -> {
                val check = o.optString("check").unhex(6) ?: return cancelLink()
                pairing = Check(cleanName(o.optString("name"), "Device"), numbers(check), automatic)
            }
            "done" -> {
                linking = false
                pairing = null
                phase = Phase.Ready
                if (primary) notice = "Device linked."
                since = SystemClock.elapsedRealtime()
                update()
            }
            else -> {
                linking = false
                pairing = null
                notice = "Linking ended. Show a new code to try again."
                update()
            }
        }
    }

    fun unlink() {
        if (store.owner != null) command(cmd("device.unlink")) { _, _ -> erase() }
    }

    fun unlink(device: Device) {
        if (primary && device in linked) command(cmd("device.unlink").put("key", device.key))
    }

    private fun erase() {
        if (erasing) return
        erasing = true
        leaveVoice(null)
        Screen.close()
        rooms.clear(); feeds.clear(); order = emptyList(); active = null; channel = null
        avatars.clear(); faces.clear(); films.clear(); covers.clear(); looks.clear(); emojis.clear()
        Stills.clear()
        Vaults.clear()
        if (engine != null) stop() else if (!stopping) { erasing = false; startOver() }
        Background.update(app, false)
    }

    // Rooms

    private fun saveRooms(list: JSONArray) {
        store.state.put("rooms", list)
        order = (0 until list.length()).map { list.getJSONObject(it).getString("id") }
        rooms.keys.filter { it !in order }.forEach { id ->
            rooms.remove(id)
            looks.remove(id)
            emojis.remove(id)
            Vaults.forget(id)
            feeds.keys.filter { it.first == id }.forEach(feeds::remove)
        }
        save()
        if (active !in order) select(live?.takeIf { it in order } ?: order.firstOrNull())
        if (live !in order) {
            leaveVoice(null)
            attach()
        }
    }

    private val adding = mutableMapOf<String, JSONObject>()

    fun addRoom(display: String, code: ByteArray? = null) {
        if (!primary || (code == null && !validName(display))) return
        val secret = code ?: ByteArray(10).also(SecureRandom()::nextBytes)
        val id = roomId(secret)
        val hex = secret.hex()
        val existing = order.firstOrNull { it == id || store.room(it)?.optString("invite") == hex }
        if (existing != null) return select(existing)
        if (id in adding) return
        if (order.size + adding.size >= 12) {
            notice = "Leave a room before adding another."
            return
        }
        val title = if (code == null) display else "Room " + Code.format(code).take(4)
        val saved = JSONObject().put("id", id).put("secret", hex).put("name", title).put("joining", code != null)
        adding[id] = saved
        val request = if (code == null) cmd("room.create").put("name", title) else cmd("room.add")
        command(request.put("room", saved)) { ok, reply ->
            adding.remove(id)
            if (ok) select(id) else notice = reply.optString("error").ifEmpty { "Couldn’t open that room." }
        }
    }

    // The first room event precedes the reply.
    private fun record(r: Room, o: JSONObject) {
        val new = adding.remove(r.id)
        val saved = new ?: store.room(r.id) ?: return
        val changed = updateRoom(saved, o)
        if (new != null) saveRooms(store.rooms.put(saved)) else if (changed) save()
    }

    fun invite(room: Room): String? {
        val secret = room.invite?.unhex(10) ?: store.room(room.id)?.optString("secret")?.unhex(10) ?: return null
        return Code.format(secret)
    }

    fun leaveRoom(id: String) {
        if (!primary || id !in order) return
        command(cmd("room.leave").put("room", id)) { ok, reply ->
            // The engine doesn't know a room that it couldn't open.
            if (ok || rooms[id]?.state == "failed") {
                val list = JSONArray()
                order.filter { it != id }.forEach { list.put(store.room(it)) }
                saveRooms(list)
            } else notice = reply.optString("error").ifEmpty { "Couldn’t leave that room." }
        }
    }

    fun handOver(id: String, member: Member) {
        if (rooms[id]?.role == "owner" && member.key != rooms[id]?.me) {
            command(cmd("role").put("room", id).put("key", member.key).put("role", "owner"))
        }
    }

    fun renameRoom(id: String, display: String) {
        if (validName(display)) administer(id, cmd("room.name").put("name", display))
    }

    fun addChannel(id: String, display: String, kind: String) {
        if (!validName(display) || kind !in listOf("text", "voice", "vault")) return
        val channel = ByteArray(16).also(SecureRandom()::nextBytes).hex()
        administer(id, cmd("channel.add").put("id", channel).put("name", display)
            .put("kind", kind).put("locked", false))
    }

    fun setLook(id: String, kind: String, data: String?) {
        val request = cmd("look").put("kind", kind)
        if (data != null && data.startsWith("/")) request.put("data", JSONObject.NULL).put("file", data)
        else request.put("data", data ?: JSONObject.NULL)
        administer(id, request)
    }

    fun addEmoji(id: String, emoji: String, data: String) {
        val request = cmd("emoji.add").put("room", id).put("name", emoji).put("data", if (data.startsWith("/")) JSONObject.NULL else data)
        if (data.startsWith("/")) request.put("file", data)
        command(request)
    }
    fun removeEmoji(id: String, emoji: String) = command(cmd("emoji.remove").put("room", id).put("name", emoji))

    private fun administer(id: String, request: JSONObject) {
        val room = rooms[id] ?: return
        if (room.open && rank(room.role) >= 2) command(request.put("room", id))
    }

    fun select(id: String?) {
        if (active == id || (id != null && id !in order)) return
        active = id
        since = SystemClock.elapsedRealtime()
        channel = id?.let(rooms::get)?.let(::firstChannel)
        store.active = id
        save()
        if (busy) view(if (apart) id else null) else attach()
        if (reading) read()
    }

    private val busy get() = voice != null || transfers.isNotEmpty() || Screen.watching != null || Share.wanted

    private fun view(id: String?) {
        here = emptySet()
        command(cmd("room.view").put("room", id ?: JSONObject.NULL))
    }

    fun attach() {
        if (erasing || !apart || (busy && live in order)) return
        view(null)
        live = active
        peers.clear()
        val room = live
        command(cmd("room.active").put("room", room ?: JSONObject.NULL)) { ok, _ ->
            // A room that couldn't be opened must not leave the one before connected.
            if (!ok && room != null && live == room) command(cmd("room.active").put("room", JSONObject.NULL)) { _, _ -> }
        }
    }

    fun returnToCall() {
        if (apart) select(live)
    }

    private fun firstChannel(r: Room) = r.channels.firstOrNull { it.kind == "text" }?.id

    private fun room(o: JSONObject) {
        val id = o.optString("room").takeIf { it.unhex(8) != null } ?: return
        fun list(k: String) = o.optJSONArray(k)?.let { a -> (0 until a.length()).map(a::getJSONObject) } ?: emptyList()
        val r = Room(
            id, cleanName(o.optString("name"), "Home"), o.getString("state"),
            if (o.isNull("role")) null else o.getString("role"), if (o.isNull("me")) null else o.getString("me"),
            list("members").map { m ->
                Member(m.getString("key"), cleanName(m.optString("name"), "Guest"), m.getString("role"),
                    devices(m.optJSONArray("devices")))
            },
            list("channels").filter { validChannel(it.optString("id")) && it.optString("kind") in listOf("text", "voice", "vault") }.map {
                Channel(it.getString("id"), cleanName(it.optString("name"), "Channel"), it.getString("kind"), it.optBoolean("locked"))
            },
            o.optString("error").ifEmpty { null },
            o.optString("invite").takeIf { it.unhex(10) != null }, o.optBoolean("conflict"), o.optBoolean("dropped"),
            if (o.isNull("writes")) null else o.getString("writes")
        )
        if (primary && id !in order && id !in adding) return
        if (phase != Phase.Ready && id !in order) return
        rooms[id] = r
        if (primary) record(r, o)
        else r.members.firstOrNull { it.key == r.me }?.let { localName(it.name) }
        if (id == active && r.channels.none { it.id == channel && it.kind == "text" }) channel = firstChannel(r)
        if (id == live && voice != null && (!r.open || r.channels.none { it.id == voice && it.voice })) {
            leaveVoice("That voice channel is gone.")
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

    fun sendPicture(uri: Uri, body: String, at: Pair<String, String>) {
        if (rooms[at.first]?.channels?.any { it.id == at.second } != true) return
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
        if (apart) return emptyList()
        val keys = room?.members?.firstOrNull { it.key == author }?.keys ?: return emptyList()
        return keys.mapNotNull { if (it in peers) links[it]?.takeIf { link -> link.room == active } else null }
    }

    // People

    /** Called from the link's thread. False while an older link to the same device is closing. */
    fun register(link: Link) = links.putIfAbsent(link.peer, link) == null
    fun unregister(link: Link) {
        links.remove(link.peer, link)
        Voice.remove(link.peer)
        Share.gone(link)
        main.post {
            if (links.containsKey(link.peer)) return@post
            peers.remove(link.peer)
            offers.remove(link)
            if (incoming === link) hangUp(null)
            if (link in ringing) declined(link)
            if (Screen.watching === link) { Screen.close(); notice = "The shared screen has ended." }
        }
    }
    fun joined(link: Link, h: Control.Hello) = main.post {
        if (links[link.peer] === link && link.room == live) peers[link.peer] = Peer(link.peer, h.name, h.voice, h.muted, h.live, link.route)
    }
    private fun peer(key: String, f: (Peer) -> Peer) { main.post { peers[key]?.let { peers[key] = f(it) } } }
    fun renamed(key: String, name: String) = peer(key) { it.copy(name = name) }
    fun voiceOf(key: String, channel: String?, muted: Boolean) {
        if (channel != null) main.post { links[key]?.takeIf { it in ringing }?.let { answered(it); waiting = false } }
        peer(key) { it.copy(voice = channel, muted = muted, speaking = it.speaking && channel != null && !muted) }
    }
    fun speaking(key: String?, on: Boolean) {
        if (key == null) main.post { talking = on } else peer(key) { it.copy(speaking = on) }
    }
    fun live(link: Link, on: Boolean) {
        peer(link.peer) { it.copy(live = on) }
        if (!on) main.post { if (Screen.watching === link) { Screen.close(); notice = "The shared screen has ended." } }
    }

    fun rename(display: String) {
        if (!primary || !validName(display)) return
        command(cmd("name").put("name", display)) { ok, reply ->
            if (ok) localName(display) else notice = reply.optString("error").ifEmpty { "Couldn’t change your name." }
        }
    }

    private fun localName(display: String) {
        if (name == display) return
        name = display
        store.name = display
        save()
        links.values.forEach { it.tell(Control.packet("Name", display)) }
    }

    /** An empty picture goes back to the drawn one. Everything else in the profile stays. */
    fun changePicture(kind: String, data: String) {
        val now = runCatching { JSONObject(String(profile!!)) }.getOrNull() ?: JSONObject()
        now.put(if (kind == "cover") "banner" else "avatar", data)
        now.put("changed", maxOf(System.currentTimeMillis(), now.optLong("changed") + 1))
        adopt(now.toString().toByteArray(), null)
    }
    private fun adopt(data: ByteArray, from: String?) {
        try {
            File(app.noBackupFilesDir, "profile").writeBytes(data)
            profile = data
            look(null, data)
            links.values.filter { it.peer != from }.forEach { it.post { sendProfile() } }
            shareProfile()
        } catch (_: Exception) {
            note("Couldn’t save your picture.")
        }
    }
    /** For this person's other devices, whatever room they have open. */
    private fun shareProfile() {
        if (connected && profile != null) command(cmd("profile.set").put("file", File(app.noBackupFilesDir, "profile").path).put("changed", changed(profile))) { _, _ -> }
    }
    private fun changed(data: ByteArray?) = data?.let { runCatching { JSONObject(String(it)).optLong("changed") }.getOrNull() } ?: 0L

    fun profileOf(peer: String, data: ByteArray) {
        look(peer, data)
        // The same person looks the same on all their devices. The newest change wins.
        // Older versions don't say when, so there the main device decides.
        main.post {
            val theirs = changed(data)
            val mine = changed(profile)
            val owner = store.owner?.optString("key") == peer
            if (isMine(peer) && !data.contentEquals(profile) && (theirs > mine || theirs == 0L && mine == 0L && owner)) adopt(data, peer)
        }
    }
    private fun look(peer: String?, data: ByteArray) {
        val o = runCatching { JSONObject(String(data)) }.getOrNull() ?: return
        val img = (o.opt("avatar") as? String)?.takeIf { it.length in 1..2_000_000 }?.let { previewOf(it, 256) }
        fun film(name: String, most: Int) = (o.opt(name) as? String)?.takeIf { it.length in 1..most }
            ?.let { runCatching { android.util.Base64.decode(it, android.util.Base64.DEFAULT) }.getOrNull() }
        val moving = film("avatar", 2_000_000)?.takeIf { it.size > 4 && it[0] == 'G'.code.toByte() }
        val cover = film("banner", 5_500_000)
        val face = o.optInt("face").takeIf { it in 0..5 } ?: 0
        main.post {
            // Kept for the person, so their messages keep their face after they leave.
            val id = if (peer == null) "me" else liveRoom?.person(peer)?.key ?: peer
            faces[id] = face
            if (img != null) avatars[id] = img else avatars.remove(id)
            if (img != null && moving != null) films[id] = moving else films.remove(id)
            if (cover != null) covers[id] = cover else covers.remove(id)
        }
    }

    fun isBlocked(peer: String) = peer in blocked
    fun asks(r: Request, on: Boolean) = main.post {
        if (on) { requests.add(r); if (!visible) Notices.request(app, rooms[r.link.room]) }
        else { requests.remove(r); if (requests.isEmpty()) Notices.clear(app, Notices.REQUEST) }
    }
    fun answer(r: Request, yes: Boolean) {
        if (!yes && rooms[r.link.room]?.open == true) {
            blocked = blocked + r.peer
            store.blocked.put(r.peer)
            runCatching { store.save() }
        }
        requests.remove(r)
        r.answer.complete(yes)
        if (yes) notice = "Numbers confirmed. Waiting for the room to update."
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
            attach()
            notice = when {
                ok && sending -> "$name was sent."
                ok -> "$name is in Downloads, in the Sandio folder."
                else -> "$name wasn’t transferred."
            }
        }
    }
    /** To this person's own PC, or to everyone else who has the room open. */
    fun sendFile(uri: Uri, own: Boolean, room: String) {
        if (apart || room != active) { notice = "The file wasn’t sent, because another room is open now."; return }
        val (raw, size) = Shared.nameOf(app, uri)
        val to = peers.keys.filter { isMine(it) == own }.mapNotNull { links[it]?.takeIf { link -> link.room == active } }
        if (size <= 0) { notice = "This file can’t be read."; return }
        if (to.isEmpty()) { notice = if (own) "Your PC isn’t here now." else "Nobody is here to receive it."; return }
        val name = repairName(raw, "File")
        to.forEach { l -> l.sendFile(name, size) { requireNotNull(app.contentResolver.openInputStream(uri)) } }
    }
    fun isMine(device: String) = liveRoom?.let { it.person(device)?.key == it.me } == true

    // Voice

    fun joinVoice(id: String) {
        val r = room ?: return
        if (apart || !r.open || r.channels.none { it.id == id && it.voice }) return
        // Android only allows the microphone to a service that says so, and only from an open app.
        voice = id
        voiceSince = SystemClock.elapsedRealtime()
        Background.update(app, true)
        if (!Voice.join(app, r.id, id)) { voice = null; notice = "The microphone isn’t available."; update(); return }
        announce()
        Background.update(app, true)
        if (peers.values.any { it.voice == id && isMine(it.key) }) notice = "Your PC is in this channel too. Leave it there if you hear an echo."
    }
    fun leaveVoice(why: String?) {
        if (voice == null) return
        voice = null
        talking = false
        quiet()
        Share.stop()
        Voice.leave()
        announce()
        attach()
        if (why != null) notice = why
        update()
    }
    fun announce() {
        val p = Link.voicePacket(Voice.channel, Voice.silent)
        links.values.filter { it.room == live }.forEach { it.tell(p) }
    }
    fun mute() { if (Voice.deaf) Voice.deafen(false).also { Voice.mute(false) } else Voice.mute(!Voice.muted); announce() }
    fun deafen() { Voice.deafen(!Voice.deaf); announce() }

    /** The devices of this person that can ring. */
    fun callable(m: Member): List<Link> {
        if (apart || m.keys.any { it != key && peers[it]?.voice != null }) return emptyList()
        return m.keys.mapNotNull { k -> links[k]?.takeIf { k != key && k in peers && it.room == active } }
    }
    /** Rings one person, or everyone else who is here. Needs the microphone permission. */
    fun call(m: Member?) {
        val r = room ?: return
        val to = (if (m != null) listOf(m) else r.members.filter { it.key != r.me }).flatMap(::callable) - ringing
        if (to.isEmpty()) { notice = if (m == null) "Nobody here to call right now." else "${m.name} can’t be called right now."; return }
        if (voice == null) {
            val v = r.channels.firstOrNull { it.voice } ?: run { notice = "This room has no voice channel yet."; return }
            val empty = peers.values.none { it.voice == v.id }
            joinVoice(v.id)
            if (voice == null) return
            waiting = empty
        }
        to.forEach { it.tell(Control.packet("Calling", "Ring")) }
        ringing = ringing + to
        main.removeCallbacks(unanswered)
        main.postDelayed(unanswered, 30_000)
    }
    private val unanswered = Runnable { if (ringing.isNotEmpty()) { quiet(); ended("No answer.") } }
    private fun quiet() {
        main.removeCallbacks(unanswered)
        ringing.forEach { it.tell(Control.packet("Calling", "Cancel")) }
        ringing = emptySet()
    }
    /** One device answered, so the same person's others stop ringing. */
    private fun answered(link: Link) {
        val person = liveRoom?.person(link.peer)
        val others = ringing.filter { it !== link && person != null && it.peer in person.keys }.toSet()
        others.forEach { it.tell(Control.packet("Calling", "Cancel")) }
        ringing = ringing - link - others
        if (ringing.isEmpty()) main.removeCallbacks(unanswered)
    }
    private fun declined(link: Link) {
        answered(link)
        if (ringing.isEmpty()) ended("Call declined or disconnected.")
    }
    private fun ended(why: String) {
        if (waiting && peers.values.none { it.voice == voice }) leaveVoice(why) else notice = why
        waiting = false
    }

    fun calling(link: Link, signal: String) = main.post {
        when (signal) {
            "Ring" -> if (apart || link.room != active || voice != null || incoming != null) link.tell(Control.packet("Calling", "Decline")) else {
                incoming = link
                // On screen, the call page rings instead.
                if (!visible) Notices.call(app, peers[link.peer]?.name ?: "Someone")
                main.postDelayed({
                    if (incoming === link) { hangUp(null); notice = "Missed a call from ${peers[link.peer]?.name ?: "someone"}." }
                }, 30_000)
            }
            "Cancel" -> if (incoming === link) hangUp(null)
            "Decline" -> if (link in ringing) declined(link)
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
