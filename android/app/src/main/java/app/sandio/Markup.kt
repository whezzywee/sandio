package app.sandio

import kotlin.math.max
import kotlin.math.min

/**
 * Profile pages: a small reader of HTML and CSS that forgives mistakes and leaves out what it doesn't know.
 * Pages come from other people, so there are no scripts, no links, no network and hard limits on everything.
 * The PC has the same one, see src/markup.rs.
 */
object Markup {
    const val LIMIT = 8192
    private const val NODES = 400
    private const val DEPTH = 16
    private const val BASE = 14f

    /** Colors are red, green, blue and opacity. */
    sealed interface Fill
    data class Plain(val color: Long) : Fill
    /** The angle and the colors with their places from 0 to 1. */
    data class Linear(val angle: Float, val stops: List<Pair<Float, Long>>) : Fill
    data class Radial(val stops: List<Pair<Float, Long>>) : Fill
    sealed interface Len
    data class Px(val n: Float) : Len
    data class Part(val n: Float) : Len
    enum class Flow { Column, Row, Wrap, Grid }
    enum class Place { Start, Center, End, Between, Stretch }
    enum class Motion { Drift, Pulse, Blink }
    enum class Shown { Inline, Boxed, Block, None }
    enum class Case { Normal, Upper, Lower, Title }
    data class Shadow(val x: Float, val y: Float, val blur: Float, val color: Long)
    private val NONE = listOf(0f, 0f, 0f, 0f)

    /** Everything about a box. Sides are in the order of CSS: top, right, bottom, left. */
    data class Frame(
        var bg: Fill? = null, var pad: List<Float> = NONE, var margin: List<Float> = NONE,
        /** Margins on the left and the right that take what is left. */
        var autoLeft: Boolean = false, var autoRight: Boolean = false,
        var edge: List<Float> = NONE, var edgeColor: Long? = null, var round: Float = 0f,
        var width: Len? = null, var most: Len? = null, var height: Float? = null, var least: Float? = null,
        var flow: Flow = Flow.Column, var columns: Int = 1, var gap: Float? = null,
        var justify: Place? = null, var align: Place? = null, var grow: Boolean? = null,
        var opacity: Float? = null, var shadow: Shadow? = null, var motion: Motion? = null, var shown: Shown? = null
    ) {
        /** Takes a place of its own instead of standing between words. */
        val stands get() = shown == Shown.Block
    }
    /** How text looks. Passes on to everything inside. */
    data class Font(
        var color: Long? = null, var back: Long? = null, var size: Float = BASE, var bold: Boolean = false, var italic: Boolean = false,
        var under: Boolean = false, var strike: Boolean = false, var family: String? = null, var place: Place = Place.Start,
        var line: Float = 1.4f, var case: Case = Case.Normal, var keep: Boolean = false
    )
    data class Run(var text: String, val font: Font)
    sealed interface Item
    data class Words(val runs: MutableList<Run>) : Item
    /** Words and little boxes, side by side. */
    data class Line(val items: List<Item>, val place: Place) : Item
    data class Block(val frame: Frame = Frame(), val items: List<Item> = emptyList()) : Item
    data class Style(val frame: Frame = Frame(), val font: Font = Font())
    data class Page(
        val body: Block = Block(), val profile: Style = Style(), val name: Style = Style(Frame(), Font(size = 24f, bold = true, line = 1.25f)),
        val avatar: Frame = Frame(), val status: Style = Style(Frame(), Font(size = 13.5f)),
        /** What this reader left out, for the person who writes the page. */
        val skipped: List<String> = emptyList()
    ) {
        val empty get() = body.items.isEmpty()
    }
    private val FONTS = listOf("Georgia", "Tahoma", "Consolas", "Arial", "Verdana", "Impact", "Comic Sans MS", "Segoe UI",
        "Courier New", "Trebuchet MS", "Times New Roman", "Segoe Script", "Segoe Print")

    // HTML

    private class Element(val tag: String) {
        var classes = emptyList<String>()
        var id = ""
        var style = ""
        var color = ""
        var align = ""
        /** Texts and elements. */
        val children = ArrayList<Any>()
    }
    private val VOID = setOf("br", "hr", "img", "input", "meta", "link", "source", "wbr")
    private val INLINE = setOf("span", "b", "strong", "i", "em", "small", "u", "s", "del", "mark", "code", "a", "font", "kbd",
        "sub", "sup", "big", "label", "button", "q")
    private val BLOCKS = setOf("body", "div", "p", "section", "header", "footer", "article", "aside", "main", "nav", "figure",
        "figcaption", "center", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "pre", "table", "tbody",
        "thead", "tr", "td", "th", "dl", "dt", "dd", "hr")
    private val RAW = setOf("script", "style", "title", "iframe", "object", "svg", "video", "audio", "canvas", "template",
        "noscript", "select", "textarea")
    private val ENTITIES = mapOf("amp" to "&", "lt" to "<", "gt" to ">", "quot" to "\"", "apos" to "'", "nbsp" to "\u00a0",
        "copy" to "©", "reg" to "®", "trade" to "™", "hearts" to "♥", "star" to "☆", "starf" to "★", "bull" to "•",
        "middot" to "·", "mdash" to "—", "ndash" to "–", "hellip" to "…", "rarr" to "→", "larr" to "←", "times" to "×", "deg" to "°")

