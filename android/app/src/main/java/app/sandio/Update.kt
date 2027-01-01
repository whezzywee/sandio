package app.sandio

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.delay
import org.json.JSONObject

/** What a release on GitHub says about its phone app. */
data class Newer(val version: String, val code: Long, val size: Long, val sha256: String) {
    companion object {
        /** Null for anything that isn't a sensible record. */
        fun parse(text: String): Newer? = runCatching {
            val o = JSONObject(text)
            Newer(o.getString("version"), o.getLong("code"), o.getLong("size"), o.getString("sha256").lowercase())
        }.getOrNull()?.takeIf {
            Regex("\\d{1,4}\\.\\d{1,4}\\.\\d{1,4}").matches(it.version) && it.code in 1..Int.MAX_VALUE &&
                it.size in 1..MOST && Regex("[0-9a-f]{64}").matches(it.sha256)
        }
        const val MOST = 256L shl 20
    }
}

/** Plain lines without anything that could mess up the page. */
fun notesOf(text: String) = text.lines().map { l -> l.filter { !it.isISOControl() }.trim().take(160) }.filter { it.isNotEmpty() }.take(12)

/** Copies exactly what was announced, or throws. */
fun copyChecked(from: InputStream, to: File, newer: Newer, progress: (Int) -> Unit) {
    val hash = MessageDigest.getInstance("SHA-256")
    var done = 0L
    to.outputStream().use { out ->
        val buf = ByteArray(1 shl 16)
        while (true) {
            val n = from.read(buf)
            if (n < 0) break
            done += n
            require(done <= newer.size) { "Longer than announced" }
            hash.update(buf, 0, n)
            out.write(buf, 0, n)
            progress((done * 100 / newer.size).toInt())
        }
        out.fd.sync()
    }
    require(done == newer.size) { "Shorter than announced" }
    require(hash.digest().hex() == newer.sha256) { "Changed on the way" }
}

/**
 * New versions from Sandio's releases on GitHub. Android itself refuses an update that isn't
 * signed with the same key as this app, so a wrong file can't replace it.
 */
object Update {
    enum class Stage { Idle, Checking, Newest, Found, Loading, Ready, Installing, Failed }

    private const val FROM = "https://github.com/whezzywee/sandio/releases"
    private const val EVERY = 6 * 3_600_000L
    /** After a try that failed, for example without internet. */
    private const val AGAIN = 15 * 60_000L
    private const val DAY = 24 * 3_600_000L

    var stage by mutableStateOf(Stage.Idle)
        private set
    var newer by mutableStateOf<Newer?>(null)
        private set
    var notes by mutableStateOf(listOf<String>())
        private set
    var percent by mutableIntStateOf(0)
        private set
    /** "Update" was pressed. It installs once the download is done and no call is open. */
    var wanted by mutableStateOf(false)
        private set
    private var hidden by mutableStateOf(false)
    /** Android wants to hear once that Sandio may install its own updates. */
    var allowing by mutableStateOf(false)
        private set
    /** Why Android refused the last try. */
    var problem by mutableStateOf<String?>(null)
        private set
    private var asked = false
    private var looked = 0L

    private val saved get() = Sandio.app.getSharedPreferences("updates", Context.MODE_PRIVATE)
    private val folder get() = File(Sandio.app.cacheDir, "update")
    var looks by mutableStateOf(true)
        private set
    var auto by mutableStateOf(true)
        private set

    fun open() {
        looks = saved.getBoolean("look", true)
        auto = saved.getBoolean("auto", true)
    }
    fun lookAlone(on: Boolean) { looks = on; saved.edit().putBoolean("look", on).apply() }
    fun loadAlone(on: Boolean) { auto = on; saved.edit().putBoolean("auto", on).apply() }

    private val occupied get() = Sandio.voice != null || Sandio.incoming != null || Screen.watching != null
    val waiting get() = newer != null && stage in listOf(Stage.Found, Stage.Ready)
    /** Whether the question is on screen. Downloads that nobody asked for stay quiet. */
    val asks get() = newer != null && !hidden && (if (wanted) true else waiting && !occupied)

