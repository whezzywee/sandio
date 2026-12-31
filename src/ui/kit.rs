//! Sandio's look in one place: controls, surfaces and motion that every screen shares.
use super::*;

pub(super) const SPRING: SpringConfig = SpringConfig::new(420., 34., 1.);

struct Tip(SharedString, Instant);
/// Whether a menu or a dialog is open, and since when that is so.
static COVER: std::sync::Mutex<(u8, Option<Instant>)> = std::sync::Mutex::new((0, None));
pub(super) fn cover(menu: bool, dialog: bool) {
    let now = u8::from(menu) + 2 * u8::from(dialog);
    let mut cover = COVER.lock().unwrap();
    if cover.0 != now {
        *cover = (now, Some(Instant::now()));
    }
}
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // A tip from below would cover what just opened. It can still come half a second late.
        let (cover, since) = *COVER.lock().unwrap();
        if cover & 1 != 0 || since.is_some_and(|t| self.1 < t + Duration::from_millis(500)) {
            return div();
        }
        div().pt_2().child(
            text(self.0.clone(), 12.5, INK)
                .font_family("Segoe UI")
                .px(px(10.))
                .py(px(5.))
                .rounded(px(8.))
                .bg(rgb(RAISED))
                .border_1()
                .border_color(rgb(LINE))
                .shadow_lg(),
        )
    }
}
pub(super) fn tip(
    label: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label = label.into();
    move |_, cx| cx.new(|_| Tip(label.clone(), Instant::now())).into()
}

/// A panel that floats on the window's background.
pub(super) fn island() -> Div {
    col()
        .rounded(px(16.))
        .bg(rgb(SIDE))
        .border_1()
        .border_color(rgb(LINE))
}

/// A round control with only an icon. The label shows on hover.
pub(super) fn round(
    id: impl Into<ElementId>,
    sym: &str,
    label: impl Into<SharedString>,
    size: f32,
    (bg, fg): (u32, u32),
    cx: &mut Cx,
    f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .size(px(size))
        .flex_none()
        .justify_center()
        .rounded_full()
        .bg(rgb(bg))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(bg).blend(rgba(0xffffff1c))))
        .active(|s| s.opacity(0.7))
        .tooltip(tip(label))
        .child(icon(sym, size * 0.47, fg))
        .on_click(cx.listener(move |v, _, w, cx| {
            f(v, w, cx);
            cx.stop_propagation();
            cx.notify()
        }))
}

/// An on/off switch whose knob slides.
pub(super) fn switch(on: bool) -> Div {
    div()
        .relative()
        .flex_none()
        .w(px(42.))
        .h(px(24.))
        .rounded_full()
        .bg(rgb(if on { ACCENT } else { 0x474754 }))
        .child(
            div()
                .absolute()
                .top(px(3.))
                .size(px(18.))
                .rounded_full()
                .bg(rgb(if on { DARK } else { INK }))
                .with_spring(
                    "knob",
                    SpringAnimation::new(SPRING).to(if on { 21f32 } else { 3. }),
                    |d, x: f32| d.left(px(x)),
                ),
        )
}

/// One setting: the whole row turns it on and off.
pub(super) fn option(
    id: impl Into<ElementId>,
    sym: &str,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    on: bool,
    cx: &mut Cx,
    f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    choice(id, sym, label, hint, cx, f).child(switch(on))
}

/// One line in a list of things to open.
pub(super) fn choice(
    id: impl Into<ElementId>,
    sym: &str,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    cx: &mut Cx,
    f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    let hint = hint.into();
    row()
        .id(id)
        .w_full()
        .flex_none()
        .gap_3()
        .px_3()
        .py(px(10.))
        .rounded(px(12.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(RAISED)))
        .child(badge_icon(sym, 34., SAND))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(title(label, 14.5))
                .when(!hint.is_empty(), |d| d.child(text(hint, 12.5, GRAY))),
        )
        .on_click(cx.listener(move |v, _, w, cx| {
            f(v, w, cx);
            cx.notify()
        }))
}
pub(super) fn badge_icon(sym: &str, n: f32, color: u32) -> Div {
    row()
        .size(px(n))
        .flex_none()
        .justify_center()
        .rounded(px(n * 0.32))
        .bg(rgb(color).opacity(0.13))
        .child(icon(sym, n * 0.53, color))
}

