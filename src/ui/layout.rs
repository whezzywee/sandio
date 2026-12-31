use super::*;

impl Room {
    pub(super) fn welcome(&self, w: &Window, cx: &mut Cx) -> Div {
        let join = self.join_tab;
        let mut tabs = row().w_full().p_1().bg(rgb(SIDE)).rounded_lg().gap_1();
        for (key, label, on) in [
            ("join-tab", "Join a room", true),
            ("create-tab", "Create a room", false),
        ] {
            tabs = tabs.child(
                button(
                    key,
                    "",
                    label,
                    if join == on { RAISED } else { SIDE },
                    cx,
                    move |v, w, cx| {
                        v.join_tab = on;
                        if on {
                            v.code.focus_handle(cx).focus(w, cx)
                        } else {
                            v.name.focus_handle(cx).focus(w, cx)
                        }
                    },
                )
                .flex_1(),
            );
        }
        let sky = div()
            .relative()
            .w(relative(0.44))
            .h_full()
            .overflow_hidden()
            .child(
                img(self.art.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                col()
                    .absolute()
                    .inset_0()
                    .p_8()
                    .child(row().gap_2().child(mark(38.)).child(title("Sandio", 32.)))
                    .child(title("Your room.", 37.).mt_8().line_height(px(43.)))
                    .child(title("Your people.", 37.).line_height(px(43.)))
                    .child(div().flex_1())
                    .child(row().gap_2().child(icon("wifi", 18., LILAC)).child(text(
                        "Online or at home · No account needed",
                        14.,
                        INK,
                    ))),
            );
        let profile = div()
            .relative()
            .h(px(129.))
            .flex_none()
            .child(
                div()
                    .relative()
                    .rounded(px(14.))
                    .overflow_hidden()
                    .h(px(94.))
                    .child(self.cover("welcome-cover", Some(&self.mine.cover))),
            )
            .child(
                row()
                    .absolute()
                    .bottom_0()
                    .left_4()
                    .p_1()
                    .rounded_full()
                    .bg(rgb(BASE))
                    .child(self.avatar(None, "", 77., false)),
            )
            .child(
                button(
                    "welcome-avatar",
                    "gear",
                    "Edit profile",
                    SIDE,
                    cx,
                    |v, w, cx| v.show(Panel::Preferences, w, cx),
                )
                .absolute()
                .right_3()
                .top_3()
                .h(px(32.)),
            );
        let form = col()
            .w_full()
            .max_w(px(418.))
            .gap_3()
            .child(profile)
            .child(title("Display name", 14.))
            .child(entry(&self.name, w, cx))
            .child(tabs.mt_1())
            .when(join, |d| {
                d.child(title("Room code", 14.))
                    .child(entry(&self.code, w, cx))
            })
            .child(text(
                if join {
                    "Get the code from Invite people on the other PC."
                } else {
                    "We’ll give you a private code to share with your friends."
                },
                14.,
                GRAY,
            ))
            .child(
                button(
                    "continue",
                    if join { "right" } else { "plus" },
                    if join { "Join room" } else { "Create room" },
                    BLUE,
                    cx,
                    move |v, w, cx| v.enter(join, w, cx),
                )
                .h(px(46.))
                .mt_1(),
            );
        row().flex_1().min_h_0().child(sky).child(
            row()
                .flex_1()
                .justify_center()
                .px_6()
                .child(self.enter_panel(("form", self.join_tab as usize), form)),
        )
    }
    pub(super) fn show_person(&mut self, id: Option<PeerId>, w: &mut Window, cx: &mut Cx) {
        self.selected = id;
        self.person_key = id.and_then(|id| self.by_id(id)).map(|m| m.key.clone());
        self.show(
            if id.is_some() {
                Panel::Person
            } else {
                Panel::Preferences
            },
            w,
            cx,
        );
    }
    fn person(&self, id: PeerId, m: &Member, cx: &mut Cx) -> impl IntoElement {
        let speaking = self.talking.contains(&Some(id)) && m.voice && !m.muted;
        let elsewhere = (m.voice && !self.same_voice(id))
            .then(|| self.voices.get(&id))
            .flatten()
            .and_then(|v| self.open()?.channels.iter().find(|c| c.id == *v))
            .map(|c| format!("In {}", c.name));
        let state: SharedString = if let Some(channel) = elsewhere {
            channel.into()
        } else if m.voice && self.config.spatial.volume(id) == 0 {
            "Muted for you".into()
        } else if !m.voice {
            self.role_of(id)
                .map_or("Online".into(), |r| format!("Online · {r}").into())
        } else if m.muted {
            "Muted".into()
        } else if speaking {
            "Speaking".into()
        } else {
            "In voice".into()
        };
        let main = row()
            .id(("member", id as usize))
            .flex_1()
            .min_w_0()
            .gap_2()
            .cursor_pointer()
            .child(self.avatar(Some(id), &m.name, 41., speaking))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(title(m.name.clone(), 14.).truncate())
                    .child(
                        row()
                            .gap_1()
                            .child(dot(if m.muted && m.voice { GRAY } else { GREEN }))
                            .child(text(state, 12., if speaking { GREEN } else { GRAY })),
                    ),
            )
            .on_click(cx.listener(move |v, _, w, cx| {
                v.show_person(Some(id), w, cx);
                cx.notify()
            }));
        row()
            .id(("person", id as usize))
            .h(px(54.))
            .px_1()
            .rounded_lg()
            .when(speaking, |d| {
                d.bg(linear_gradient(
                    90.,
                    linear_color_stop(rgb(0x19322e), 0.),
                    linear_color_stop(rgb(0x141e23), 1.),
                ))
            })
            .hover(|s| s.bg(rgb(PANEL)))
            .child(main)
            .when(self.viewing && self.watch == Some(id), |r| {
                r.child(text("Watching", 12., GREEN).px_2())
            })
            .when(m.live.is_some() && self.watch != Some(id), |r| {
                r.child(
                    button(
                        ("watch", id as usize),
                        "",
                        "Watch",
                        BLUE,
                        cx,
                        move |v, w, cx| v.start_watch(id, w, cx),
                    )
                    .h(px(28.))
                    .px_2(),
                )
            })
            .when(
                speaking && m.live.is_none() && !self.config.reduce_motion,
                |r| r.child(equalizer(id as usize)),
            )
            .when(
                m.voice && m.live.is_none() && (!speaking || self.config.reduce_motion),
                |r| {
                    r.child(icon(
                        if m.muted { "mute" } else { "mic" },
                        16.,
                        if speaking { GREEN } else { GRAY },
                    ))
                },
            )
    }
    pub(super) fn sidebar(&self, cx: &mut Cx) -> Div {
        let name = self.config.room().unwrap().name.clone();
        // Nobody is visible until this PC is a member itself.
        let open = self.open().is_some();
        let away = self.offline_members();
        let here: Vec<_> = self
            .members
            .iter()
            .filter(|(id, _)| !self.beside_pc(**id))
            .collect();
        let mut people = div()
            .id("people")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(self.channel_list(cx))
            .child(
                row()
                    .mt_4()
                    .mb_1()
                    .px_2()
                    .child(
                        text(
                            if open {
                                format!("PEOPLE   {}", self.online())
                            } else {
                                "CONNECTION".into()
                            },
                            12.,
                            GRAY,
                        )
                        .font_weight(FontWeight::BOLD),
                    )
                    .child(div().flex_1())
                    .child(icon("wifi", 15., if self.offline { RED } else { GREEN }))
                    .child(text(format!(" {}", self.connection()), 12., GRAY)),
            );
        let alone = here.is_empty();
        for (&id, m) in here {
            people = people
                .child(self.enter_panel(("new-person", id), div().child(self.person(id, m, cx))))
        }
        if open && alone {
            people = people.child(
                text("Nobody else is here right now", 13., GRAY)
                    .px_2()
                    .mt_2(),
            )
        }
        if !away.is_empty() {
            people = people.child(
                text(format!("OFFLINE   {}", away.len()), 12., GRAY)
                    .font_weight(FontWeight::BOLD)
                    .px_2()
                    .mt_3()
                    .mb_1(),
            );
        }
        for (id, m) in away {
            people = people.child(
                row()
                    .id(("away", id as usize))
                    .h(px(44.))
                    .px_1()
                    .gap_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(PANEL)))
                    .child(
                        div()
                            .opacity(0.5)
                            .child(self.avatar(Some(id), &m.name, 34., false)),
                    )
                    .child(
                        text(m.name.clone(), 14., GRAY)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .children(self.role_of(id).map(|r| text(r, 12., GRAY)))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.show_person(Some(id), w, cx);
                        cx.notify()
                    })),
            )
        }
        let me = row()
            .id("my-profile")
            .cursor_pointer()
            .gap_2()
            .flex_1()
            .min_w_0()
            .child(self.avatar(
                None,
                "",
                42.,
                self.talking.contains(&None) && !self.muted && !self.deaf,
            ))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .child(title(self.config.name.clone(), 14.).truncate())
                    .child(
                        row()
                            .gap_1()
                            .child(dot(if self.port_busy { RED } else { GREEN }))
                            .child(text("Edit profile", 12., GRAY)),
                    ),
            )
            .on_click(cx.listener(|v, _, w, cx| {
                v.show_person(None, w, cx);
                cx.notify()
            }));
        let mut side = col()
            .w(px(254.))
            .flex_none()
            .bg(rgb(SIDE))
            .px_3()
            .pb_3()
            .gap_1()
            .child(
                row()
                    .id("rooms")
                    .my_2()
                    .h(px(46.))
                    .px_2()
                    .gap_2()
                    .rounded_lg()
                    .hover(|s| s.bg(rgb(PANEL)))
                    .cursor_pointer()
                    .child(
                        row()
                            .size(px(32.))
                            .bg(rgb(0x2b2c51))
                            .justify_center()
                            .rounded_lg()
                            .child(mark(22.)),
                    )
                    .child(title(name, 17.).truncate().flex_1())
                    .child(icon("chevron", 16., GRAY))
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.show(Panel::Rooms, w, cx);
                        cx.notify()
                    })),
            )
            .when(open, |d| {
                d.child(button(
                    "invite",
                    "invite",
                    "Invite people",
                    RAISED,
                    cx,
                    |v, w, cx| v.show(Panel::Invite, w, cx),
                ))
            })
            .child(people)
            .child(
                button("inbox", "folder", "Received files", SIDE, cx, Self::inbox).justify_start(),
            )
            .when(!self.on_stage() || !self.joined, |side| {
                side.child(
                    button(
                        "sound-open",
                        "radar",
                        "Spatial audio",
                        if self.config.spatial.enabled {
                            0x25294b
                        } else {
                            SIDE
                        },
                        cx,
                        |v, w, cx| v.show(Panel::Spatial, w, cx),
                    )
                    .justify_start(),
                )
            });
        if self.joined && !self.on_stage() {
            side = side.child(self.enter_panel("voice-dock", self.voice_dock(cx)))
        }
        side.child(
            row()
                .mt_1()
                .p_2()
                .rounded_lg()
                .bg(rgb(PANEL))
                .child(me)
                .child(button("prefs", "gear", "", PANEL, cx, |v, w, cx| {
                    v.show(Panel::Settings, w, cx)
                })),
        )
    }
    pub(super) fn header(&self, cx: &mut Cx) -> Div {
        let voice = self
            .voice_choice()
            .map(|c| (c.name.clone(), self.in_voice(&c.id)));
        let count = voice.as_ref().map_or(0, |v| v.1);
        let mut bar = row()
            .h(px(64.))
            .flex_none()
            .gap_2()
            .px_4()
            .border_b_1()
            .border_color(rgb(LINE));
        if self.on_stage() {
            bar = bar
                .bg(rgb(SIDE))
                .child(
                    row()
                        .size(px(36.))
                        .rounded_full()
                        .justify_center()
                        .bg(rgb(0x193731))
                        .child(icon("signal", 19., GREEN)),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            title(
                                voice.as_ref().map_or("Room call".into(), |v| v.0.clone()),
                                17.,
                            )
                            .truncate(),
                        )
                        .child(text(
                            format!("{count} in voice   ·   {}", self.voice_time()),
                            13.,
                            GREEN,
                        )),
                );
        } else {
            bar = bar
                .child(
                    row()
                        .size(px(33.))
                        .justify_center()
                        .rounded(px(11.))
                        .bg(rgb(0x2b2c51))
                        .child(icon("hash", 19., LILAC)),
                )
                .child(
                    title(
                        self.text_channel()
                            .map_or(String::new(), |c| c.name.clone()),
                        17.,
                    )
                    .truncate(),
                )
                .when(self.text_channel().is_some_and(|c| c.locked), |r| {
                    r.child(icon("lock", 15., GRAY))
                })
                .when(!self.members.is_empty(), |r| {
                    r.child(row().gap_1().ml_2().child(dot(GREEN)).child(text(
                        format!("{} online", self.online()),
                        12.,
                        GRAY,
                    )))
                })
                .child(div().flex_1());
            if self.joined {
                bar = bar.child(button(
                    "show-call",
                    "headphones",
                    "Back to call",
                    BLUE,
                    cx,
                    |v, w, cx| {
                        v.collapsed = false;
                        v.neutral.focus(w, cx);
                    },
                ));
            } else if self.incoming.is_none() && voice.is_some() {
                let label = if count > 0 {
                    format!("Join voice ({count})")
                } else {
                    "Join voice".into()
                };
                bar = bar
                    .child(
                        button("join-call", "mic", &label, BLUE, cx, Self::toggle_voice)
                            .rounded_r_none(),
                    )
                    .child(
                        self.arrow("join-devices", true, false, BLUE, cx)
                            .ml(px(-8.)),
                    );
            }
        }
        if self.outgoing.is_empty()
            && self.incoming.is_none()
            && voice.is_some()
            && self.members.values().any(|m| self.callable(m))
        {
            bar = bar.child(button(
                "call-room",
                "phone",
                "Call room",
                RAISED,
                cx,
                |v, w, cx| v.call(None, w, cx),
            ));
        }
        if self.on_stage() {
            bar.child(button(
                "game-overlay",
                "pop",
                "Overlay",
                RAISED,
                cx,
                Self::pop_out,
            ))
            .child(self.chat_button(cx))
        } else {
            bar.when(self.live.is_none(), |r| {
                r.child(
                    button("share", "screen", "Share screen", RAISED, cx, |v, w, cx| {
                        v.show(Panel::Share, w, cx)
                    })
                    .rounded_r_none(),
                )
                .child(
                    self.arrow("chat-sources", false, false, RAISED, cx)
                        .ml(px(-8.)),
                )
            })
        }
    }
    pub(super) fn compose(&self, w: &Window, cx: &mut Cx) -> Div {
        if !self.writable() {
            return row()
                .mx_5()
                .mb_5()
                .mt_2()
                .p_3()
                .gap_2()
                .flex_none()
                .rounded(px(13.))
                .bg(rgb(PANEL))
                .child(icon("lock", 16., GRAY))
                .child(text("Only moderators and up can write here.", 14., GRAY));
        }
        let mut box_ = col()
            .mx_5()
            .mb_5()
            .mt_2()
            .flex_none()
            .p_2()
            .gap_2()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(if self.composer.focus_handle(cx).is_focused(w) {
                0x555a85
            } else {
                LINE
            }))
            .rounded(px(13.));
        if self.preparing {
            box_ = box_.child(text("Preparing media preview…", 13., LILAC).px_2());
        }
        if let Some(path) = &self.attachment {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            box_ = box_.child(
                self.enter_panel(
                    "attached",
                    row()
                        .bg(rgb(SIDE))
                        .rounded_lg()
                        .gap_3()
                        .p_2()
                        .child(icon("file", 22., LILAC))
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .child(title(name, 14.).truncate().text_ellipsis_middle())
                                .child(text(
                                    if crate::attachment::kind(path).is_some() {
                                        "Streams from this PC. Others can save the original."
                                    } else {
                                        "Send will offer this file to everyone online now."
                                    },
                                    12.,
                                    GRAY,
                                )),
                        )
                        .child(button(
                            "clear-file",
                            "close",
                            "Remove",
                            RAISED,
                            cx,
                            |v, _, _| v.attachment = None,
                        )),
                ),
            );
        }
        box_.child(
            row()
                .gap_3()
                .child(
                    button(
                        "file",
                        "attach",
                        if self.picking { "Opening…" } else { "File" },
                        RAISED,
                        cx,
                        Self::pick_file,
                    )
                    .px(px(10.)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .child(self.composer.clone()),
                )
                .child(button("send", "send", "Send", BLUE, cx, Self::submit)),
        )
    }
}