    private fun entities(s: String): String {
        val out = StringBuilder(s.length)
        var i = 0
        while (i < s.length) {
            if (s[i] != '&') { out.append(s[i++]); continue }
            val end = s.indexOf(';', i).takeIf { it in i + 1..i + 11 }
            val name = end?.let { s.substring(i + 1, it) }
            val c = name?.let { ENTITIES[it] ?: code(it) }
            if (c == null) { out.append('&'); i++ } else { out.append(c); i = end + 1 }
        }
        return out.toString()
    }
    private fun code(name: String): String? {
        if (!name.startsWith("#")) return null
        val n = if (name.length > 1 && name[1] in "xX") name.substring(2).toIntOrNull(16) else name.substring(1).toIntOrNull()
        return n?.takeIf { it in 0..0x10ffff && it !in 0xd800..0xdfff && !Character.isISOControl(it) }?.let { String(Character.toChars(it)) }
    }
    /** From what is between < and >. */
    private fun tag(inside: String): Element {
        val s = inside.trimEnd('/').trim()
        val n = s.indexOfFirst(Char::isWhitespace).let { if (it < 0) s.length else it }
        val e = Element(s.substring(0, n).lowercase())
        var rest = s.substring(n).trimStart()
        while (rest.isNotEmpty()) {
            val k = rest.indexOfFirst { it == '=' || it.isWhitespace() }.let { if (it < 0) rest.length else it }
            val name = rest.substring(0, k).lowercase()
            rest = rest.substring(k).trimStart()
            var value = ""
            if (rest.startsWith("=")) {
                val r = rest.substring(1).trimStart()
                val q = r.firstOrNull()?.takeIf { it == '"' || it == '\'' }
                if (q != null) {
                    val end = r.indexOf(q, 1).let { if (it < 0) r.length else it }
                    value = r.substring(1, end)
                    rest = r.drop(end + 1).trimStart()
                } else {
                    val end = r.indexOfFirst(Char::isWhitespace).let { if (it < 0) r.length else it }
                    value = r.substring(0, end)
                    rest = r.substring(end).trimStart()
                }
            } else if (k == 0) break
            value = entities(value)
            when (name) {
                "class" -> e.classes = value.split(Regex("\\s+")).filter { it.isNotEmpty() }
                "id" -> e.id = value
                "style" -> e.style = value
                "color" -> e.color = value
                "align" -> e.align = value
            }
        }
        return e
    }
    private fun skip(list: MutableList<String>, what: String) { if (list.size < 12 && what !in list) list.add(what) }

    /** The page as a tree, and the CSS that was in its style tags. */
    private fun html(source: String, skipped: MutableList<String>): Pair<Element, String> {
        val css = StringBuilder()
        val open = ArrayList<Element>().apply { add(Element("body")) }
        var count = 0
        var at = 0
        fun close() { val e = open.removeAt(open.size - 1); open.last().children.add(e) }
        while (at < source.length) {
            if (source[at] != '<') {
                val end = source.indexOf('<', at).let { if (it < 0) source.length else it }
                open.last().children.add(entities(source.substring(at, end)))
                at = end
                continue
            }
            if (source.startsWith("<!--", at)) {
                val end = source.indexOf("-->", at + 4)
                if (end < 0) break
                at = end + 3
                continue
            }
            val next = source.getOrElse(at + 1) { ' ' }
            if (!(next in 'a'..'z' || next in 'A'..'Z' || next in "/!?")) {
                // Like in "1 < 2".
                open.last().children.add("<")
                at++
                continue
            }
            // A > inside quotes doesn't end the tag.
            var quote: Char? = null
            var end = at + 1
            while (end < source.length) {
                val c = source[end]
                if (quote == null) {
                    if (c == '>') break
                    if ((c == '"' || c == '\'') && next != '/') quote = c
                } else if (c == quote) quote = null
                end++
            }
            if (end >= source.length) break
            val inside = source.substring(at + 1, end)
            at = end + 1
            if (next == '!' || next == '?') continue
            if (next == '/') {
                val name = inside.substring(1).trim().lowercase()
                val n = open.indexOfLast { it.tag == name }
                if (n > 0) while (open.size > n) close()
                continue
            }
            val e = tag(inside)
            val name = e.tag
            if (name in RAW) {
                val stop = source.indexOf("</$name", at, true).let { if (it < 0) source.length else it }
                if (name == "style") css.append(source, at, stop).append('\n') else if (name != "title") skip(skipped, "<$name>")
                at = source.indexOf('>', stop).let { if (it < 0) source.length else it + 1 }
                continue
            }
            when (name) {
                "html", "head", "meta", "link", "wbr" -> continue
                "body" -> { open[0].classes = e.classes; open[0].id = e.id; open[0].style = e.style; continue }
                "img", "input", "source" -> { skip(skipped, "<$name>"); continue }
            }
            // These end by themselves when the next one starts.
            val ends = when {
                name == "li" -> listOf("li")
                name == "dt" || name == "dd" -> listOf("dt", "dd")
                name == "tr" -> listOf("tr")
                name == "td" || name == "th" -> listOf("td", "th")
                name in BLOCKS -> listOf("p")
                else -> emptyList()
            }
            if (open.last().tag in ends && open.size > 1) close()
            count++
            if (count > NODES) { skip(skipped, "the end of this long page"); break }
            if (name in VOID) open.last().children.add(e) else if (open.size < DEPTH) open.add(e)
        }
        while (open.size > 1) close()
        return open[0] to css.toString()
    }

    // CSS

