package app.sandio

import android.content.ContentValues
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.media.ExifInterface
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.util.Base64
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.OutputStream
import java.io.RandomAccessFile
import java.security.SecureRandom

/** Pictures sent from this phone. Others fetch them from here, so the copies stay until they are cleared. */
object Shared {
    private lateinit var dir: File
    fun open(app: Context) { dir = File(app.filesDir, "shared") }

    fun file(room: String, id: String): File = File(dir, "$room-$id")
    fun size() = dir.listFiles()?.sumOf { it.length() } ?: 0
    fun clear() { dir.listFiles()?.forEach { it.delete() } }

    fun read(room: String, id: String, offset: Long): ByteArray? {
        val f = file(room, id)
        if (room.unhex(8) == null || id.toULongOrNull() == null || !f.isFile || offset < 0 || offset >= f.length()) return null
        return runCatching {
            RandomAccessFile(f, "r").use {
                it.seek(offset)
                ByteArray(minOf(PART.toLong(), it.length() - offset).toInt()).also(it::readFully)
            }
        }.getOrNull()
    }

    /** Copies what was picked, without its location, and makes the small preview that the log keeps. */
    fun add(app: Context, room: String, uri: Uri): Pair<Media, File> {
        dir.mkdirs()
        val type = app.contentResolver.getType(uri).orEmpty()
        val clip = type.startsWith("video/")
        val given = nameOf(app, uri).first
        val id = (SecureRandom().nextLong() ushr 11).toString()
        val out = file(room, id)
        try {
            val ext = when (type) {
                "image/jpeg" -> "jpg"; "image/png" -> "png"; "image/webp" -> "webp"; "image/gif" -> "gif"
                "video/mp4" -> "mp4"; "video/quicktime" -> "mov"; "video/x-m4v" -> "m4v"
                else -> if (clip) error("PCs can’t play this kind of video. Send it as a file.") else "heic"
            }
            if (ext == "heic") {
                // PCs cannot open every picture format of a phone.
                val img = ImageDecoder.decodeBitmap(ImageDecoder.createSource(app.contentResolver, uri)) { d, info, _ ->
                    val scale = 4096f / maxOf(info.size.width, info.size.height)
                    if (scale < 1) d.setTargetSize((info.size.width * scale).toInt(), (info.size.height * scale).toInt())
                    d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                }
                out.outputStream().use { img.compress(Bitmap.CompressFormat.JPEG, 90, it) }
            } else {
                requireNotNull(app.contentResolver.openInputStream(uri)).use { input ->
                    out.outputStream().use { input.copyTo(it, 1 shl 16) }
                }
                if (ext == "jpg") runCatching { strip(out) }
            }
            val stem = given.substringBeforeLast('.')
                // The photo picker hides the real name and gives a number.
                .let { if (it.all(Char::isDigit)) if (clip) "Video" else "Picture" else it }
            val end = if (ext == "heic") "jpg" else ext
            val name = repairName("$stem.$end", if (clip) "Video.$end" else "Picture.$end")
            val media = Media(id, name, out.length(), runCatching { poster(out, clip) }.getOrDefault(""))
            check(media.size > 0)
            return media to out
        } catch (e: Exception) {
            out.delete()
            throw e
        }
    }

    private fun strip(f: File) {
        val exif = ExifInterface(f.path)
        val tags = listOf(
            ExifInterface.TAG_GPS_LATITUDE, ExifInterface.TAG_GPS_LATITUDE_REF, ExifInterface.TAG_GPS_LONGITUDE,
            ExifInterface.TAG_GPS_LONGITUDE_REF, ExifInterface.TAG_GPS_ALTITUDE, ExifInterface.TAG_GPS_ALTITUDE_REF,
            ExifInterface.TAG_GPS_TIMESTAMP, ExifInterface.TAG_GPS_DATESTAMP, ExifInterface.TAG_GPS_PROCESSING_METHOD
        )
        if (tags.none { exif.getAttribute(it) != null }) return
        tags.forEach { exif.setAttribute(it, null) }
        exif.saveAttributes()
    }

