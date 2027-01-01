//! Draws the page of a profile, see crate::markup for what it can have.
use super::*;
use crate::markup::{Block, Color, Fill, Flow, Font, Frame, Item, Len, Motion, Page, Place, Run};
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    /// GPUI paints gradients of two colors. The others become a small picture once.
    static PAINT: RefCell<HashMap<String, Arc<Image>>> = RefCell::default();
}
fn mix(stops: &[(f32, Color)], t: f32) -> [u8; 4] {
    let after = stops.iter().position(|s| s.0 >= t).unwrap_or(stops.len() - 1);
    let (a, b) = (stops[after.saturating_sub(1)], stops[after]);
    let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)).clamp(0., 1.) } else { 1. };
    let (a, b) = (a.1.to_be_bytes(), b.1.to_be_bytes());
    std::array::from_fn(|i| (f32::from(a[i]) * (1. - k) + f32::from(b[i]) * k).round() as u8)
}
fn painted(fill: &Fill) -> Option<Arc<Image>> {
    const N: u32 = 96;
    let (Fill::Linear(_, stops) | Fill::Radial(stops)) = fill else {
        return None;
    };
    if stops.is_empty() {
        return None;
    }
    let key = format!("{fill:?}");
    if let Some(image) = PAINT.with_borrow(|p| p.get(&key).cloned()) {
        return Some(image);
    }
    let image = image::RgbaImage::from_fn(N, N, |x, y| {
        let at = |n: u32| (n as f32 + 0.5) / N as f32 - 0.5;
        let (x, y) = (at(x), at(y));
        let t = match fill {
            Fill::Linear(angle, _) => {
                let (s, c) = angle.to_radians().sin_cos();
                (x * s - y * c) / (s.abs() + c.abs()) + 0.5
            }
            _ => x.hypot(y) * std::f32::consts::SQRT_2,
        };
        image::Rgba(mix(stops, t))
    });
    let mut png = std::io::Cursor::new(vec![]);
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    let image = Arc::new(Image::from_bytes(ImageFormat::Png, png.into_inner()));
    PAINT.with_borrow_mut(|p| {
        if p.len() >= 64 {
            p.clear()
        }
        p.insert(key, image.clone());
    });
    Some(image)
}
fn lay(fill: &Fill, round: f32, d: Div) -> Div {
    match fill {
        Fill::Plain(c) => d.bg(rgba(*c)),
        Fill::Linear(angle, stops) if stops.len() == 2 => d.bg(linear_gradient(
            *angle,
            linear_color_stop(rgba(stops[0].1), stops[0].0),
            linear_color_stop(rgba(stops[1].1), stops[1].0),
        )),
        _ => match painted(fill) {
            Some(image) => d.relative().child(
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(px(round))
                    .object_fit(ObjectFit::Fill),
            ),
            None => d,
        },
    }
}
fn family(name: &str) -> &str {
    match name {
        "serif" => "Georgia",
        "monospace" => "Consolas",
        "cursive" => "Segoe Script",
        "sans-serif" => "Segoe UI",
        name => name,
    }
}
fn letters(f: &Font, d: Div) -> Div {
    d.text_size(px(f.size))
        .line_height(px((f.size * f.line).round()))
        .when_some(f.color, |d, c| d.text_color(rgba(c)))
        .when(f.bold, |d| d.font_weight(FontWeight::BOLD))
        .when(f.italic, |d| d.italic())
        .when_some(f.family, |d, n| d.font_family(family(n).to_owned()))
}
fn length(n: Len) -> DefiniteLength {
    match n {
        Len::Px(n) => px(n).into(),
        Len::Part(n) => relative(n),
    }
}
/// Colors, sides and sizes of a box.
fn paint(f: &Frame, mut d: Div) -> Div {
    let [pt, pr, pb, pl] = f.pad.map(px);
    let [mt, mr, mb, ml] = f.margin.map(px);
    let [et, er, eb, el] = f.edge.map(px);
    if let Some(fill) = &f.bg {
        d = lay(fill, f.round, d)
    }
    if f.pad != [0.; 4] {
        d = d.pt(pt).pr(pr).pb(pb).pl(pl)
    }
    if f.margin != [0.; 4] {
        d = d.mt(mt).mr(mr).mb(mb).ml(ml)
    }
    if f.edge != [0.; 4] {
        d = d
            .border_t(et)
            .border_r(er)
            .border_b(eb)
            .border_l(el)
            .border_color(rgba(f.edge_color.unwrap_or(0xffffff40)))
    }
    d.when(f.auto[0], |d| d.ml_auto())
        .when(f.auto[1], |d| d.mr_auto())
        .when(f.round > 0., |d| d.rounded(px(f.round)))
        .when_some(f.width, |d, n| d.w(length(n)))
        .when_some(f.most, |d, n| d.max_w(length(n)))
        .when_some(f.height, |d, n| d.h(px(n)).overflow_hidden())
        .when_some(f.least, |d, n| d.min_h(px(n)))
        .when_some(f.opacity, |d, n| d.opacity(n))
        .when_some(f.shadow, |d, (x, y, blur, c)| {
            d.shadow(vec![BoxShadow {
                color: rgba(c).into(),
                offset: point(px(x), px(y)),
                blur_radius: px(blur),
                spread_radius: px(0.),
                inset: false,
            }])
        })
}
fn aligned(place: Place, d: Div) -> Div {
    match place {
        Place::Center => d.text_center(),
        Place::End => d.text_right(),
        _ => d,
    }
}
fn words(runs: &[Run]) -> AnyElement {
    let Some(first) = runs.first() else {
        return div().into_any_element();
    };
    let base = &first.font;
    // One text has one size. Words of different sizes go next to each other.
    if runs.iter().any(|r| r.font.size != base.size) {
        let mut line = row().flex_wrap().items_baseline().min_w_0();
        line = match base.place {
            Place::Center => line.justify_center(),
            Place::End => line.justify_end(),
            _ => line,
        };
        for r in runs {
            line = line.child(words(std::slice::from_ref(r)))
        }
        return line.into_any_element();
    }
    let (mut all, mut looks, mut fonts) = (String::new(), vec![], vec![]);
    for r in runs {
        let from = all.len();
        all.push_str(&r.text);
        let (at, f) = (from..all.len(), &r.font);
        looks.push((
            at.clone(),
            HighlightStyle {
                color: (f.color != base.color).then(|| rgba(f.color.unwrap_or(INK << 8 | 255)).into()),
                font_weight: (f.bold != base.bold).then_some(if f.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                }),
                font_style: (f.italic != base.italic).then_some(if f.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                }),
                background_color: f.back.map(|c| rgba(c).into()),
                underline: f.under.then(|| UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                strikethrough: f.strike.then(|| StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ));
        if f.family != base.family {
            fonts.push((at, family(f.family.unwrap_or("sans-serif")).to_owned().into()))
        }
    }
    let text = StyledText::new(all).with_highlights(looks);
    let text = if fonts.is_empty() {
        text
    } else {
        text.with_font_family_overrides(fonts)
    };
    aligned(base.place, letters(base, div()))
        .min_w_0()
        .child(text)
        .into_any_element()
}
/// Gives moving boxes names of their own.
struct Draw {
    still: bool,
    next: usize,
}
impl Draw {
    fn item(&mut self, item: &Item, parent: &Frame) -> AnyElement {
        match item {
            Item::Text(runs) => words(runs),
            Item::Line(items, place) => {
                let mut line = row().flex_wrap().min_w_0().gap(px(5.));
                line = match place {
                    Place::Center => line.justify_center(),
                    Place::End => line.justify_end(),
                    _ => line,
                };
                for i in items {
                    line = line.child(self.item(i, &Frame::default()))
                }
                line.into_any_element()
            }
            Item::Box(b) => {
                // The parts of a plain row share its width, like the tiles of a shelf.
                let share = parent.flow == Flow::Row
                    && b.frame.stands()
                    && b.frame.width.is_none()
                    && parent.justify.is_none();
                self.block(b, b.frame.grow.unwrap_or(share))
            }
        }
    }
    fn block(&mut self, b: &Block, grow: bool) -> AnyElement {
        let f = &b.frame;
        let mut d = paint(f, div()).min_w_0().when(grow, |d| d.flex_1());
        d = match f.flow {
            Flow::Column => d.flex().flex_col(),
            Flow::Row => d.flex(),
            Flow::Wrap => d.flex().flex_wrap(),
            Flow::Grid(n) => d.grid().grid_cols(n),
        };
        d = d.gap(px(f.gap.unwrap_or(if b.items.len() > 1 { 6. } else { 0. })));
        d = match f.justify {
            Some(Place::Center) => d.justify_center(),
            Some(Place::End) => d.justify_end(),
            Some(Place::Between) => d.justify_between(),
            _ => d,
        };
        d = match f.align {
            Some(Place::Center) => d.items_center(),
            Some(Place::Start) => d.items_start(),
            Some(Place::End) => d.items_end(),
            _ => d,
        };
        for i in &b.items {
            d = d.child(self.item(i, f))
        }
        let Some(motion) = f.motion.filter(|_| !self.still) else {
            return d.into_any_element();
        };
        self.next += 1;
        let base = f.opacity.unwrap_or(1.);
        let (time, move_it): (u64, fn(Div, f32, f32) -> Div) = match motion {
            Motion::Float => (3200, |d, t, _| {
                d.relative().top(px(-4. * (t * std::f32::consts::TAU).sin()))
            }),
            Motion::Pulse => (2000, |d, t, base| {
                d.opacity(base * (0.78 + 0.22 * (t * std::f32::consts::TAU).cos()))
            }),
            Motion::Blink => (1100, |d, t, base| d.opacity(if t < 0.5 { base } else { 0.15 })),
        };
        d.with_animation(
            ("page-motion", self.next),
            Animation::new(Duration::from_millis(time)).repeat().with_max_fps(30.),
            move |d, t| move_it(d, t, base),
        )
        .into_any_element()
    }
}
pub(super) fn body(page: &Page, still: bool) -> AnyElement {
    Draw { still, next: 0 }.block(&page.body, false)
}
/// The name, the picture's ring and the whole card follow the page too.
pub(super) fn dressed(frame: &Frame, d: Div) -> Div {
    paint(frame, d)
}
pub(super) fn heading(part: &(Frame, Font), d: Div) -> Div {
    letters(&part.1, paint(&part.0, d))
}
pub(super) fn empty(page: &Page) -> bool {
    page.body.items.is_empty()
}

/// Ready pages to start from, for people who write their own.
pub(super) const SAMPLES: [(&str, &str, &str); 5] = [
    (
        "Retro",
        r#"<section><h2>About me</h2><p>Building worlds after school.</p></section><div class="shelf"><div class="tile"><b>Listening to</b><p>Dream pop</p></div><div class="tile"><b>Playing</b><p>Co-op</p></div></div>"#,
        ".profile{background:linear-gradient(145deg,#251348,#112f46);border:2px solid #b38df2;border-radius:17px}.name{font-family:Georgia;color:#ffd7f7;font-size:24px}.avatar{border:3px solid #ffbbef;border-radius:48px}body{font-family:Tahoma;color:#ebedff;gap:7px}section{background:#100d27;padding:9px;border-radius:8px}h2{color:#ffb1ef}.shelf{display:flex;gap:7px}.tile{background:#28385e;padding:8px;border-radius:8px}b{color:#93eae9;font-size:12px}",
    ),
    (
        "Neon",
        r#"<div class="line"><span class="pill">plays hard</span> <span class="pill b">laughs loud</span> <span class="pill c">always late</span></div><div class="box"><h2>GG everyone</h2><p>Ranked until <b>2 am</b>, coffee until <i>noon</i>.</p></div><p class="foot">made with too little sleep</p>"#,
        ".profile{background:linear-gradient(160deg,#0b0820,#2a0a4a,#0a2a4a)}.name{color:#7df9ff;font-size:26px}.avatar{border:3px solid #ff2fd0;border-radius:48px;box-shadow:0 0 22px #ff2fd0}.line{text-align:center}.pill{background:#ff2fd0;color:#16041f;padding:4px 12px;border-radius:20px;font-weight:bold;font-size:12px}.b{background:#7df9ff}.c{background:#c6ff5e}.box{border:1px solid #7df9ff;border-radius:14px;padding:14px;background:rgba(125,249,255,.07)}h2{color:#c6ff5e;text-align:center}.foot{text-align:center;color:#a99cd8;font-size:12px}",
    ),
    (
        "Cozy",
        r#"<blockquote>Rain outside, lights low, everyone on one channel.</blockquote><div class="grid"><div class="card"><small>Reading</small><p>Old comics</p></div><div class="card"><small>Drinking</small><p>Hot cocoa</p></div><div class="card"><small>Playing</small><p>Farm games</p></div><div class="card"><small>Mood</small><p>Sleepy</p></div></div>"#,
        ".profile{background:linear-gradient(170deg,#4a2c2a,#2b1d1a)}.name{color:#ffe0b5;font-family:Georgia}.avatar{border:4px solid #ffcf8f;border-radius:48px}body{color:#ffeedd}blockquote{border-left:3px solid #ffb26b;padding:4px 12px;font-family:Georgia;font-style:italic;font-size:16px}.grid{display:grid;grid-template-columns:1fr 1fr;gap:8px}.card{background:#5c3a33;padding:10px;border-radius:12px}small{color:#ffbf86}",
    ),
    (
        "Mint",
        "<h1>Player two</h1><p>Always up for a game.</p><small>Available to play</small>",
        ".profile{background:linear-gradient(165deg,#0d3b36,#0c1f24)}.name{color:#8ff7d0}body{background:#103232;padding:14px;border-radius:16px}h1{color:#74f1c0}small{color:#9fc7c1;font-style:italic}",
    ),
    ("Empty", "", ""),
];
/// The colors of the simple editor: two for the card, the name, the ring and the box.
const COLORS: [[&str; 5]; 8] = [
    ["#3b2a5e", "#1b1830", "#ffd9c2", "#ffab6e", "#2c2346"],
    ["#0d4a5c", "#0b1d30", "#b8fff0", "#4fe0c8", "#0f3343"],
    ["#6b2434", "#2a0f1e", "#ffe3cf", "#ff7d6b", "#481a2a"],
    ["#24523a", "#0f2019", "#e0ffd6", "#8fe07a", "#1a3a2a"],
    ["#7a2f72", "#2b1140", "#ffdcf6", "#ff8fd8", "#52205a"],
    ["#23407a", "#0e1630", "#dbe8ff", "#7fb0ff", "#1a2c56"],
    ["#5c4415", "#21180a", "#fff0c2", "#ffcf5c", "#3d2e10"],
    ["#3a3d4a", "#17181f", "#f4f4fa", "#b9bccb", "#292b36"],
];
fn colored(i: usize) -> String {
    let [a, b, name, ring, section] = COLORS[i % COLORS.len()];
    format!(
        ".profile{{background:linear-gradient(165deg,{a},{b})}}.name{{color:{name}}}.avatar{{border:4px solid {ring};border-radius:48px}}section{{background:{section};padding:14px;border-radius:14px}}p{{color:#f3f0fa;font-size:14px}}"
    )
}
/// A page from plain words and one of the colors.
fn simple(words: &str, color: usize) -> (String, String) {
    let mut html = String::new();
    for line in words.trim().lines() {
        let line = line.trim();
        let safe = line.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        html += &format!("<p>{}</p>", if line.is_empty() { "&#160;" } else { &safe });
    }
    if !html.is_empty() {
        html = format!("<section>{html}</section>")
    }
    (html, colored(color))
}
/// The words and the color of a page that the simple editor made.
fn plain(html: &str, css: &str) -> Option<(String, usize)> {
    if html.trim().is_empty() && css.trim().is_empty() {
        return Some((String::new(), 0));
    }
    let color = (0..COLORS.len()).find(|i| colored(*i) == css.trim())?;
    if html.trim().is_empty() {
        return Some((String::new(), color));
    }
    let inner = html.trim().strip_prefix("<section>")?.strip_suffix("</section>")?;
    let mut lines = vec![];
    for line in inner.strip_prefix("<p>")?.strip_suffix("</p>")?.split("</p><p>") {
        lines.push(if line == "&#160;" {
            String::new()
        } else {
            line.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
        })
    }
    let words = lines.join("\n");
    (simple(&words, color).0 == html.trim()).then_some((words, color))
}
impl Room {
    pub(super) fn set_code(&mut self, html: &str, css: &str, cx: &mut Cx) {
        self.edit_css = false;
        self.html = input::code(cx, html);
        self.css = input::code(cx, css);
        let (words, color) = plain(html, css).unwrap_or_default();
        self.about = input::page(cx, "A few words about you", &words);
        self.about_color = color;
        self.own_page = plain(html, css).is_none();
        cx.observe(&self.about, |v, _, cx| {
            v.write_simple(cx);
            cx.notify()
        })
        .detach();
        for field in [&self.html, &self.css] {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
        }
        cx.notify()
    }
    /// What the simple editor says, as a page.
    fn write_simple(&mut self, cx: &mut Cx) {
        if self.styling || self.own_page {
            return;
        }
        let words = self.about.read(cx).content.to_string();
        let (html, css) = if words.trim().is_empty() && self.about_color == 0 {
            Default::default()
        } else {
            simple(&words, self.about_color)
        };
        self.html = input::code(cx, &html);
        self.css = input::code(cx, &css);
    }
    fn words_editor(&self, w: &Window, cx: &mut Cx) -> Div {
        if self.own_page {
            return col()
                .gap_2()
                .p_3()
                .rounded(px(14.))
                .bg(rgb(SIDE))
                .child(text(
                    "Your page is written in HTML. You can change it under HTML & CSS, or start over with plain words.",
                    13.5,
                    GRAY,
                ))
                .child(row().child(button(
                    "start-simple",
                    "pencil",
                    "Start over with words",
                    RAISED,
                    cx,
                    |v, w, cx| {
                        v.set_code("", "", cx);
                        v.about.focus_handle(cx).focus(w, cx)
                    },
                )));
        }
        let mut colors = row().gap_2();
        for (i, [a, b, _, ring, _]) in COLORS.iter().enumerate() {
            let c = |s: &str| rgba(crate::markup::color(s).unwrap_or(0xff));
            colors = colors.child(
                div()
                    .id(("about-color", i))
                    .size(px(38.))
                    .p(px(3.))
                    .rounded_full()
                    .border_2()
                    .border_color(if self.about_color == i { rgb(INK) } else { rgb(PANEL) })
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(GRAY)))
                    .child(
                        div()
                            .size_full()
                            .rounded_full()
                            .border_2()
                            .border_color(c(ring))
                            .bg(linear_gradient(
                                165.,
                                linear_color_stop(c(a), 0.),
                                linear_color_stop(c(b), 1.),
                            )),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.about_color = i;
                        v.write_simple(cx);
                        cx.notify()
                    })),
            );
        }
        col()
            .gap_3()
            .child(title("About you", 14.))
            .child(entry(&self.about, w, cx))
            .child(title("Colors", 14.))
            .child(colors)
    }
    fn code_editor(&self, w: &Window, cx: &mut Cx) -> Div {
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
                .px_2()
                .flex_1(),
            )
        }
        let tabs = segments(
            "source-tab",
            &[("", "HTML"), ("", "CSS")],
            usize::from(self.edit_css),
            cx,
            |v, i, w, cx| {
                v.edit_css = i == 1;
                let source = if v.edit_css { &v.css } else { &v.html };
                source.focus_handle(cx).focus(w, cx)
            },
        );
        let (html, css) = (&self.html.read(cx).content, &self.css.read(cx).content);
        let bytes = html.len() + css.len();
        let skipped = crate::markup::parse(html, css).skipped;
        let field = if self.edit_css { &self.css } else { &self.html };
        col()
            .gap_3()
            .child(
                row().gap_3().child(div().flex_1().child(tabs)).child(text(
                    format!("{:.1} of 8 KB", bytes as f32 / 1024.),
                    12.5,
                    if bytes > crate::markup::LIMIT { ROSE } else { GRAY },
                )),
            )
            .child(self.enter_panel(("code-page", self.edit_css as usize), entry(field, w, cx)))
            .when(!skipped.is_empty(), |d| {
                let some: Vec<_> = skipped.iter().take(4).map(String::as_str).collect();
                d.child(text(
                    format!("Left out, because Sandio doesn’t know it: {}", some.join("   ·   ")),
                    12.5,
                    SAND,
                ))
            })
            .child(
                row()
                    .gap_2()
                    .child(button("import", "file", "Load .html", RAISED, cx, |v, _, cx| {
                        v.choose(Picker::Page, cx)
                    }))
                    .child(button("copy-page", "copy", "Copy page", RAISED, cx, |v, _, cx| {
                        let markup = format!(
                            "<style>{}</style>\n{}",
                            v.css.read(cx).content,
                            v.html.read(cx).content
                        );
                        cx.write_to_clipboard(ClipboardItem::new_string(markup));
                        v.notify("Page copied.", cx)
                    })),
            )
            .child(title("Start from", 14.))
            .child(examples)
            .child(text(
                "Use .profile, .name, .avatar and .status to style the card itself.",
                12.5,
                GRAY,
            ))
    }
    pub(super) fn edit_profile(&self, w: &Window, cx: &mut Cx) -> Div {
        let tabs = segments(
            "profile-kind",
            &[("image", "Simple"), ("detail", "HTML & CSS")],
            usize::from(self.styling),
            cx,
            |v, i, w, cx| {
                if (i == 1) == v.styling {
                    return;
                }
                let (html, css) = (
                    v.html.read(cx).content.to_string(),
                    v.css.read(cx).content.to_string(),
                );
                v.set_code(&html, &css, cx);
                v.styling = i == 1;
                if v.styling {
                    v.html.focus_handle(cx).focus(w, cx)
                } else {
                    v.name.focus_handle(cx).focus(w, cx)
                }
            },
        );
        // The form scrolls. What others see and the buttons stay where they are.
        let height = (w.viewport_size().height - px(210.)).min(px(600.));
        let left = col().gap_3().child(tabs).map(|d| {
            if self.styling {
                d.child(self.code_editor(w, cx))
            } else {
                d.child(self.appearance(w, cx)).child(self.words_editor(w, cx))
            }
        });
        let page = crate::markup::parse(&self.html.read(cx).content, &self.css.read(cx).content);
        let right = col()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(title("This is what others see", 14.))
            .child(self.profile_card(
                card::Who {
                    id: None,
                    name: self.name.read(cx).content.to_string(),
                    real: None,
                    here: true,
                    status: Some(self.status.read(cx).content.trim().to_owned()),
                    chips: self.chips_of(&self.mesh.person(), self.open().and_then(|r| r.role.as_deref())),
                },
                &self.preview,
                &page,
                230.,
            ));
        col()
            .gap_4()
            .child(
                row()
                    .h(height)
                    .gap_5()
                    .items_start()
                    .child(
                        div()
                            .id(("profile-form", usize::from(self.styling)))
                            .w(px(440.))
                            .flex_none()
                            .h_full()
                            .overflow_y_scroll()
                            .child(left),
                    )
                    .child(
                        div()
                            .id("profile-preview")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .child(right),
                    ),
            )
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(button("discard", "", "Cancel", RAISED, cx, Self::close))
                    .child(button(
                        "save-profile",
                        "check",
                        "Save profile",
                        ACCENT,
                        cx,
                        Self::save_name,
                    )),
            )
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn words_become_a_page_and_come_back() {
    for (i, words) in ["Hi & <b>\n\nsecond line", "", "é ☆"].into_iter().enumerate() {
        let (html, css) = simple(words, i + 3);
        assert_eq!(plain(&html, &css), Some((words.to_owned(), i + 3)));
        let page = crate::markup::parse(&html, &css);
        assert!(page.skipped.is_empty(), "{:?}", page.skipped);
        assert_eq!(empty(&page), words.is_empty());
    }
    assert_eq!(plain("<p>own</p>", ""), None);
    assert_eq!(plain("", ""), Some(Default::default()));
    for (name, h, s) in SAMPLES {
        let page = crate::markup::parse(h, s);
        assert!(page.skipped.is_empty(), "{name}: {:?}", page.skipped);
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn gradients_go_from_the_first_color_to_the_last() {
    let fill = Fill::Linear(90., vec![(0., 0xff0000ff), (0.5, 0x00ff00ff), (1., 0x0000ffff)]);
    let image = image::load_from_memory(&painted(&fill).unwrap().bytes).unwrap().to_rgba8();
    assert!(image.get_pixel(0, 40)[0] > 240 && image.get_pixel(95, 40)[2] > 240);
    assert!(image.get_pixel(48, 9)[1] > 240);
    let up = Fill::Linear(180., vec![(0., 0xff), (1., 0xffffffff), (1., 0xffffffff)]);
    let image = image::load_from_memory(&painted(&up).unwrap().bytes).unwrap().to_rgba8();
    assert!(image.get_pixel(3, 0)[0] < 10 && image.get_pixel(3, 95)[0] > 245);
}