    private class Simple(val tag: String, val classes: List<String>, val id: String) {
        fun fits(n: Name) = (tag.isEmpty() || tag == n.tag) && (id.isEmpty() || id == n.id) && n.classes.containsAll(classes)
        companion object {
            fun read(selector: String): Simple? {
                val s = if (selector == ":root" || selector == "html") "body" else selector
                fun ok(c: Char) = c.isLetterOrDigit() || c == '-' || c == '_'
                var at = if (s.startsWith("*")) 1 else s.indexOfFirst { !ok(it) }.let { if (it < 0) s.length else it }
                val tag = if (s.startsWith("*")) "" else s.substring(0, at).lowercase()
                val classes = ArrayList<String>()
                var id = ""
                while (at < s.length) {
                    val kind = s[at++]
                    val from = at
                    while (at < s.length && ok(s[at])) at++
                    if (at == from) return null
                    when (kind) { '.' -> classes.add(s.substring(from, at)); '#' -> id = s.substring(from, at); else -> return null }
                }
                return Simple(tag, classes, id)
            }
        }
    }
    private class Name(val tag: String, val classes: List<String>, val id: String)
    /** The last one of the path is the element itself, those before it are around it. */
    private class Rule(val path: List<Simple>, val declarations: List<Pair<String, String>>) {
        val weight = path.count { it.id.isNotEmpty() } * 1_000_000 + path.sumOf { it.classes.size } * 1000 + path.count { it.tag.isNotEmpty() }
    }
    /** Splits at some letters, but not inside brackets. */
    private fun split(s: String, at: (Char) -> Boolean): List<String> {
        val out = ArrayList<String>()
        var depth = 0
        var from = 0
        for (i in s.indices) {
            val c = s[i]
            if (c == '(') depth++ else if (c == ')') depth--
            if (depth <= 0 && at(c)) { out.add(s.substring(from, i)); from = i + 1 }
        }
        out.add(s.substring(from))
        return out.map { it.trim() }.filter { it.isNotEmpty() }
    }
    private fun words(s: String) = split(s, Char::isWhitespace)
    private fun declarations(s: String) = split(s) { it == ';' }.mapNotNull { part ->
        val at = part.indexOf(':')
        if (at < 0) return@mapNotNull null
        val k = part.substring(0, at).trim()
        (if (k.startsWith("--")) k else k.lowercase()) to part.substring(at + 1).trim().removeSuffix("!important").removeSuffix("! important").trim()
    }
    private fun css(source: String, skipped: MutableList<String>): List<Rule> {
        val s = source.replace(Regex("/\\*.*?(\\*/|$)", RegexOption.DOT_MATCHES_ALL), "")
        val rules = ArrayList<Rule>()
        var at = 0
        while (true) {
            val brace = s.indexOfAny(charArrayOf('{', ';'), at)
            if (brace < 0) break
            val head = s.substring(at, brace).trim()
            val word = head.split(Regex("\\s+")).first()
            if (s[brace] == ';') {
                // Like @import.
                if (head.startsWith("@")) skip(skipped, word)
                at = brace + 1
                continue
            }
            var depth = 0
            var end = brace
            while (end < s.length) {
                if (s[end] == '{') depth++ else if (s[end] == '}') depth--
                if (depth == 0) break
                end++
            }
            val inside = s.substring(brace + 1, max(end, brace + 1).coerceAtMost(s.length))
            at = min(end + 1, s.length)
            if (head.startsWith("@")) { skip(skipped, word); continue }
            val list = declarations(inside)
            for (selector in head.split(',')) {
                val path = selector.replace('>', ' ').split(Regex("\\s+")).filter { it.isNotEmpty() }.map { Simple.read(it) }
                if (path.isEmpty() || path.any { it == null }) { skip(skipped, selector.trim()); continue }
                if (rules.size >= 300) break
                rules.add(Rule(path.filterNotNull(), list))
            }
        }
        // Keeps the order of the page for those that weigh the same.
        return rules.sortedBy { it.weight }
    }

    private val NAMED = ("aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray 808080 grey 808080 green 008000 greenyellow adff2f honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff lightgray d3d3d3 lightgreen 90ee90 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32").split(' ').chunked(2).associate { it[0] to (it[1].toLong(16) shl 8 or 255) }

    private fun number(s: String): Float? = s.takeIf { it.matches(Regex("[+-]?(\\d+\\.?\\d*|\\.\\d+)")) }?.toFloatOrNull()?.takeIf { it.isFinite() }