    fun poster(f: File, clip: Boolean, vault: Boolean = false): String {
        val img = if (clip) MediaMetadataRetriever().use {
            it.setDataSource(f.path)
            requireNotNull(it.getScaledFrameAtTime(0, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 640, 640))
        } else ImageDecoder.decodeBitmap(ImageDecoder.createSource(f)) { d, info, _ ->
            if (vault) checkPicture(info)
            val scale = 560f / maxOf(info.size.width, info.size.height)
            if (scale < 1) d.setTargetSize(maxOf(1, (info.size.width * scale).toInt()), maxOf(1, (info.size.height * scale).toInt()))
            d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        val sizes = if (vault) listOf(Triple(480, 480, 82), Triple(384, 384, 62), Triple(240, 240, 52))
            else listOf(Triple(320, 180, 78), Triple(280, 158, 70), Triple(200, 112, 60), Triple(120, 68, 56))
        for ((w, h, q) in sizes) {
            val scale = minOf(w.toFloat() / img.width, h.toFloat() / img.height, 1f)
            val small = Bitmap.createScaledBitmap(img, maxOf(1, (img.width * scale).toInt()), maxOf(1, (img.height * scale).toInt()), true)
            val bytes = ByteArrayOutputStream().also { small.compress(Bitmap.CompressFormat.JPEG, q, it) }.toByteArray()
            if (bytes.size <= (if (vault) 65536 else 15000)) return Base64.encodeToString(bytes, Base64.NO_WRAP)
        }
        return ""
    }

    fun nameOf(app: Context, uri: Uri): Pair<String, Long> {
        app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use {
            if (it.moveToFirst()) return (it.getString(0) ?: "") to (if (it.isNull(1)) -1 else it.getLong(1))
        }
        return "" to -1
    }
}

fun checkPicture(info: ImageDecoder.ImageInfo) {
    val (w, h) = info.size.width to info.size.height
    require(w in 1..12288 && h in 1..12288 && w.toLong() * h <= 32L shl 20)
    require(info.mimeType in setOf("image/jpeg", "image/png", "image/webp", "image/gif", "image/heif", "image/avif"))
}

/** Small previews come from other people. Look at the header before decoding. */
fun previewOf(base64: String, limit: Int): Bitmap? = runCatching {
    val raw = Base64.decode(base64, Base64.DEFAULT)
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(raw, 0, raw.size, o)
    require(o.outWidth in 1..limit && o.outHeight in 1..limit && o.outMimeType in setOf("image/jpeg", "image/gif"))
    BitmapFactory.decodeByteArray(raw, 0, raw.size)
}.getOrNull()

/** Saves received files in the phone's Downloads. A file only becomes visible when it is complete. */
object Inbox {
    lateinit var app: Context

    class File(val name: String, val size: Long, private val uri: Uri, private val out: OutputStream) {
        var done = 0L
            private set
        private var open = true
        fun append(data: ByteArray, from: Int) {
            require(done + data.size - from <= size)
            out.write(data, from, data.size - from)
            done += data.size - from
        }
        fun finish() {
            require(done == size)
            out.close()
            app.contentResolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
            open = false
        }
        fun cancel() {
            if (!open) return
            open = false
            runCatching { out.close() }
            runCatching { app.contentResolver.delete(uri, null, null) }
        }
    }

    fun create(name: String, size: Long): File {
        require(safeName(name) && app.filesDir.usableSpace > size + (64L shl 20))
        val v = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            // Android adds an extension when it does not know this type, so no type is claimed.
            put(MediaStore.Downloads.MIME_TYPE, "application/octet-stream")
            put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/Sandio")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = requireNotNull(app.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v))
        try {
            return File(name, size, uri, requireNotNull(app.contentResolver.openOutputStream(uri)))
        } catch (e: Exception) {
            app.contentResolver.delete(uri, null, null)
            throw e
        }
    }
}

/** Fetches a picture from whichever of the sender's devices has it. */
class Fetcher(private val room: String, private val media: Media, private val holders: () -> List<Link>) {
    @Volatile var cancelled = false

    fun load(app: Context, progress: (Float) -> Unit): File? {
        local(app, room, media)?.let { return it }
        val dir = File(app.cacheDir, "media").apply { mkdirs() }
        val done = File(dir, "$room-${media.id}")
        if (dir.usableSpace < media.size + (64L shl 20)) return null
        val part = File.createTempFile("get", null, dir)
        try {
            for (link in holders()) {
                if (link.room == room && from(link, part, progress)) {
                    check(part.renameTo(done))
                    trim(dir, done)
                    return done
                }
                if (cancelled) return null
            }
            return null
        } finally {
            part.delete()
        }
    }

    private fun from(link: Link, part: File, progress: (Float) -> Unit): Boolean {
        part.outputStream().buffered().use { out ->
            val waiting = ArrayDeque<Pair<Int, java.util.concurrent.Future<ByteArray>>>()
            var asked = 0L
            var got = 0L
            while (got < media.size) {
                while (waiting.size < 4 && asked < media.size) {
                    val n = minOf(PART.toLong(), media.size - asked).toInt()
                    waiting.addLast(n to link.fetch(media.id, asked))
                    asked += n
                }
                val (n, answer) = waiting.removeFirst()
                val data = runCatching { answer.get(6, java.util.concurrent.TimeUnit.SECONDS) }.getOrNull()
                if (cancelled || data == null || data.size != n) return false
                out.write(data)
                got += n
                progress(got.toFloat() / media.size)
            }
        }
        return true
    }

    companion object {
        /** The file if this phone sent it or already fetched it. */
        fun local(app: Context, room: String, media: Media): File? =
            listOf(Shared.file(room, media.id), File(app.cacheDir, "media/$room-${media.id}")).firstOrNull { it.isFile && it.length() == media.size }
    }

    // The cache keeps the newest 500 MB.
    private fun trim(dir: File, keep: File) {
        var total = 0L
        for (f in dir.listFiles().orEmpty().filter { !it.name.startsWith("get") }.sortedByDescending { it.lastModified() }) {
            total += f.length()
            if (total > 500L shl 20 && f != keep) f.delete()
        }
    }
}
