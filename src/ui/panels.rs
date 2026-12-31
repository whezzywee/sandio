//! The chat and people panels can sit on any side or float anywhere, like windows on a
//! desktop: drag one by its top to move it, and its edges to resize it.
use super::*;
use crate::room::{Dock, Panels, Place};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Which {
    Chat,
    People,
}
impl Panels {
    fn get(&self, which: Which) -> Place {
        match which {
            Which::Chat => self.chat,
            Which::People => self.people,
        }
    }
    fn at(&mut self, which: Which) -> &mut Place {
        match which {
            Which::Chat => &mut self.chat,
            Which::People => &mut self.people,
        }
    }
    pub(super) fn side(&self) -> f32 {
        within(self.side, 210., 420.)
    }
}
/// Settings come from a file, so anything can be in there.
fn within(n: f32, low: f32, high: f32) -> f32 {
    if n.is_finite() {
        n.max(low).min(high.max(low))
    } else {
        low
    }
}
const SMALL: (f32, f32) = (230., 200.);
/// What always stays for the call or the chat itself.
const REST: (f32, f32) = (380., 230.);
impl Place {
    fn docked(&self, desk: Size<Pixels>) -> f32 {
        let (w, h) = (f32::from(desk.width), f32::from(desk.height));
        match self.dock {
            Dock::Top | Dock::Bottom => within(self.height, 170., h - REST.1),
            _ => within(self.width, SMALL.0, w - REST.0),
        }
    }
    /// Inside the window, whatever size that has now.
    fn floating(&self, desk: Size<Pixels>) -> [f32; 4] {
        let (dw, dh) = (f32::from(desk.width), f32::from(desk.height));
        let w = within(self.free[2], SMALL.0, dw);
        let h = within(self.free[3], SMALL.1, dh);
        [
            within(self.free[0], 0., dw - w),
            within(self.free[1], 0., dh - h),
            w,
            h,
        ]
    }
}
/// Near an edge the panel snaps to that side.
fn zone(x: f32, y: f32, w: f32, h: f32) -> Option<Dock> {
    let edge = |n: f32, all: f32| n < (all * 0.12).clamp(40., 110.);
    if edge(x, w) {
        Some(Dock::Left)
    } else if edge(w - x, w) {
        Some(Dock::Right)
    } else if edge(y, h) {
        Some(Dock::Top)
    } else if edge(h - y, h) {
        Some(Dock::Bottom)
    } else {
        None
    }
}
#[derive(Clone, Copy, PartialEq)]
enum What {
    Move(Which),
    /// Which edges follow the pointer: -1 the first, 1 the second, 0 neither.
    Edge(Which, i8, i8),
    Split(Which),
    Side,
}
pub(super) struct Drag {
    what: What,
    from: Point<Pixels>,
    before: Panels,
    moved: bool,
    zone: Option<Dock>,
}