    fun color(text: String): Long? {
        val s = text.trim().lowercase()
        if (s.startsWith("#")) {
            val hex = s.substring(1)
            if (hex.isEmpty() || hex.length > 8 || hex.any { it !in '0'..'9' && it !in 'a'..'f' }) return null
            val wide = hex.map { "$it$it" }.joinToString("")
            return when (hex.length) {
                3 -> wide.toLong(16) shl 8 or 255
                4 -> wide.toLong(16)
                6 -> hex.toLong(16) shl 8 or 255
                8 -> hex.toLong(16)
                else -> null
            }
        }
        if (s == "transparent") return 0
        val bracket = s.indexOf('(')
        if (bracket < 0 || !s.endsWith(")")) return NAMED[s]
        val v = s.substring(bracket + 1, s.length - 1).split(',', '/', ' ', '\t', '\n').filter { it.isNotEmpty() }
        if (v.size !in 3..4) return null
        // A number, or a percentage of something.
        fun n(s: String, of: Float) = if (s.endsWith("%")) number(s.dropLast(1))?.let { it * of / 100 } else number(s.removeSuffix("deg"))
        val a = if (v.size > 3) (n(v[3], 1f) ?: return null).coerceIn(0f, 1f) else 1f
        val (r, g, b) = when (s.substring(0, bracket)) {
            "rgb", "rgba" -> listOf(n(v[0], 255f) ?: return null, n(v[1], 255f) ?: return null, n(v[2], 255f) ?: return null)
            "hsl", "hsla" -> {
                val h = (n(v[0], 360f) ?: return null).mod(360f) / 30
                fun share(s: String) = number(s.trimEnd('%'))?.let { (it / 100).coerceIn(0f, 1f) }
                val sat = share(v[1]) ?: return null
                val l = share(v[2]) ?: return null
                fun at(i: Float): Float {
                    val k = (i + h) % 12
                    return 255 * (l - sat * min(l, 1 - l) * min(k - 3, 9 - k).coerceIn(-1f, 1f))
                }
                listOf(at(0f), at(8f), at(4f))
            }
            else -> return null
        }
        fun byte(f: Float) = Math.round(f).coerceIn(0, 255).toLong()
        return byte(r) shl 24 or (byte(g) shl 16) or (byte(b) shl 8) or byte(a * 255)
    }
    private fun len(text: String, em: Float): Len? {
        val s = text.trim()
        val n = s.indexOfFirst { it !in '0'..'9' && it !in ".-+" }.let { if (it < 0) s.length else it }
        val v = number(s.substring(0, n)) ?: return null
        return when (s.substring(n)) {
            "", "px" -> Px(v)
            "em" -> Px(v * em)
            "rem" -> Px(v * BASE)
            "pt" -> Px(v * 4 / 3)
            "%", "vw" -> Part(v / 100)
            else -> null
        }
    }
    private fun px(s: String, em: Float, most: Float): Float? = when (val l = len(s, em)) {
        is Px -> l.n.coerceIn(0f, most)
        is Part -> (l.n * 300).coerceIn(0f, most)
        null -> null
    }
    fun fill(text: String): Fill? {
        val first = split(text) { it == ',' }.firstOrNull() ?: return null
        (color(text) ?: color(first))?.let { return Plain(it) }
        // A gradient, maybe with more words around it.
        val radial = "radial-gradient(" in text
        val at = text.indexOf("linear-gradient(").let { if (it < 0) text.indexOf("radial-gradient(") else it }
        if (at < 0) return words(text).firstNotNullOfOrNull(::color)?.let(::Plain)
        val s = text.substring(at + 16)
        var depth = 1
        val end = s.indexOfFirst { if (it == '(') depth++ else if (it == ')') depth--; depth == 0 }
        if (end < 0) return null
        var parts = split(s.substring(0, end)) { it == ',' }
        fun stop(p: String): Pair<Float?, Long>? {
            val w = words(p)
            val c = color(w.firstOrNull() ?: return null) ?: return null
            return (w.getOrNull(1)?.let { len(it, BASE) } as? Part)?.n?.coerceIn(0f, 1f) to c
        }
        var angle = 180f
        val way = parts.firstOrNull()
        if (way != null && stop(way) == null) {
            if (way.endsWith("deg")) angle = (number(way.dropLast(3).trim()) ?: return null).mod(360f)
            else if (way.endsWith("turn")) angle = ((number(way.dropLast(4).trim()) ?: return null) * 360).mod(360f)
            else if (way.startsWith("to ")) {
                val to = way.substring(3).split(' ')
                angle = when {
                    "top" in to -> if ("right" in to) 45f else if ("left" in to) 315f else 0f
                    "bottom" in to -> if ("right" in to) 135f else if ("left" in to) 225f else 180f
                    "right" in to -> 90f
                    "left" in to -> 270f
                    else -> 180f
                }
            }
            parts = parts.drop(1)
        }
        val found = parts.mapNotNull(::stop).take(8)
        if (found.size < 2) return found.firstOrNull()?.let { Plain(it.second) }
        var last = 0f
        val stops = found.mapIndexed { i, (place, c) ->
            last = max(place ?: (i / (found.size - 1f)), last)
            last to c
        }
        return if (radial) Radial(stops) else Linear(angle, stops)
    }
    /** One to four values, as for padding. */
    private fun sides(s: String, em: Float, most: Float): List<Float>? {
        val v = s.split(Regex("\\s+")).filter { it.isNotEmpty() }.map { px(it, em, most) ?: return null }
        return when (v.size) {
            1 -> listOf(v[0], v[0], v[0], v[0])
            2 -> listOf(v[0], v[1], v[0], v[1])
            3 -> listOf(v[0], v[1], v[2], v[1])
            4 -> v
            else -> null
        }
    }
    private val SIDES = listOf("top", "right", "bottom", "left")
    private fun place(w: String) = when (w) {
        "start", "left", "flex-start", "normal", "baseline", "justify" -> Place.Start
        "center" -> Place.Center
        "end", "right", "flex-end" -> Place.End
        "space-between", "space-around", "space-evenly" -> Place.Between
        "stretch" -> Place.Stretch
        else -> null
    }

