//! Profile pages: a small reader of HTML and CSS that forgives mistakes and leaves out what
//! it doesn't know. Pages come from other people, so there are no scripts, no links, no
//! network and hard limits on everything. The phone has the same one, see Markup.kt.
use std::collections::HashMap;

pub const LIMIT: usize = 8192;
const NODES: usize = 400;
const DEPTH: usize = 16;
const BASE: f32 = 14.;

/// Red, green, blue and opacity.
pub type Color = u32;
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Plain(Color),
    /// The angle and the colors with their places from 0 to 1.
    Linear(f32, Vec<(f32, Color)>),
    Radial(Vec<(f32, Color)>),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    Px(f32),
    Part(f32),
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Flow {
    #[default]
    Column,
    Row,
    Wrap,
    Grid(u16),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Start,
    Center,
    End,
    Between,
    Stretch,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Float,
    Pulse,
    Blink,
}
/// Everything about a box. Sides are in the order of CSS: top, right, bottom, left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub bg: Option<Fill>,
    pub pad: [f32; 4],
    pub margin: [f32; 4],
    /// Margins on the left and the right that take what is left.
    pub auto: [bool; 2],
    pub edge: [f32; 4],
    pub edge_color: Option<Color>,
    pub round: f32,
    pub width: Option<Len>,
    pub most: Option<Len>,
    pub height: Option<f32>,
    pub least: Option<f32>,
    pub flow: Flow,
    pub gap: Option<f32>,
    pub justify: Option<Place>,
    pub align: Option<Place>,
    pub grow: Option<bool>,
    pub opacity: Option<f32>,
    /// Right, down, blur, color.
    pub shadow: Option<(f32, f32, f32, Color)>,
    pub motion: Option<Motion>,
    shown: Option<Shown>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shown {
    Inline,
    Boxed,
    Block,
    None,
}
/// How text looks. Passes on to everything inside.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub color: Option<Color>,
    pub back: Option<Color>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    /// serif, sans-serif, monospace, cursive or a name from FONTS.
    pub family: Option<&'static str>,
    pub place: Place,
    pub line: f32,
    case: Case,
    keep: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Normal,
    Upper,
    Lower,
    Title,
}
impl Frame {
    /// Takes a place of its own instead of standing between words.
    pub fn stands(&self) -> bool {
        self.shown == Some(Shown::Block)
    }
}
impl Default for Font {
    fn default() -> Self {
        Self {
            color: None,
            back: None,
            size: BASE,
            bold: false,
            italic: false,
            under: false,
            strike: false,
            family: None,
            place: Place::Start,
            line: 1.4,
            case: Case::Normal,
            keep: false,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub font: Font,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Text(Vec<Run>),
    /// Words and little boxes, side by side.
    Line(Vec<Item>, Place),
    Box(Block),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub frame: Frame,
    pub items: Vec<Item>,
}
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub body: Block,
    /// The whole card, the name, the picture and the status have names of their own.
    pub profile: (Frame, Font),
    pub name: (Frame, Font),
    pub avatar: Frame,
    pub status: (Frame, Font),
    /// What this reader left out, for the person who writes the page.
    pub skipped: Vec<String>,
}
const FONTS: [&str; 13] = [
    "Georgia",
    "Tahoma",
    "Consolas",
    "Arial",
    "Verdana",
    "Impact",
    "Comic Sans MS",
    "Segoe UI",
    "Courier New",
    "Trebuchet MS",
    "Times New Roman",
    "Segoe Script",
    "Segoe Print",
];

// ---- HTML ----

#[derive(Debug, Default)]
struct Element {
    tag: String,
    classes: Vec<String>,
    id: String,
    style: String,
    color: String,
    align: String,
    children: Vec<Child>,
}
#[derive(Debug)]
enum Child {
    Text(String),
    Element(Element),
}
const VOID: [&str; 8] = ["br", "hr", "img", "input", "meta", "link", "source", "wbr"];
const INLINE: [&str; 20] = [
    "span", "b", "strong", "i", "em", "small", "u", "s", "del", "mark", "code", "a", "font", "kbd",
    "sub", "sup", "big", "label", "button", "q",
];
const BLOCKS: [&str; 34] = [
    "body",
    "div",
    "p",
    "section",
    "header",
    "footer",
    "article",
    "aside",
    "main",
    "nav",
    "figure",
    "figcaption",
    "center",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "blockquote",
    "pre",
    "table",
    "tbody",
    "thead",
    "tr",
    "td",
    "th",
    "dl",
    "dt",
    "dd",
    "hr",
];

fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let found = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "copy" => '©',
                "reg" => '®',
                "trade" => '™',
                "hearts" => '♥',
                "star" => '☆',
                "starf" => '★',
                "bull" => '•',
                "middot" => '·',
                "mdash" => '—',
                "ndash" => '–',
                "hellip" => '…',
                "rarr" => '→',
                "larr" => '←',
                "times" => '×',
                "deg" => '°',
                _ => {
                    let code = name.strip_prefix('#')?;
                    let n = match code.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => code.parse().ok()?,
                    };
                    char::from_u32(n).filter(|c| !c.is_control())?
                }
            };
            Some((c, end + 1))
        });
        match found {
            Some((c, n)) => {
                out.push(c);
                rest = &rest[n..]
            }
            None => {
                out.push('&');
                rest = &rest[1..]
            }
        }
    }
    out.push_str(rest);
    out
}
/// The name of a tag and its attributes, from what is between < and >.
fn tag(s: &str) -> (String, Element) {
    let s = s.trim_end_matches('/').trim();
    let n = s.find(char::is_whitespace).unwrap_or(s.len());
    let mut e = Element {
        tag: s[..n].to_ascii_lowercase(),
        ..Default::default()
    };
    let mut rest = s[n..].trim_start();
    while !rest.is_empty() {
        let n = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let name = rest[..n].to_ascii_lowercase();
        rest = rest[n..].trim_start();
        let mut value = "";
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            let quote = r.chars().next().filter(|c| matches!(c, '"' | '\''));
            if let Some(q) = quote {
                let n = r[1..].find(q).unwrap_or(r.len() - 1);
                value = &r[1..1 + n];
                rest = r.get(n + 2..).unwrap_or("").trim_start();
            } else {
                let n = r.find(char::is_whitespace).unwrap_or(r.len());
                value = &r[..n];
                rest = r[n..].trim_start();
            }
        } else if n == 0 {
            break;
        }
        let value = entities(value);
        match name.as_str() {
            "class" => e.classes = value.split_whitespace().map(str::to_owned).collect(),
            "id" => e.id = value,
            "style" => e.style = value,
            "color" => e.color = value,
            "align" => e.align = value,
            _ => {}
        }
    }
    (e.tag.clone(), e)
}
fn skip(list: &mut Vec<String>, what: String) {
    if list.len() < 12 && !list.contains(&what) {
        list.push(what)
    }
}
/// The page as a tree, and the CSS that was in its style tags.
fn html(source: &str, skipped: &mut Vec<String>) -> (Element, String) {
    let mut css = String::new();
    let mut open = vec![Element {
        tag: "body".into(),
        ..Default::default()
    }];
    let mut count = 0;
    let mut rest = source;
    fn close(open: &mut Vec<Element>) {
        let e = open.pop().unwrap();
        open.last_mut().unwrap().children.push(Child::Element(e))
    }
    while !rest.is_empty() {
        let at = rest.find('<').unwrap_or(rest.len());
        if at > 0 {
            open.last_mut()
                .unwrap()
                .children
                .push(Child::Text(entities(&rest[..at])));
            rest = &rest[at..];
            continue;
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |n| &r[n + 3..]);
            continue;
        }
        let next = rest[1..].chars().next().unwrap_or(' ');
        if !(next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?')) {
            // Like in "1 < 2".
            open.last_mut()
                .unwrap()
                .children
                .push(Child::Text("<".into()));
            rest = &rest[1..];
            continue;
        }
        // A > inside quotes doesn't end the tag.
        let mut quote = None;
        let end = rest.char_indices().skip(1).find(|(_, c)| {
            match (quote, c) {
                (None, '>') => return true,
                (None, '"' | '\'') if !rest.starts_with("</") => quote = Some(*c),
                (Some(q), c) if q == *c => quote = None,
                _ => {}
            }
            false
        });
        let Some((end, _)) = end else { break };
        let inside = &rest[1..end];
        rest = &rest[end + 1..];
        if inside.starts_with(['!', '?']) {
            continue;
        }
        if let Some(name) = inside.strip_prefix('/') {
            let name = name.trim().to_ascii_lowercase();
            if let Some(n) = open.iter().rposition(|e| e.tag == name)
                && n > 0
            {
                while open.len() > n {
                    close(&mut open)
                }
            }
            continue;
        }
        let (name, e) = tag(inside);
        if matches!(
            name.as_str(),
            "script" | "style" | "title" | "iframe" | "object" | "svg" | "video" | "audio"
                | "canvas" | "template" | "noscript" | "select" | "textarea"
        ) {
            let lower = rest.to_ascii_lowercase();
            let n = lower.find(&format!("</{name}")).unwrap_or(rest.len());
            if name == "style" {
                css.push_str(&rest[..n]);
                css.push('\n');
            } else if name != "title" {
                skip(skipped, format!("<{name}>"))
            }
            rest = &rest[n..];
            rest = rest.find('>').map_or("", |n| &rest[n + 1..]);
            continue;
        }
        if matches!(name.as_str(), "html" | "head" | "meta" | "link" | "wbr") {
            continue;
        }
        if name == "body" {
            let root = &mut open[0];
            root.classes = e.classes;
            root.id = e.id;
            root.style = e.style;
            continue;
        }
        if name == "img" || name == "input" || name == "source" {
            skip(skipped, format!("<{name}>"));
            continue;
        }
        // These end by themselves when the next one starts.
        let ends: &[&str] = match name.as_str() {
            "li" => &["li"],
            "dt" | "dd" => &["dt", "dd"],
            "tr" => &["tr"],
            "td" | "th" => &["td", "th"],
            _ if BLOCKS.contains(&name.as_str()) => &["p"],
            _ => &[],
        };
        let inner = open.last().unwrap().tag.as_str();
        if ends.contains(&inner) && open.len() > 1 {
            close(&mut open)
        }
        count += 1;
        if count > NODES {
            skip(skipped, "the end of this long page".into());
            break;
        }
        if VOID.contains(&name.as_str()) {
            open.last_mut().unwrap().children.push(Child::Element(e))
        } else if open.len() < DEPTH {
            open.push(e)
        }
    }
    while open.len() > 1 {
        close(&mut open)
    }
    (open.pop().unwrap(), css)
}

