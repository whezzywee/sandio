package app.sandio

import android.app.Application
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        Sandio.open(this)
        Update.open()
    }
}

/** Keeps the connection while Sandio is not on screen. There is no server that could wake the phone. */
class Background : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        if (intent?.action == STOP) {
            Sandio.leaveVoice(null)
            Sandio.keepRunning(false)
            return START_NOT_STICKY
        }
        val voice = Sandio.voice != null
        if (intent?.action == ALONE) { Share.stop(); return START_STICKY }
        val share = Share.wanted
        val type = ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE or
            (if (voice && Build.VERSION.SDK_INT >= 30) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0) or
            if (share) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION else 0
        try {
            startForeground(Notices.STATUS, Notices.status(this, voice, share), type)
            if (share) Share.begin(this)
        } catch (_: Exception) {
            // Android can refuse this while the app is in the background.
            stopSelf()
        }
        return START_STICKY
    }

    override fun onDestroy() {
        state = null
        super.onDestroy()
    }

    companion object {
        const val STOP = "stop"
        const val ALONE = "alone"
        private var state: String? = null

        fun update(app: Context, on: Boolean) {
            val next = if (on) "on ${Sandio.voice} ${Share.wanted}" else null
            if (next == state) return
            val intent = Intent(app, Background::class.java)
            try {
                if (on) app.startForegroundService(intent) else app.stopService(intent)
                state = next
            } catch (_: Exception) {
                // Not allowed from the background. The next time the app opens, this runs again.
            }
        }
    }
}

object Notices {
    const val STATUS = 1
    const val REQUEST = 2
    const val CALL = 3
    private const val OFFER = 4
    private const val UPDATED = 5
    private const val MESSAGES = 10

    private fun manager(app: Context) = app.getSystemService(NotificationManager::class.java)

    fun create(app: Context) {
        manager(app).createNotificationChannels(listOf(
            NotificationChannel("status", "Staying connected", NotificationManager.IMPORTANCE_MIN),
            NotificationChannel("messages", "Messages", NotificationManager.IMPORTANCE_DEFAULT),
            NotificationChannel("people", "Calls and join requests", NotificationManager.IMPORTANCE_HIGH)
        ))
    }

    private fun open(app: Context) = PendingIntent.getActivity(
        app, 0, Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE
    )

    private fun build(app: Context, channel: String, title: String, body: String) =
        Notification.Builder(app, channel).setSmallIcon(R.drawable.status).setColor(0xffffab6e.toInt())
            .setContentTitle(title).setContentText(body).setContentIntent(open(app)).setAutoCancel(true)
            // The lock screen says that something arrived, not what.
            .setVisibility(Notification.VISIBILITY_PRIVATE)

    fun status(app: Context, voice: Boolean, share: Boolean): Notification {
        val alone = PendingIntent.getService(
            app, 2, Intent(app, Background::class.java).setAction(Background.ALONE), PendingIntent.FLAG_IMMUTABLE
        )
        val stop = PendingIntent.getService(
            app, 1, Intent(app, Background::class.java).setAction(Background.STOP), PendingIntent.FLAG_IMMUTABLE
        )
        return build(app, "status", if (share) "Sharing your screen" else if (voice) "In a voice channel" else "Sandio is connected", "Tap to open")
            .setOngoing(true).setAutoCancel(false)
            .apply { if (share) addAction(Notification.Action.Builder(null, "Stop sharing", alone).build()) }
            .addAction(Notification.Action.Builder(null, if (voice) "Leave and disconnect" else "Disconnect", stop).build()).build()
    }

    private fun post(app: Context, id: Int, n: Notification) = runCatching { manager(app).notify(id, n) }
    fun clear(app: Context, id: Int) = manager(app).cancel(id)
    fun clearMessages(app: Context) {
        manager(app).activeNotifications.filter { it.id >= MESSAGES || it.id == OFFER }.forEach { manager(app).cancel(it.id) }
    }

    fun message(app: Context, room: Room?, at: Pair<String, String>, m: Message, count: Int) {
        val name = room?.members?.firstOrNull { it.key == m.author }?.name ?: m.name
        val where = room?.channels?.firstOrNull { it.id == at.second }?.name ?: ""
        val body = m.body.ifEmpty { "Sent ${if (m.media?.kind == Kind.Video) "a video" else "a picture"}" }.take(300)
        val more = if (count > 1) " and ${count - 1} more" else ""
        val n = build(app, "messages", "$name in ${room?.name ?: "Sandio"}, $where$more", body)
            .setStyle(Notification.BigTextStyle().bigText(body)).build()
        post(app, MESSAGES + (at.hashCode() and 0xffff), n)
    }
    fun request(app: Context, room: Room?) =
        post(app, REQUEST, build(app, "people", "Someone wants to join", "Open Sandio to compare numbers for ${room?.name ?: "your room"}.").build())
    fun offer(app: Context, who: String, file: String) =
        post(app, OFFER, build(app, "messages", "$who wants to send you a file", file).build())
    fun updated(app: Context) =
        post(app, UPDATED, build(app, "messages", "Sandio ${BuildConfig.VERSION_NAME} is installed", "Tap to open it again.").build())
    fun call(app: Context, who: String) =
        post(app, CALL, build(app, "people", "$who is calling", "Open Sandio to join the voice channel.")
            .setCategory(Notification.CATEGORY_CALL).setTimeoutAfter(30_000).build())
}