    /** False when it is not known here. */
    private fun apply(k: String, v: String, f: Frame, t: Font): Boolean {
        val em = t.size
        val w = v.lowercase()
        when (k) {
            "color" -> t.color = color(v) ?: return false
            "background", "background-color", "background-image" -> f.bg = if (w == "none") null else fill(v) ?: return false
            "opacity" -> f.opacity = (number(v) ?: return false).coerceIn(0f, 1f)
            "padding" -> f.pad = sides(v, em, 48f) ?: return false
            "margin" -> {
                val parts = w.split(Regex("\\s+"))
                f.autoLeft = parts.getOrNull(when (parts.size) { 1 -> 0; 2, 3 -> 1; else -> 3 }) == "auto"
                f.autoRight = parts.getOrNull(if (parts.size == 1) 0 else 1) == "auto"
                f.margin = sides(w.replace("auto", "0"), em, 48f) ?: return false
            }
            "border", "border-top", "border-right", "border-bottom", "border-left" -> {
                var width = 2f
                for (p in words(v)) when (p) {
                    "none", "hidden" -> width = 0f
                    "thin" -> width = 1f
                    "medium" -> width = 3f
                    "thick" -> width = 5f
                    else -> color(p)?.let { f.edgeColor = it } ?: px(p, em, 10f)?.let { width = it }
                }
                val side = SIDES.indexOfFirst { k.endsWith(it) }
                f.edge = List(4) { if (side < 0 || it == side) width else f.edge[it] }
            }
            "border-width" -> f.edge = sides(v, em, 10f) ?: return false
            "border-color" -> f.edgeColor = color(words(v).firstOrNull() ?: return false) ?: return false
            "border-style" -> if (w == "none") f.edge = NONE else if (f.edge == NONE) f.edge = listOf(2f, 2f, 2f, 2f)
            "border-radius" -> f.round = when (val l = len(v.split('/', ' ')[0], em) ?: return false) {
                is Px -> l.n.coerceIn(0f, 200f)
                is Part -> (l.n * 200).coerceIn(0f, 200f)
            }
            "box-shadow" -> {
                if (w == "none") { f.shadow = null; return true }
                val at = ArrayList<Float>()
                var c = 0x66L
                for (p in words(split(v) { it == ',' }.firstOrNull() ?: return false)) {
                    val l = len(p, em)
                    if (l is Px) at.add(l.n.coerceIn(-40f, 60f)) else color(p)?.let { c = it }
                }
                if (at.size < 2) return false
                f.shadow = Shadow(at[0], at[1], max(0f, at.getOrElse(2) { 0f }), c)
            }
            "width", "max-width" -> {
                val n = if (w in setOf("auto", "none", "fit-content", "max-content")) null else when (val l = len(v, em) ?: return false) {
                    is Px -> Px(l.n.coerceIn(0f, 1000f))
                    is Part -> Part(l.n.coerceIn(0f, 1f))
                }
                if (k == "width") f.width = n else f.most = n
            }
            "height", "min-height" -> {
                val l = len(v, em)
                val n = if (l is Px) l.n.coerceIn(0f, 600f) else if (w == "auto" || w.endsWith("%") || w.endsWith("vh")) null else return false
                if (k == "height") f.height = n else f.least = n
            }
            "display" -> when (w) {
                "flex", "inline-flex" -> { if (f.flow != Flow.Wrap) f.flow = Flow.Row; if (w != "flex") f.shown = Shown.Boxed }
                "grid", "inline-grid" -> if (f.flow != Flow.Grid) { f.flow = Flow.Grid; f.columns = 1 }
                "block", "list-item" -> { f.flow = Flow.Column; f.shown = Shown.Block }
                "inline-block" -> f.shown = Shown.Boxed
                "inline" -> f.shown = Shown.Inline
                "none" -> f.shown = Shown.None
                else -> return false
            }
            "flex-direction" -> when (w) {
                "column", "column-reverse" -> f.flow = Flow.Column
                "row", "row-reverse" -> if (f.flow != Flow.Wrap) f.flow = Flow.Row
                else -> return false
            }
            "flex-wrap", "flex-flow" -> if ("wrap" in w && "nowrap" !in w) f.flow = Flow.Wrap
            "grid-template-columns" -> {
                val n = if (w.startsWith("repeat(")) w.substring(7).substringBefore(',').trim().toIntOrNull() ?: 2 else words(w).size
                f.flow = Flow.Grid
                f.columns = n.coerceIn(1, 6)
            }
            "gap", "grid-gap", "row-gap", "column-gap" -> f.gap = px(v.trim().split(Regex("\\s+"))[0], em, 48f) ?: return false
            "justify-content" -> f.justify = place(w) ?: return false
            "align-items" -> f.align = place(w) ?: return false
            "flex", "flex-grow" -> f.grow = w !in setOf("none", "0", "0 0 auto", "initial") && !w.startsWith("0 ")
            "font-size" -> t.size = when (w) {
                "small", "smaller" -> 12f
                "medium" -> 14f
                "large", "larger" -> 18f
                "x-large" -> 22f
                "xx-large" -> 28f
                else -> when (val l = len(v, em) ?: return false) { is Px -> l.n; is Part -> l.n * em }
            }.coerceIn(9f, 48f)
            "font-weight" -> t.bold = when (w) { "bold", "bolder" -> true; "normal", "lighter" -> false; else -> (w.toUIntOrNull() ?: return false) >= 600u }
            "font-style" -> t.italic = w == "italic" || w == "oblique"
            "font-family" -> t.family = v.split(',').firstNotNullOfOrNull { raw ->
                when (val name = raw.trim().trim('\'', '"').lowercase()) {
                    "serif" -> "serif"
                    "sans-serif", "system-ui" -> "sans-serif"
                    "monospace" -> "monospace"
                    "cursive", "fantasy" -> "cursive"
                    else -> FONTS.firstOrNull { it.equals(name, true) }
                }
            } ?: return false
            "line-height" -> t.line = (number(v) ?: if (w == "normal") 1.4f else when (val l = len(v, em) ?: return false) { is Px -> l.n / em; is Part -> l.n }).coerceIn(0.9f, 3f)
            "text-align" -> t.place = place(w) ?: return false
            "text-decoration", "text-decoration-line" -> { t.under = "underline" in w; t.strike = "line-through" in w }
            "text-transform" -> t.case = when (w) { "uppercase" -> Case.Upper; "lowercase" -> Case.Lower; "capitalize" -> Case.Title; "none" -> Case.Normal; else -> return false }
            "white-space" -> t.keep = w.startsWith("pre") || w == "break-spaces"
            "animation", "animation-name" -> f.motion = when {
                listOf("float", "bounce", "bob", "hover").any { it in w } -> Motion.Drift
                listOf("pulse", "glow", "fade", "breathe").any { it in w } -> Motion.Pulse
                listOf("blink", "flash", "flicker").any { it in w } -> Motion.Blink
                w == "none" -> null
                else -> return false
            }
            // Nothing to see of these here, so nothing to tell about them either.
            "list-style", "list-style-type", "box-sizing", "overflow", "overflow-x", "overflow-y", "cursor", "transition", "font",
            "word-break", "overflow-wrap", "word-wrap" -> {}
            else -> {
                // padding-left and the like.
                val side = SIDES.indexOfFirst { k == "padding-$it" || k == "margin-$it" }
                if (side < 0) return false
                if (k[0] == 'p') { val n = px(v, em, 48f) ?: return false; f.pad = List(4) { if (it == side) n else f.pad[it] } }
                else if (w == "auto") { if (side == 3) f.autoLeft = true else if (side == 1) f.autoRight = true }
                else { val n = px(v, em, 48f) ?: return false; f.margin = List(4) { if (it == side) n else f.margin[it] } }
            }
        }
        return true
    }