// ---- CSS ----

struct Simple {
    tag: String,
    classes: Vec<String>,
    id: String,
}
struct Rule {
    /// The last one is the element itself, those before it are around it.
    path: Vec<Simple>,
    weight: (usize, usize, usize),
    declarations: Vec<(String, String)>,
}
type Name<'a> = (&'a str, &'a [String], &'a str);
impl Simple {
    fn read(s: &str) -> Option<Self> {
        let mut me = Self {
            tag: String::new(),
            classes: vec![],
            id: String::new(),
        };
        let s = if s == ":root" || s == "html" { "body" } else { s };
        let ok = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
        let mut rest = s;
        if let Some(r) = rest.strip_prefix('*') {
            rest = r
        } else {
            let n = rest.find(|c| !ok(c)).unwrap_or(rest.len());
            me.tag = rest[..n].to_ascii_lowercase();
            rest = &rest[n..];
        }
        while let Some(kind) = rest.chars().next() {
            let r = &rest[kind.len_utf8()..];
            let n = r.find(|c| !ok(c)).unwrap_or(r.len());
            if n == 0 {
                return None;
            }
            match kind {
                '.' => me.classes.push(r[..n].to_owned()),
                '#' => me.id = r[..n].to_owned(),
                _ => return None,
            }
            rest = &r[n..];
        }
        Some(me)
    }
    fn fits(&self, (tag, classes, id): Name) -> bool {
        (self.tag.is_empty() || self.tag == tag)
            && (self.id.is_empty() || self.id == id)
            && self.classes.iter().all(|c| classes.contains(c))
    }
}
fn declarations(s: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    // A ; inside brackets belongs to the value.
    let mut depth = 0;
    for part in s.split(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        c == ';' && depth <= 0
    }) {
        if let Some((k, v)) = part.split_once(':') {
            let v = v.trim();
            let v = v
                .strip_suffix("!important")
                .or_else(|| v.strip_suffix("! important"))
                .unwrap_or(v);
            let k = k.trim();
            let k = if k.starts_with("--") {
                k.to_owned()
            } else {
                k.to_ascii_lowercase()
            };
            out.push((k, v.trim().to_owned()))
        }
    }
    out
}
fn css(source: &str, skipped: &mut Vec<String>) -> Vec<Rule> {
    let mut clean = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find("/*") {
        clean.push_str(&rest[..at]);
        rest = rest[at + 2..]
            .find("*/")
            .map_or("", |n| &rest[at + n + 4..]);
    }
    clean.push_str(rest);
    let mut rules: Vec<Rule> = vec![];
    let mut rest = clean.as_str();
    while let Some(at) = rest.find(['{', ';']) {
        let head = rest[..at].trim();
        if rest[at..].starts_with(';') {
            // Like @import.
            if head.starts_with('@') {
                skip(skipped, head.split_whitespace().next().unwrap().to_owned())
            }
            rest = &rest[at + 1..];
            continue;
        }
        let mut depth = 0;
        let end = rest[at..].find(|c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            depth == 0
        });
        let end = at + end.unwrap_or(rest.len() - at);
        let inside = &rest[at + 1..end.max(at + 1)];
        rest = rest.get(end + 1..).unwrap_or("");
        if head.starts_with('@') {
            skip(
                skipped,
                head.split_whitespace().next().unwrap_or("@").to_owned(),
            );
            continue;
        }
        let list = declarations(inside);
        for selector in head.split(',') {
            let selector = selector.replace('>', " ");
            let path: Option<Vec<_>> = selector.split_whitespace().map(Simple::read).collect();
            let Some(path) = path.filter(|p| !p.is_empty()) else {
                skip(skipped, selector.trim().to_owned());
                continue;
            };
            if rules.len() >= 300 {
                break;
            }
            let count = |f: fn(&Simple) -> usize| path.iter().map(f).sum();
            rules.push(Rule {
                weight: (
                    count(|s| usize::from(!s.id.is_empty())),
                    count(|s| s.classes.len()),
                    count(|s| usize::from(!s.tag.is_empty())),
                ),
                path,
                declarations: list.clone(),
            })
        }
    }
    // Keeps the order of the page for those that weigh the same.
    rules.sort_by_key(|r| r.weight);
    rules
}

