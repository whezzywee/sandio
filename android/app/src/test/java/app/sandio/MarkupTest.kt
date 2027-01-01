package app.sandio

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkupTest {
    private fun words(b: Markup.Block): String {
        fun one(i: Markup.Item): String = when (i) {
            is Markup.Words -> i.runs.joinToString("") { it.text }
            is Markup.Line -> i.items.joinToString("", transform = ::one)
            is Markup.Block -> "[" + i.items.joinToString("", transform = ::one) + "]"
        }
        return b.items.joinToString("", transform = ::one)
    }
    private fun first(b: Markup.Block) = b.items.firstNotNullOf { it as? Markup.Block }

    /** The same pages and answers as in src/markup.rs. */
    @Test fun pagesWithMistakesStillShow() {
        for ((html, want) in listOf(
            "<p>Hi <b>there</b>,  you</p>" to "[Hi there, you]",
            "<p>one<p>two" to "[one][two]",
            "a < b & c &amp; d &#9829; &nope;" to "a < b & c & d ♥ &nope;",
            "<div><b>open</div>after" to "[open]after",
            "</div>x</p>" to "x",
            "<script>alert(1)</script><p onclick='x()'>ok</p>" to "[ok]",
            "<ul><li>a<li>b</ul><ol><li>c</ol>" to "[[•  a][•  b]][[1.  c]]",
            "<marquee>wow</marquee> <blink>hey</blink>" to "wow hey",
            "one<br>two<br/>three" to "one\ntwo\nthree",
            "<span style='background:red'>A</span> and B" to "[A] and B",
            "<img src=http://x/y.png>text<iframe src=x></iframe>" to "text",
            "<a title='a > b' href=x>link</a>" to "link",
            "<p" to "", "" to ""
        )) assertEquals(html, want, words(Markup.parse(html, "").body))
    }
    @Test fun stylesComeFromEverySide() {
        val p = Markup.parse(
            "<style>.a{color:red}</style><div class='a b' id=c><p>x</p></div>",
            """:root{--hot:#f2a} .b{color:var(--hot);padding:4px 1em;padding-bottom:9px;margin-left:auto} #c p, h9:hover{color:hsl(120,100%,50%);font-size:2em}
             @media(x){p{color:blue}} @keyframes y{from{top:0}to{top:1px}} .name{color:gold} .a{position:fixed}"""
        )
        val div = first(p.body)
        assertEquals(listOf(4f, 14f, 9f, 14f), div.frame.pad)
        val font = (first(div).items[0] as Markup.Words).runs[0].font
        assertEquals(0x00ff00ffL to 28f, font.color to font.size)
        assertEquals(0xffd700ffL, p.name.font.color)
        assertEquals(listOf("h9:hover", "@media(x)", "@keyframes", "position: fixed"), p.skipped)
    }
    @Test fun colorsAndGradients() {
        for ((s, want) in listOf(
            "#abc" to 0xaabbccffL, "#abcd" to 0xaabbccddL, "#102030" to 0x102030ffL, "RGB(255, 0, 10)" to 0xff000affL,
            "rgba(255 0 10 / 50%)" to 0xff000a80L, "hsl(0, 100%, 50%)" to 0xff0000ffL, "rebeccapurple" to 0x663399ffL,
            "#12" to null, "url(x)" to null, "rgb(nan,0,0)" to null
        )) assertEquals(s, want, Markup.color(s))
        val (a, b, c) = listOf(0xff0000ffL, 0x00ff00ffL, 0x0000ffffL)
        assertEquals(Markup.Linear(180f, listOf(0f to a, 1f to b)), Markup.fill("linear-gradient(red, lime)"))
        assertEquals(Markup.Linear(90f, listOf(0f to a, 0.3f to b, 1f to c)), Markup.fill("linear-gradient(to right, red, lime 30%, blue)"))
        assertEquals(Markup.Radial(listOf(0f to a, 1f to c)), Markup.fill("radial-gradient(circle at top, red, blue)"))
        assertNull(Markup.fill("url(https://x.org/a.png)"))
        assertEquals(Markup.Plain(a), Markup.fill("url(x) no-repeat red"))
    }
    @Test fun nothingMakesItFallOver() {
        assertTrue(Markup.parse("<div>".repeat(1600), "").skipped.any { "long" in it })
        Markup.parse("<b>x".repeat(1000), "*{font-size:200%;padding:9999px;margin:-5px;width:NaNpx}")
        Markup.parse("x".repeat(9000), "")
        // Cut at every place of a page with a bit of everything.
        val html = "<p class=\"é\" style='color:rgb(1,2,3)'>ü&#x1F600;<br/>&am<b>ß</b><!-- ☆ --></p>"
        val css = "/* ☆ */p>b,.é{background:linear-gradient(45deg,#fff,rgb(1,2,3) 20%);border:1px solid var(--ü,red)}@x;"
        for (s in listOf(html, css)) for (i in s.indices) {
            Markup.parse(html.take(i), css.take(i))
            Markup.parse(s.drop(i), s.take(i))
            Markup.parse(s.take(i), s.drop(i))
        }
        for (v in listOf("(", ")", "var(", "var(--x", "linear-gradient(", "linear-gradient()", "1", "-", "%", "é", ""))
            for (k in listOf("color", "background", "padding", "margin", "border", "font-size", "flex", "gap", "box-shadow",
                "grid-template-columns", "border-radius", "font-family", "animation", "line-height", "height", "margin-left", "font-weight"))
                Markup.parse("<p>x", "p{$k:$v}")
    }
    @Test fun wordsBecomeAPageAndComeBack() {
        for ((i, words) in listOf("Hi & <b>\n\nsecond line", "", "é ☆").withIndex()) {
            val (html, css) = Markup.simple(words, i + 3)
            assertEquals(words to i + 3, Markup.plain(html, css))
            val page = Markup.parse(html, css)
            assertEquals(emptyList<String>(), page.skipped)
            assertEquals(words.isEmpty(), page.empty)
        }
        assertNull(Markup.plain("<p>own</p>", ""))
        assertEquals("" to 0, Markup.plain("", ""))
        for ((name, h, s) in Markup.SAMPLES) assertEquals(name, emptyList<String>(), Markup.parse(h, s).skipped)
    }
    @Test fun findsMentions() {
        val names = listOf("Sam" to true, "Sam Lee" to false, "" to false)
        assertEquals(listOf(0..3 to true, 10..17 to false), mentions("@Sam, ask @Sam Lee or @Samuel @", names))
        assertEquals("a".repeat(80), brief("  a\u202e" + "a".repeat(90)))
    }
}