    // Both together

    private class Reader(val rules: List<Rule>, val skipped: MutableList<String>) {
        val vars = rules.flatMap { it.declarations }.filter { it.first.startsWith("--") }.toMap()

        /** var(--name, something else) */
        fun value(text: String): String {
            var v = text
            repeat(8) {
                val at = v.indexOf("var(")
                if (at < 0) return v
                var depth = 0
                var end = at
                while (end < v.length) {
                    if (v[end] == '(') depth++ else if (v[end] == ')') { depth--; if (depth == 0) break }
                    end++
                }
                if (end >= v.length) return v
                val inside = v.substring(at + 4, end)
                val new = vars[inside.substringBefore(',').trim()] ?: inside.substringAfter(',', "").trim()
                if (new.length > 1000) return v
                v = v.replaceRange(at, end + 1, new)
            }
            return v
        }
        fun style(around: List<Name>, me: Name, own: String, f: Frame, t: Font) {
            val all = ArrayList<Pair<String, String>>()
            for (r in rules) {
                if (!r.path.last().fits(me)) continue
                var left = r.path.size - 2
                for (a in around.asReversed()) if (left >= 0 && r.path[left].fits(a)) left--
                if (left < 0) all.addAll(r.declarations)
            }
            all.addAll(declarations(own))
            // Sizes in em need the size of the text first.
            for ((k, raw) in all.sortedBy { it.first != "font-size" }) {
                if (k.startsWith("--")) continue
                val v = value(raw)
                if (v.length > 1000 || !apply(k, v, f, t)) skip(skipped, if (v.length > 40) k else "$k: $v")
            }
        }
        /** What it looks like before the page says anything. */
        fun plain(tag: String, f: Frame, t: Font) {
            when (tag) {
                "h1" -> t.size = 24f
                "h2" -> t.size = 19f
                "h3" -> t.size = 16f
                "small", "sub", "sup", "figcaption" -> t.size = max(9f, t.size * 0.86f)
                "big" -> t.size *= 1.2f
                "i", "em" -> t.italic = true
                "u", "a" -> t.under = true
                "s", "del" -> t.strike = true
                "center" -> t.place = Place.Center
                "code", "kbd", "pre" -> { t.family = "monospace"; if (tag == "pre") t.keep = true }
                "mark" -> { t.back = 0xffe066ffL; t.color = 0x1c1c25ffL }
                "blockquote" -> { f.edge = listOf(0f, 0f, 0f, 3f); f.edgeColor = 0xffffff55L; f.pad = listOf(2f, 0f, 2f, 12f) }
                "ul", "ol" -> f.pad = listOf(0f, 0f, 0f, 6f)
                "tr" -> f.flow = Flow.Row
                "button" -> { f.shown = Shown.Boxed; f.bg = Plain(0xffffff24L); f.pad = listOf(6f, 12f, 6f, 12f); f.round = 10f }
                "hr" -> { f.height = 1f; f.bg = Plain(0xffffff33L) }
            }
            if (tag in setOf("b", "strong", "th", "h1", "h2", "h3", "h4", "h5", "h6")) t.bold = true
        }
        fun block(e: Element, around: List<Name>, frame: Frame, font: Font, mark: String?): Block {
            val out = ArrayList<Item>()
            val line = ArrayList<Item>()
            if (mark != null) line.add(Words(mutableListOf(Run(mark, font.copy()))))
            fill(e, around + Name(e.tag, e.classes, e.id), font, frame, out, line)
            flush(line, out, font, frame)
            return Block(frame, out)
        }
        fun fill(e: Element, inside: List<Name>, font: Font, frame: Frame, out: MutableList<Item>, line: MutableList<Item>) {
            var number = 0
            for (c in e.children) {
                if (c is String) { push(line, c, font); continue }
                c as Element
                if (c.tag == "br") { raw(line, "\n", font); continue }
                val f = Frame()
                val t = font.copy()
                plain(c.tag, f, t)
                color(c.color)?.let { t.color = it }
                if (c.align == "center") t.place = Place.Center else if (c.align == "right") t.place = Place.End
                val name = Name(c.tag, c.classes, c.id)
                style(inside, name, c.style, f, t)
                val known = c.tag in INLINE
                val stands = !known && c.tag in BLOCKS
                if (!known && !stands) skip(skipped, "<${c.tag}>")
                val boxed = f.bg != null || f.pad != NONE || f.edge != NONE || f.round > 0 || f.motion != null || f.shadow != null || f.opacity != null
                val shown = f.shown ?: if (stands || f.flow != Flow.Column) Shown.Block else if (boxed) Shown.Boxed else Shown.Inline
                when {
                    shown == Shown.None -> {}
                    shown == Shown.Inline && !boxed -> fill(c, inside + name, t, frame, out, line)
                    shown != Shown.Block -> { f.shown = Shown.Boxed; line.add(block(c, inside, f, t, null)) }
                    else -> {
                        flush(line, out, font, frame)
                        val mark = if (c.tag != "li") null else { number++; if (e.tag == "ol") "$number.  " else "•  " }
                        f.shown = if (known) Shown.Boxed else Shown.Block
                        out.add(block(c, inside, f, t, mark))
                    }
                }
            }
        }
    }
    private fun raw(line: MutableList<Item>, s: String, font: Font) {
        val last = line.lastOrNull()
        if (last is Words) {
            val r = last.runs.lastOrNull()
            if (r != null && r.font == font) r.text += s else last.runs.add(Run(s, font.copy()))
        } else line.add(Words(mutableListOf(Run(s, font.copy()))))
    }
    /** Like in a browser, any amount of space is one space. */
    private fun push(line: MutableList<Item>, s: String, font: Font) {
        if (font.keep) return raw(line, s, font)
        val last = line.lastOrNull()
        var space = last == null || last is Words && last.runs.lastOrNull()?.text?.lastOrNull().let { it == null || it == ' ' || it == '\n' }
        val out = StringBuilder()
        for (c in s) {
            if (c.isWhitespace() && c != '\u00a0') {
                if (!space) out.append(' ')
                space = true
            } else if (!Character.isISOControl(c) && c !in '\u202a'..'\u202e' && c !in '\u2066'..'\u2069') { out.append(c); space = false }
        }
        val text = when (font.case) {
            Case.Normal -> out.toString()
            Case.Upper -> out.toString().uppercase()
            Case.Lower -> out.toString().lowercase()
            Case.Title -> out.toString().split(' ').joinToString(" ") { it.replaceFirstChar(Char::uppercase) }
        }
        if (text.isNotEmpty()) raw(line, text, font)
    }
    /** Ends a line of words and little boxes. */
    private fun flush(line: MutableList<Item>, out: MutableList<Item>, font: Font, frame: Frame) {
        for (item in line) if (item is Words) item.runs.lastOrNull()?.let { if (!it.font.keep) it.text = it.text.trimEnd(' ', '\n') }
        val items = line.filter { it !is Words || it.runs.any { r -> r.text.isNotEmpty() } }
        line.clear()
        // The parts of a row or a grid stay apart.
        if (frame.flow != Flow.Column || items.size == 1 && items[0] is Words) out.addAll(items)
        else if (items.isNotEmpty()) out.add(Line(items, font.place))
    }

