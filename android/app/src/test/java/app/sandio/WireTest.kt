package app.sandio

import org.junit.Assert.*
import org.junit.Test
import org.json.JSONObject

class WireTest {
    @Test fun roomIds() {
        assertEquals("ceb0851012742a3a", roomId(ByteArray(10)))
        assertEquals("89067bba9cdf045b", roomId(ByteArray(10) { it.toByte() }))
        assertEquals("c1d9abad0e40d03e", roomId(ByteArray(10) { -1 }))
        assertThrows(IllegalArgumentException::class.java) { roomId(ByteArray(9)) }
    }

    @Test fun photosAreNotFiles() {
        // Every JPEG starts like this, and a slash is also how a path starts.
        val jpeg = java.util.Base64.getEncoder().encodeToString(byteArrayOf(-1, -40, -1, -32, 0, 16, 74, 70, 73, 70))
        assertTrue(jpeg.startsWith("/9j/"))
        assertFalse(inFile(jpeg))
        assertFalse(inFile("iVBORw0KGgo="))
        assertTrue(inFile("/data/user/0/app.sandio/cache/look-banner.part"))
    }

    @Test fun theCallSquareRestsAtTheNearestSide() {
        // 200 of room sideways, and from 100 to 500 down.
        assertEquals(false to 0.25f, rest(90f, 200f, 0f, 0f, 200f, 100f, 500f))
        assertEquals(true to 0.25f, rest(110f, 200f, 0f, 0f, 200f, 100f, 500f))
        assertEquals("thrown across", true to 1f, rest(20f, 400f, 2000f, 3000f, 200f, 100f, 500f))
        assertEquals("no room above the keyboard", false to 0f, rest(0f, 900f, 0f, 0f, 200f, 100f, 100f))
    }

    @Test fun formattedCodes() {
        assertEquals("000G-40R4-0M30-E209", Code.format(ByteArray(10) { it.toByte() }))
        assertEquals("ZZZZ-ZZZZ-ZZZZ-ZZZZ", Code.format(ByteArray(10) { -1 }))
        repeat(256) { offset ->
            val bytes = ByteArray(10) { (offset + 29 * it).toByte() }
            assertArrayEquals(bytes, Code.parse(Code.format(bytes).lowercase().replace('-', ' ')))
        }
        assertThrows(IllegalArgumentException::class.java) { Code.format(ByteArray(11)) }
        assertNull(Code.parse("0".repeat(14) + "ß"))
    }

    @Test fun roomKeysSurviveNewInvitesAndFailedOpens() {
        val secret = ByteArray(10) { it.toByte() }
        val id = roomId(secret)
        val room = JSONObject().put("id", id).put("secret", secret.hex()).put("joining", true)
        val event = JSONObject().put("room", id).put("state", "pending").put("name", "Studio")
        assertFalse(updateRoom(room, event))
        assertTrue(room.getBoolean("joining"))
        val key = "12".repeat(32)
        val enc = "34".repeat(32)
        event.put("state", "open").put("key", key).put("enc", enc)
        assertTrue(updateRoom(room, event))
        assertFalse(room.getBoolean("joining"))
        assertEquals("Studio", room.getString("name"))
        val invite = "ab".repeat(10)
        assertTrue(updateRoom(room, event.put("invite", invite)))
        assertFalse(updateRoom(room, event.put("state", "failed").put("key", JSONObject.NULL)))
        assertEquals(id, room.getString("id"))
        assertEquals(secret.hex(), room.getString("secret"))
        assertEquals(key, room.getString("key"))
        assertEquals(enc, room.getString("enc"))
        assertEquals(invite, room.getString("invite"))
    }

    @Test fun codes() {
        val bytes = ByteArray(10) { (it * 29 + 7).toByte() }
        // The same encoding as Room::code() on the PC: five bits a letter, high bits first.
        val letters = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"
        var bits = ""
        for (b in bytes) bits += (b.toInt() and 255).toString(2).padStart(8, '0')
        val code = bits.chunked(5).joinToString("") { letters[it.toInt(2)].toString() }
        assertArrayEquals(bytes, Code.parse(code))
        assertArrayEquals(bytes, Code.parse(Code.tidy(code.lowercase())))
        assertNull(Code.parse(code.dropLast(1)))
        assertNull(Code.parse(code + "0"))
        assertNull(Code.parse("U".repeat(16)))
        assertArrayEquals(Code.parse("0".repeat(8) + "1".repeat(8)), Code.parse("OoOo-OoOo-IiLl-IiLl"))
    }

