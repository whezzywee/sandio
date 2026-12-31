use super::*;
use crate::{
    sources::{self, Source},
    voice::{self, Endpoint},
};

pub(super) enum Items {
    Audio(Vec<Endpoint>, Vec<Endpoint>),
    Sources(Vec<Source>),
}
pub(super) struct Menu {
    at: Point<Pixels>,
    items: Option<Items>,
    focus: Option<usize>,
    audio: bool,
}
impl Room {
    fn open_menu(&mut self, at: Point<Pixels>, audio: bool, w: &mut Window, cx: &mut Cx) {
        self.neutral.focus(w, cx);
        self.menu = Some(Menu {
            at,
            items: None,
            focus: None,
            audio,
        });
        self.note = None;
        cx.spawn(async move |this, cx| {
            let items = cx
                .background_executor()
                .spawn(async move {
                    if audio {
                        Items::Audio(voice::endpoints(true), voice::endpoints(false))
                    } else {
                        Items::Sources(sources::list())
                    }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(menu) = &mut v.menu
                    && menu.audio == audio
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
    pub(super) fn arrow(
        &self,
        id: &'static str,
        audio: bool,
        tall: bool,
        bg: u32,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .flex_none()
            .w(px(if tall { 26. } else { 24. }))
            .h(px(if tall { 58. } else { 36. }))
            .rounded_r(px(if tall { 13. } else { 8. }))
            .cursor_pointer()
            .justify_center()
            .bg(rgb(bg).blend(rgba(0x00000019)))
            .hover(move |s| s.bg(rgb(bg).blend(rgba(0xffffff28))))
            .child(icon("chevron", 16., INK))
            .on_click(
                cx.listener(move |v, e: &ClickEvent, w, cx| {
                    v.open_menu(e.position(), audio, w, cx)
                }),
            )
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
                d.child(text("Saved device unavailable. Choose another.", 12., 0xffb0b8).px_2())
            })
            .child(list)
    }
    pub(super) fn dropdown(&self, menu: &Menu, w: &Window, cx: &mut Cx) -> Stateful<Div> {
        let width = if menu.audio { 365. } else { 666. };
        let viewport = w.viewport_size();
        let left = (f32::from(menu.at.x) - width * 0.65)
            .clamp(10., (f32::from(viewport.width) - width - 10.).max(10.));
        let y = f32::from(menu.at.y);
        let height = f32::from(viewport.height);
        let mut card = col()
            .w(px(width))
            .p_3()
            .gap_2()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(0x414554))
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
            None => card.child(text(
                if menu.audio {
                    "Looking for devices…"
                } else {
                    "Finding screens and windows…"
                },
                14.,
                GRAY,
            )),
            Some(Items::Audio(inputs, outputs)) => card
                .child(self.endpoint_list(true, inputs, cx))
                .child(div().h(px(1.)).bg(rgb(LINE)))
                .child(self.endpoint_list(false, outputs, cx))
                .child(
                    row()
                        .px_1()
                        .child(text("Saved on this PC", 12., GRAY).flex_1())
                        .child(
                            button("done-devices", "check", "Done", BLUE, cx, |v, w, cx| {
                                v.dismiss_menu(w, cx)
                            })
                            .h(px(30.)),
                        ),
                ),
            Some(Items::Sources(sources)) => {
                let selected = if self.modal == Some(Panel::Share) {
                    self.source.target
                } else if self.live.is_some() {
                    self.live_source.target
                } else {
                    sources::Target::Primary
                };
                let mut choices = col().flex_1().min_w_0().gap_2();
                for app in [false, true] {
                    let mut list = div()
                        .id(if app { "share-apps" } else { "monitors" })
                        .max_h(px(if app { 239. } else { 105. }))
                        .overflow_y_scroll();
                    let mut count = 0;
                    for (i, s) in sources
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.target.process().is_some() == app)
                    {
                        count += 1;
                        let name = if app {
                            s.title.clone()
                        } else {
                            format!("{}   ·   {} × {}", s.title, s.size.0, s.size.1)
                        };
                        let source = s.clone();
                        list = list.child(
                            menu_item(("source", i), name, selected == s.target)
                                .on_hover(cx.listener(move |v, hovered: &bool, _, cx| {
                                    if *hovered
                                        && let Some(m) = &mut v.menu
                                        && m.focus != Some(i)
                                    {
                                        m.focus = Some(i);
                                        cx.notify()
                                    }
                                }))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    if !source.target.available() {
                                        v.dismiss_menu(w, cx);
                                        v.notify(
                                            "Source closed. Select another screen or window.",
                                            cx,
                                        );
                                        return;
                                    }
                                    if v.modal != Some(Panel::Share) {
                                        v.show(Panel::Share, w, cx);
                                    }
                                    v.menu = None;
                                    v.source = source.clone();
                                    cx.notify();
                                })),
                        );
                    }
                    if count == 0 {
                        list =
                            list.child(text("Open an app window to share it.", 13., GRAY).px_2());
                    }
                    choices = choices
                        .child(section(
                            if app { "pop" } else { "screen" },
                            if app { "App windows" } else { "Entire screens" },
                        ))
                        .child(list);
                }
                let current = menu
                    .focus
                    .and_then(|i| sources.get(i))
                    .or_else(|| sources.iter().find(|s| s.target == selected))
                    .unwrap_or(&sources[0]);
                let preview = col()
                    .w(px(292.))
                    .gap_2()
                    .child(section("screen", "Preview"))
                    .child(self.source_preview(current.target, 292.))
                    .child(title(current.title.clone(), 14.).truncate())
                    .child(text("Hover to preview. Click to choose.", 12., GRAY));
                card.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(choices)
                        .child(div().w(px(1.)).bg(rgb(LINE)))
                        .child(preview),
                )
            }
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
        .child(icon(symbol, 16., LILAC))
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
        .bg(rgb(if selected { 0x313653 } else { PANEL }))
        .hover(|s| s.bg(rgb(0x3b4051)))
        .child(
            text(label, 13., if selected { INK } else { 0xced0de })
                .flex_1()
                .min_w_0()
                .truncate(),
        )
        .when(selected, |r| r.child(icon("check", 16., LILAC)))
}