    /** Reads any page. Only its size can be wrong. */
    fun parse(source: String, style: String): Page {
        if (source.toByteArray().size + style.toByteArray().size > LIMIT) return Page()
        val skipped = ArrayList<String>()
        val (root, inner) = html(source, skipped)
        val reader = Reader(css("$inner\n$style", skipped), skipped)
        fun part(name: String, font: Font): Style {
            val f = Frame()
            reader.style(emptyList(), Name("", listOf(name), ""), "", f, font)
            return Style(f, font)
        }
        val profile = part("profile", Font())
        val name = part("name", Font(color = profile.font.color, family = profile.font.family, size = 24f, bold = true, line = 1.25f))
        val avatar = part("avatar", Font()).frame
        val status = part("status", Font(size = 13.5f, family = profile.font.family))
        val f = Frame()
        val t = profile.font.copy()
        reader.style(emptyList(), Name("body", root.classes, root.id), root.style, f, t)
        return Page(reader.block(root, emptyList(), f, t, null), profile, name, avatar, status, skipped)
    }

    // Ready pages, the same as on the PC.

    val SAMPLES = listOf(
        Triple("Retro", """<section><h2>About me</h2><p>Building worlds after school.</p></section><div class="shelf"><div class="tile"><b>Listening to</b><p>Dream pop</p></div><div class="tile"><b>Playing</b><p>Co-op</p></div></div>""", ".profile{background:linear-gradient(145deg,#251348,#112f46);border:2px solid #b38df2;border-radius:17px}.name{font-family:Georgia;color:#ffd7f7;font-size:24px}.avatar{border:3px solid #ffbbef;border-radius:48px}body{font-family:Tahoma;color:#ebedff;gap:7px}section{background:#100d27;padding:9px;border-radius:8px}h2{color:#ffb1ef}.shelf{display:flex;gap:7px}.tile{background:#28385e;padding:8px;border-radius:8px}b{color:#93eae9;font-size:12px}"),
        Triple("Neon", """<div class="line"><span class="pill">plays hard</span> <span class="pill b">laughs loud</span> <span class="pill c">always late</span></div><div class="box"><h2>GG everyone</h2><p>Ranked until <b>2 am</b>, coffee until <i>noon</i>.</p></div><p class="foot">made with too little sleep</p>""", ".profile{background:linear-gradient(160deg,#0b0820,#2a0a4a,#0a2a4a)}.name{color:#7df9ff;font-size:26px}.avatar{border:3px solid #ff2fd0;border-radius:48px;box-shadow:0 0 22px #ff2fd0}.line{text-align:center}.pill{background:#ff2fd0;color:#16041f;padding:4px 12px;border-radius:20px;font-weight:bold;font-size:12px}.b{background:#7df9ff}.c{background:#c6ff5e}.box{border:1px solid #7df9ff;border-radius:14px;padding:14px;background:rgba(125,249,255,.07)}h2{color:#c6ff5e;text-align:center}.foot{text-align:center;color:#a99cd8;font-size:12px}"),
        Triple("Cozy", """<blockquote>Rain outside, lights low, everyone on one channel.</blockquote><div class="grid"><div class="card"><small>Reading</small><p>Old comics</p></div><div class="card"><small>Drinking</small><p>Hot cocoa</p></div><div class="card"><small>Playing</small><p>Farm games</p></div><div class="card"><small>Mood</small><p>Sleepy</p></div></div>""", ".profile{background:linear-gradient(170deg,#4a2c2a,#2b1d1a)}.name{color:#ffe0b5;font-family:Georgia}.avatar{border:4px solid #ffcf8f;border-radius:48px}body{color:#ffeedd}blockquote{border-left:3px solid #ffb26b;padding:4px 12px;font-family:Georgia;font-style:italic;font-size:16px}.grid{display:grid;grid-template-columns:1fr 1fr;gap:8px}.card{background:#5c3a33;padding:10px;border-radius:12px}small{color:#ffbf86}"),
        Triple("Mint", """<h1>Player two</h1><p>Always up for a game.</p><small>Available to play</small>""", ".profile{background:linear-gradient(165deg,#0d3b36,#0c1f24)}.name{color:#8ff7d0}body{background:#103232;padding:14px;border-radius:16px}h1{color:#74f1c0}small{color:#9fc7c1;font-style:italic}"),
        Triple("Empty", """""", "")
    )
    /** The colors of the simple editor: two for the card, the name, the ring and the box. */
    val COLORS = listOf(
        listOf("#3b2a5e", "#1b1830", "#ffd9c2", "#ffab6e", "#2c2346"),
        listOf("#0d4a5c", "#0b1d30", "#b8fff0", "#4fe0c8", "#0f3343"),
        listOf("#6b2434", "#2a0f1e", "#ffe3cf", "#ff7d6b", "#481a2a"),
        listOf("#24523a", "#0f2019", "#e0ffd6", "#8fe07a", "#1a3a2a"),
        listOf("#7a2f72", "#2b1140", "#ffdcf6", "#ff8fd8", "#52205a"),
        listOf("#23407a", "#0e1630", "#dbe8ff", "#7fb0ff", "#1a2c56"),
        listOf("#5c4415", "#21180a", "#fff0c2", "#ffcf5c", "#3d2e10"),
        listOf("#3a3d4a", "#17181f", "#f4f4fa", "#b9bccb", "#292b36")
    )
    private fun colored(i: Int): String {
        val (a, b, name, ring, section) = COLORS[i % COLORS.size]
        return ".profile{background:linear-gradient(165deg,$a,$b)}.name{color:$name}.avatar{border:4px solid $ring;border-radius:48px}section{background:$section;padding:14px;border-radius:14px}p{color:#f3f0fa;font-size:14px}"
    }
    /** A page from plain words and one of the colors. */
    fun simple(words: String, color: Int): Pair<String, String> {
        if (words.isBlank()) return "" to if (color == 0) "" else colored(color)
        val html = words.trim().lines().joinToString("") { raw ->
            val line = raw.trim().replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
            "<p>${line.ifEmpty { "&#160;" }}</p>"
        }
        return "<section>$html</section>" to colored(color)
    }
    /** The words and the color of a page that the simple editor made. */
    fun plain(html: String, css: String): Pair<String, Int>? {
        if (html.isBlank() && css.isBlank()) return "" to 0
        val color = COLORS.indices.firstOrNull { colored(it) == css.trim() } ?: return null
        if (html.isBlank()) return "" to color
        val inner = html.trim().takeIf { it.startsWith("<section><p>") && it.endsWith("</p></section>") } ?: return null
        val words = inner.removePrefix("<section><p>").removeSuffix("</p></section>").split("</p><p>")
            .joinToString("\n") { if (it == "&#160;") "" else it.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&") }
        return if (simple(words, color).first == html.trim()) words to color else null
    }
}