    @Test fun checkNumbers() {
        assertEquals("0000  0000  0258", numbers(byteArrayOf(0, 0, 0, 0, 1, 2)))
        assertEquals((281474976710655 % 1_000_000_000_000).toString().chunked(4).joinToString("  "), numbers(ByteArray(6) { -1 }))
    }

    @Test fun names() {
        assertTrue(validName("Sam 🎮"))
        assertFalse(validName(" Sam"))
        assertFalse(validName("Sam\u202e"))
        assertFalse(validName("\uFEFF"))
        assertEquals("a".repeat(32), cleanName("a".repeat(50), "x"))
        for (bad in listOf("CON.txt", "a/b.png", "x:y", "", ".", "a.", "a ", "com1.png", "a\u0000.png")) assertFalse(bad, safeName(bad))
        assertTrue(safeName("Holiday (1).jpg"))
        assertEquals("a_b.png", repairName("a:b.png", "x"))
        assertEquals("x", repairName("CON.txt", "x"))
        assertTrue(safeName(repairName("ü".repeat(300) + ".jpeg", "x")))
    }

    @Test fun controls() {
        val hello = """{"Hello":{"v":4,"instance":18446744073709551615,"media_v3":true,"media_v4":true,"video_feedback":true,"extras":true,"release":null,"name":"Sam","room":"Home","voice":null,"muted":false,"live":"P1080"}}"""
        assertEquals(Control.Hello("Sam", null, false, true), Control.read(Control.packet(hello)))
        // Nothing may round a 64 bit file number.
        assertEquals(Control.Fetch("18446744073709551615", 32768, 18446744073709551614UL),
            Control.read(Control.packet("""{"Fetch":[18446744073709551615,32768,18446744073709551614]}""")))
        assertEquals("{\"Fetch\":[18446744073709551615,0,1]}", String(Control.ids("Fetch", "18446744073709551615", 0L, 1UL)).drop(1))
        assertEquals(Control.Voice("voice", true), Control.read(Control.packet("""{"Voice":["voice",true]}""")))
        assertEquals("""{"Voice":[null,false]}""", String(Link.voicePacket(null, false)).drop(1))
        assertEquals("""{"Live":null}""", String(Control.packet("Live", null)).drop(1))
        assertEquals(Control.Other, Control.read(Control.packet("\"Ping\"")))
        assertEquals(Control.Offer("3", "say \"hi\" 123456789012345678.txt", 9),
            Control.read(Control.packet("""{"Offer":[3,"say \"hi\" 123456789012345678.txt",9]}""")))
        for (bad in listOf("{}", "\"Nope\"", "{\"Voice\":[\"bad channel\",true]}", "{\"Name\":\" x\"}", "{\"Fetch\":[-1,0,0]}",
            "{\"Watch\":1}", "{\"A\":1,\"B\":2}", "[1]", hello.replace("\"v\":4", "\"v\":3"))) {
            assertThrows(bad, Exception::class.java) { Control.read(Control.packet(bad)) }
        }
    }

    @Test fun pictures() {
        val a = Assembler(100)
        assertNull("a tail from before", a.push(byteArrayOf(3, 1, 9)))
        assertNull(a.push(byteArrayOf(3, 2, 1, 2)))
        assertArrayEquals(byteArrayOf(1, 2, 3), a.push(byteArrayOf(3, 1, 3)))
        assertArrayEquals(byteArrayOf(5), a.push(byteArrayOf(3, 3, 5)))
        assertNull(a.push(byteArrayOf(3, 2, 1)))
        assertArrayEquals("a new start drops the old one", byteArrayOf(7), a.push(byteArrayOf(3, 3, 7)))
        assertThrows(IllegalArgumentException::class.java) { a.push(byteArrayOf(3, 2) + ByteArray(101)) }
        assertThrows(IllegalArgumentException::class.java) { a.push(byteArrayOf(3, 4)) }
    }

    @Test fun mixing() {
        val m = Mixer()
        val out = ShortArray(Mixer.SAMPLES)
        val f = ShortArray(Mixer.SAMPLES) { 20000 }
        assertArrayEquals(f, Mixer.decode(Mixer.encode(f)))
        assertNull(Mixer.decode(ByteArray(640)))
        m.push("a", f)
        assertFalse(m.mix(out))
        m.push("a", f); m.push("b", f); m.push("b", f)
        assertTrue(m.mix(out))
        assertEquals(32767, out[0].toInt())
        repeat(20) { m.push("a", f) }
        var n = 0
        while (m.mix(out)) n++
        assertTrue("$n", n <= 6)
        assertTrue(Mixer.loud(ShortArray(320) { 3000 }) && !Mixer.loud(ShortArray(320) { 10 }))
    }

