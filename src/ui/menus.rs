use super::*;
use crate::voice::{self, Endpoint};

pub(super) enum Items {
    Room,
    /// Another room's tab.
    Tab(usize),
    Message(usize),
    File(String),
    /// The flag adds what the people list can do: ranks, roles and removing.
    Person(PeerId, bool),
    Channel(String),
    /// Your own row.
    Me,
    /// The empty space of a vault.
    Folder,
    /// The files chosen together in a vault.
    Picked,
    /// The other channels, for the chat next to a call.
    Chats,
    Emojis,
    /// How the running share looks.
    Quality,
    Audio(Vec<Endpoint>, Vec<Endpoint>),
}
pub(super) struct Menu {
    at: Point<Pixels>,
    pub(super) items: Option<Items>,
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
    pub(super) fn open_items(
        &mut self,
        items: Items,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.neutral.focus(w, cx);
        self.sure = None;
        self.menu = Some(Menu {
            at,
            items: Some(items),
        });
        cx.notify()
    }
    pub(super) fn open_tab_menu(
        &mut self,
        i: usize,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if i == self.config.active {
            self.open_room_menu(at, w, cx)
        } else {
            self.open_items(Items::Tab(i), at, w, cx)
        }
    }
    /// One line of a menu. It closes the menu before it does anything.
    pub(super) fn menu_line(
        &self,
        id: &'static str,
        sym: &str,
        label: impl Into<SharedString>,
        color: u32,
        cx: &mut Cx,
        f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .h(px(38.))
            .px_3()
            .gap_3()
            .rounded(px(11.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(RAISED)))
            .child(icon(sym, 17., if color == INK { SAND } else { color }))
            .child(
                text(label, 14., color)
                    .font_weight(FontWeight::MEDIUM)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .on_click(cx.listener(move |v, _, w, cx| {
                v.dismiss_menu(w, cx);
                f(v, w, cx);
                cx.stop_propagation();
                cx.notify()
            }))
    }
    /// Like menu_line, but asks once more in place.
    pub(super) fn menu_careful(
        &self,
        id: &'static str,
        sym: &str,
        label: &'static str,
        ask: &'static str,
        cx: &mut Cx,
        f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
    ) -> Stateful<Div> {
        if self.sure.as_deref() == Some(id) {
            return self
                .menu_line(id, sym, ask, 0xffffff, cx, move |v, w, cx| {
                    v.sure = None;
                    f(v, w, cx)
                })
                .bg(rgb(RED))
                .hover(|s| s.bg(rgb(RED).opacity(0.85)));
        }
        row()
            .id(id)
            .h(px(38.))
            .px_3()
            .gap_3()
            .rounded(px(11.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(RAISED)))
            .child(icon(sym, 17., ROSE))
            .child(text(label, 14., ROSE).font_weight(FontWeight::MEDIUM))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.sure = Some(id.into());
                cx.stop_propagation();
                cx.notify()
            }))
    }
    pub(super) fn rule() -> Div {
        div().h(px(1.)).mx_2().my_1().flex_none().bg(rgb(LINE))
    }
    fn tab_menu(&self, i: usize, card: Div, cx: &mut Cx) -> Div {
        let Some(r) = self.config.rooms.get(i) else {
            return card;
        };
        let open = move |v: &mut Room, w: &mut Window, cx: &mut Cx| {
            if i < v.config.rooms.len() {
                v.config.active = i;
                v.switch(w, cx)
            }
        };
        card.child(
            row()
                .px_2()
                .pb_1()
                .gap_2()
                .child(self.room_tile(&r.name, r.tag(), 26.))
                .child(title(r.name.clone(), 14.).truncate()),
        )
        .child(self.menu_line("tab-open", "right", "Open room", INK, cx, open))
        .child(self.menu_line(
            "tab-invite",
            "invite",
            "Invite people",
            INK,
            cx,
            move |v, w, cx| {
                open(v, w, cx);
                v.show(Panel::Invite, w, cx)
            },
        ))
        .child(Self::rule())
        .child(self.menu_line(
            "tab-leave",
            "leave",
            "Leave this room",
            ROSE,
            cx,
            move |v, w, cx| {
                open(v, w, cx);
                v.show(Panel::Leave, w, cx)
            },
        ))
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
    fn my_menu(&self, card: Div, cx: &mut Cx) -> Div {
        let muted = self.muted || self.deaf;
        card.child(self.menu_line("me-status", "smile", "Set a status", INK, cx, |v, w, cx| {
            v.edit_status(None, w, cx)
        }))
        .child(self.menu_line("me-edit", "pencil", "Edit profile", INK, cx, |v, w, cx| {
            v.show(Panel::Preferences, w, cx)
        }))
        .when(self.level() >= 3, |d| {
            let roles = self.role_lines(&self.mesh.person(), cx);
            d.when(!roles.is_empty(), |d| {
                d.child(Self::rule()).child(
                    col()
                        .id("my-roles")
                        .max_h(px(176.))
                        .overflow_y_scroll()
                        .children(roles),
                )
            })
        })
        .child(Self::rule())
        .child(self.menu_line(
            "me-mic",
            if muted { "mute" } else { "mic" },
            if muted { "Unmute" } else { "Mute" },
            INK,
            cx,
            Self::toggle_mic,
        ))
        .child(self.menu_line(
            "me-deaf",
            if self.deaf { "deaf" } else { "headphones" },
            if self.deaf { "Hear others again" } else { "Stop hearing others" },
            INK,
            cx,
            Self::deafen,
        ))
        .child(Self::rule())
        .child(self.menu_line("me-accounts", "swap", "Switch account", INK, cx, |v, w, cx| {
            v.open_settings(0, w, cx)
        }))
        .child(self.menu_line("me-settings", "gear", "Settings", INK, cx, |v, w, cx| {
            v.open_settings(0, w, cx)
        }))
    }
    fn room_menu(&self, mut card: Div, cx: &mut Cx) -> Div {
        let level = self.level();
        if level > 0 && self.live.is_none() && !self.apart() {
            card = card.child(self.menu_line(
                "menu-share",
                "screen",
                "Share your screen",
                INK,
                cx,
                |v, w, cx| v.show(Panel::Share, w, cx),
            ));
        }
        if level > 0 {
            card = card.child(self.menu_line(
                "menu-invite",
                "invite",
                "Invite people",
                INK,
                cx,
                |v, w, cx| v.show(Panel::Invite, w, cx),
            ));
        }
        if level >= 3 {
            card = card
                .child(self.menu_line(
                    "menu-rename",
                    "pencil",
                    "Rename room",
                    INK,
                    cx,
                    |v, w, cx| {
                        if let Some(room) = v.config.room() {
                            v.field = input::new(cx, "Room name", &room.name);
                            v.show(Panel::Rename, w, cx)
                        }
                    },
                ))
                .child(self.menu_line(
                    "menu-look",
                    "image",
                    "Picture and banner",
                    INK,
                    cx,
                    |v, w, cx| v.show(Panel::Look, w, cx),
                ))
                .child(self.menu_line("menu-roles", "tag", "Roles", INK, cx, Self::open_roles))
                .child(self.menu_line(
                    "menu-channel",
                    "plus",
                    "Add a channel or vault",
                    INK,
                    cx,
                    |v, w, cx| {
                        v.channel_form = Default::default();
                        v.field = input::new(cx, "Channel name", "");
                        v.show(Panel::Channel, w, cx)
                    },
                ));
        }
        if level > 0 {
            card = card
                .child(
                    self.menu_line("menu-emojis", "smile", "Emojis", INK, cx, |v, w, cx| {
                        v.show(Panel::Emojis, w, cx)
                    }),
                )
                .child(self.menu_line(
                    "menu-people",
                    "users",
                    if self.people_open { "Hide people" } else { "Show people" },
                    INK,
                    cx,
                    |v, w, cx| {
                        v.people_open = !v.people_open;
                        if v.people_open && v.on_stage() {
                            v.chat(w, cx)
                        }
                    },
                ))
                .child(Self::rule());
        }
        card.child(self.menu_line(
            "menu-leave",
            "leave",
            "Leave this room",
            ROSE,
            cx,
            |v, w, cx| v.show(Panel::Leave, w, cx),
        ))
    }
    pub(super) fn endpoint_list(&self, input: bool, options: &[Endpoint], cx: &mut Cx) -> Div {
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
        let width = match menu.items {
            Some(Items::Audio(..) | Items::Quality | Items::Emojis) | None => 365.,
            Some(Items::Person(..)) => 290.,
            _ => 256.,
        };
        let viewport = w.viewport_size();
        let short = width < 300.;
        let left = (f32::from(menu.at.x) - if short { 20. } else { width * 0.65 })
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
        let anchor = if short {
            anchor
        } else if y > height * 0.6 {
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
            Some(Items::Quality) => card
                .child(section("screen", "Sharing quality"))
                .child(self.quality_choices(cx))
                .child(text("Changes right away for everyone who watches.", 12., GRAY).px_2()),
            Some(Items::Room) => self.room_menu(card.p_2().gap_0(), cx),
            Some(Items::Tab(i)) => self.tab_menu(*i, card.p_2().gap_0(), cx),
            Some(Items::Message(seq)) => self.message_menu(*seq, card.p_2().gap_0(), cx),
            Some(Items::File(id)) => self.file_menu(id, card.p_2().gap_0(), cx),
            Some(Items::Person(id, manage)) => {
                self.person_menu(*id, *manage, card.p_2().gap_0(), cx)
            }
            Some(Items::Channel(id)) => self.channel_menu(id, card.p_2().gap_0(), cx),
            Some(Items::Emojis) => self.emoji_picker(card, cx),
            Some(Items::Me) => self.my_menu(card.p_2().gap_0(), cx),
            Some(Items::Picked) => self.picked_menu(card.p_2().gap_0(), cx),
            Some(Items::Chats) => self.chats_menu(card.p_2().gap_0(), cx),
            Some(Items::Folder) => self.folder_menu(card.p_2().gap_0(), cx),
        };
        div()
            .id("menu-layer")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &MouseDownEvent, w, cx| {
                    // The first click opened this layer over the file.
                    if e.click_count == 2
                        && let Some(Items::File(id)) =
                            v.menu.as_ref().and_then(|m| m.items.as_ref())
                    {
                        let id = id.clone();
                        v.dismiss_menu(w, cx);
                        v.double_open(&id, cx);
                    } else {
                        v.dismiss_menu(w, cx)
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, w, cx| v.dismiss_menu(w, cx)),
            )
            .child(if short {
                // Right at the pointer, moved up when it would not fit below.
                anchored()
                    .position(point(menu.at.x - px(20.), menu.at.y + px(8.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(self.enter_panel("picker-card", card))
                    .into_any_element()
            } else {
                anchor
                    .child(self.enter_panel("picker-card", card))
                    .into_any_element()
            })
    }
    pub(super) fn dismiss_menu(&mut self, w: &mut Window, cx: &mut Cx) {
        self.menu = None;
        self.sure = None;
        // A code on the first screen stays valid.
        if self.modal.is_none() && self.linking.is_none() {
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