impl Room {
    fn desk_size(&self) -> Size<Pixels> {
        self.desk.get().map_or(size(px(800.), px(620.)), |b| b.size)
    }
    fn grab(&mut self, what: What, e: &MouseDownEvent, cx: &mut Cx) {
        if let What::Move(which) = what
            && e.click_count == 2
        {
            let first = Panels::default().get(which);
            *self.config.panels.at(which) = first;
            self.drag = None;
            self.save(cx);
            cx.notify();
            return;
        }
        self.drag = Some(Drag {
            what,
            from: e.position,
            before: self.config.panels.clone(),
            moved: false,
            zone: None,
        });
    }
    fn follow(&mut self, e: &MouseMoveEvent, cx: &mut Cx) {
        let desk = self.desk_size();
        let origin = self.desk.get().map_or(Point::default(), |b| b.origin);
        let Some(drag) = &mut self.drag else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.finish_drag(cx);
            return;
        }
        let (dx, dy) = (
            f32::from(e.position.x - drag.from.x),
            f32::from(e.position.y - drag.from.y),
        );
        if !drag.moved && dx.hypot(dy) < 5. {
            return;
        }
        drag.moved = true;
        let panels = &mut self.config.panels;
        match drag.what {
            What::Side => panels.side = drag.before.side() + dx,
            What::Split(which) => {
                let old = drag.before.get(which);
                let start = old.docked(desk);
                let place = panels.at(which);
                match old.dock {
                    Dock::Left => place.width = start + dx,
                    Dock::Top => place.height = start + dy,
                    Dock::Bottom => place.height = start - dy,
                    _ => place.width = start - dx,
                }
                if matches!(old.dock, Dock::Top | Dock::Bottom) {
                    place.height = place.docked(desk)
                } else {
                    place.width = place.docked(desk)
                }
            }
            What::Edge(which, ex, ey) => {
                let [mut x, mut y, mut w, mut h] = drag.before.get(which).floating(desk);
                let pull = |at: &mut f32, len: &mut f32, side: i8, d: f32, min: f32| match side {
                    -1 => {
                        let d = d.clamp(-*at, (*len - min).max(0.));
                        *at += d;
                        *len -= d;
                    }
                    1 => *len = (*len + d).max(min),
                    _ => {}
                };
                pull(&mut x, &mut w, ex, dx, SMALL.0);
                pull(&mut y, &mut h, ey, dy, SMALL.1);
                w = w.min(f32::from(desk.width) - x);
                h = h.min(f32::from(desk.height) - y);
                panels.at(which).free = [x, y, w, h];
            }
            What::Move(which) => {
                let old = drag.before.get(which);
                let (x, y) = (
                    f32::from(e.position.x - origin.x),
                    f32::from(e.position.y - origin.y),
                );
                let [fx, fy, w, h] = old.floating(desk);
                let place = panels.at(which);
                place.free = if old.dock == Dock::Free {
                    [fx + dx, fy + dy, w, h]
                } else {
                    // Out of its side it takes its own size, with the pointer on its top.
                    [x - w / 2., y - 26., w, h]
                };
                place.dock = Dock::Free;
                drag.zone = zone(x, y, desk.width.into(), desk.height.into());
            }
        }
        cx.notify()
    }
    pub(super) fn drop_panel(&mut self, cx: &mut Cx) {
        let Some(drag) = self.drag.take().filter(|d| d.moved) else {
            return;
        };
        if let What::Move(which) = drag.what {
            let desk = self.desk_size();
            let place = self.config.panels.at(which);
            match drag.zone {
                Some(dock) => {
                    place.free = drag.before.get(which).free;
                    place.dock = dock
                }
                None => place.free = place.floating(desk),
            }
        }
        self.config.panels.side = self.config.panels.side();
        self.save(cx);
        cx.notify()
    }
    /// The part of a panel that moves it.
    pub(super) fn grip(
        &self,
        id: &'static str,
        which: Which,
        head: Div,
        cx: &mut Cx,
    ) -> AnyElement {
        head.id(id)
            .cursor_move()
            .tooltip(tip("Drag to move. Double-click to put it back."))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    v.grab(What::Move(which), e, cx);
                    cx.stop_propagation()
                }),
            )
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| v.follow(e, cx)))
            .into_any_element()
    }
    fn handle(&self, id: &'static str, what: What, upright: bool, cx: &mut Cx) -> Stateful<Div> {
        let busy = self.drag.as_ref().is_some_and(|d| d.what == what);
        div()
            .id(id)
            .group("handle")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .map(|d| {
                if upright {
                    d.w(px(8.)).h_full().cursor_ew_resize()
                } else {
                    d.h(px(8.)).w_full().cursor_ns_resize()
                }
            })
            .child(
                div()
                    .rounded_full()
                    .map(|d| {
                        if upright {
                            d.w(px(3.)).h(px(44.))
                        } else {
                            d.h(px(3.)).w(px(44.))
                        }
                    })
                    .bg(rgb(if busy { ACCENT } else { BASE }))
                    .group_hover("handle", |s| s.bg(rgb(ACCENT))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    v.grab(what, e, cx);
                    cx.stop_propagation()
                }),
            )
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| v.follow(e, cx)))
    }
    pub(super) fn side_handle(&self, cx: &mut Cx) -> Stateful<Div> {
        self.handle("size-side", What::Side, true, cx)
    }
    /// The main area with a panel at one of its sides or floating over it.
    pub(super) fn desk(&self, main: Div, panel: Option<(Which, Div)>, cx: &mut Cx) -> Div {
        let bounds = self.desk.clone();
        let size = self.desk_size();
        let base = div().relative().flex_1().min_w_0().h_full().child(
            canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .inset_0()
                .size_full(),
        );
        let main = main.flex_1().min_w_0().min_h_0();
        let Some((which, body)) = panel else {
            return base.child(div().flex().size_full().child(main));
        };
        let place = self.config.panels.get(which);
        let body = island().overflow_hidden().child(body.size_full());
        let split = |v: &Self, upright, cx: &mut Cx| {
            v.handle("size-panel", What::Split(which), upright, cx)
        };
        let n = px(place.docked(size));
        let out = match place.dock {
            Dock::Left | Dock::Right => {
                let body = body.flex_none().w(n).h_full();
                let bar = split(self, true, cx);
                let line = div().flex().size_full();
                if place.dock == Dock::Left {
                    line.child(body).child(bar).child(main)
                } else {
                    line.child(main).child(bar).child(body)
                }
            }
            Dock::Top | Dock::Bottom => {
                let body = body.flex_none().h(n).w_full();
                let bar = split(self, false, cx);
                let line = col().size_full();
                if place.dock == Dock::Top {
                    line.child(body).child(bar).child(main)
                } else {
                    line.child(main).child(bar).child(body)
                }
            }
            Dock::Free => {
                let [x, y, w, h] = place.floating(size);
                let mut frame = div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .occlude()
                    .child(body.size_full().border_color(rgb(0x3a3a48)).shadow_2xl());
                for (i, (ex, ey)) in [
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-1, -1),
                    (1, -1),
                    (-1, 1),
                    (1, 1),
                ]
                .into_iter()
                .enumerate()
                {
                    let edge = div().id(("edge", i)).absolute();
                    let edge = match ex {
                        -1 => edge.left(px(-3.)).w(px(9.)),
                        1 => edge.right(px(-3.)).w(px(9.)),
                        _ => edge.left(px(9.)).right(px(9.)),
                    };
                    let edge = match ey {
                        -1 => edge.top(px(-3.)).h(px(9.)),
                        1 => edge.bottom(px(-3.)).h(px(9.)),
                        _ => edge.top(px(9.)).bottom(px(9.)),
                    };
                    let edge = match (ex, ey) {
                        (_, 0) => edge.cursor_ew_resize(),
                        (0, _) => edge.cursor_ns_resize(),
                        (1, 1) | (-1, -1) => edge.cursor_nwse_resize(),
                        _ => edge.cursor_nesw_resize(),
                    };
                    frame = frame.child(
                        edge.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                                v.grab(What::Edge(which, ex, ey), e, cx);
                                cx.stop_propagation()
                            }),
                        )
                        .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| v.follow(e, cx))),
                    );
                }
                div().relative().flex().size_full().child(main).child(frame)
            }
        };
        base.child(out).children(self.landing(size))
    }
    /// Where the panel goes when it is let go.
    fn landing(&self, desk: Size<Pixels>) -> Option<AnyElement> {
        let drag = self.drag.as_ref().filter(|d| d.moved)?;
        let What::Move(which) = drag.what else {
            return None;
        };
        let dock = drag.zone?;
        let place = Place {
            dock,
            ..drag.before.get(which)
        };
        let n = px(place.docked(desk));
        let mark = div()
            .absolute()
            .rounded(px(16.))
            .bg(rgb(ACCENT).opacity(0.16))
            .border_2()
            .border_color(rgb(ACCENT).opacity(0.6));
        let mark = match dock {
            Dock::Left => mark.left_0().top_0().h_full().w(n),
            Dock::Right => mark.right_0().top_0().h_full().w(n),
            Dock::Top => mark.left_0().top_0().w_full().h(n),
            _ => mark.left_0().bottom_0().w_full().h(n),
        };
        Some(self.enter_panel(
            ("landing", dock as usize),
            div().absolute().inset_0().child(mark),
        ))
    }
    /// Over everything while dragging, so nothing else reacts to the pointer.
    pub(super) fn drag_cover(&self, cx: &mut Cx) -> Option<Stateful<Div>> {
        let drag = self.drag.as_ref()?;
        let cover = div().id("drag-cover").absolute().inset_0();
        // Until it moves this may still be a click on something below.
        let cover = if drag.moved { cover.occlude() } else { cover };
        let cover = match drag.what {
            What::Move(_) => cover.cursor_move(),
            What::Side => cover.cursor_ew_resize(),
            What::Split(which) => match self.config.panels.get(which).dock {
                Dock::Top | Dock::Bottom => cover.cursor_ns_resize(),
                _ => cover.cursor_ew_resize(),
            },
            What::Edge(_, _, 0) => cover.cursor_ew_resize(),
            What::Edge(_, 0, _) => cover.cursor_ns_resize(),
            What::Edge(_, x, y) if x == y => cover.cursor_nwse_resize(),
            What::Edge(..) => cover.cursor_nesw_resize(),
        };
        Some(
            cover
                .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| v.follow(e, cx)))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|v, _, _, cx| v.finish_drag(cx)),
                ),
        )
    }
}

#[cfg(test)]
#[core::prelude::v1::test]
fn panels_stay_inside_the_window() {
    let desk = size(px(900.), px(600.));
    let mut place = Place {
        dock: Dock::Free,
        free: [5000., f32::NAN, 9000., 10.],
        ..Default::default()
    };
    let [x, y, w, h] = place.floating(desk);
    assert_eq!([x, y, w, h], [0., 0., 900., SMALL.1]);
    place.dock = Dock::Right;
    place.width = 2000.;
    assert_eq!(place.docked(desk), 900. - REST.0);
    assert_eq!(zone(3., 300., 900., 600.), Some(Dock::Left));
    assert_eq!(zone(450., 590., 900., 600.), Some(Dock::Bottom));
    assert_eq!(zone(450., 300., 900., 600.), None);
    // Settings saved by an older version have no panels at all.
    assert_eq!(
        serde_json::from_str::<Panels>("{}").unwrap(),
        Panels::default()
    );
}