    private fun msg(id: String, sending: Sending? = null) = Message(id, "a", "n", id, 0, false, false, null, sending)

    @Test fun feeds() {
        fun ids(f: Feed) = f.lines.joinToString("") { it.id }
        var f = combine(Feed(), listOf("c", "d").associateWith { msg(it) }, listOf("c", "d"), false, true)
        assertEquals("cd", ids(f))
        f = combine(f, listOf("a", "b").associateWith { msg(it) }, listOf("a", "b"), true, false)
        assertEquals("abcd", ids(f))
        f = f.copy(lines = f.lines + msg("e", Sending.Waiting))
        f = combine(f, mapOf("e" to msg("e")), listOf("d", "e"), false, true)
        assertEquals("older lines stay, the sent one is not doubled", "abcde", ids(f))
        assertTrue(f.lines.all { it.sending == null } && !f.more)
        f = combine(f, listOf("x", "y").associateWith { msg(it) }, listOf("x", "y"), false, true)
        assertEquals("a gap is never hidden", "xy", ids(f))
        assertTrue(f.more)
    }

    @Test fun oldPairProof() {
        val a = Link.oldPair(ByteArray(32) { 1 }, true, ByteArray(64) { 2 }, ByteArray(32) { 3 }, ByteArray(32) { 4 })
        assertEquals("ff114c51c3af00e1fcc4816d5e09e30cb4fac8b62ddca55a2447c9adbc88fa50", a.hex())
    }
}

class AccessTest {
    @org.junit.Test fun controlKeepsLongNumbers() {
        val serial = "17446744073709551615"
        org.junit.Assert.assertEquals(Control.Access(serial), Control.read(Control.packet("{\"Access\":$serial}")))
        org.junit.Assert.assertEquals(Control.Access(null), Control.read(Control.packet("{\"Access\":null}")))
    }
}

class EmojiTest {
    @org.junit.Test fun findsKnownNames() {
        val known = setOf("cat", "ok")
        fun names(s: String) = Emoji.find(s) { it in known }.map { it.second }
        org.junit.Assert.assertEquals(listOf("cat", "cat", "ok"), names("hi :cat: at 10:30:cat::ok:"))
        org.junit.Assert.assertEquals(listOf("cat"), names(":dog:cat:"))
        org.junit.Assert.assertEquals("party_cat_2", Emoji.tidy("Party--Cat (2)"))
    }
    @org.junit.Test fun hintsFollowTheCursor() {
        val all = listOf("cat", "party_cat", "ok").map { Emoji(it, "", java.io.File(it)) }
        org.junit.Assert.assertEquals(listOf("cat", "party_cat"), Emoji.hints("hi :ca", all)?.second?.map { it.name })
        org.junit.Assert.assertNull(Emoji.hints("at 10:3", all))
        org.junit.Assert.assertNull(Emoji.hints("hi :", all))
    }

    @Test fun updatesAreExactlyWhatWasAnnounced() {
        val data = ByteArray(200_000) { (it * 7).toByte() }
        val sum = java.security.MessageDigest.getInstance("SHA-256").digest(data).hex()
        val text = """{"version":"0.17.1","code":20,"size":${data.size},"sha256":"${sum.uppercase()}"}"""
        val n = Newer.parse(text)!!
        assertEquals(20L, n.code)
        for (bad in listOf("", "[]", "{}", text.replace("0.17.1", "../x"), text.replace("20,", "-1,"), text.replace("${data.size}", "999999999999"), text.replace(sum.uppercase(), "00")))
            assertNull(bad, Newer.parse(bad))
        val to = java.io.File.createTempFile("sandio", null)
        try {
            var seen = 0
            copyChecked(data.inputStream(), to, n) { seen = it }
            assertEquals(100, seen)
            assertArrayEquals(data, to.readBytes())
            for (bad in listOf(data.copyOf(data.size - 1), data + 1, data.copyOf().also { it[5] = 0 }))
                assertTrue(runCatching { copyChecked(bad.inputStream(), to, n) {} }.isFailure)
        } finally { to.delete() }
        assertEquals(listOf("Better calls", "Faster"), notesOf("Better calls\r\n\n  \u0007Faster\n"))
    }
}
