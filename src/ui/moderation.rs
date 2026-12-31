use super::*;

fn label(role: &str) -> &'static str {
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
    fn target(&self) -> Option<&peer::Member> {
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
    pub(super) fn member_panel(&self, cx: &mut Cx) -> Div {
        let mut body = self.person_card(cx);
        let Some(member) = self.target() else {
            return body;
        };
        let (mine, theirs) = (self.level(), rank(&member.role));
        body = body.child(
            row()
                .gap_2()
                .child(icon("users", 18., SAND))
                .child(title(label(&member.role), 14.).flex_1())
                .when(!self.reachable(member), |r| {
                    r.child(text("Offline", 13., GRAY))
                }),
        );
        if mine >= 3 && mine > theirs {
            let open: Vec<_> = ["member", "moderator", "admin"]
                .into_iter()
                .filter(|r| rank(r) < mine)
                .collect();
            let labels: Vec<_> = open.iter().map(|r| ("", label(r))).collect();
            let chosen = open.iter().position(|r| *r == member.role).unwrap_or(0);
            let roles = segments("member-role", &labels, chosen, cx, move |v, i, _, cx| {
                if i != chosen {
                    v.act(|m, tag, key| m.set_role(tag, key, open[i]), cx);
                }
            });
            body = body.child(roles);
        }
        if mine >= 2 && mine > theirs {
            body = body.child(
                row()
                    .gap_2()
                    .justify_end()
                    .when(mine == 4, |r| {
                        r.child(button(
                            "make-owner",
                            "",
                            "Make owner",
                            RAISED,
                            cx,
                            |v, w, cx| v.show(Panel::Handover, w, cx),
                        ))
                    })
                    .child(self.careful(
                        "remove-member".into(),
                        "Remove",
                        "Remove them?",
                        cx,
                        |v, w, cx| {
                            if v.act(|m, tag, key| m.remove_member(tag, key, false), cx) {
                                v.close(w, cx)
                            }
                        },
                    ))
                    .child(self.careful(
                        "ban-member".into(),
                        "Ban",
                        "Ban them?",
                        cx,
                        |v, w, cx| {
                            if v.act(|m, tag, key| m.remove_member(tag, key, true), cx) {
                                v.close(w, cx)
                            }
                        },
                    )),
            );
        }
        body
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
        let devices = self.mesh.devices();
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
                    "You own this room. Open someone’s profile in the people list and choose Make owner, then you can leave.",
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
                    v.rooms.remove(&tag);
                    v.room_looks.remove(&tag);
                    v.shelf.leave(tag);
                    v.feeds.retain(|(t, _), _| *t != tag);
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
                "Check that both PCs show the same numbers, then approve on both.".into(),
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
