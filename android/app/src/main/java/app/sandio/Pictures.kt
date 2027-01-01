package app.sandio

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.net.Uri
import android.util.Base64
import android.widget.ImageView
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.viewinterop.AndroidView
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

private const val LIMIT = 512 * 1024
private const val FILM = 3 * 1024 * 1024

data class RoomLook(val icon: File?, val banner: File?)

fun roomLook(o: JSONObject): RoomLook? {
    val id = o.optString("room").takeIf { it.unhex(8) != null } ?: return null
    val dir = File(Sandio.store.peerDir, "looks/$id")
    fun file(kind: String): File? {
        val path = o.opt(kind) as? String ?: return null
        val f = File(path)
        return f.takeIf { it.parentFile == dir && it.name.matches(Regex("$kind-[a-f0-9]{32}")) }
    }
    return RoomLook(file("icon"), file("banner"))
}

fun readPicture(f: File): Drawable? = runCatching {
    val size = f.length()
    require(size in 1L..FILM.toLong() && f.canonicalFile == File(f.parentFile?.canonicalFile, f.name))
    val bytes = ByteArray(size.toInt())
    f.inputStream().buffered().use { input ->
        java.io.DataInputStream(input).readFully(bytes)
        require(input.read() == -1)
    }
    drawable(bytes)
}.getOrNull()

/** A small picture from someone else. GIFs come back ready to move. */
fun drawable(bytes: ByteArray): Drawable {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    require(bounds.outMimeType in setOf("image/jpeg", "image/png", "image/gif"))
    require(bounds.outWidth in 1..2048 && bounds.outHeight in 1..2048)
    return ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(bytes)))
}

/** Fills its space. A GIF moves while it is on screen, unless the phone's animations are off. */
@Composable
fun Moving(picture: Drawable, modifier: Modifier, play: Boolean = true) = AndroidView(
    { ImageView(it).apply { scaleType = ImageView.ScaleType.CENTER_CROP; importantForAccessibility = ImageView.IMPORTANT_FOR_ACCESSIBILITY_NO } },
    modifier.clipToBounds(), onRelease = { (it.drawable as? AnimatedImageDrawable)?.stop(); it.setImageDrawable(null) }
) {
    if (it.drawable !== picture) it.setImageDrawable(picture)
    (picture as? AnimatedImageDrawable)?.let { film ->
        if (play && ValueAnimator.areAnimatorsEnabled()) { if (!film.isRunning) film.start() } else film.stop()
    }
}

@Composable
fun RoomPicture(id: String, banner: Boolean, modifier: Modifier) {
    val look = Sandio.looks[id] ?: return
    val file = (if (banner) look.banner else look.icon) ?: return
    key(file) {
        val picture by produceState<Drawable?>(null, file) {
            value = withContext(Dispatchers.IO) { readPicture(file) }
        }
        picture?.let { Moving(it, modifier) }
    }
}

/** Whether [picture] made a file. A JPEG in base64 also starts with a slash, but never has a dot. */
fun inFile(data: String) = data.startsWith("/") && '.' in data

