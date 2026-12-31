//! A small profile-only renderer. No browser, I/O, event handlers, or script execution.
use super::*;

type Parsed<T> = std::result::Result<T, &'static str>;
#[derive(Clone, Default)]
struct Style {
    gradient: Option<(f32, u32, u32)>,
    edge: Option<(f32, u32)>,
    font: Option<String>,
    horizontal: bool,
    gap: Option<f32>,
    decoration: bool,
    color: Option<u32>,
    bg: Option<u32>,
    size: Option<f32>,
    round: f32,
    pad: f32,
    bold: bool,
    center: bool,
    italic: bool,
}
#[derive(Clone)]
struct Node {
    style: Style,
    content: String,
    children: Vec<Node>,
}
#[derive(Clone)]
pub(super) struct Card(Node, Style, Style, Style);

fn color(s: &str) -> Parsed<u32> {
    let s = s
        .strip_prefix('#')
        .ok_or("Use a hex color such as #aabbee.")?;
    if !(s.len() == 3 || s.len() == 6) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Use #rgb or #rrggbb colors.");
    }
    let v = u32::from_str_radix(s, 16).map_err(|_| "Invalid color.")?;
    Ok(if s.len() == 3 {
        ((v & 0xf00) << 8 | (v & 0xf0) << 4 | (v & 15)) * 17
    } else {
        v
    })
}
fn pixels(s: &str) -> Parsed<f32> {
    s.trim_end_matches("px")
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or("Use a size in pixels such as 16px.")
}
fn declarations(s: &str, style: &mut Style) -> Parsed<()> {
    for entry in s.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let (key, value) = entry
            .split_once(':')
            .ok_or("Use a colon between each property and value.")?;
        let value = value.trim();
        match key.trim() {
            "color" => style.color = Some(color(value)?),
            "background" if value.starts_with("linear-gradient(") => {
                let values = value[16..]
                    .strip_suffix(')')
                    .ok_or("Close linear-gradient().")?
                    .split(',')
                    .map(str::trim)
                    .collect::<Vec<_>>();
                let (angle, a, b) = match values.as_slice() {
                    [a, b] => (180., a, b),
                    [angle, a, b] => (
                        pixels(
                            angle
                                .strip_suffix("deg")
                                .ok_or("Use 135deg or another angle.")?,
                        )?
                        .rem_euclid(360.),
                        a,
                        b,
                    ),
                    _ => return Err("Use linear-gradient(135deg, #123, #456)."),
                };
                style.gradient = Some((angle, color(a)?, color(b)?));
            }
            "background" | "background-color" => {
                style.bg = Some(color(value)?);
                style.gradient = None;
            }
            "border" => {
                let mut parts = value.split_whitespace();
                let width = pixels(parts.next().unwrap_or(""))?.clamp(0., 6.);
                if parts.next() != Some("solid") {
                    return Err("Use a border such as 1px solid #abc.");
                }
                style.edge = Some((width, color(parts.next().unwrap_or(""))?));
            }
            "display" if matches!(value, "flex" | "block") => style.horizontal = value == "flex",
            "gap" => style.gap = Some(pixels(value)?.clamp(0., 24.)),
            "text-decoration" => style.decoration = value == "underline",
            "font-family" => {
                let font = value.trim_matches(['\'', '"']);
                style.font = Some(
                    match font {
                        "monospace" => "Consolas",
                        "serif" => "Georgia",
                        "sans-serif" => "Segoe UI",
                        "Georgia" | "Tahoma" | "Consolas" | "Arial" | "Verdana" | "Impact"
                        | "Comic Sans MS" | "Segoe UI" | "Courier New" => font,
                        _ => {
                            return Err(
                                "Use a local font such as Tahoma, Georgia, Arial or monospace.",
                            );
                        }
                    }
                    .to_string(),
                );
            }
            "border-radius" => style.round = pixels(value)?.clamp(0., 64.),
            "padding" => style.pad = pixels(value)?.clamp(0., 18.),
            "font-size" => style.size = Some(pixels(value)?.clamp(11., 28.)),
            "font-weight" => style.bold = matches!(value, "bold" | "600" | "700" | "800" | "900"),
            "font-style" => style.italic = value == "italic",
            "text-align" => style.center = value == "center",
            _ => return Err("Unsupported CSS property. Use the examples below."),
        }
    }
    Ok(())
}
fn node(n: roxmltree::Node<'_, '_>, rules: &[(&str, &str)], depth: u8) -> Parsed<Node> {
    if depth > 8 {
        return Err("Keep the markup within eight levels.");
    }
    let tag = n.tag_name().name();
    if !matches!(
        tag,
        "section"
            | "header"
            | "footer"
            | "article"
            | "aside"
            | "main"
            | "h3"
            | "ul"
            | "li"
            | "blockquote"
            | "code"
            | "hr"
            | "body"
            | "h1"
            | "h2"
            | "p"
            | "span"
            | "div"
            | "b"
            | "strong"
            | "i"
            | "em"
            | "small"
            | "br"
    ) {
        return Err("Use headings, paragraphs, div, span or simple text formatting.");
    }
    if n.attributes()
        .any(|a| !matches!(a.name(), "class" | "style" | "id"))
    {
        return Err("Only class, id and style attributes are supported.");
    }
    let mut style = Style {
        size: match tag {
            "h1" => Some(22.),
            "h2" => Some(18.),
            "h3" => Some(16.),
            "small" => Some(12.),
            _ => None,
        },
        bold: matches!(tag, "b" | "strong" | "h1" | "h2" | "h3"),
        italic: matches!(tag, "i" | "em"),
        ..Default::default()
    };
    for &(selector, decl) in rules {
        if tag == selector
            || selector == "*"
            || selector.strip_prefix('.').is_some_and(|s| {
                n.attribute("class")
                    .unwrap_or_default()
                    .split_whitespace()
                    .any(|c| c == s)
            })
            || selector
                .strip_prefix('#')
                .is_some_and(|s| n.attribute("id") == Some(s))
        {
            declarations(decl, &mut style)?
        }
    }
    if let Some(d) = n.attribute("style") {
        declarations(d, &mut style)?
    }
    if tag == "hr" {
        style.pad = 1.;
        style.bg = Some(style.bg.unwrap_or(0x757792));
    }
    if tag == "code" {
        style.font = Some("Consolas".into())
    }
    let mut children = vec![];
    for child in n.children() {
        if child.is_element() {
            children.push(node(child, rules, depth + 1)?)
        } else if child.is_text() {
            let s = child.text().unwrap_or_default().trim();
            if !s.is_empty() {
                children.push(Node {
                    style: Style::default(),
                    content: if tag == "li" {
                        format!("•  {s}")
                    } else {
                        s.to_string()
                    },
                    children: vec![],
                })
            }
        }
    }
    Ok(Node {
        style,
        children,
        content: if tag == "br" {
            " ".into()
        } else {
            String::new()
        },
    })
}
pub(super) fn parse(html: &str, css: &str) -> Parsed<Card> {
    if html.len() + css.len() > 8192 {
        return Err("Use at most 8 KB for the HTML and CSS together.");
    }
    let mut rest = css.trim();
    let mut rules = Vec::new();
    while !rest.is_empty() {
        let (selector, r) = rest
            .split_once('{')
            .ok_or("Add an opening brace to the CSS rule.")?;
        let (d, tail) = r
            .split_once('}')
            .ok_or("Close the CSS rule with a brace.")?;
        let selector = selector.trim();
        if selector.is_empty()
            || !selector
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"*.-#_".contains(&c))
        {
            return Err("Select a tag, .class or #id in each CSS rule.");
        }
        declarations(d, &mut Style::default())?;
        rules.push((selector, d));
        rest = tail.trim();
    }
    let source = format!(
        "<body>{}</body>",
        html.replace("<br>", "<br/>").replace("<hr>", "<hr/>")
    );
    let doc = roxmltree::Document::parse_with_options(
        &source,
        roxmltree::ParsingOptions {
            nodes_limit: 160,
            ..Default::default()
        },
    )
    .map_err(|_| "Close your HTML tags, quote attributes and use &amp; for an ampersand.")?;
    let special = |class: &str| -> Parsed<Style> {
        let mut s = Style::default();
        for &(selector, d) in &rules {
            if selector == class {
                declarations(d, &mut s)?;
            }
        }
        Ok(s)
    };
    Ok(Card(
        node(doc.root_element(), &rules, 0)?,
        special(".profile")?,
        special(".name")?,
        special(".avatar")?,
    ))
}
impl Style {
    fn paint(&self, d: Div) -> Div {
        d.when_some(self.color, |d, v| d.text_color(rgb(v)))
            .when_some(self.bg, |d, v| d.bg(rgb(v)))
            .when_some(self.gradient, |d, (a, v, w)| {
                d.bg(linear_gradient(
                    a,
                    linear_color_stop(rgb(v), 0.),
                    linear_color_stop(rgb(w), 1.),
                ))
            })
            .when_some(self.edge, |d, (w, c)| d.border(px(w)).border_color(rgb(c)))
            .when_some(self.font.clone(), |d, f| d.font_family(f))
            .when_some(self.size, |d, n| {
                d.text_size(px(n)).line_height(px(n * 1.3))
            })
            .when(self.pad > 0., |d| d.p(px(self.pad)))
            .when(self.round > 0., |d| d.rounded(px(self.round)))
            .when(self.bold, |d| d.font_weight(FontWeight::BOLD))
            .when(self.italic, |d| d.italic())
            .when(self.center, |d| d.text_center())
            .when(self.decoration, |d| d.underline())
    }
}
impl Node {
    fn view(&self) -> Div {
        let s = &self.style;
        let mut d = s.paint(
            col()
                .flex_none()
                .w_full()
                .min_w_0()
                .gap(px(s.gap.unwrap_or(4.)))
                .overflow_hidden()
                .when(s.horizontal, |d| d.flex_row()),
        );
        if !self.content.is_empty() {
            d = d.child(self.content.clone())
        }
        for n in &self.children {
            d = d.child(n.view().when(s.horizontal, |d| d.flex_1().w_auto()))
        }
        d
    }
}
impl Card {
    pub(super) fn view(&self) -> impl IntoElement {
        div()
            .id("card-scroll")
            .w_full()
            .max_h(px(186.))
            .overflow_y_scroll()
            .text_size(px(14.))
            .child(self.0.view())
    }
}
const SAMPLES: [(&str, &str, &str); 4] = [
    (
        "Retro",
        r#"<section><h2>About me</h2><p>Building worlds after school.</p></section><div class="shelf"><div class="tile"><b>Listening to</b><p>Dream pop</p></div><div class="tile"><b>Playing</b><p>Co-op</p></div></div>"#,
        ".profile{background:linear-gradient(145deg,#251348,#112f46);border:2px solid #b38df2;border-radius:17px}.name{font-family:Georgia;color:#ffd7f7;font-size:24px}.avatar{border:3px solid #ffbbef;border-radius:48px}body{font-family:Tahoma;color:#ebedff;gap:7px}section{background:#100d27;padding:9px;border-radius:8px}h2{color:#ffb1ef}.shelf{display:flex;gap:7px}.tile{background:#28385e;padding:8px;border-radius:8px}b{color:#93eae9;font-size:12px}",
    ),
    (
        "Orbit",
        r#"<h2>After hours</h2><p>Music, maps and co-op.</p><div class="tag">SQUAD LEADER</div>"#,
        "body{background:#19162f;padding:12px;border-radius:14px} h2{color:#cfbaff} .tag{background:#403071;color:#eddcff;padding:6px;border-radius:8px;text-align:center}",
    ),
    (
        "Mint",
        "<h1>Player two</h1><p>Always up for a game.</p><small>Available to play</small>",
        "body{background:#103232;padding:14px;border-radius:16px} h1{color:#74f1c0} small{color:#9fc7c1;font-style:italic}",
    ),
    ("Clear", "", ""),
];
impl Room {
    pub(super) fn set_code(&mut self, html: &str, css: &str, cx: &mut Cx) {
        self.edit_css = false;
        self.html = input::code(cx, html);
        self.css = input::code(cx, css);
        for field in [&self.html, &self.css] {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
        }
        cx.notify()
    }
    pub(super) fn profile_page(
        &self,
        look: &Look,
        name: String,
        person: Option<PeerId>,
        parsed: Parsed<&Card>,
    ) -> Div {
        let mut page = col()
            .w_full()
            .rounded(px(17.))
            .bg(rgb(SIDE))
            .overflow_hidden();
        let mut label = title(name, 21.).truncate();
        let mut outer = div().rounded_full().flex_none();
        if let Ok(c) = parsed {
            page = c.1.paint(page);
            label = c.2.paint(label);
            outer = c.3.paint(outer);
        }
        let face = if person.is_some() {
            self.avatar(person, "", 76., self.talking.contains(&person))
        } else {
            Self::portrait(
                look.face.frame(
                    !self.config.reduce_motion && (self.try_motion || self.talking.contains(&None)),
                ),
                76.,
                false,
            )
        };
        page.child(
            div()
                .relative()
                .h(px(113.))
                .flex_none()
                .child(self.cover("profile-cover", Some(&look.cover))),
        )
        .child(
            col()
                .px_4()
                .mt(px(-40.))
                .gap_1()
                .child(row().child(outer.child(face)))
                .child(label)
                .child(
                    row()
                        .gap_2()
                        .child(dot(GREEN))
                        .child(text("Online", 13., GRAY)),
                ),
        )
        .child(div().p_3().child(match parsed {
            Ok(c) => c.view().into_any_element(),
            Err(e) => text(e, 13., 0xff9bad).into_any_element(),
        }))
    }
    pub(super) fn edit_profile(&self, w: &Window, cx: &mut Cx) -> Div {
        let mut tabs = row().gap_2();
        for (id, label, code) in [
            ("visual", "Appearance", false),
            ("markup", "HTML & CSS", true),
        ] {
            tabs = tabs.child(
                button(
                    id,
                    "",
                    label,
                    if self.styling == code { BLUE } else { RAISED },
                    cx,
                    move |v, w, cx| {
                        v.styling = code;
                        v.edit_css = false;
                        if code {
                            v.html.focus_handle(cx).focus(w, cx)
                        } else {
                            v.name.focus_handle(cx).focus(w, cx)
                        }
                    },
                )
                .flex_1(),
            )
        }
        let mut left = col().w(px(450.)).gap_3().child(tabs);
        if self.styling {
            let mut examples = row().gap_2();
            for (i, (label, h, s)) in SAMPLES.into_iter().enumerate() {
                examples = examples.child(
                    button(("preset", i), "", label, RAISED, cx, move |v, w, cx| {
                        let markup = h.replace("><", ">\n<");
                        let css = s
                            .replace('{', " {\n  ")
                            .replace(';', ";\n  ")
                            .replace('}', "\n}\n");
                        v.set_code(&markup, &css, cx);
                        v.html.focus_handle(cx).focus(w, cx)
                    })
                    .flex_1(),
                )
            }
            let mut tabs = row().gap_2();
            for (css, label) in [(false, "HTML"), (true, "CSS")] {
                tabs = tabs.child(
                    button(
                        ("source-tab", css as usize),
                        "",
                        label,
                        if self.edit_css == css { 0x414876 } else { SIDE },
                        cx,
                        move |v, w, cx| {
                            v.edit_css = css;
                            let source = if css { &v.css } else { &v.html };
                            source.focus_handle(cx).focus(w, cx)
                        },
                    )
                    .h(px(29.)),
                );
            }
            let bytes = self.html.read(cx).content.len() + self.css.read(cx).content.len();
            let field = if self.edit_css { &self.css } else { &self.html };
            left = left
                .child(tabs.child(div().flex_1()).child(text(
                    format!("{bytes} / 8192 bytes"),
                    12.,
                    if bytes > 8192 { RED } else { GRAY },
                )))
                .child(self.enter_panel(("code-page", self.edit_css as usize), entry(field, w, cx)))
                .child(text(
                    "Drop an .html file here or choose a theme below.",
                    13.,
                    LILAC,
                ))
                .child(
                    row()
                        .gap_2()
                        .child(button(
                            "import",
                            "file",
                            "Load .html",
                            RAISED,
                            cx,
                            |v, _, cx| v.choose(Picker::Page, cx),
                        ))
                        .child(button(
                            "copy-page",
                            "copy",
                            "Copy page",
                            RAISED,
                            cx,
                            |v, _, cx| {
                                let markup = format!(
                                    "<style>{}</style>\n{}",
                                    v.css.read(cx).content,
                                    v.html.read(cx).content
                                );
                                cx.write_to_clipboard(ClipboardItem::new_string(markup));
                                v.notify("Profile source copied.", cx)
                            },
                        )),
                )
                .child(title("Themes", 14.))
                .child(examples);
        } else {
            left = left.child(self.appearance(w, cx))
        }
        let parsed = parse(&self.html.read(cx).content, &self.css.read(cx).content);
        let card = self.profile_page(
            &self.preview,
            self.name.read(cx).content.to_string(),
            None,
            parsed.as_ref().map_err(|e| *e),
        );
        let right = col()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(title("Live preview", 15.))
                    .when(!self.config.reduce_motion, |d| {
                        d.child(
                            button(
                                "talk-preview",
                                "mic",
                                if self.try_motion {
                                    "Stop preview"
                                } else {
                                    "Preview avatar"
                                },
                                if self.try_motion { BLUE } else { RAISED },
                                cx,
                                |v, _, _| v.try_motion = !v.try_motion,
                            )
                            .h(px(28.))
                            .px_2(),
                        )
                    }),
            )
            .child(card);
        col()
            .gap_3()
            .child(div().flex().gap_5().child(left).child(right))
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(button("discard", "", "Cancel", RAISED, cx, Self::close))
                    .child(button(
                        "save-profile",
                        "check",
                        "Save profile",
                        BLUE,
                        cx,
                        Self::save_name,
                    )),
            )
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn templates_and_restrictions() {
    for (_, h, s) in SAMPLES {
        assert!(parse(h, s).is_ok())
    }
    assert!(parse("<script>bad</script>", "").is_err());
    assert!(parse("<p onclick=\"x\">a</p>", "").is_err());
    assert!(parse("", "p{background:url(https://example.org)}").is_err());
    assert!(parse("<p>x</p>", "p{padding:NaN}").is_err());
    assert_eq!(color("#abc"), Ok(0xaabbcc));
    let c = parse("<p class=\"badge\">Hi</p>", ".badge{color:#f2a}").unwrap();
    assert_eq!(c.0.children[0].style.color, Some(0xff22aa));
}
