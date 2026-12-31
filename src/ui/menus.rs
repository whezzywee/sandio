use super::*;
use crate::voice::{self, Endpoint};

pub(super) enum Items {
    Room,
    Audio(Vec<Endpoint>, Vec<Endpoint>),
}
pub(super) struct Menu {
    at: Point<Pixels>,
    items: Option<Items>,
}
impl Room {
    pub(super) fn open_room_menu(&mut self, at: Point<Pixels>, w: &mut Window, cx: &mut Cx) {
        self.neutral.focus(w, cx);
        self.menu = Some(Menu {
            at,
            items: Some(Items::Room),
        });
        cx.notify()
    }
    /// Microphones and speakers. Asking Windows for them can take a moment.
    pub(super) fn open_menu(&mut self, at: Point<Pixels>, w: &mut Window, cx: &mut Cx) {
        self.neutral.focus(w, cx);
        self.menu = Some(Menu { at, items: None });
        self.note = None;
        cx.spawn(async move |this, cx| {
            let items = cx
                .background_executor()
                .spawn(async move { Items::Audio(voice::endpoints(true), voice::endpoints(false)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(menu) = &mut v.menu
                    && menu.items.is_none()
                {
                    menu.items = Some(items);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn room_menu(&self, mut card: Div, cx: &mut Cx) -> Div {
        let level = self.level();
        let mut add = |sym: &str, label: &'static str, f: fn(&mut Room, &mut Window, &mut Cx)| {
            card = std::mem::replace(&mut card, div()).child(
                choice(label, sym, label, "", cx, move |v, w, cx| {
                    v.menu = None;
                    f(v, w, cx)
                })
                .py(px(6.)),
            );
        };
        if level > 0 {
            add("invite", "Invite people", |v, w, cx| {
                v.show(Panel::Invite, w, cx)
            });
        }
        if level >= 3 {
            add("pencil", "Rename room", |v, w, cx| {
                if let Some(room) = v.config.room() {
                    v.field = input::new(cx, "Room name", &room.name);
                    v.show(Panel::Rename, w, cx)
                }
            });
            add("plus", "Add a channel", |v, w, cx| {
                v.channel_form = Default::default();
                v.field = input::new(cx, "Channel name", "");
                v.show(Panel::Channel, w, cx)
            });
        }
        add("wifi", "Connection help", |v, w, cx| {
            v.show(Panel::Help, w, cx)
        });
        add("leave", "Leave this room", |v, w, cx| {
            v.show(Panel::Leave, w, cx)
        });
        card
    }
    fn endpoint_list(&self, input: bool, options: &[Endpoint], cx: &mut Cx) -> Div {
        let chosen = if input {
            &self.config.devices.input
        } else {
            &self.config.devices.output
        };
        let mut list = div()
            .id(if input { "inputs" } else { "outputs" })
            .max_h(px(141.))
            .overflow_y_scroll();
        for (index, choice) in std::iter::once(None)
            .chain(options.iter().cloned().map(Some))
            .enumerate()
        {
            let label = choice
                .as_ref()
                .map_or_else(|| "Windows default".into(), Endpoint::label);
            let active = *chosen == choice;
            list = list.child(
                menu_item((if input { "in" } else { "out" }, index), label, active).on_click(
                    cx.listener(move |v, _, _, cx| {
                        let devices = &mut v.config.devices;
                        if input {
                            devices.input = choice.clone()
                        } else {
                            devices.output = choice.clone()
                        }
                        v.mesh.set_devices(devices.clone());
                        v.save(cx);
                        cx.notify();
                    }),
                ),
            );
        }
        let missing = chosen.as_ref().is_some_and(|e| !options.contains(e));
        col()
            .gap_1()
            .child(section(
                if input { "mic" } else { "headphones" },
                if input {
                    "Microphone"
                } else {
                    "Speakers / headphones"
                },
            ))
            .when(missing, |d| {
                d.child(text("Saved device unavailable. Choose another.", 12., ROSE).px_2())
            })
            .child(list)
    }
    pub(super) fn dropdown(&self, menu: &Menu, w: &Window, cx: &mut Cx) -> Stateful<Div> {
        let width = if matches!(menu.items, Some(Items::Room)) {
            270.
        } else {
            365.
        };
        let viewport = w.viewport_size();
        let left = (f32::from(menu.at.x) - width * 0.65)
            .clamp(10., (f32::from(viewport.width) - width - 10.).max(10.));
        let y = f32::from(menu.at.y);
        let height = f32::from(viewport.height);
        let mut card = col()
            .w(px(width))
            .p_3()
            .gap_2()
            .rounded(px(18.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .shadow_xl()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let anchor = div().absolute().left(px(left));
        let anchor = if y > height * 0.6 {
            anchor.bottom(px((height - y + 34.).min((height - 430.).max(8.))))
        } else {
            anchor.top(px((y + 26.).min((height - 430.).max(8.))))
        };
        card = match &menu.items {
            None => card.child(text("Looking for devices…", 14., GRAY)),
            Some(Items::Audio(inputs, outputs)) => card
                .child(self.endpoint_list(true, inputs, cx))
                .child(div().h(px(1.)).bg(rgb(LINE)))
                .child(self.endpoint_list(false, outputs, cx))
                .child(
                    row()
                        .px_1()
                        .child(text("Saved on this PC", 12., GRAY).flex_1())
                        .child(
                            button("done-devices", "check", "Done", ACCENT, cx, |v, w, cx| {
                                v.dismiss_menu(w, cx)
                            })
                            .h(px(30.)),
                        ),
                ),
            Some(Items::Room) => self.room_menu(card.p_2().gap_0(), cx),
        };
        div()
            .id("menu-layer")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, w, cx| v.dismiss_menu(w, cx)),
            )
            .child(anchor.child(self.enter_panel("picker-card", card)))
    }
    pub(super) fn dismiss_menu(&mut self, w: &mut Window, cx: &mut Cx) {
        self.menu = None;
        if self.modal.is_none() {
            self.close(w, cx);
        }
        cx.notify();
    }
}
fn section(symbol: &str, label: &'static str) -> Div {
    row()
        .gap_2()
        .px_2()
        .h(px(24.))
        .child(icon(symbol, 16., SAND))
        .child(title(label, 14.))
}
fn menu_item(id: (&'static str, usize), label: String, selected: bool) -> Stateful<Div> {
    row()
        .id(id)
        .h(px(34.))
        .mx_1()
        .px_2()
        .gap_2()
        .cursor_pointer()
        .rounded(px(7.))
        .bg(rgb(if selected { RAISED } else { PANEL }))
        .hover(|s| s.bg(rgb(RAISED)))
        .child(text(label, 13., INK).flex_1().min_w_0().truncate())
        .when(selected, |r| r.child(icon("check", 16., SAND)))
}
