package app.sandio

import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QrTest {
    @Test fun signInText() {
        val code = "AB".repeat(10)
        val key = "0F".repeat(32)
        val prefix = "SANDIO:1:$code:$key:"
        assertEquals(Ticket(code.lowercase(), key.lowercase(), false), Ticket.parse(prefix + "I"))
        assertEquals(Ticket(code.lowercase(), key.lowercase(), true), Ticket.parse(prefix + "J"))
        for (bad in listOf(prefix, prefix + "X", prefix + "J ", prefix + "I:extra", prefix.lowercase() + "J",
            prefix.replace(":1:", ":2:") + "J", prefix.replace(code, code.drop(1)) + "I",
            prefix.replace(key, key + "0") + "J", prefix.replace(key, "Z".repeat(64)) + "J")) {
            assertNull(bad, Ticket.parse(bad))
        }
    }

    @Test fun onlyANewPhoneCanAutomaticallyAcceptAScan() {
        val code = "ab".repeat(10)
        val key = "0f".repeat(32)
        val join = Ticket(code, key, true)
        val invite = Ticket(code, key, false)
        val main = deviceRequest(true, code, "", join)!!
        assertEquals("device.invite", main.getString("c"))
        assertEquals(key, main.getString("peer"))
        assertEquals(code, main.getString("code"))
        assertFalse(main.has("auto"))
        assertNull(deviceRequest(false, code, "Phone", join))
        assertNull(deviceRequest(true, code, "", invite))
        val fresh = deviceRequest(false, code, "Phone", invite)!!
        assertEquals("device.join", fresh.getString("c"))
        assertEquals("Phone", fresh.getString("name"))
        assertEquals(key, fresh.getString("peer"))
        assertTrue(fresh.getBoolean("auto"))
        for (primary in listOf(true, false)) {
            val typed = deviceRequest(primary, code, "Phone", null)!!
            assertFalse(typed.has("peer"))
            assertFalse(typed.has("auto"))
        }
    }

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
        assertEquals(Ticket("0f".repeat(10), "a7".repeat(32), true), Ticket.parse(found.text))
    }
}