/// A few choices next to each other. The highlight slides to the chosen one.
pub(super) fn segments(
    id: &'static str,
    items: &[(&str, &str)],
    chosen: usize,
    cx: &mut Cx,
    f: impl Fn(&mut Room, usize, &mut Window, &mut Cx) + Clone + 'static,
) -> Div {
    let n = items.len() as f32;
    let mut bar = row().relative().size_full().child(
        div()
            .absolute()
            .top_0()
            .h_full()
            .w(relative(1. / n))
            .rounded(px(9.))
            .bg(rgb(RAISED))
            .with_spring(
                id,
                SpringAnimation::new(SPRING).to(chosen as f32 / n),
                |d, x: f32| d.left(relative(x)),
            ),
    );
    for (i, (sym, label)) in items.iter().enumerate() {
        let f = f.clone();
        let color = if i == chosen { INK } else { GRAY };
        bar = bar.child(
            row()
                .id((id, i))
                .flex_1()
                .h_full()
                .gap_2()
                .justify_center()
                .cursor_pointer()
                .rounded(px(9.))
                .hover(|s| s.bg(rgba(0xffffff08)))
                .when(!sym.is_empty(), |d| {
                    d.child(icon(sym, 16., if i == chosen { SAND } else { GRAY }))
                })
                .child(text(label.to_string(), 13.5, color).font_weight(FontWeight::SEMIBOLD))
                .on_click(cx.listener(move |v, _, w, cx| {
                    f(v, i, w, cx);
                    cx.notify()
                })),
        );
    }
    div()
        .w_full()
        .flex_none()
        .h(px(42.))
        .p(px(4.))
        .rounded(px(13.))
        .bg(rgb(BASE))
        .child(bar)
}

/// Something is happening. Always next to words that say what.
pub(super) fn spinner(id: impl Into<ElementId>, n: f32, color: u32) -> impl IntoElement {
    icon("spin", n, color).with_animation(
        id,
        Animation::new(Duration::from_millis(850))
            .repeat()
            .with_max_fps(60.),
        |s, t| s.with_transformation(Transformation::rotate(percentage(t))),
    )
}
/// Waves that spread from whatever is in the middle, for ringing and searching.
pub(super) fn waves(
    key: &'static str,
    n: f32,
    inner: f32,
    color: u32,
    middle: impl IntoElement,
) -> Div {
    let mut area = row().relative().flex_none().size(px(n)).justify_center();
    for i in 0..3u64 {
        area = area.child(
            div()
                .absolute()
                .rounded_full()
                .bg(rgb(color).opacity(0.16))
                .border_1()
                .border_color(rgb(color).opacity(0.5))
                .with_animation(
                    (key, i as usize),
                    Animation::new(Duration::from_millis(2600))
                        .repeat()
                        .with_max_fps(40.),
                    move |d, t| {
                        let p = (t + i as f32 / 3.).fract();
                        let size = inner + (n - inner) * (1. - (1. - p).powi(2));
                        d.size(px(size))
                            .left(px((n - size) / 2.))
                            .top(px((n - size) / 2.))
                            .opacity((1. - p) * 0.9)
                    },
                ),
        );
    }
    area.child(div().relative().child(middle))
}
/// A thin moving line for work without a known end.
pub(super) fn beam(id: &'static str) -> Div {
    div()
        .relative()
        .w_full()
        .h(px(3.))
        .flex_none()
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(RAISED))
        .child(
            div()
                .absolute()
                .h_full()
                .w(relative(0.32))
                .rounded_full()
                .bg(rgb(ACCENT))
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(1300))
                        .repeat()
                        .with_easing(ease_in_out)
                        .with_max_fps(60.),
                    |d, t| d.left(relative(t * 1.32 - 0.32)),
                ),
        )
}
/// Placeholder that breathes until the real thing is there.
pub(super) fn ghost(id: impl Into<ElementId>, d: Div) -> impl IntoElement {
    d.bg(rgb(RAISED)).with_animation(
        id,
        Animation::new(Duration::from_millis(1400))
            .repeat()
            .with_max_fps(30.),
        |d, t| d.opacity(0.42 + 0.3 * (t * std::f32::consts::TAU).cos()),
    )
}

const TILES: [(u32, u32); 6] = [
    (0xffb27a, 0xd9634f),
    (0xf3a7b8, 0xa8506f),
    (0x9fb4f2, 0x5560a8),
    (0x86dcc0, 0x2f8274),
    (0xf0cf7c, 0xb9803a),
    (0xc9a6ee, 0x7850a8),
];
/// A room's letter on its own colour, so rooms can be told apart at a glance.
/// The colour comes from the room's id, so a new name or another device keeps it.
pub(super) fn tile(name: &str, tag: crate::trust::Tag, n: f32) -> Div {
    let (a, b) = TILES[usize::from(tag[0]) % TILES.len()];
    row()
        .size(px(n))
        .flex_none()
        .justify_center()
        .rounded(px(n * 0.32))
        .bg(linear_gradient(
            145.,
            linear_color_stop(rgb(a), 0.),
            linear_color_stop(rgb(b), 1.),
        ))
        .child(
            text(
                name.chars().take(1).collect::<String>().to_uppercase(),
                n * 0.47,
                0xffffff,
            )
            .font_weight(FontWeight::BOLD),
        )
}
pub(super) fn chip(label: impl Into<SharedString>, color: u32) -> Div {
    text(label, 11., color)
        .font_weight(FontWeight::SEMIBOLD)
        .flex_none()
        .px(px(7.))
        .py(px(1.))
        .rounded_full()
        .bg(rgb(color).opacity(0.14))
}
