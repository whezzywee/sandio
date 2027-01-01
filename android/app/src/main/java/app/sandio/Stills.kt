package app.sandio

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.media.MediaMetadataRetriever
import android.net.ConnectivityManager
import android.os.SystemClock
import androidx.compose.runtime.mutableStateMapOf
import java.util.concurrent.Executors

/**
 * Sharp pictures in chat. The log only holds a small preview, so the picture is fetched while it is on screen.
 * A video is only fetched when someone plays it. After that it shows a real frame too.
 */
object Stills {
    private const val KEEP = 24
    val ready = mutableStateMapOf<String, Bitmap>()
    val busy = mutableStateMapOf<String, Float>()
    /** GIFs that move in the chat. */
    val films = mutableStateMapOf<String, AnimatedImageDrawable>()
    private val used = LinkedHashSet<String>()
    private val failed = HashMap<String, Long>()
    private val work = Executors.newFixedThreadPool(2) { Thread(it, "stills").apply { isDaemon = true } }

    fun clear() { ready.clear(); films.clear(); busy.clear(); used.clear(); failed.clear() }

    private fun limit(app: Context): Long {
        val metered = app.getSystemService(ConnectivityManager::class.java)?.isActiveNetworkMetered != false
        return if (metered) 4L shl 20 else 24L shl 20
    }

    private fun moving(f: java.io.File) = ImageDecoder.decodeDrawable(ImageDecoder.createSource(f)) { d, info, _ ->
        checkPicture(info)
        val scale = 720f / maxOf(info.size.width, info.size.height)
        if (scale < 1) d.setTargetSize(maxOf(1, (info.size.width * scale).toInt()), maxOf(1, (info.size.height * scale).toInt()))
    } as? AnimatedImageDrawable

    /** Main thread. Returns what to call when the picture leaves the screen. */
    fun want(app: Context, room: String, media: Media, author: String): () -> Unit {
        val key = "$room-${media.id}"
        if (used.remove(key)) used.add(key)
        if (key in ready || key in busy) return {}
        val clip = media.kind == Kind.Video
        if (if (clip) Fetcher.local(app, room, media) == null else media.size > limit(app)) return {}
        if (SystemClock.elapsedRealtime() < (failed[key] ?: 0)) return {}
        busy[key] = 0f
        val f = Fetcher(room, media) { Sandio.holders(author) }
        work.execute {
            var film: AnimatedImageDrawable? = null
            val img = if (f.cancelled) null else if (clip) runCatching {
                MediaMetadataRetriever().use {
                    it.setDataSource(Fetcher.local(app, room, media)!!.path)
                    it.getScaledFrameAtTime(0, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 1200, 1200)
                }
            }.getOrNull() else runCatching {
                f.load(app.applicationContext) { p -> Sandio.main.post { if (key in busy) busy[key] = p } }?.let {
                    if (media.kind == Kind.Gif) film = runCatching { moving(it) }.getOrNull()
                    ImageDecoder.decodeBitmap(ImageDecoder.createSource(it)) { d, info, _ ->
                        val scale = 1200f / maxOf(info.size.width, info.size.height)
                        if (scale < 1) d.setTargetSize(maxOf(1, (info.size.width * scale).toInt()), maxOf(1, (info.size.height * scale).toInt()))
                        d.setOnPartialImageListener { false }
                    }
                }
            }.getOrNull()
            Sandio.main.post {
                // Unlinking may have forgotten it by now.
                if (busy.remove(key) == null) return@post
                if (img != null) {
                    ready[key] = img
                    film?.let { films[key] = it }
                    used.add(key)
                    while (used.size > KEEP) used.first().let { used.remove(it); ready.remove(it); films.remove(it) }
                } else if (!f.cancelled) failed[key] = SystemClock.elapsedRealtime() + 15_000
            }
        }
        return { f.cancelled = true }
    }
}