const NAMED: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray 808080 grey 808080 green 008000 greenyellow adff2f honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff lightgray d3d3d3 lightgreen 90ee90 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32";

pub fn color(s: &str) -> Option<Color> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(hex, 16).ok()?;
        let wide = |v: u32| (0..4).fold(0, |o, i| o | ((((v >> (i * 4)) & 15) * 17) << (i * 8)));
        return match hex.len() {
            3 => Some(wide(v << 4 | 15)),
            4 => Some(wide(v)),
            6 => Some(v << 8 | 255),
            8 => Some(v),
            _ => None,
        };
    }
    if s == "transparent" {
        return Some(0);
    }
    if let Some((kind, values)) = s.strip_suffix(')').and_then(|s| s.split_once('(')) {
        let v: Vec<_> = values
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .collect();
        if !(3..=4).contains(&v.len()) {
            return None;
        }
        // A number, or a percentage of something.
        let n = |s: &str, of: f32| {
            let v = match s.strip_suffix('%') {
                Some(p) => p.parse::<f32>().ok()? * of / 100.,
                None => s.trim_end_matches("deg").parse().ok()?,
            };
            v.is_finite().then_some(v)
        };
        let a = v.get(3).map_or(Some(1.), |a| n(a, 1.))?.clamp(0., 1.);
        let (r, g, b) = match kind {
            "rgb" | "rgba" => (n(v[0], 255.)?, n(v[1], 255.)?, n(v[2], 255.)?),
            "hsl" | "hsla" => {
                let h = n(v[0], 360.)?.rem_euclid(360.) / 30.;
                let share = |s: &str| n(s.trim_end_matches('%'), 1.).map(|v| (v / 100.).clamp(0., 1.));
                let (s, l) = (share(v[1])?, share(v[2])?);
                let at = |i: f32| {
                    let k = (i + h) % 12.;
                    255. * (l - s * l.min(1. - l) * (k - 3.).min(9. - k).clamp(-1., 1.))
                };
                (at(0.), at(8.), at(4.))
            }
            _ => return None,
        };
        let byte = |v: f32| v.round().clamp(0., 255.) as u32;
        return Some(byte(r) << 24 | byte(g) << 16 | byte(b) << 8 | byte(a * 255.));
    }
    let mut names = NAMED.split(' ');
    while let (Some(name), Some(hex)) = (names.next(), names.next()) {
        if name == s {
            return Some(u32::from_str_radix(hex, 16).ok()? << 8 | 255);
        }
    }
    None
}
fn len(s: &str, em: f32) -> Option<Len> {
    let s = s.trim();
    let n = s
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(s.len());
    let v: f32 = s[..n].parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some(match &s[n..] {
        "" | "px" => Len::Px(v),
        "em" => Len::Px(v * em),
        "rem" => Len::Px(v * BASE),
        "pt" => Len::Px(v * 4. / 3.),
        "%" => Len::Part(v / 100.),
        "vw" => Len::Part(v / 100.),
        _ => return None,
    })
}
fn px(s: &str, em: f32, most: f32) -> Option<f32> {
    match len(s, em)? {
        Len::Px(v) => Some(v.clamp(0., most)),
        Len::Part(v) => Some((v * 300.).clamp(0., most)),
    }
}
/// Splits at commas or spaces, but not inside brackets.
fn split(s: &str, at: fn(char) -> bool) -> Vec<&str> {
    let mut depth = 0;
    s.split(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        depth <= 0 && at(c)
    })
    .map(str::trim)
    .filter(|p| !p.is_empty())
    .collect()
}
fn fill(s: &str) -> Option<Fill> {
    let first = split(s, |c| c == ',').first().copied()?;
    if let Some(c) = color(s).or_else(|| color(first)) {
        return Some(Fill::Plain(c));
    }
    // A gradient, maybe with more words around it.
    let radial = s.contains("radial-gradient(");
    let at = s.find("linear-gradient(").or_else(|| s.find("radial-gradient("));
    let Some(at) = at else {
        return split(s, char::is_whitespace).into_iter().find_map(color).map(Fill::Plain);
    };
    let s = &s[at + 16..];
    let mut depth = 1;
    let end = s.find(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        depth == 0
    })?;
    let mut parts = split(&s[..end], |c| c == ',');
    let mut angle = 180.;
    let stop = |p: &str| {
        let words = split(p, char::is_whitespace);
        let c = color(words.first()?)?;
        let at = words.get(1).and_then(|w| len(w, BASE)).and_then(|l| match l {
            Len::Part(v) => Some(v.clamp(0., 1.)),
            Len::Px(_) => None,
        });
        Some((at, c))
    };
    if let Some(first) = parts.first()
        && stop(first).is_none()
    {
        if let Some(d) = first.strip_suffix("deg") {
            angle = d.trim().parse::<f32>().ok().filter(|d| d.is_finite())?.rem_euclid(360.)
        } else if let Some(d) = first.strip_suffix("turn") {
            angle = (d.trim().parse::<f32>().ok().filter(|d| d.is_finite())? * 360.).rem_euclid(360.)
        } else if let Some(to) = first.strip_prefix("to ") {
            let has = |w| to.split_whitespace().any(|x| x == w);
            angle = match (has("top"), has("right"), has("bottom"), has("left")) {
                (true, true, ..) => 45.,
                (true, _, _, true) => 315.,
                (true, ..) => 0.,
                (_, true, true, _) => 135.,
                (_, true, ..) => 90.,
                (_, _, true, true) => 225.,
                (_, _, _, true) => 270.,
                _ => 180.,
            }
        }
        parts.remove(0);
    }
    let found: Vec<_> = parts.into_iter().filter_map(stop).take(8).collect();
    let n = found.len();
    if n < 2 {
        return found.first().map(|f| Fill::Plain(f.1));
    }
    let mut last = 0f32;
    let stops: Vec<_> = found
        .into_iter()
        .enumerate()
        .map(|(i, (at, c))| {
            last = at.unwrap_or(i as f32 / (n - 1) as f32).max(last);
            (last, c)
        })
        .collect();
    Some(if radial {
        Fill::Radial(stops)
    } else {
        Fill::Linear(angle, stops)
    })
}
/// One to four values, as for padding.
fn sides(s: &str, em: f32, most: f32) -> Option<[f32; 4]> {
    let v: Option<Vec<_>> = s.split_whitespace().map(|p| px(p, em, most)).collect();
    Some(match v?.as_slice() {
        [a] => [*a; 4],
        [a, b] => [*a, *b, *a, *b],
        [a, b, c] => [*a, *b, *c, *b],
        [a, b, c, d] => [*a, *b, *c, *d],
        _ => return None,
    })
}
const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