    /** Runs while Sandio is on screen. */
    fun tick() {
        val now = SystemClock.elapsedRealtime()
        if (looks && (looked == 0L || now - looked > if (stage == Stage.Failed) AGAIN else EVERY)) look(false)
        if (wanted && !allowing && stage == Stage.Ready && !occupied) install()
    }
    /** Back from Android's settings. */
    fun back() {
        if (!allowing) return
        allowing = false
        if (Sandio.app.packageManager.canRequestPackageInstalls()) tick() else wanted = false
    }
    fun check() {
        saved.edit().remove("skip").remove("later").apply()
        asked = true
        hidden = false
        look(false)
    }
    private fun look(fetch: Boolean) {
        if (stage in listOf(Stage.Checking, Stage.Loading, Stage.Installing)) return
        looked = SystemClock.elapsedRealtime()
        stage = Stage.Checking
        Sandio.work.execute {
            val end = runCatching { search(fetch) }.getOrDefault(Stage.Failed)
            Sandio.main.post {
                stage = end
                if (asked && end == Stage.Newest) Sandio.notice = "You have the newest version."
                if ((asked || wanted) && end == Stage.Failed) Sandio.notice = "Couldn’t get the update from GitHub. Try again in a while."
                asked = false
                if (end == Stage.Failed || end == Stage.Newest) wanted = false
                // Pressed while this was still looking.
                if (wanted && end == Stage.Found) look(true) else tick()
            }
        }
    }
    private fun <T> get(file: String, use: (InputStream) -> T): T {
        val c = URL("$FROM/$file").openConnection() as HttpURLConnection
        c.connectTimeout = 15_000
        c.readTimeout = 30_000
        try {
            require(c.responseCode == 200) { "The server answered ${c.responseCode}" }
            return c.inputStream.use(use)
        } finally { c.disconnect() }
    }
    private fun small(file: String) = get(file) { from ->
        val buf = ByteArray(4097)
        var n = 0
        while (n < buf.size) { val more = from.read(buf, n, buf.size - n); if (more < 0) break; n += more }
        require(n < buf.size) { "Too long" }
        String(buf, 0, n)
    }
    private fun search(fetch: Boolean): Stage {
        val found = requireNotNull(Newer.parse(small("latest/download/Sandio-android.json")))
        val to = File(folder, "Sandio-${found.version}.apk")
        folder.listFiles()?.forEach { if (it != to) it.delete() }
        if (found.code <= BuildConfig.VERSION_CODE || found.version == saved.getString("skip", null)) {
            to.delete()
            Sandio.main.post { newer = null }
            return Stage.Newest
        }
        val lines = runCatching { notesOf(small("download/v${found.version}/notes.txt")) }.getOrDefault(listOf())
        val later = saved.getString("later", "") == found.version && System.currentTimeMillis() - saved.getLong("when", 0) in 0..DAY
        Sandio.main.post { if (later && !wanted && !asked) hidden = true; notes = lines; newer = found }
        // Only complete files have this name.
        if (to.exists()) return Stage.Ready
        val metered = Sandio.app.getSystemService(ConnectivityManager::class.java).isActiveNetworkMetered
        if (!fetch && (!auto || metered)) return Stage.Found
        Sandio.main.post { percent = 0; stage = Stage.Loading }
        folder.mkdirs()
        val part = File(folder, "part")
        try {
            var last = 0
            get("download/v${found.version}/Sandio.apk") { from ->
                copyChecked(from, part, found) { if (it != last) { last = it; Sandio.main.post { percent = it } } }
            }
            val info = Sandio.app.packageManager.getPackageArchiveInfo(part.path, 0)
            require(info?.packageName == Sandio.app.packageName && info.longVersionCode == found.code) { "Another app" }
            require(part.renameTo(to))
        } finally { part.delete() }
        return Stage.Ready
    }

