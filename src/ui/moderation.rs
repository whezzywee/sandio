use super::*;

pub(super) fn label(role: &str) -> &'static str {
    match role {
        "owner" => "Owner",
        "admin" => "Admin",
        "moderator" => "Moderator",
        _ => "Member",
    }
}

impl Room {
    pub(super) fn by_id(&self, id: PeerId) -> Option<&peer::Member> {
        let live = self.mesh.tag().and_then(|tag| self.rooms.get(&tag));
        live.into_iter()
            .chain(self.community())
            .flat_map(|r| &r.members)
            .find(|m| m.keys().any(|k| peer_id(k) == Some(id)))
    }
    pub(super) fn role_of(&self, id: PeerId) -> Option<&'static str> {
        self.community()?
            .members
            .iter()
            .find(|m| m.keys().any(|k| peer_id(k) == Some(id)))
            .map(|m| label(&m.role))
            .filter(|r| *r != "Member")
    }
    pub(super) fn target(&self) -> Option<&peer::Member> {
        let key = self.person_key.as_ref()?;
        self.open()?.members.iter().find(|m| m.key == *key)
    }
    pub(super) fn offline_members(&self) -> Vec<(PeerId, &peer::Member)> {
        let me = self.mesh.person();
        self.open().map_or(vec![], |r| {
            r.members
                .iter()
                .filter(|m| m.key != me)
                .filter(|m| !self.reachable(m))
                .filter_map(|m| Some((peer_id(&m.key)?, m)))
                .collect()
        })
    }
    pub(super) fn reachable(&self, member: &peer::Member) -> bool {
        let mut ids = member.keys().filter_map(|k| peer_id(k));
        if self.apart() {
            ids.any(|id| self.here.contains(&id))
        } else {
            ids.any(|id| self.members.contains_key(&id))
        }
    }
    /// People in the room on screen while the live links are somewhere else.
    pub(super) fn others_here(&self) -> Vec<(PeerId, &peer::Member)> {
        let me = self.mesh.person();
        self.open()
            .into_iter()
            .flat_map(|r| &r.members)
            .filter(|m| m.key != me && self.reachable(m))
            .filter_map(|m| Some((peer_id(&m.key)?, m)))
            .collect()
    }
    fn act(&mut self, f: impl Fn(&Mesh, Tag, &str) -> anyhow::Result<u64>, cx: &mut Cx) -> bool {
        let Some((tag, key)) = self.tag().zip(self.person_key.clone()) else {
            return false;
        };
        let sent = f(&self.mesh, tag, &key);
        self.command(sent, cx)
    }
    /// Everything to do with one person, right where they were clicked.
    pub(super) fn open_person(
        &mut self,
        id: PeerId,
        manage: bool,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.selected = Some(id);
        self.person_key = self.by_id(id).map(|m| m.key.clone());
        self.open_items(menus::Items::Person(id, manage), at, w, cx)
    }
    pub(super) fn person_menu(
        &self,
        id: PeerId,
        manage: bool,
        mut card: Div,
        cx: &mut Cx,
    ) -> Div {
        let member = self.target();
        let live = self.members.get(&id).filter(|_| !self.apart());
        let here = live.is_some() || member.is_some_and(|m| self.reachable(m));
        let name = member.map_or_else(|| self.who(id), |m| m.name.clone());
        let role = member.map(|m| label(&m.role));
        card = card.child(
            row()
                .px_2()
                .py_1()
                .gap(px(10.))
                .child(self.faced(Some(id), &name, 38., false, here))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(title(name, 14.5).truncate())
                        .child(
                            text(
                                match role {
                                    Some(r) if here => r.to_owned(),
                                    Some(r) => format!("{r}, offline"),
                                    None => "Not in this room".into(),
                                },
                                12.5,
                                GRAY,
                            )
                            .truncate(),
                        ),
                ),
        );
        if live.is_some_and(|m| m.voice) {
            card = card.child(self.volume(id, cx)).child(Self::rule());
        }
        if live.is_some_and(|m| m.live.is_some()) && self.watch != Some(id) {
            card = card.child(self.menu_line(
                "person-watch",
                "screen",
                "Watch their screen",
                INK,
                cx,
                move |v, w, cx| v.start_watch(id, w, cx),
            ));
        }
        if live.is_some_and(|m| self.callable(m)) && self.outgoing.is_empty() {
            card = card.child(self.menu_line(
                "person-call",
                "phone",
                "Call",
                INK,
                cx,
                move |v, w, cx| v.call(Some(id), w, cx),
            ));
        }
        if member.is_some() && self.open().is_some() {
            card = card.child(self.menu_line(
                "person-mention",
                "at",
                "Mention",
                INK,
                cx,
                move |v, w, cx| v.mention(id, w, cx),
            ));
        }
        if member.is_some() {
            card = card.child(self.menu_line(
                "person-rename",
                "pencil",
                "Rename for yourself",
                INK,
                cx,
                |v, w, cx| v.rename_person(w, cx),
            ));
        }
        card = card.child(self.menu_line(
            "person-profile",
            "users",
            "See profile",
            INK,
            cx,
            move |v, w, cx| v.show_person(Some(id), w, cx),
        ));
        // Ranks, roles and removing belong to the people list.
        let Some(member) = member.filter(|_| manage) else {
            return card;
        };
        let (mine, theirs) = (self.level(), rank(&member.role));
        if mine >= 3 {
            let roles = self.role_lines(&member.key, cx);
            card = card
                .child(Self::rule())
                .when(!roles.is_empty(), |d| {
                    d.child(
                        col()
                            .id("give-roles")
                            .max_h(px(176.))
                            .overflow_y_scroll()
                            .children(roles),
                    )
                })
                .child(self.menu_line(
                    "person-roles",
                    "tag",
                    "Make and change roles",
                    INK,
                    cx,
                    Self::open_roles,
                ));
        }
        if mine < 2 || mine <= theirs {
            return card;
        }
        card = card.child(Self::rule());
        if mine >= 3 {
            let open: Vec<_> = ["member", "moderator", "admin"]
                .into_iter()
                .filter(|r| rank(r) < mine)
                .collect();
            let words: Vec<_> = open.iter().map(|r| ("", label(r))).collect();
            let now = open.iter().position(|r| *r == member.role).unwrap_or(0);
            card = card.child(
                div()
                    .px_2()
                    .py_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(segments("person-role", &words, now, cx, move |v, i, _, cx| {
                        if i != now {
                            let role = open[i];
                            v.act(|m, tag, key| m.set_role(tag, key, role), cx);
                        }
                    })),
            );
            card = card.child(Self::rule());
        }
        if mine == 4 {
            card = card.child(self.menu_line(
                "person-owner",
                "home",
                "Make owner",
                INK,
                cx,
                |v, w, cx| v.show(Panel::Handover, w, cx),
            ));
        }
        card.child(self.menu_careful(
            "person-remove",
            "leave",
            "Remove from the room",
            "Remove them?",
            cx,
            |v, _, cx| {
                v.act(|m, tag, key| m.remove_member(tag, key, false), cx);
            },
        ))
        .child(self.menu_careful(
            "person-ban",
            "lock",
            "Ban",
            "Ban them?",
            cx,
            |v, _, cx| {
                v.act(|m, tag, key| m.remove_member(tag, key, true), cx);
            },
        ))
    }
    /// How loud someone is, for this PC only.
    fn volume(&self, id: PeerId, cx: &mut Cx) -> Div {
        let level = self.config.spatial.volume(id);
        col()
            .px_3()
            .py_2()
            .gap_1()
            .child(self.slider(
                calls::VOLUME,
                "Voice",
                if level == 0 {
                    "Muted".into()
                } else {
                    format!("{level}%")
                },
                f32::from(level) / 200.,
                cx,
            ))
            .child(
                row()
                    .gap_2()
                    .child(
                        button(
                            "person-mute",
                            if level == 0 { "voice" } else { "silent" },
                            if level == 0 { "Unmute" } else { "Mute for me" },
                            if level == 0 { ACCENT } else { RAISED },
                            cx,
                            move |v, _, cx| {
                                v.set_volume(id, if level == 0 { 100 } else { 0 });
                                v.save(cx);
                                cx.stop_propagation()
                            },
                        )
                        .h(px(30.)),
                    )
                    .when(level != 100 && level != 0, |r| {
                        r.child(
                            button("person-normal", "", "Reset", RAISED, cx, move |v, _, cx| {
                                v.set_volume(id, 100);
                                v.save(cx);
                                cx.stop_propagation()
                            })
                            .h(px(30.)),
                        )
                    }),
            )
    }
    /// The same for all their devices, so it stays when they move from a phone to a PC.
    pub(super) fn set_volume(&mut self, id: PeerId, level: u16) {
        let mut ids: Vec<_> = self
            .by_id(id)
            .map_or(vec![], |m| m.keys().filter_map(|k| peer_id(k)).collect());
        ids.push(id);
        for id in ids {
            if level == 100 {
                self.config.spatial.volumes.remove(&id);
            } else {
                self.config.spatial.volumes.insert(id, level);
            }
        }
        self.sync_positions()
    }
    pub(super) fn handover(&self, cx: &mut Cx) -> Div {
        let name = self
            .target()
            .map_or("this person".into(), |m| m.name.clone());
        col()
            .gap_3()
            .child(text(
                format!("{name} will own this room and you’ll become an admin. Only they can give it back."),
                14.,
                GRAY,
            ))
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(button("keep-owner", "", "Cancel", RAISED, cx, Self::close))
                    .child(button("give-owner", "", "Make owner", RED, cx, |v, w, cx| {
                        if v.act(|m, tag, key| m.set_role(tag, key, "owner"), cx) {
                            v.close(w, cx)
                        }
                    })),
            )
    }
    pub(super) fn ban_list(&self, cx: &mut Cx) -> Div {
        let Some(room) = self
            .open()
            .filter(|r| self.level() >= 2 && !r.bans.is_empty())
        else {
            return col();
        };
        let devices = self
            .tag()
            .map_or_else(Vec::new, |t| self.mesh.devices_in(t));
        let mut list = col().id("bans").gap_1().max_h(px(150.)).overflow_y_scroll();
        for (i, key) in room.bans.iter().take(200).enumerate() {
            let name = devices
                .iter()
                .find(|d| peer::hex(&d.key) == *key)
                .map_or_else(
                    || format!("Device {}", &key[..8.min(key.len())]),
                    |d| d.name.clone(),
                );
            let key = key.clone();
            list = list.child(
                row()
                    .gap_2()
                    .child(text(name, 14., INK).flex_1().min_w_0().truncate())
                    .child(
                        button(("unban", i), "", "Unban", RAISED, cx, move |v, _, cx| {
                            if let Some(tag) = v.tag() {
                                let sent = v.mesh.unban(tag, &key);
                                v.command(sent, cx);
                            }
                        })
                        .h(px(28.)),
                    ),
            );
        }
        col()
            .w_full()
            .gap_2()
            .child(title(format!("Banned   {}", room.bans.len()), 14.))
            .child(list)
    }
    pub(super) fn leave_dialog(&self, cx: &mut Cx) -> Div {
        if self.mesh.signed_in() {
            return col().gap_3().child(text(
                "This PC follows your main device. Leave the room there and it disappears here too.",
                14.,
                GRAY,
            ));
        }
        let others = self.open().is_some_and(|r| r.members.len() > 1);
        if self.level() == 4 && others {
            return col()
                .gap_3()
                .child(text(
                    "You own this room. Right-click someone in the people list and choose Make owner, then you can leave.",
                    14.,
                    GRAY,
                ))
                .child(
                    row()
                        .justify_end()
                        .child(button("stay", "", "Close", RAISED, cx, Self::close)),
                );
        }
        let warning = if !others && self.level() == 4 {
            "Nobody else is in this room, so its messages can’t be recovered from anyone. Saved files stay in your inbox."
        } else {
            "You’ll need the code and a new approval to come back. Saved files stay in your inbox."
        };
        col().gap_3().child(text(warning, 14., GRAY)).child(
            row()
                .gap_2()
                .justify_end()
                .child(button("cancel", "", "Cancel", RAISED, cx, Self::close))
                .child(button("leave", "", "Leave room", RED, cx, |v, w, cx| {
                    let Some(tag) = v.config.room().map(NetworkRoom::tag) else {
                        return;
                    };
                    if let Err(e) = v.mesh.forget_room(tag) {
                        v.notify(e.to_string(), cx);
                        return;
                    }
                    v.select_text(None, w, cx);
                    v.forget(tag);
                    v.config.rooms.remove(v.config.active);
                    v.config.active = 0;
                    v.switch(w, cx)
                })),
        )
    }
    /// Shown instead of the chat until this PC is an approved member.
    pub(super) fn room_status(&self, cx: &mut Cx) -> AnyElement {
        let room = self.community();
        let state = room.map_or("", |r| r.state.as_str());
        let network = self.dht || !self.addresses.is_empty();
        let waited = self.since.elapsed().as_secs();
        let (sym, head, body) = match state {
            _ if self.offline => (
                "wifi",
                "Reconnecting…",
                "Sandio’s connection service stopped. It restarts by itself in a moment.".into(),
            ),
            "legacy" => (
                "home",
                "This room is from an older Sandio",
                "If a friend has already upgraded it, wait here and you’ll join them. Otherwise one of you upgrades it once and becomes the owner.".into(),
            ),
            "joining" => (
                "radar",
                "Joining the room…",
                if waited < 25 {
                    "This usually takes a few seconds.".to_owned()
                } else if network {
                    "Still looking. Ask the owner, an admin or a moderator to open this room on their PC. You’ll get in as soon as they’re here.".into()
                } else {
                    "Still connecting. Check that this PC is online.".into()
                },
            ),
            "pending" => (
                "users",
                "Almost in",
                "Check that both devices show the same numbers, then approve on both.".into(),
            ),
            "removed" => (
                "leave",
                "You’re no longer in this room",
                "Leave it here, then ask for the current code if you’d like to come back.".into(),
            ),
            "failed" => (
                "help",
                "This room couldn’t be opened",
                room.and_then(|r| r.error.clone())
                    .unwrap_or_else(|| "Its saved messages can’t be read. Your other rooms are fine.".into()),
            ),
            _ => ("home", "Opening your room…", "Getting the latest messages.".into()),
        };
        // Someone new needs live links, and those are busy with the call.
        let waits = self.apart() && matches!(state, "joining" | "pending" | "legacy");
        let (sym, head, body) = if waits {
            (
                "headphones",
                "Waiting for your call to end",
                "You’re still in a call in another room. This one continues connecting right after.".into(),
            )
        } else {
            (sym, head, body)
        };
        let busy = !waits && (self.offline || !matches!(state, "legacy" | "removed" | "failed"));
        let mut actions = row().gap_2().mt_3();
        if waits {
            actions = actions.child(button(
                "status-call",
                "headphones",
                "Back to the call",
                PANEL,
                cx,
                |v, w, cx| {
                    v.return_to_call(w, cx);
                    v.collapsed = !v.joined;
                },
            ));
        }
        if state == "legacy" && !self.offline && !waits {
            actions = actions.child(self.careful(
                "upgrade".into(),
                "Upgrade room",
                "Upgrade as owner?",
                cx,
                |v, _, cx| {
                    if let Some((tag, name)) = v.config.room().map(|r| (r.tag(), r.name.clone())) {
                        let sent = v.mesh.upgrade_room(tag, &name);
                        v.command(sent, cx);
                    }
                },
            ));
        }
        if state == "legacy" || (state == "joining" && waited >= 12) {
            actions = actions.child(button(
                "status-help",
                "wifi",
                "Connection help",
                PANEL,
                cx,
                |v, w, cx| v.show(Panel::Help, w, cx),
            ));
        }
        if matches!(state, "removed" | "failed" | "joining") {
            actions = actions.child(button(
                "status-leave",
                "leave",
                if state == "joining" {
                    "Stop joining"
                } else {
                    "Leave"
                },
                PANEL,
                cx,
                |v, w, cx| v.show(Panel::Leave, w, cx),
            ));
        }
        let middle = badge_icon(sym, 76., SAND);
        let steps = (!waits && matches!(state, "joining" | "pending")).then(|| {
            let at = match state {
                "pending" => 2,
                _ if network => 1,
                _ => 0,
            };
            let names = [
                "Connect to the network",
                "Find someone in the room",
                "Compare numbers and approve",
                "Get the messages",
            ];
            let mut list = col()
                .w(px(300.))
                .text_left()
                .gap_3()
                .p_4()
                .rounded(px(18.))
                .bg(rgb(PANEL));
            for (i, name) in names.into_iter().enumerate() {
                let mark = row().size(px(20.)).flex_none().justify_center();
                list = list.child(
                    row()
                        .gap_3()
                        .child(if i < at {
                            mark.rounded_full()
                                .bg(rgb(GREEN))
                                .child(icon("check", 13., 0x06281c))
                        } else if i == at {
                            mark.child(spinner("status-step", 19., SAND))
                        } else {
                            mark.child(dot(LINE))
                        })
                        .child(text(name, 14., if i <= at { INK } else { GRAY }).flex_1())
                        .when(i == at && waited >= 5, |d| {
                            d.child(text(
                                format!("{}:{:02}", waited / 60, waited % 60),
                                12.5,
                                GRAY,
                            ))
                        }),
                );
            }
            list
        });
        col()
            .flex_1()
            .min_h_0()
            .justify_center()
            .items_center()
            .child(
                self.enter_panel(
                    SharedString::from(format!("status-{state}")),
                    col()
                        .max_w(px(460.))
                        .items_center()
                        .text_center()
                        .gap_3()
                        .child(if busy {
                            waves("status-waves", 176., 76., ACCENT, middle).into_any_element()
                        } else {
                            middle.into_any_element()
                        })
                        .child(title(head, 24.))
                        .child(text(body, 14.5, GRAY))
                        .children(steps)
                        .child(actions),
                ),
            )
            .into_any_element()
    }
}
