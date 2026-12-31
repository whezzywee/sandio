package app.sandio

import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import org.junit.Assert.assertEquals
import org.junit.Test

class QrTest {
    /** The PC draws its codes itself, so another program has to agree that they can be read. */
    @Test fun readsTheCodeOfThePc() {
        val lines = javaClass.getResource("/qr.txt")!!.readText().trim().lines()
        val art = lines.drop(1)
        val dot = 6
        val side = (art.size + 8) * dot
        val picture = IntArray(side * side) { i ->
            val on = art.getOrNull(i / side / dot - 4)?.getOrNull(i % side / dot - 4) == '#'
            if (on) 0xff101014.toInt() else -1
        }
        val found = QRCodeReader().decode(BinaryBitmap(HybridBinarizer(RGBLuminanceSource(side, side, picture))))
        assertEquals(BarcodeFormat.QR_CODE, found.barcodeFormat)
        assertEquals(lines[0], found.text)
    }
}
