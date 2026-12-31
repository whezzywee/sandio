package app.sandio

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

@Composable
fun ScanCode(found: (String) -> Unit) {
    val app = LocalContext.current
    var scanning by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        scanning = it
        failed = !it
    }
    if (!scanning) {
        Push("Scan QR code", Modifier.fillMaxWidth(), "radar", Accent) {
            failed = false
            if (app.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) scanning = true
            else permission.launch(Manifest.permission.CAMERA)
        }
        if (failed) Label("Camera unavailable. Type the code below instead.", 14.sp, Sand)
        return
    }

    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val rotation = (LocalView.current.display?.rotation ?: 0) * 90
    var frame by remember { mutableStateOf<Bitmap?>(null) }
    val result by rememberUpdatedState(found)
    DisposableEffect(lifecycle, rotation) {
        var camera: Scanner? = null
        fun stop() {
            camera?.close()
            camera = null
            frame = null
        }
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                camera = Scanner(rotation, { frame = it }) { text ->
                    scanning = false
                    failed = text == null
                    if (text != null) result(text)
                }.also { it.start(app) }
            } else if (event == Lifecycle.Event.ON_PAUSE) stop()
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer); stop() }
    }
    Box(Modifier.fillMaxWidth().height(260.dp).clip(RoundedCornerShape(18.dp)).background(Base), Alignment.Center) {
        val image = frame
        if (image == null) Spin(26.dp) else Image(image.asImageBitmap(), "Camera preview", Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    }
    Push("Type the code instead", Modifier.fillMaxWidth()) { scanning = false }
}

/** One Y plane supplies both the preview and the reader. No camera frames leave the phone. */
private class Scanner(val rotation: Int, val preview: (Bitmap) -> Unit, val result: (String?) -> Unit) {
    private val thread = HandlerThread("scan").apply { start() }
    private val handler = Handler(thread.looper)
    private val decoder = QRCodeReader()
    private var camera: CameraDevice? = null
    private var reader: ImageReader? = null
    private var angle = 0
    private var next = 0L
    @Volatile private var closed = false

    fun close() {
        closed = true
        handler.post {
            camera?.close()
            reader?.close()
            thread.quitSafely()
        }
    }

    private fun finish(text: String? = null) {
        Sandio.main.post {
            if (!closed) {
                closed = true
                result(text)
            }
        }
    }

    @SuppressLint("MissingPermission")
    fun start(app: Context) {
        handler.post {
            try {
                val manager = app.getSystemService(CameraManager::class.java)
                val cameras = manager.cameraIdList.map { it to manager.getCameraCharacteristics(it) }
                val (id, info) = cameras.firstOrNull { it.second[CameraCharacteristics.LENS_FACING] == CameraCharacteristics.LENS_FACING_BACK }
                    ?: cameras.first()
                val front = info[CameraCharacteristics.LENS_FACING] == CameraCharacteristics.LENS_FACING_FRONT
                angle = (info[CameraCharacteristics.SENSOR_ORIENTATION] ?: 0) + if (front) rotation else -rotation
                val sizes = requireNotNull(info[CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP])
                val size = sizes.getOutputSizes(ImageFormat.YUV_420_888)
                    .filter { it.width <= 1280 && it.height <= 1280 }.maxBy { it.width * it.height }
                reader = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2).also {
                    it.setOnImageAvailableListener({ source -> read(source) }, handler)
                }
                // A late open must still close the camera after the worker has stopped.
                if (closed) return@post
                manager.openCamera(id, object : CameraDevice.StateCallback() {
                    override fun onOpened(device: CameraDevice) {
                        if (closed) device.close() else handler.post { capture(device) }
                    }
                    override fun onDisconnected(device: CameraDevice) { device.close(); finish() }
                    override fun onError(device: CameraDevice, error: Int) { device.close(); finish() }
                }, Sandio.main)
            } catch (_: Exception) { finish() }
        }
    }

    @Suppress("DEPRECATION")
    private fun capture(device: CameraDevice) {
        camera = device
        try {
            val surface = requireNotNull(reader).surface
            val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply { addTarget(surface) }.build()
            device.createCaptureSession(listOf(surface), object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(session: CameraCaptureSession) {
                    if (closed) return
                    try { session.setRepeatingRequest(request, null, handler) } catch (_: Exception) { finish() }
                }
                override fun onConfigureFailed(session: CameraCaptureSession) { finish() }
            }, handler)
        } catch (_: Exception) { finish() }
    }

    private fun read(source: ImageReader) {
        if (closed) return
        try {
            source.acquireLatestImage()?.use { image ->
                val now = SystemClock.elapsedRealtime()
                if (now < next) return
                next = now + 125
                val plane = image.planes[0]
                val bytes = ByteArray(plane.buffer.remaining())
                plane.buffer.get(bytes)
                val y = PlanarYUVLuminanceSource(bytes, plane.rowStride, image.height, 0, 0, image.width, image.height, false)
                try {
                    val qr = decoder.decode(BinaryBitmap(HybridBinarizer(y)))
                    return finish(qr.text)
                } catch (_: ReaderException) {
                    // Keep showing the camera until the whole code is in view.
                } finally { decoder.reset() }
                val small = Bitmap.createBitmap(y.renderThumbnail(), y.thumbnailWidth, y.thumbnailHeight, Bitmap.Config.ARGB_8888)
                val turn = Matrix().apply { setRotate(angle.toFloat()) }
                val bitmap = Bitmap.createBitmap(small, 0, 0, small.width, small.height, turn, false)
                Sandio.main.post { if (!closed) preview(bitmap) }
            }
        } catch (_: Exception) { finish() }
    }
}
