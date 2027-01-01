use super::*;

impl Room {
    pub(super) fn bar(&self, cx: &mut Cx) -> Div {
        let live = self.mesh.tag().filter(|_| self.joined);
        let mut tabs = row()
            .id("room-tabs")
            .h_full()
            .min_w_0()
            .gap_1()
            .overflow_x_scroll();
        for (i, r) in self.config.rooms.iter().enumerate() {
            let on = i == self.config.active;
            tabs = tabs.child(
                row()
                    .id(("tab", i))
                    .flex_none()
                    .relative()
                    .h(px(36.))
                    .max_w(px(200.))
                    .pl(px(6.))
                    .pr_3()
                    .gap_2()
                    .rounded(px(12.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(PANEL)))
                    .hover(|s| s.bg(rgb(PANEL)))
                    .child(self.room_tile(&r.name, r.tag(), 25.))
                    .child(
                        text(r.name.clone(), 13., if on { INK } else { GRAY })
                            .font_weight(FontWeight::SEMIBOLD)
                            .min_w_0()
                            .truncate(),
                    )
                    .when(live == Some(r.tag()), |d| {
                        d.child(icon("voice", 14., GREEN))
                    })
                    .when(on, |d| d.child(icon("chevron", 13., GRAY)))
                    .tooltip(tip(if on { "Room menu" } else { "Open room" }))
                    .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                        if i == v.config.active {
                            v.open_room_menu(e.position(), w, cx)
                        } else {
                            v.config.active = i;
                            v.switch(w, cx)
                        }
                        cx.notify()
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            v.open_tab_menu(i, e.position, w, cx);
                            cx.stop_propagation()
                        }),
                    ),
            );
        }
        let rooms = !self.config.rooms.is_empty();
        let mut b = row()
            .h(px(48.))
            .flex_none()
            .pl_4()
            .child(
                row()
                    .h_full()
                    .pr_3()
                    .gap_2()
                    .flex_none()
                    .window_control_area(WindowControlArea::Drag)
                    .child(mark(21.))
                    .when(!rooms, |d| d.child(title("Sandio", 14.))),
            )
            .when(rooms, |d| {
                d.child(tabs).child(
                    round(
                        "add-room",
                        "plus",
                        "Add a room",
                        32.,
                        (BASE, GRAY),
                        cx,
                        |v, w, cx| v.show(Panel::Rooms, w, cx),
                    )
                    .ml_1(),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(70.))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            );
        b = b.child(
            round("prefs", "gear", "Settings", 34., (BASE, GRAY), cx, |v, w, cx| {
                v.open_settings(0, w, cx)
            })
            .mr_2(),
        );
        if self.config.lan_updates
            && let Some(version) = self.mesh.updates.available()
        {
            b = b.child(
                button(
                    "restart-update",
                    "download",
                    &format!("Restart for {version}"),
                    ACCENT,
                    cx,
                    |v, _, cx| {
                        if v.joined
                            || v.live.is_some()
                            || v.watch.is_some()
                            || v.playing.is_some()
                            || v.saving.is_some()
                            || v.preparing
                            || !v.transfers.is_empty()
                        {
                            v.notify("Finish calls, streams and transfers before restarting.", cx);
                        } else if v.mesh.updates.restart().is_ok() {
                            cx.quit();
                        } else {
                            v.notify("Update failed. Close Sandio and run the installer.", cx);
                        }
                    },
                )
                .h(px(30.))
                .mr_2(),
            );
        }
        for id in ["min", "max", "close"] {
            b = b.child(
                row()
                    .id(id)
                    .h_full()
                    .w(px(46.))
                    .justify_center()
                    .hover(move |s| s.bg(rgb(if id == "close" { RED } else { PANEL })))
                    .child(icon(id, 16., GRAY))
                    .on_click(move |_, w, cx| match id {
                        "min" => w.minimize_window(),
                        "max" => w.zoom_window(),
                        _ => cx.quit(),
                    }),
            )
        }
        b
    }
    pub(super) fn welcome(&self, w: &Window, cx: &mut Cx) -> Div {
        let join = self.start == 0;
        let signing = self.start == 2 || self.mesh.signed_in();
        let sky = div()
            .relative()
            .w(relative(0.46))
            .h_full()
            .child(
                img(self.art.clone())
                    .size_full()
                    .rounded(px(20.))
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                col()
                    .absolute()
                    .inset_0()
                    .p_8()
                    .child(row().gap_2().child(mark(34.)).child(title("Sandio", 27.)))
                    .child(div().flex_1())
                    .child(title("Your room.", 42.).line_height(px(48.)))
                    .child(title("Your people.", 42.).line_height(px(48.)))
                    .child(
                        text(
                            "Talk, share screens and send files straight between your devices. No server in between.",
                            15.,
                            INK,
                        )
                        .mt_3()
                        .max_w(px(340.)),
                    ),
            );
        let profile = div()
            .relative()
            .h(px(134.))
            .flex_none()
            .child(div().relative().h(px(98.)).child(self.cover(
                "welcome-cover",
                Some(&self.mine.cover),
                16.,
            )))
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
                    "pencil",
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
            .max_w(px(400.))
            .gap_3()
            .child(profile)
            .child(text("Your name", 13., GRAY))
            .child(entry(&self.name, w, cx))
            .when(join, |d| d.child(entry(&self.code, w, cx)))
            .child(text(
                if join {
                    "Your friend finds the code under Invite people."
                } else {
                    "You’ll get a private code to share with your friends."
                },
                13.5,
                GRAY,
            ))
            .child(
                button(
                    "continue",
                    "",
                    if join { "Join room" } else { "Create room" },
                    ACCENT,
                    cx,
                    move |v, w, cx| v.enter(join, w, cx),
                )
                .h(px(46.))
                .mt_1(),
            );
        let tabs = segments(
            "welcome-tabs",
            &[("right", "Join"), ("plus", "Create"), ("mobile", "Sign in")],
            self.start,
            cx,
            |v, i, w, cx| {
                if v.start == i {
                    return;
                }
                v.start = i;
                v.stop_linking();
                match i {
                    0 => v.code.focus_handle(cx).focus(w, cx),
                    1 => v.name.focus_handle(cx).focus(w, cx),
                    _ => {
                        v.neutral.focus(w, cx);
                        v.show_sign_in(w, cx)
                    }
                }
            },
        )
        .bg(rgb(SIDE));
        let page = col()
            .w_full()
            .max_w(px(400.))
            .gap_4()
            .when(!self.mesh.signed_in(), |d| d.child(tabs))
            .child(self.enter_panel(
                ("start", if signing { 1usize } else { 0 }),
                if signing { self.sign_in_form(cx) } else { form },
            ))
            .when(self.accounts.len() > 1, |d| {
                d.child(
                    button(
                        "other-accounts",
                        "swap",
                        "Use another account",
                        SIDE,
                        cx,
                        |v, w, cx| v.open_settings(0, w, cx),
                    )
                    .h(px(42.)),
                )
            });
        row()
            .flex_1()
            .min_h_0()
            .p_2()
            .pt_0()
            .child(sky)
            .child(row().flex_1().justify_center().px_6().child(page))
    }
    pub(super) fn show_person(&mut self, id: Option<PeerId>, w: &mut Window, cx: &mut Cx) {
        self.selected = id;
        self.person_key = id.and_then(|id| self.by_id(id)).map(|m| m.key.clone());
        self.show(
            // Before the first room there is nothing to show yet.
            if id.is_some() || self.config.room().is_some() {
                Panel::Person
            } else {
                Panel::Preferences
            },
            w,
            cx,
        );
    }
    /// What the connection is doing, in words. The flag says it is still busy.
    pub(super) fn presence(&self) -> (String, u32, bool) {
        let state = self.community().map_or("", |r| r.state.as_str());
        let friends = self.open().is_some_and(|r| r.members.len() > 1);
        let online = self.online();
        if self.offline {
            return ("Reconnecting…".into(), SAND, true);
        }
        match state {
            "open" => {}
            "pending" => return ("Waiting for approval…".into(), SAND, true),
            "legacy" => return ("Needs an upgrade".into(), GRAY, false),
            "removed" | "failed" => return ("Not connected".into(), GRAY, false),
            _ => return ("Connecting…".into(), SAND, true),
        }
        if self
            .community()
            .is_some_and(|r| r.writes.as_deref() == Some("replaced"))
        {
            ("Moved to another device".into(), GRAY, false)
        } else if online < 2 && !self.dht && self.addresses.is_empty() {
            ("No network".into(), ROSE, false)
        } else if online < 2 && friends && self.searching() {
            ("Finding your friends…".into(), SAND, true)
        } else if online < 2 {
            ("Only you online".into(), GRAY, false)
        } else {
            (format!("{online} online"), GREEN, false)
        }
    }
    /// Finding people takes a few seconds. After that, nobody is likely to be there.
    pub(super) fn searching(&self) -> bool {
        self.since.elapsed() < Duration::from_secs(25)
    }
    fn person(&self, id: PeerId, m: &Member, cx: &mut Cx) -> impl IntoElement {
        let speaking = self.talking.contains(&Some(id)) && m.voice && !m.muted;
        let channel = m
            .voice
            .then(|| self.voices.get(&id))
            .flatten()
            .and_then(|v| self.open()?.channels.iter().find(|c| c.id == *v))
            .map(|c| c.name.clone());
        let (state, color) = if m.live.is_some() {
            ("Sharing a screen".to_owned(), SAND)
        } else if m.voice && self.config.spatial.volume(id) == 0 {
            ("Muted for you".into(), GRAY)
        } else if speaking {
            ("Speaking".into(), GREEN)
        } else if let Some(channel) = channel {
            (format!("In {channel}"), GRAY)
        } else if let Some(status) = self.by_id(id).and_then(|m| self.status_of(&m.key)) {
            (status, GRAY)
        } else {
            ("Online".into(), GRAY)
        };
        row()
            .id(("person", id as usize))
            .group("person")
            .h(px(50.))
            .px_2()
            .gap(px(10.))
            .rounded(px(12.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(PANEL)))
            .child(self.faced(Some(id), &m.name, 36., speaking, true))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        row()
                            .gap(px(6.))
                            .child(self.named(
                                format!("person-{id}"),
                                self.by_id(id).map(|m| m.key.as_str()),
                                m.name.clone(),
                                14.,
                            ))
                            .children(self.role_of(id).map(|r| chip(r, SAND))),
                    )
                    .child(text(state, 12., color).truncate()),
            )
            .child(self.person_more(id, cx))
            .when(m.live.is_some() && self.watch != Some(id), |r| {
                r.child(
                    button(
                        ("watch", id as usize),
                        "",
                        "Watch",
                        ACCENT,
                        cx,
                        move |v, w, cx| {
                            v.start_watch(id, w, cx);
                            cx.stop_propagation()
                        },
                    )
                    .h(px(28.))
                    .px(px(10.)),
                )
            })
            .on_click(cx.listener(move |v, _, w, cx| {
                v.show_person(Some(id), w, cx);
                cx.notify()
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    v.open_person(id, true, e.position, w, cx)
                }),
            )
    }
    /// Everything else a person's row can do.
    fn person_more(&self, id: PeerId, cx: &mut Cx) -> Stateful<Div> {
        div()
            .id(("person-more", id as usize))
            .flex_none()
            .p(px(4.))
            .rounded(px(8.))
            .invisible()
            .group_hover("person", |s| s.visible())
            .hover(|s| s.bg(rgb(RAISED)))
            .child(icon("more", 16., GRAY))
            .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                cx.stop_propagation();
                v.open_person(id, true, e.position(), w, cx)
            }))
    }
    /// An avatar with a dot that says whether they are here.
    pub(super) fn faced(
        &self,
        id: Option<PeerId>,
        name: &str,
        n: f32,
        speaking: bool,
        here: bool,
    ) -> Div {
        div()
            .relative()
            .flex_none()
            .child(self.avatar(id, name, n, speaking))
            .child(
                div()
                    .absolute()
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .size(px(12.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(SIDE))
                    .bg(rgb(if here { GREEN } else { 0x5b5766 })),
            )
    }
    fn section(label: String) -> Div {
        text(label, 12., GRAY)
            .font_weight(FontWeight::SEMIBOLD)
            .px_2()
            .mt_3()
            .mb_1()
    }
    /// Everyone in the room, here or not.
    pub(super) fn people_panel(&self, cx: &mut Cx) -> Div {
        let away = self.offline_members();
        let apart = self.apart();
        let here: Vec<_> = self
            .members
            .iter()
            .filter(|(id, _)| !apart && !self.beside_pc(**id))
            .collect();
        let head = row()
            .flex_none()
            .pr_1()
            .child(Self::section(format!("Online · {}", self.online())).flex_1())
            .child(round(
                "close-people",
                "close",
                "Hide people",
                26.,
                (SIDE, GRAY),
                cx,
                |v, _, _| v.people_open = false,
            ));
        let head = self.grip("move-people", Which::People, head, cx);
        let mut list = div()
            .id("people")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                row()
                    .id("me-row")
                    .h(px(50.))
                    .px_2()
                    .gap(px(10.))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(PANEL)))
                    .child(self.faced(None, "", 36., self.speaking_self(), true))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(self.named(
                                "person-me",
                                Some(&self.mesh.person()),
                                self.config.name.clone(),
                                14.,
                            ))
                            .child(
                                text(
                                    self.status_of(&self.mesh.person())
                                        .unwrap_or_else(|| "You".into()),
                                    12.,
                                    GRAY,
                                )
                                .truncate(),
                            ),
                    )
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.show_person(None, w, cx);
                        cx.notify()
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|v, e: &MouseDownEvent, w, cx| {
                            v.open_items(menus::Items::Me, e.position, w, cx)
                        }),
                    ),
            );
        for (&id, m) in here {
            list = list
                .child(self.enter_panel(("new-person", id), div().child(self.person(id, m, cx))))
        }
        for (id, m) in if apart { self.others_here() } else { vec![] } {
            list = list.child(self.quiet_person(("here", id as usize), id, m, true, cx))
        }
        if away.is_empty() && self.members.is_empty() && !apart {
            list = list.child(
                text("Friends you invite show up here.", 13., GRAY)
                    .px_2()
                    .mt_2(),
            );
        }
        if !away.is_empty() {
            let (label, _, busy) = self.presence();
            list = list.child(
                row()
                    .gap_2()
                    .child(Self::section(format!("Offline · {}", away.len())))
                    .when(busy, |d| {
                        d.child(
                            row()
                                .mt_2()
                                .gap(px(5.))
                                .child(spinner("people-busy", 13., SAND))
                                .child(text(
                                    if label.starts_with("Finding") {
                                        "Looking…"
                                    } else {
                                        "Connecting…"
                                    },
                                    12.,
                                    SAND,
                                )),
                        )
                    }),
            );
        }
        for (id, m) in away {
            list = list.child(self.quiet_person(("away", id as usize), id, m, false, cx))
        }
        col().p_2().child(head).child(list).child(
            button(
                "invite",
                "invite",
                "Invite people",
                PANEL,
                cx,
                |v, w, cx| v.show(Panel::Invite, w, cx),
            )
            .mt_2()
            .h(px(40.)),
        )
    }
    /// Someone without a live link here: away, or only seen while a call is somewhere else.
    fn quiet_person(
        &self,
        key: (&'static str, usize),
        id: PeerId,
        m: &peer::Member,
        here: bool,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        row()
            .id(key)
            .group("person")
            .h(px(46.))
            .px_2()
            .gap(px(10.))
            .rounded(px(12.))
            .cursor_pointer()
            .when(!here, |d| d.opacity(0.6))
            .hover(|s| s.bg(rgb(PANEL)).opacity(1.))
            .child(self.faced(Some(id), &m.name, 34., false, here))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(self.named(format!("away-{id}"), Some(&m.key), m.name.clone(), 14.))
                    .children(
                        self.status_of(&m.key)
                            .map(|s| text(s, 12., GRAY).truncate()),
                    ),
            )
            .children(self.role_of(id).map(|r| chip(r, GRAY)))
            .child(self.person_more(id, cx))
            .on_click(cx.listener(move |v, _, w, cx| {
                v.show_person(Some(id), w, cx);
                cx.notify()
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    v.open_person(id, true, e.position, w, cx)
                }),
            )
    }
    pub(super) fn speaking_self(&self) -> bool {
        self.talking.contains(&None) && !self.muted && !self.deaf
    }
    pub(super) fn sidebar(&self, cx: &mut Cx) -> Div {
        let name = self.config.room().unwrap().name.clone();
        let (status, color, busy) = self.presence();
        let banner = self.room_look().and_then(|l| l.banner.clone());
        let head = row()
            .id("room-menu")
            .p_2()
            .gap(px(10.))
            .rounded(px(12.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(PANEL)))
            .when_some(banner, |d, art| {
                d.relative()
                    .h(px(128.))
                    .items_end()
                    .rounded(px(13.))
                    .child(self.cover("side-banner", Some(&art), 13.))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(13.))
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(rgba(0x0c0c1118), 0.25),
                                linear_color_stop(rgba(0x0c0c11e0), 0.95),
                            )),
                    )
            })
            .child(
                col()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(title(name, 17.).truncate())
                    .child(
                        row()
                            .gap(px(6.))
                            .when(busy, |d| d.child(spinner("side-busy", 13., color)))
                            .when(!busy, |d| d.child(dot(color).size(px(7.))))
                            .child(text(status, 12.5, color)),
                    ),
            )
            .child(div().relative().child(icon("chevron", 17., GRAY)))
            .on_click(cx.listener(|v, e: &ClickEvent, w, cx| v.open_room_menu(e.position(), w, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, e: &MouseDownEvent, w, cx| v.open_room_menu(e.position, w, cx)),
            );
        // Only who you are. Everything else is in its menu, in the call and at the top.
        let me = row()
            .id("my-profile")
            .p_2()
            .gap(px(10.))
            .rounded(px(14.))
            .bg(rgb(PANEL))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(RAISED)))
            .tooltip(tip("Your profile"))
            .child(self.faced(None, "", 38., self.speaking_self(), !self.offline))
            .child(title(self.config.name.clone(), 14.5).flex_1().min_w_0().truncate())
            .on_click(cx.listener(|v, _, w, cx| {
                v.show_person(None, w, cx);
                cx.notify()
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, e: &MouseDownEvent, w, cx| {
                    v.open_items(menus::Items::Me, e.position, w, cx)
                }),
            );
        let mut side = island()
            .w(px(self.config.panels.side()))
            .flex_none()
            .p_2()
            .gap_1()
            .child(head)
            .child(
                div()
                    .id("channels")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.channel_list(cx)),
            );
        if self.joined && !self.on_stage() {
            side = side.child(self.enter_panel("voice-dock", self.voice_dock(cx)))
        }
        side.child(me)
    }
    pub(super) fn header(&self, cx: &mut Cx) -> Div {
        let channel = self.text_channel();
        let voice = self
            .voice_choice()
            .map(|c| (c.name.clone(), self.in_voice(&c.id)));
        let bar = row()
            .h(px(58.))
            .flex_none()
            .gap(px(6.))
            .pl_4()
            .pr_3()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(icon("hash", 20., GRAY))
            .child(
                title(channel.map_or(String::new(), |c| c.name.clone()), 16.)
                    .min_w_0()
                    .truncate(),
            )
            .when(channel.is_some_and(|c| c.locked), |r| {
                r.child(icon("lock", 15., GRAY))
            })
            .child(div().flex_1());
        let apart = self.apart();
        bar.when(!self.joined && self.incoming.is_none(), |d| {
            d.when_some(voice, |d, (_, count)| {
                d.child(
                    button(
                        "join-call",
                        "headphones",
                        &if count > 0 {
                            format!("Join voice · {count}")
                        } else {
                            "Join voice".into()
                        },
                        if count > 0 { GREEN } else { PANEL },
                        cx,
                        Self::toggle_voice,
                    )
                    .rounded_full(),
                )
            })
        })
        .when(
            !apart
                && self.outgoing.is_empty()
                && self.incoming.is_none()
                && self.members.values().any(|m| self.callable(m)),
            |d| {
                d.child(round(
                    "call-room",
                    "phone",
                    "Ring everyone",
                    36.,
                    (PANEL, INK),
                    cx,
                    |v, w, cx| v.call(None, w, cx),
                ))
            },
        )
        .child(round(
            "inbox",
            "folder",
            "Received files",
            36.,
            (PANEL, INK),
            cx,
            Self::inbox,
        ))
        .child(self.people_toggle(cx))
    }
    pub(super) fn people_toggle(&self, cx: &mut Cx) -> Stateful<Div> {
        round(
            "people-toggle",
            "users",
            if self.people_open {
                "Hide people"
            } else {
                "Show people"
            },
            36.,
            if self.people_open {
                (RAISED, SAND)
            } else {
                (PANEL, INK)
            },
            cx,
            |v, _, _| v.people_open = !v.people_open,
        )
    }
    fn attached(&self, path: &std::path::Path, cx: &mut Cx) -> Div {
        let kind = crate::attachment::kind(path);
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let small = path.metadata().is_ok_and(|m| m.len() < 20 << 20);
        let art = if small && kind == Some(crate::attachment::Kind::Image) {
            img(path.to_owned())
                .size(px(58.))
                .rounded(px(10.))
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        } else {
            badge_icon(if kind.is_some() { "play" } else { "file" }, 58., SAND).into_any_element()
        };
        row()
            .p_2()
            .gap_3()
            .rounded(px(14.))
            .bg(rgb(SIDE))
            .child(art)
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .child(title(name, 14.).truncate().text_ellipsis_middle())
                    .child(text(
                        if kind.is_some() {
                            "Plays from this PC. Others can save the original."
                        } else {
                            "Offered to everyone who is online now."
                        },
                        12.5,
                        GRAY,
                    )),
            )
            .child(round(
                "clear-file",
                "close",
                "Remove",
                32.,
                (SIDE, GRAY),
                cx,
                |v, _, _| v.attachment = None,
            ))
    }
    pub(super) fn compose(&self, w: &Window, cx: &mut Cx) -> Div {
        let shell = col()
            .mx_3()
            .mb_3()
            .mt_1()
            .flex_none()
            .rounded(px(18.))
            .bg(rgb(PANEL));
        if !self.writable() {
            return shell.child(
                row()
                    .p_4()
                    .gap_2()
                    .child(icon("lock", 16., GRAY))
                    .child(text(
                        match self.community().and_then(|r| r.writes.as_deref()) {
                            Some("waiting") => "You can’t write in this room yet.",
                            Some(_) => "You can’t write here with this old copy.",
                            None => "Only moderators and up can write here.",
                        },
                        14.,
                        GRAY,
                    )),
            );
        }
        let ready = !self.composer.read(cx).content.trim().is_empty() || self.attachment.is_some();
        shell
            .p(px(6.))
            .gap(px(6.))
            .border_1()
            .border_color(if self.composer.focus_handle(cx).is_focused(w) {
                rgb(ACCENT).opacity(0.45)
            } else {
                rgb(LINE)
            })
            .when(self.preparing, |d| {
                d.child(
                    row()
                        .gap_2()
                        .px_2()
                        .pt_1()
                        .child(spinner("preparing", 15., SAND))
                        .child(text("Preparing your picture…", 13., SAND)),
                )
            })
            .when_some(self.attachment.as_ref(), |d, path| {
                d.child(self.enter_panel("attached", self.attached(path, cx)))
            })
            .children(self.emoji_hints(cx))
            .child(
                row()
                    .gap_2()
                    .child(round(
                        "file",
                        "plus",
                        if self.picking {
                            "Opening…"
                        } else {
                            "Add a picture or file"
                        },
                        38.,
                        (RAISED, INK),
                        cx,
                        Self::pick_file,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .child(self.composer.clone()),
                    )
                    .child(
                        row()
                            .id("open-emojis")
                            .size(px(38.))
                            .flex_none()
                            .justify_center()
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(RAISED)))
                            .tooltip(tip("Emojis"))
                            .child(icon("smile", 20., GRAY))
                            .on_click(cx.listener(|v, e: &ClickEvent, w, cx| {
                                v.open_items(menus::Items::Emojis, e.position(), w, cx)
                            })),
                    )
                    .child(round(
                        "send",
                        "send",
                        "Send",
                        38.,
                        if ready { (ACCENT, DARK) } else { (PANEL, GRAY) },
                        cx,
                        Self::submit,
                    )),
            )
    }
}