    /** "Update", wherever it is pressed. */
    fun now() {
        wanted = true
        problem = null
        hidden = false
        if (stage == Stage.Ready) { if (!occupied) install() } else look(true)
    }
    fun later() {
        wanted = false
        allowing = false
        hidden = true
        saved.edit().putString("later", newer?.version).putLong("when", System.currentTimeMillis()).apply()
    }
    fun skip() {
        wanted = false
        saved.edit().putString("skip", newer?.version).apply()
        newer = null
        stage = Stage.Newest
        Sandio.work.execute { folder.listFiles()?.forEach { it.delete() } }
    }
    private fun install() {
        val apk = File(folder, "Sandio-${newer?.version ?: return}.apk")
        if (!Sandio.app.packageManager.canRequestPackageInstalls()) { allowing = true; return }
        stage = Stage.Installing
        Sandio.work.execute {
            val sent = runCatching {
                val installer = Sandio.app.packageManager.packageInstaller
                installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
                val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
                params.setAppPackageName(Sandio.app.packageName)
                params.setSize(apk.length())
                // Newer phones let an app that is already installed update itself without asking again.
                if (Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                val id = installer.createSession(params)
                installer.openSession(id).use { s ->
                    s.openWrite("Sandio", 0, apk.length()).use { out -> apk.inputStream().use { it.copyTo(out) }; s.fsync(out) }
                    val answer = Intent(Sandio.app, Updated::class.java).setAction(Updated.ANSWER)
                    val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                    saved.edit().putBoolean("reopen", true).commit()
                    s.commit(PendingIntent.getBroadcast(Sandio.app, id, answer, flags).intentSender)
                }
            }
            if (sent.isFailure) Sandio.main.post { stop("Couldn’t install the update. Check your free space.") }
        }
    }
    /** The download stays, so the next try starts right away. */
    fun stop(why: String?) {
        wanted = false
        allowing = false
        if (stage == Stage.Installing) stage = Stage.Ready
        saved.edit().remove("reopen").apply()
        problem = why
    }
    /** True once, after an update that was started here. */
    fun finished(app: Context): Boolean {
        val p = app.getSharedPreferences("updates", Context.MODE_PRIVATE)
        return p.getBoolean("reopen", false).also { p.edit().remove("reopen").apply() }
    }
}

/** Android's answers about the installation. */
class Updated : BroadcastReceiver() {
    override fun onReceive(app: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) {
            // Android closes an app to replace it, and doesn't let it open itself again.
            if (Update.finished(app)) Notices.updated(app)
            return
        }
        if (intent.action != ANSWER) return
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION") val ask = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
                if (ask == null || runCatching { app.startActivity(ask.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isFailure) Update.stop("Open Sandio to install the update.")
            }
            PackageInstaller.STATUS_SUCCESS -> {}
            PackageInstaller.STATUS_FAILURE_ABORTED -> Update.stop(null)
            PackageInstaller.STATUS_FAILURE_STORAGE -> Update.stop("There isn’t enough free space for the update.")
            PackageInstaller.STATUS_FAILURE_CONFLICT, PackageInstaller.STATUS_FAILURE_INCOMPATIBLE ->
                Update.stop("This phone can’t install the update.")
            else -> Update.stop("Android couldn’t install the update.")
        }
    }
    companion object { const val ANSWER = "app.sandio.INSTALL" }
}

/** Looks for updates while Sandio is open, and asks when there is one. */
@Composable
fun Updates() {
    LaunchedEffect(Unit) { delay(5000); while (true) { Update.tick(); delay(15_000) } }
    val n = Update.newer
    if (n == null || !Update.asks) return
    Menu({ Update.later() }) {
        val wanted = Update.wanted
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
            Badge("down", 52.dp)
            Column(Modifier.weight(1f)) {
                Title(if (Update.allowing) "Allow updates once" else if (wanted && Update.stage != Update.Stage.Ready) "${if (Update.stage == Update.Stage.Installing) "Installing" else "Getting"} Sandio ${n.version}" else if (Update.stage == Update.Stage.Ready) "Sandio ${n.version} is ready" else "Sandio ${n.version} is out", 21.sp)
                Label(
                    when {
                        Update.allowing -> "Android asks before an app may install its own updates. Turn on “Allow from this source”, then come back."
                        Update.stage == Update.Stage.Installing -> "Installing. Sandio closes for a moment."
                        wanted && Update.stage == Update.Stage.Ready -> "It installs when your call ends."
                        wanted && Update.stage == Update.Stage.Loading -> "${Update.percent}% of ${pretty(n.size)}"
                        wanted -> "Connecting…"
                        Update.stage == Update.Stage.Ready -> "You have ${BuildConfig.VERSION_NAME}. Updating takes a few seconds."
                        else -> "You have ${BuildConfig.VERSION_NAME}. The download is ${pretty(n.size)}."
                    }, 14.sp
                )
            }
        }
        if (Update.allowing) {
            val settings = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { Update.back() }
            Push("Open settings", Modifier.fillMaxWidth(), color = Accent) {
                val page = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${Sandio.app.packageName}"))
                if (runCatching { settings.launch(page) }.isFailure) Update.stop("Allow Sandio to install apps in Android’s settings.")
            }
        } else if (wanted) LinearProgressIndicator(
            { if (Update.stage == Update.Stage.Loading) Update.percent / 100f else if (Update.stage == Update.Stage.Checking) 0f else 1f },
            Modifier.fillMaxWidth().height(6.dp), Accent, Raised, drawStopIndicator = {}
        ) else if (Update.notes.isNotEmpty()) Column(
            Modifier.fillMaxWidth().background(Base, RoundedCornerShape(18.dp)).padding(16.dp), Arrangement.spacedBy(6.dp)
        ) {
            Title("What’s new", 14.sp)
            Update.notes.forEach { Label(it, 14.sp) }
        }
        Update.problem?.let { Label(it, 14.sp, Rose) }
        if (!wanted) Push("Update", Modifier.fillMaxWidth(), color = Accent) { Update.now() }
        if (Update.stage != Update.Stage.Installing) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Push("Later", Modifier.weight(1f)) { Update.later() }
            if (!wanted) Push("Skip", Modifier.weight(1f)) { Update.skip() }
        }
    }
}