fn apply(k: &str, v: &str, f: &mut Frame, t: &mut Font) -> Option<()> {
    let em = t.size;
    let word = v.to_ascii_lowercase();
    let w = word.as_str();
    let place = |w: &str| {
        Some(match w {
            "start" | "left" | "flex-start" | "normal" | "baseline" | "justify" => Place::Start,
            "center" => Place::Center,
            "end" | "right" | "flex-end" => Place::End,
            "space-between" | "space-around" | "space-evenly" => Place::Between,
            "stretch" => Place::Stretch,
            _ => return None,
        })
    };
    match k {
        "color" => t.color = Some(color(v)?),
        "background" | "background-color" | "background-image" => {
            f.bg = if w == "none" { None } else { Some(fill(v)?) }
        }
        "opacity" => f.opacity = Some(v.parse::<f32>().ok().filter(|n| n.is_finite())?.clamp(0., 1.)),
        "padding" => f.pad = sides(v, em, 48.)?,
        "margin" => {
            let parts: Vec<_> = w.split_whitespace().collect();
            let wide = match parts.len() {
                1 => [0, 0],
                2 | 3 => [1, 1],
                _ => [1, 3],
            };
            f.auto = wide.map(|i| parts.get(i) == Some(&"auto"));
            f.margin = sides(&w.replace("auto", "0"), em, 48.)?
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let mut width = 2.;
            for p in split(v, char::is_whitespace) {
                match p {
                    "none" | "hidden" => width = 0.,
                    "thin" => width = 1.,
                    "medium" => width = 3.,
                    "thick" => width = 5.,
                    p => {
                        if let Some(c) = color(p) {
                            f.edge_color = Some(c)
                        } else if let Some(n) = px(p, em, 10.) {
                            width = n
                        }
                    }
                }
            }
            match SIDES.iter().position(|s| k.ends_with(s)) {
                Some(i) => f.edge[i] = width,
                None => f.edge = [width; 4],
            }
        }
        "border-width" => f.edge = sides(v, em, 10.)?,
        "border-color" => f.edge_color = Some(color(split(v, char::is_whitespace).first()?)?),
        "border-style" => {
            if w == "none" {
                f.edge = [0.; 4]
            } else if f.edge == [0.; 4] {
                f.edge = [2.; 4]
            }
        }
        "border-radius" => {
            f.round = match len(v.split(['/', ' ']).next()?, em)? {
                Len::Px(n) => n.clamp(0., 200.),
                Len::Part(p) => (p * 200.).clamp(0., 200.),
            }
        }
        "box-shadow" => {
            if w == "none" {
                f.shadow = None;
                return Some(());
            }
            let first = *split(v, |c| c == ',').first()?;
            let mut at = vec![];
            let mut c = 0x00000066;
            for p in split(first, char::is_whitespace) {
                if let Some(Len::Px(n)) = len(p, em) {
                    at.push(n.clamp(-40., 60.))
                } else if let Some(v) = color(p) {
                    c = v
                }
            }
            f.shadow = Some((*at.first()?, *at.get(1)?, at.get(2).copied().unwrap_or(0.).max(0.), c))
        }
        "width" | "max-width" => {
            let n = match w {
                "auto" | "none" | "fit-content" | "max-content" => None,
                _ => Some(match len(v, em)? {
                    Len::Px(n) => Len::Px(n.clamp(0., 1000.)),
                    Len::Part(p) => Len::Part(p.clamp(0., 1.)),
                }),
            };
            if k == "width" {
                f.width = n
            } else {
                f.most = n
            }
        }
        "height" | "min-height" => {
            let n = match len(v, em) {
                Some(Len::Px(n)) => Some(n.clamp(0., 600.)),
                _ if w == "auto" || w.ends_with('%') || w.ends_with("vh") => None,
                _ => return None,
            };
            if k == "height" {
                f.height = n
            } else {
                f.least = n
            }
        }
        "display" => match w {
            "flex" | "inline-flex" => {
                if !matches!(f.flow, Flow::Wrap) {
                    f.flow = Flow::Row
                }
                if w != "flex" {
                    f.shown = Some(Shown::Boxed)
                }
            }
            "grid" | "inline-grid" => {
                if !matches!(f.flow, Flow::Grid(_)) {
                    f.flow = Flow::Grid(1)
                }
            }
            "block" | "list-item" => {
                f.flow = Flow::Column;
                f.shown = Some(Shown::Block)
            }
            "inline-block" => f.shown = Some(Shown::Boxed),
            "inline" => f.shown = Some(Shown::Inline),
            "none" => f.shown = Some(Shown::None),
            _ => return None,
        },
        "flex-direction" => match w {
            "column" | "column-reverse" => f.flow = Flow::Column,
            "row" | "row-reverse" => {
                if !matches!(f.flow, Flow::Wrap) {
                    f.flow = Flow::Row
                }
            }
            _ => return None,
        },
        "flex-wrap" | "flex-flow" => {
            if w.contains("wrap") && !w.contains("nowrap") {
                f.flow = Flow::Wrap
            }
        }
        "grid-template-columns" => {
            let n = match w.strip_prefix("repeat(").and_then(|r| r.split(',').next()) {
                Some(n) => n.trim().parse::<u16>().unwrap_or(2),
                None => split(w, char::is_whitespace).len() as u16,
            };
            f.flow = Flow::Grid(n.clamp(1, 6))
        }
        "gap" | "grid-gap" | "row-gap" | "column-gap" => {
            f.gap = Some(px(v.split_whitespace().next()?, em, 48.)?)
        }
        "justify-content" => f.justify = Some(place(w)?),
        "align-items" => f.align = Some(place(w)?),
        "flex" | "flex-grow" => {
            f.grow = Some(!matches!(w, "none" | "0" | "0 0 auto" | "initial") && !w.starts_with("0 "))
        }
        "font-size" => {
            t.size = match w {
                "small" | "smaller" => 12.,
                "medium" => 14.,
                "large" | "larger" => 18.,
                "x-large" => 22.,
                "xx-large" => 28.,
                _ => match len(v, em)? {
                    Len::Px(n) => n,
                    Len::Part(p) => p * em,
                },
            }
            .clamp(9., 48.)
        }
        "font-weight" => {
            t.bold = match w {
                "bold" | "bolder" => true,
                "normal" | "lighter" => false,
                _ => w.parse::<u32>().ok()? >= 600,
            }
        }
        "font-style" => t.italic = matches!(w, "italic" | "oblique"),
        "font-family" => {
            t.family = Some(v.split(',').find_map(|name| {
                let name = name.trim().trim_matches(['\'', '"']);
                match name.to_ascii_lowercase().as_str() {
                    "serif" => Some("serif"),
                    "sans-serif" | "system-ui" => Some("sans-serif"),
                    "monospace" => Some("monospace"),
                    "cursive" | "fantasy" => Some("cursive"),
                    lower => FONTS.into_iter().find(|f| f.eq_ignore_ascii_case(lower)),
                }
            })?)
        }
        "line-height" => {
            t.line = match v.parse::<f32>() {
                Ok(n) if n.is_finite() => n,
                _ if w == "normal" => 1.4,
                _ => match len(v, em)? {
                    Len::Px(n) => n / em,
                    Len::Part(p) => p,
                },
            }
            .clamp(0.9, 3.)
        }
        "text-align" => t.place = place(w)?,
        "text-decoration" | "text-decoration-line" => {
            t.under = w.contains("underline");
            t.strike = w.contains("line-through")
        }
        "text-transform" => {
            t.case = match w {
                "uppercase" => Case::Upper,
                "lowercase" => Case::Lower,
                "capitalize" => Case::Title,
                "none" => Case::Normal,
                _ => return None,
            }
        }
        "white-space" => t.keep = w.starts_with("pre") || w == "break-spaces",
        "animation" | "animation-name" => {
            let has = |names: &[&str]| names.iter().any(|n| w.contains(n));
            f.motion = if has(&["float", "bounce", "bob", "hover"]) {
                Some(Motion::Float)
            } else if has(&["pulse", "glow", "fade", "breathe"]) {
                Some(Motion::Pulse)
            } else if has(&["blink", "flash", "flicker"]) {
                Some(Motion::Blink)
            } else if w == "none" {
                None
            } else {
                return None;
            }
        }
        // Nothing to see of these here, so nothing to tell about them either.
        "list-style" | "list-style-type" | "box-sizing" | "overflow" | "overflow-x" | "overflow-y"
        | "cursor" | "transition" | "font" | "word-break" | "overflow-wrap" | "word-wrap" => {}
        // padding-left and the like.
        _ => {
            let (kind, side) = k.split_once('-')?;
            let i = SIDES.iter().position(|s| *s == side)?;
            match kind {
                "padding" => f.pad[i] = px(v, em, 48.)?,
                "margin" if w == "auto" => match i {
                    3 => f.auto[0] = true,
                    1 => f.auto[1] = true,
                    _ => {}
                },
                "margin" => f.margin[i] = px(v, em, 48.)?,
                _ => return None,
            }
        }
    }
    Some(())
}