/** Ready to send: base64, or a file for a GIF that is too large for one message. */
private fun picture(app: Context, uri: Uri, kind: String): String {
    val width = when (kind) { "banner" -> 960; "icon" -> 256; "cover" -> 384; "emoji" -> 256; "role" -> 64; else -> 128 }
    val height = when (kind) { "banner" -> 400; "cover" -> 128; else -> width }
    val limit = if (kind == "avatar" || kind == "cover") 29_000 else if (kind == "role") 23_000 else LIMIT
    var film: ByteArray? = null
    val input = requireNotNull(app.contentResolver.openInputStream(uri)).use { stream ->
        val bytes = ByteArrayOutputStream()
        val chunk = ByteArray(32768)
        while (true) {
            val count = stream.read(chunk)
            if (count == -1) break
            require(count > 0 && bytes.size() + count <= 16 * 1024 * 1024)
            bytes.write(chunk, 0, count)
        }
        bytes.toByteArray().let {
            if (kind == "banner" || kind == "icon" || kind == "emoji") film = it.takeIf(::moves)
            ImageDecoder.createSource(ByteBuffer.wrap(it))
        }
    }
    film?.let { require(kind != "emoji" || it.size <= LIMIT) { "Use a GIF under 512 KB for an emoji." } }
    film?.let { return File(app.cacheDir, "look-$kind.part").apply { writeBytes(it) }.path }
    val source = ImageDecoder.decodeBitmap(input) { decoder, info, _ ->
        val w = info.size.width
        val h = info.size.height
        require(w in 1..16384 && h in 1..16384 && w.toLong() * h <= 64_000_000)
        val scale = minOf(1f, 2048f / maxOf(w, h), if (kind == "emoji" || kind == "role") minOf(width.toFloat() / w, height.toFloat() / h) else maxOf(width.toFloat() / w, height.toFloat() / h))
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        decoder.setTargetSize(maxOf(1, (w * scale).toInt()), maxOf(1, (h * scale).toInt()))
    }
    val output = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    if (kind == "emoji" || kind == "role") {
        // The whole picture, with see-through space around it.
        Canvas(output).drawBitmap(source, (width - source.width) / 2f, (height - source.height) / 2f, Paint(Paint.FILTER_BITMAP_FLAG))
        source.recycle()
        val png = ByteArrayOutputStream().also { output.compress(Bitmap.CompressFormat.PNG, 100, it) }
        require(png.size() <= limit)
        return Base64.encodeToString(png.toByteArray(), Base64.NO_WRAP)
    }
    val x = maxOf(0, (source.width - source.height * width / height) / 2)
    val y = maxOf(0, (source.height - source.width * height / width) / 2)
    val crop = Rect(x, y, source.width - x, source.height - y)
    Canvas(output).drawBitmap(source, crop, Rect(0, 0, width, height), Paint(Paint.FILTER_BITMAP_FLAG))
    source.recycle()
    val bytes = ByteArrayOutputStream()
    for (quality in listOf(90, 80, 65, 45)) {
        bytes.reset()
        val format = if (kind == "icon" && quality == 90) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
        if (output.compress(format, quality, bytes) && bytes.size() in 1..limit) {
            return Base64.encodeToString(bytes.toByteArray(), Base64.NO_WRAP)
        }
    }
    error("Picture too large")
}

/** A GIF that every device can show as it is. */
private fun moves(b: ByteArray): Boolean {
    if (b.size !in 20..FILM || String(b, 0, 4, Charsets.ISO_8859_1) != "GIF8") return false
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(b, 0, b.size, o)
    val frames = (0 until b.size - 1).count { b[it].toInt() == 0x21 && b[it + 1].toInt() == 0xf9 - 256 }
    return o.outWidth in 1..960 && o.outHeight in 1..960 && frames in 2..300 && o.outWidth.toLong() * o.outHeight * frames <= 12_000_000
}

@Composable
fun rememberPicture(room: String?): (String) -> Unit {
    var kind by rememberSaveable(room) { mutableStateOf("") }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null && kind.isNotEmpty()) {
            val chosen = kind
            val account = Sandio.key
            Sandio.work.execute {
                val data = runCatching { picture(Sandio.app, uri, chosen) }.getOrNull()
                Sandio.main.post {
                    if (account != Sandio.key || Sandio.phase != Phase.Ready) return@post
                    if (data == null) Sandio.notice = "Couldn’t open that picture. Try a smaller one."
                    else if (room == null) Sandio.changePicture(chosen, data)
                    else Sandio.setLook(room, chosen, data)
                }
            }
        }
    }
    return {
        kind = it
        try {
            picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
        } catch (_: android.content.ActivityNotFoundException) {
            Sandio.notice = "No picture picker is available on this phone."
        }
    }
}

/** Gives the picture, ready to send, and a name for it. */
@Composable
fun rememberEmoji(done: (String, String) -> Unit) = rememberArt("emoji", done)
@Composable
fun rememberArt(kind: String, done: (String, String) -> Unit): () -> Unit {
    val next by rememberUpdatedState(done)
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) Sandio.work.execute {
            val data = runCatching { picture(Sandio.app, uri, kind) }
            val name = runCatching { Shared.nameOf(Sandio.app, uri).first.substringBeforeLast('.') }.getOrDefault("")
            Sandio.main.post {
                data.onSuccess { next(it, if (name.all(Char::isDigit)) "" else Emoji.tidy(name)) }
                    .onFailure { Sandio.notice = it.message?.takeIf { m -> m.startsWith("Use a GIF") } ?: "Couldn’t open that picture. Try another one." }
            }
        }
    }
    return {
        try { picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }
        catch (_: android.content.ActivityNotFoundException) { Sandio.notice = "No picture picker is available on this phone." }
    }
}
