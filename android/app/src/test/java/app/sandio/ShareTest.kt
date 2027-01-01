package app.sandio

import org.junit.Assert.*
import org.junit.Test

class ShareTest {
    @Test fun picturesFitEveryViewer() {
        for (lines in Clarity.SIZES) for (level in 0..2) for ((w, h) in listOf(1080 to 2400, 2400 to 1080, 1440 to 3200, 1812 to 2176, 320 to 480)) {
            val (a, b) = Clarity(lines).fit(w, h, level)
            assertTrue("$a $b", a in 64..minOf(w, 3840) && b in 64..minOf(h, 2160) && a % 16 == 0 && b % 16 == 0)
            assertEquals(w.toFloat() / h, a.toFloat() / b, 0.06f * w / h)
        }
        assertEquals(960 to 2160, Clarity().fit(1080, 2400, 0))
    }

    @Test fun slotSendsPiecesInOrderAndKeepsABound() {
        var now = 1L
        val s = Slot { now }
        val data = ByteArray(BLOCK * 2 + 5) { it.toByte() }
        assertTrue(s.free() && s.offer(data))
        val join = Assembler()
        val flags = ArrayList<Int>()
        var whole: ByteArray? = null
        while (true) {
            val size = s.size()
            val p = s.next() ?: break
            assertEquals(size, p.size)
            flags.add(p[1].toInt())
            whole = join.push(p)
        }
        assertEquals(listOf(2, 0, 1), flags)
        assertArrayEquals(data, whole)
        repeat(4) { assertTrue(s.free()); s.offer(ByteArray(10)); s.next() }
        assertFalse("five are on their way", s.free())
        now += 40_000_000
        repeat(5) { s.received() }
        assertEquals(data.size + 40L, s.delivered)
        assertTrue(s.free())
        assertEquals(0, s.queue())
        s.offer(data); s.next()
        now += 300_000_000
        assertEquals(260, s.queue())
        repeat(3) { assertTrue(s.offer(data)) }
        assertFalse("never collects more", s.offer(data))
    }

    /** A line of this speed, with a queue in front of it. */
    private fun settle(mbps: Double, clarity: Clarity = Clarity()): Pair<Int, Int> {
        val pace = Pace()
        var queue = 0.0
        repeat(200) {
            val sent = pace.bits / 1e6 * 0.6
            val got = minOf(mbps * 0.6, sent + queue)
            queue = maxOf(0.0, queue + sent - got)
            val late = (queue / mbps * 1000).toLong()
            if (late > 250) queue = mbps * 0.25
            pace.update(clarity.bits, minOf(late, 250), if (late > 200) 5 else 0, got / 0.6 * 1e6, sent / 0.6 * 1e6, 16)
            pace.resize(1080, 2400, clarity)
        }
        return pace.bits to pace.level
    }

    @Test fun rateFollowsTheLine() {
        val (fast, sharp) = settle(200.0)
        assertEquals(25_000_000, fast)
        assertEquals(0, sharp)
        val still = Pace(10_000_000)
        repeat(9) { still.update(25_000_000, 400, 1, 1e4, 1e4, 16) }
        assertEquals(10_000_000, still.bits)
        val (middle, _) = settle(10.0)
        assertTrue("$middle", middle in 6_500_000..11_500_000)
        val (slow, small) = settle(2.0)
        assertTrue("$slow", slow in 1_200_000..2_400_000)
        assertEquals(2, small)
    }

    @Test fun typingSendsOnlyWhatChanged() {
        assertEquals(0 to "H", typed("..", "..H"))
        assertEquals(0 to "i5", typed("..H", "..Hi5"))
        assertEquals(1 to "", typed("..Hi5", "..Hi"))
        assertEquals(2 to "", typed("..", ""))
        assertEquals(1 to "😁", typed("..😀", "..😁"))
        assertEquals(1 to "", typed("..😀", ".."))
    }
}