// ---- Both together ----

struct Reader {
    rules: Vec<Rule>,
    vars: HashMap<String, String>,
    skipped: Vec<String>,
}
impl Reader {
    /// var(--name, something else)
    fn value(&self, v: &str) -> String {
        let mut v = v.to_owned();
        for _ in 0..8 {
            let Some(at) = v.find("var(") else { break };
            let mut depth = 0;
            let Some(n) = v[at..].find(|c| {
                depth += i32::from(c == '(') - i32::from(c == ')');
                c == ')' && depth == 0
            }) else {
                break;
            };
            let inside = &v[at + 4..at + n];
            let (name, other) = inside.split_once(',').unwrap_or((inside, ""));
            let new = self.vars.get(name.trim()).map_or(other.trim(), |s| s).to_owned();
            if new.len() > 1000 {
                break;
            }
            v.replace_range(at..at + n + 1, &new)
        }
        v
    }
    fn style(&mut self, around: &[Name], me: Name, own: &str, f: &mut Frame, t: &mut Font) {
        let mut all = vec![];
        for r in &self.rules {
            let (last, before) = r.path.split_last().unwrap();
            if !last.fits(me) {
                continue;
            }
            let mut left = before.iter().rev().peekable();
            for a in around.iter().rev() {
                if left.peek().is_some_and(|s| s.fits(*a)) {
                    left.next();
                }
            }
            if left.peek().is_none() {
                all.extend(r.declarations.iter().cloned())
            }
        }
        all.extend(declarations(own));
        // Sizes in em need the size of the text first.
        all.sort_by_key(|(k, _)| k != "font-size");
        for (k, v) in all {
            if k.starts_with("--") {
                continue;
            }
            let v = self.value(&v);
            if v.len() > 1000 || apply(&k, &v, f, t).is_none() {
                let what = if v.len() > 40 { k } else { format!("{k}: {v}") };
                skip(&mut self.skipped, what)
            }
        }
    }
    /// What it looks like before the page says anything.
    fn plain(&self, tag: &str, f: &mut Frame, t: &mut Font) {
        match tag {
            "h1" => t.size = 24.,
            "h2" => t.size = 19.,
            "h3" => t.size = 16.,
            "small" | "sub" | "sup" | "figcaption" => t.size = (t.size * 0.86).max(9.),
            "big" => t.size *= 1.2,
            "i" | "em" => t.italic = true,
            "u" => t.under = true,
            "s" | "del" => t.strike = true,
            "a" => t.under = true,
            "center" => t.place = Place::Center,
            "code" | "kbd" | "pre" => {
                t.family = Some("monospace");
                t.keep |= tag == "pre"
            }
            "mark" => {
                t.back = Some(0xffe066ff);
                t.color = Some(0x1c1c25ff)
            }
            "blockquote" => {
                f.edge = [0., 0., 0., 3.];
                f.edge_color = Some(0xffffff55);
                f.pad = [2., 0., 2., 12.]
            }
            "ul" | "ol" => f.pad = [0., 0., 0., 6.],
            "tr" => f.flow = Flow::Row,
            "button" => {
                f.shown = Some(Shown::Boxed);
                f.bg = Some(Fill::Plain(0xffffff24));
                f.pad = [6., 12., 6., 12.];
                f.round = 10.
            }
            "hr" => {
                f.height = Some(1.);
                f.bg = Some(Fill::Plain(0xffffff33))
            }
            _ => {}
        }
        if matches!(tag, "b" | "strong" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            t.bold = true
        }
    }
    fn block(&mut self, e: &Element, around: &[Name], frame: Frame, font: &Font, mark: Option<String>) -> Block {
        let me: Name = (&e.tag, &e.classes, &e.id);
        let mut inside = around.to_vec();
        inside.push(me);
        let mut out = vec![];
        let mut line = vec![];
        if let Some(m) = mark {
            line.push(Item::Text(vec![Run { text: m, font: font.clone() }]))
        }
        self.fill(e, &inside, font, &frame, &mut out, &mut line);
        flush(&mut line, &mut out, font, &frame);
        Block { frame, items: out }
    }
    fn fill(&mut self, e: &Element, inside: &[Name], font: &Font, frame: &Frame, out: &mut Vec<Item>, line: &mut Vec<Item>) {
        let mut number = 0;
        for child in &e.children {
            let c = match child {
                Child::Text(s) => {
                    push(line, s, font);
                    continue;
                }
                Child::Element(c) => c,
            };
            if c.tag == "br" {
                push_raw(line, "\n", font);
                continue;
            }
            let (mut f, mut t) = (Frame::default(), font.clone());
            t.back = font.back;
            self.plain(&c.tag, &mut f, &mut t);
            if let Some(v) = color(&c.color) {
                t.color = Some(v)
            }
            if matches!(c.align.as_str(), "center" | "right") {
                t.place = if c.align == "center" { Place::Center } else { Place::End }
            }
            self.style(inside, (&c.tag, &c.classes, &c.id), &c.style, &mut f, &mut t);
            let known = INLINE.contains(&c.tag.as_str());
            if !known && !BLOCKS.contains(&c.tag.as_str()) {
                skip(&mut self.skipped, format!("<{}>", c.tag))
            }
            let boxed = f.bg.is_some() || f.pad != [0.; 4] || f.edge != [0.; 4] || f.round > 0. || f.motion.is_some() || f.shadow.is_some() || f.opacity.is_some();
            let shown = f.shown.unwrap_or(if !known && BLOCKS.contains(&c.tag.as_str()) || !matches!(f.flow, Flow::Column) {
                Shown::Block
            } else if boxed {
                Shown::Boxed
            } else {
                Shown::Inline
            });
            match shown {
                Shown::None => {}
                Shown::Inline if !boxed => {
                    let mut names = inside.to_vec();
                    names.push((&c.tag, &c.classes, &c.id));
                    self.fill(c, &names, &t, frame, out, line)
                }
                Shown::Inline | Shown::Boxed => {
                    f.shown = Some(Shown::Boxed);
                    let b = self.block(c, inside, f, &t, None);
                    line.push(Item::Box(b))
                }
                Shown::Block => {
                    flush(line, out, font, frame);
                    let mark = (c.tag == "li").then(|| {
                        number += 1;
                        if e.tag == "ol" { format!("{number}.  ") } else { "•  ".into() }
                    });
                    f.shown = Some(if known { Shown::Boxed } else { Shown::Block });
                    let b = self.block(c, inside, f, &t, mark);
                    out.push(Item::Box(b))
                }
            }
        }
    }
}
fn push_raw(line: &mut Vec<Item>, s: &str, font: &Font) {
    if let Some(Item::Text(runs)) = line.last_mut() {
        if let Some(r) = runs.last_mut()
            && r.font == *font
        {
            r.text.push_str(s)
        } else {
            runs.push(Run { text: s.into(), font: font.clone() })
        }
    } else {
        line.push(Item::Text(vec![Run { text: s.into(), font: font.clone() }]))
    }
}
/// Like in a browser, any amount of space is one space.
fn push(line: &mut Vec<Item>, s: &str, font: &Font) {
    if font.keep {
        return push_raw(line, s, font);
    }
    let ends = |line: &[Item]| match line.last() {
        Some(Item::Text(r)) => r.last().is_none_or(|r| r.text.ends_with([' ', '\n'])),
        Some(_) => false,
        None => true,
    };
    let mut text = String::new();
    let mut space = ends(line);
    for c in s.chars() {
        if c.is_whitespace() && c != '\u{a0}' {
            if !space {
                text.push(' ')
            }
            space = true
        } else if !(c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
            text.push(c);
            space = false
        }
    }
    let text = match font.case {
        Case::Normal => text,
        Case::Upper => text.to_uppercase(),
        Case::Lower => text.to_lowercase(),
        Case::Title => {
            let mut start = true;
            text.chars()
                .flat_map(|c| {
                    let up = start;
                    start = c.is_whitespace();
                    if up { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] }
                })
                .collect()
        }
    };
    if !text.is_empty() {
        push_raw(line, &text, font)
    }
}
/// Ends a line of words and little boxes.
fn flush(line: &mut Vec<Item>, out: &mut Vec<Item>, font: &Font, frame: &Frame) {
    let mut items = std::mem::take(line);
    for item in &mut items {
        if let Item::Text(runs) = item
            && let Some(last) = runs.last_mut()
            && !last.font.keep
        {
            let n = last.text.trim_end_matches([' ', '\n']).len();
            last.text.truncate(n)
        }
    }
    items.retain(|i| !matches!(i, Item::Text(r) if r.iter().all(|r| r.text.is_empty())));
    // The parts of a row or a grid stay apart.
    if !matches!(frame.flow, Flow::Column) {
        return out.extend(items);
    }
    match items.len() {
        0 => {}
        1 if matches!(items[0], Item::Text(_)) => out.append(&mut items),
        _ => out.push(Item::Line(items, font.place)),
    }
}

/// Reads any page. Only its size can be wrong.
pub fn parse(source: &str, style: &str) -> Page {
    let mut skipped = vec![];
    if source.len() + style.len() > LIMIT {
        return Page::default();
    }
    let (root, inner) = html(source, &mut skipped);
    let rules = css(&format!("{inner}\n{style}"), &mut skipped);
    let vars = rules
        .iter()
        .flat_map(|r| &r.declarations)
        .filter(|(k, _)| k.starts_with("--"))
        .cloned()
        .collect();
    let mut reader = Reader {
        rules,
        vars,
        skipped,
    };
    let mut part = |class: &str, font: Font| {
        let classes = [class.to_owned()];
        let (mut f, mut t) = (Frame::default(), font);
        reader.style(&[], ("", &classes, ""), "", &mut f, &mut t);
        (f, t)
    };
    let heading = Font {
        size: 24.,
        bold: true,
        line: 1.25,
        ..Default::default()
    };
    let profile = part("profile", Font::default());
    let name = part("name", Font { color: profile.1.color, family: profile.1.family, ..heading });
    let avatar = part("avatar", Font::default()).0;
    let status = part("status", Font { size: 13.5, family: profile.1.family, ..Default::default() });
    let (mut f, mut t) = (Frame::default(), profile.1.clone());
    reader.style(&[], ("body", &root.classes, &root.id), &root.style, &mut f, &mut t);
    let body = reader.block(&root, &[], f, &t, None);
    Page {
        body,
        profile,
        name,
        avatar,
        status,
        skipped: reader.skipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(b: &Block) -> String {
        fn one(i: &Item, out: &mut String) {
            match i {
                Item::Text(r) => r.iter().for_each(|r| out.push_str(&r.text)),
                Item::Line(v, _) => v.iter().for_each(|i| one(i, out)),
                Item::Box(b) => {
                    out.push('[');
                    b.items.iter().for_each(|i| one(i, out));
                    out.push(']')
                }
            }
        }
        let mut out = String::new();
        b.items.iter().for_each(|i| one(i, &mut out));
        out
    }
    fn first(b: &Block) -> &Block {
        b.items
            .iter()
            .find_map(|i| match i {
                Item::Box(b) => Some(b),
                _ => None,
            })
            .unwrap()
    }

    /// The same pages and answers as in MarkupTest.kt.
    #[test]
    fn pages_with_mistakes_still_show() {
        for (html, want) in [
            ("<p>Hi <b>there</b>,  you</p>", "[Hi there, you]"),
            ("<p>one<p>two", "[one][two]"),
            ("a < b & c &amp; d &#9829; &nope;", "a < b & c & d ♥ &nope;"),
            ("<div><b>open</div>after", "[open]after"),
            ("</div>x</p>", "x"),
            ("<script>alert(1)</script><p onclick='x()'>ok</p>", "[ok]"),
            ("<ul><li>a<li>b</ul><ol><li>c</ol>", "[[•  a][•  b]][[1.  c]]"),
            ("<marquee>wow</marquee> <blink>hey</blink>", "wow hey"),
            ("one<br>two<br/>three", "one\ntwo\nthree"),
            ("<span style='background:red'>A</span> and B", "[A] and B"),
            ("<img src=http://x/y.png>text<iframe src=x></iframe>", "text"),
            ("<a title='a > b' href=x>link</a>", "link"),
            ("<p", ""),
            ("", ""),
        ] {
            assert_eq!(words(&parse(html, "").body), want, "{html}");
        }
    }
    #[test]
    fn styles_come_from_every_side() {
        let p = parse(
            "<style>.a{color:red}</style><div class='a b' id=c><p>x</p></div>",
            ":root{--hot:#f2a} .b{color:var(--hot);padding:4px 1em;padding-bottom:9px;margin-left:auto} #c p, h9:hover{color:hsl(120,100%,50%);font-size:2em}
             @media(x){p{color:blue}} @keyframes y{from{top:0}to{top:1px}} .name{color:gold} .a{position:fixed}",
        );
        let div = first(&p.body);
        assert_eq!(div.frame.pad, [4., 14., 9., 14.]);
        let Item::Text(runs) = &first(div).items[0] else { panic!() };
        assert_eq!((runs[0].font.color, runs[0].font.size), (Some(0x00ff00ff), 28.));
        assert_eq!(p.name.1.color, Some(0xffd700ff));
        assert_eq!(p.skipped, ["h9:hover", "@media(x)", "@keyframes", "position: fixed"]);
    }
    #[test]
    fn colors_and_gradients() {
        for (s, want) in [
            ("#abc", Some(0xaabbccff)),
            ("#abcd", Some(0xaabbccdd)),
            ("#102030", Some(0x102030ff)),
            ("RGB(255, 0, 10)", Some(0xff000aff)),
            ("rgba(255 0 10 / 50%)", Some(0xff000a80)),
            ("hsl(0, 100%, 50%)", Some(0xff0000ff)),
            ("rebeccapurple", Some(0x663399ff)),
            ("#12", None),
            ("url(x)", None),
            ("rgb(nan,0,0)", None),
        ] {
            assert_eq!(color(s), want, "{s}");
        }
        let (a, b, c) = (0xff0000ff, 0x00ff00ff, 0x0000ffff);
        assert_eq!(fill("linear-gradient(red, lime)"), Some(Fill::Linear(180., vec![(0., a), (1., b)])));
        assert_eq!(
            fill("linear-gradient(to right, red, lime 30%, blue)"),
            Some(Fill::Linear(90., vec![(0., a), (0.3, b), (1., c)]))
        );
        assert_eq!(fill("radial-gradient(circle at top, red, blue)"), Some(Fill::Radial(vec![(0., a), (1., c)])));
        assert_eq!(fill("url(https://x.org/a.png)"), None);
        assert_eq!(fill("url(x) no-repeat red"), Some(Fill::Plain(a)));
    }
    #[test]
    fn nothing_makes_it_fall_over() {
        let deep = "<div>".repeat(1600);
        let p = parse(&deep, "");
        assert!(p.skipped.iter().any(|s| s.contains("long")));
        parse(&"<b>x".repeat(1000), "*{font-size:200%;padding:9999px;margin:-5px;width:NaNpx}");
        parse(&"x".repeat(9000), "");
        // Cut at every place of a page with a bit of everything.
        let html = "<p class=\"é\" style='color:rgb(1,2,3)'>ü&#x1F600;<br/>&am<b>ß</b><!-- ☆ --></p>";
        let css = "/* ☆ */p>b,.é{background:linear-gradient(45deg,#fff,rgb(1,2,3) 20%);border:1px solid var(--ü,red)}@x;";
        for s in [html, css] {
            for (i, _) in s.char_indices() {
                parse(&html[..html.floor_char_boundary(i)], &css[..css.floor_char_boundary(i)]);
                parse(&s[i..], &s[..i]);
                parse(&s[..i], &s[i..]);
            }
        }
        for v in ["(", ")", "var(", "var(--x", "linear-gradient(", "linear-gradient()", "1", "-", "%", "é"] {
            for k in ["color", "background", "padding", "margin", "border", "font-size", "flex", "gap", "box-shadow",
                "grid-template-columns", "border-radius", "font-family", "animation", "line-height", "height"] {
                parse("<p>x", &format!("p{{{k}:{v}}}"));
            }
        }
    }
}
