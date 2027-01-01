use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    #[default]
    Text,
    Voice,
    Vault,
}
impl Kind {
    pub(super) const ALL: [Self; 3] = [Self::Text, Self::Voice, Self::Vault];
    /// The name the engine uses.
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Voice => "voice",
            Self::Vault => "vault",
        }
    }
    fn of(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|k| k.id() == id)
            .unwrap_or_default()
    }
}
#[derive(Default)]
pub(super) struct Form {
    /// None while adding.
    pub id: Option<String>,
    pub kind: Kind,
    pub locked: bool,
}

impl Room {
    pub(super) fn in_voice(&self, channel: &str) -> usize {
        // Two rooms can use the same ids.
        if self.apart() {
            return 0;
        }
        self.voices.values().filter(|v| *v == channel).count()
            + usize::from(self.joined && self.voice.as_deref() == Some(channel))
    }
    /// Whether this PC is in the call of this channel.
    pub(super) fn in_this_voice(&self, channel: &str) -> bool {
        self.joined && !self.apart() && self.voice.as_deref() == Some(channel)
    }
    fn channel_head(&self, kind: Kind, cx: &mut Cx) -> Div {
        let room = self.level() >= 3 && self.open().is_some_and(|r| r.channels.len() < 50);
        row()
            .h(px(26.))
            .mt_3()
            .pl_2()
            .child(
                text(["Chat", "Voice", "Vaults"][kind as usize], 12., GRAY)
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_1(),
            )
            .when(room, |r| {
                r.child(round(
                    ("add-channel", kind as usize),
                    "plus",
                    [
                        "Add a chat channel",
                        "Add a voice channel",
                        "Add a vault, a folder everyone shares",
                    ][kind as usize],
                    24.,
                    (SIDE, GRAY),
                    cx,
                    move |v, w, cx| {
                        v.channel_form = Form {
                            kind,
                            ..Form::default()
                        };
                        v.field = input::new(cx, "Channel name", "");
                        v.show(Panel::Channel, w, cx)
                    },
                ))
            })
    }
    pub(super) fn channel_list(&self, cx: &mut Cx) -> Div {
        let mut list = col().gap(px(2.));
        let Some(room) = self.open() else {
            // The shape of what is coming, while the room opens.
            for i in 0..5usize {
                list = list.child(ghost(
                    ("channel-ghost", i),
                    div()
                        .mt_2()
                        .mx_2()
                        .h(px(20.))
                        .rounded_full()
                        .w(relative(0.8 - (i % 3) as f32 * 0.16)),
                ));
            }
            return list;
        };
        let admin = self.level() >= 3;
        let tag = self.config.room().map(NetworkRoom::tag);
        for kind in Kind::ALL {
            let voice = kind == Kind::Voice;
            let group: Vec<_> = room
                .channels
                .iter()
                .enumerate()
                .filter(|(_, c)| c.kind == kind.id())
                .collect();
            if group.is_empty() && !admin {
                continue;
            }
            list = list.child(self.channel_head(kind, cx));
            for (i, c) in group {
                let here = if voice {
                    self.joined && !self.apart() && self.voice.as_ref() == Some(&c.id)
                } else if kind == Kind::Vault {
                    !self.on_stage() && self.vault.as_ref().is_some_and(|v| v.id == c.id)
                } else {
                    !self.on_stage() && self.channel.as_ref().is_some_and(|(_, id)| *id == c.id)
                };
                let unread = tag.is_some_and(|tag| {
                    self.feeds
                        .get(&(tag, c.id.clone()))
                        .is_some_and(|f| f.unread)
                });
                let id = c.id.clone();
                let (more, menu) = (c.id.clone(), c.id.clone());
                let color = if here || unread { INK } else { GRAY };
                let line = row()
                    .id(("channel", i))
                    .group("channel")
                    .relative()
                    .h(px(36.))
                    .px_2()
                    .gap(px(9.))
                    .rounded(px(11.))
                    .cursor_pointer()
                    .when(here, |d| d.bg(rgb(RAISED)))
                    .hover(|s| s.bg(rgb(PANEL)))
                    .child(
                        div()
                            .absolute()
                            .left(px(-8.))
                            .top(px(9.))
                            .w(px(4.))
                            .h(px(18.))
                            .rounded_r(px(4.))
                            .bg(rgb(if voice { GREEN } else { ACCENT }))
                            .with_spring(
                                "here",
                                SpringAnimation::new(SPRING).to(if here {
                                    18f32
                                } else if unread {
                                    8.
                                } else {
                                    0.
                                }),
                                |d, h: f32| {
                                    let h = h.max(0.);
                                    d.h(px(h)).top(px(18. - h / 2.)).opacity((h / 6.).min(1.))
                                },
                            ),
                    )
                    .child(icon(
                        ["hash", "voice", "vault"][kind as usize],
                        17.,
                        if here && voice {
                            GREEN
                        } else if here {
                            SAND
                        } else {
                            color
                        },
                    ))
                    .child(
                        text(c.name.clone(), 14.5, color)
                            .when(unread || here, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .when(c.locked, |d| d.child(icon("lock", 13., GRAY)))
                    .child(
                        div()
                            .id(("channel-more", i))
                            .flex_none()
                            .p(px(4.))
                            .rounded(px(8.))
                            .invisible()
                            .group_hover("channel", |s| s.visible())
                            .hover(|s| s.bg(rgb(RAISED)))
                            .child(icon("more", 16., GRAY))
                            .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                                cx.stop_propagation();
                                v.open_items(
                                    menus::Items::Channel(more.clone()),
                                    e.position(),
                                    w,
                                    cx,
                                )
                            })),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener({
                            let id = menu.clone();
                            move |v, e: &MouseDownEvent, w, cx| {
                                v.open_items(menus::Items::Channel(id.clone()), e.position, w, cx)
                            }
                        }),
                    )
                    .on_click(
                        cx.listener(move |v, _, w, cx| v.open_channel(id.clone(), w, cx)),
                    );
                list = list.child(line);
                if let Some(words) = self.voice_status(&c.id).filter(|_| {
                    // Left over when the last person's PC just went away.
                    voice && (self.in_this_voice(&c.id) || self.voices.values().any(|v| *v == c.id))
                }) {
                    let edit = c.id.clone();
                    list = list.child(
                        row()
                            .id(("voice-status", i))
                            .pl(px(34.))
                            .pr_2()
                            .pb(px(4.))
                            .cursor_pointer()
                            .tooltip(tip(words.clone()))
                            .child(text(words.clone(), 12.5, SAND).min_w_0().truncate())
                            .on_click(cx.listener(move |v, _, w, cx| {
                                if v.in_this_voice(&edit) {
                                    v.edit_status(Some(edit.clone()), w, cx);
                                    cx.notify()
                                }
                            })),
                    );
                }
                if voice {
                    list = list.child(self.voice_people(&c.id, cx));
                }
            }
        }
        list
    }
    pub(super) fn open_channel(&mut self, id: String, w: &mut Window, cx: &mut Cx) {
        let kind = self
            .open()
            .and_then(|r| r.channels.iter().find(|c| c.id == id))
            .map(|c| Kind::of(&c.kind));
        match kind {
            Some(Kind::Voice) => {
                if self.joined && !self.apart() && self.voice.as_ref() == Some(&id) {
                    self.collapsed = false;
                    self.neutral.focus(w, cx);
                } else {
                    self.join_voice(id, w, cx);
                }
            }
            Some(kind) => {
                if self.on_stage() {
                    self.chat(w, cx);
                }
                if kind == Kind::Vault {
                    self.open_vault(id, w, cx)
                } else {
                    self.select_text(Some(id), w, cx)
                }
            }
            None => {}
        }
        cx.notify()
    }
    pub(super) fn channel_menu(&self, id: &str, mut card: Div, cx: &mut Cx) -> Div {
        let Some(c) = self
            .open()
            .and_then(|r| r.channels.iter().find(|c| c.id == id))
            .cloned()
        else {
            return card.child(text("This channel is gone.", 14., GRAY).p_2());
        };
        let kind = Kind::of(&c.kind);
        let inside = kind == Kind::Voice
            && self.joined
            && !self.apart()
            && self.voice.as_deref() == Some(id);
        card = card.child(
            row()
                .px_3()
                .pb_1()
                .pt_1()
                .gap_2()
                .child(icon(["hash", "voice", "vault"][kind as usize], 17., SAND))
                .child(title(c.name.clone(), 14.).min_w_0().truncate()),
        );
        let go = c.id.clone();
        card = card.child(self.menu_line(
            "channel-open",
            ["chat", "headphones", "folder"][kind as usize],
            match kind {
                Kind::Voice if inside => "Show the call",
                Kind::Voice => "Join voice",
                Kind::Text => "Open channel",
                Kind::Vault => "Open vault",
            },
            INK,
            cx,
            move |v, w, cx| v.open_channel(go.clone(), w, cx),
        ));
        if inside {
            let about = c.id.clone();
            card = card.child(self.menu_line(
                "channel-status",
                "pencil",
                if self.voice_status(id).is_some() { "Change the status" } else { "Set a status" },
                INK,
                cx,
                move |v, w, cx| v.edit_status(Some(about.clone()), w, cx),
            ));
            card = card.child(self.menu_line(
                "channel-leave",
                "hangup",
                "Leave voice",
                INK,
                cx,
                Self::toggle_voice,
            ));
        }
        if self.level() > 0 {
            card = card.child(self.menu_line(
                "channel-invite",
                "invite",
                "Invite people",
                INK,
                cx,
                |v, w, cx| v.show(Panel::Invite, w, cx),
            ));
        }
        if self.level() < 3 {
            return card;
        }
        let only = kind == Kind::Text
            && self
                .open()
                .is_some_and(|r| r.channels.iter().filter(|c| c.kind == "text").count() < 2);
        let (edit, lock, gone) = (c.clone(), c.clone(), c.id.clone());
        card.child(Self::rule())
            .child(self.menu_line(
                "channel-edit",
                "pencil",
                "Rename",
                INK,
                cx,
                move |v, w, cx| {
                    v.field = input::new(cx, "Channel name", &edit.name);
                    v.channel_form = Form {
                        id: Some(edit.id.clone()),
                        kind: Kind::of(&edit.kind),
                        locked: edit.locked,
                    };
                    v.show(Panel::Channel, w, cx);
                },
            ))
            .child(self.menu_line(
                "channel-lock",
                "lock",
                if c.locked {
                    "Open it for everyone"
                } else {
                    "Only for moderators"
                },
                INK,
                cx,
                move |v, _, cx| {
                    if let Some(tag) = v.tag() {
                        let sent = v.mesh.edit_channel(tag, &lock.id, &lock.name, !lock.locked);
                        v.command(sent, cx);
                    }
                },
            ))
            .when(!only, |d| {
                d.child(self.menu_careful(
                    "channel-remove",
                    "trash",
                    "Remove for everyone",
                    "Remove this channel?",
                    cx,
                    move |v, _, cx| {
                        if let Some(tag) = v.tag() {
                            let sent = v.mesh.remove_channel(tag, &gone);
                            v.command(sent, cx);
                        }
                    },
                ))
            })
    }
    /// Who is in a voice channel, right under its name.
    fn voice_people(&self, channel: &str, cx: &mut Cx) -> Div {
        let mut people = vec![];
        if self.apart() {
            return col();
        }
        if self.joined && self.voice.as_deref() == Some(channel) {
            people.push((
                None,
                self.config.name.clone(),
                self.muted || self.deaf,
                false,
            ));
        }
        for (id, m) in &self.members {
            if m.voice && self.voices.get(id).is_some_and(|v| v == channel) {
                people.push((Some(*id), m.name.clone(), m.muted, m.live.is_some()));
            }
        }
        let mut list = col().pl(px(30.)).pr_1();
        for (id, name, muted, live) in people {
            let speaking = self.talking.contains(&id) && !muted;
            let key = id.unwrap_or_default() as usize;
            list = list.child(
                self.enter_panel(
                    ("voice-person", key),
                    div().child(
                        row()
                            .id(("in-voice", key))
                            .h(px(30.))
                            .px(px(6.))
                            .gap_2()
                            .rounded(px(9.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(PANEL)))
                            .child(self.avatar(id, &name, 22., speaking))
                            .child(
                                text(name.clone(), 13., if speaking { INK } else { GRAY })
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .when(speaking, |d| d.child(equalizer(key)))
                            .when(muted, |d| d.child(icon("mute", 14., ROSE)))
                            .when(live, |d| d.child(chip("LIVE", ROSE)))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                v.show_person(id, w, cx);
                                cx.notify()
                            }))
                            .when_some(id, |d, id| {
                                d.on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                                        v.open_person(id, false, e.position, w, cx)
                                    }),
                                )
                            }),
                    ),
                ),
            );
        }
        list
    }
    pub(super) fn channel_editor(&self, w: &Window, cx: &mut Cx) -> Div {
        let mut body = col().gap_3().child(entry(&self.field, w, cx));
        if self.modal == Some(Panel::Rename) {
            return body.child(button(
                "save-name",
                "check",
                "Save",
                ACCENT,
                cx,
                Self::save_channel,
            ));
        }
        let form = &self.channel_form;
        if form.id.is_none() {
            body = body.child(segments(
                "channel-kind",
                &[("hash", "Chat"), ("voice", "Voice"), ("vault", "Vault")],
                form.kind as usize,
                cx,
                |v, i, _, _| v.channel_form.kind = Kind::ALL[i],
            ));
            if form.kind == Kind::Vault {
                body = body.child(text(
                    "A folder everyone in the room shares. Pictures and videos play right from the devices that have them, until someone saves a copy. Everyone needs Sandio 0.14 to stay in this room.",
                    13.5,
                    GRAY,
                ));
            }
        }
        body = body.child(option(
            "lock-channel",
            "lock",
            [
                "Only moderators can write",
                "Only moderators can join",
                "Only moderators can add files",
            ][form.kind as usize],
            [
                "Everyone can still read it.",
                "",
                "Everyone can still open and save them.",
            ][form.kind as usize],
            form.locked,
            cx,
            |v, _, _| v.channel_form.locked = !v.channel_form.locked,
        ));
        let last = form.kind == Kind::Text
            && self
                .open()
                .is_some_and(|r| r.channels.iter().filter(|c| c.kind == "text").count() < 2);
        let removable = form.id.is_some() && !last;
        body.child(
            row()
                .gap_2()
                .justify_end()
                .when(removable, |r| {
                    r.child(self.careful(
                        "remove-channel".into(),
                        "Remove channel",
                        "Remove for everyone?",
                        cx,
                        |v, w, cx| {
                            let Some((tag, id)) = v.tag().zip(v.channel_form.id.clone()) else {
                                return;
                            };
                            if v.command(v.mesh.remove_channel(tag, &id), cx) {
                                v.close(w, cx)
                            }
                        },
                    ))
                })
                .child(button(
                    "save-channel",
                    "check",
                    "Save",
                    ACCENT,
                    cx,
                    Self::save_channel,
                )),
        )
    }
    pub(super) fn save_channel(&mut self, w: &mut Window, cx: &mut Cx) {
        let name = self.field.read(cx).content.trim().to_owned();
        if name.is_empty() || room::clean_name(&name, "") != name {
            self.notify("Use a name of 1 to 32 characters.", cx);
            return;
        }
        let Some(tag) = self.tag() else { return };
        let form = &self.channel_form;
        let sent = if self.modal == Some(Panel::Rename) {
            self.mesh.rename_room(tag, &name)
        } else if let Some(id) = &form.id {
            self.mesh.edit_channel(tag, id, &name, form.locked)
        } else {
            let Some(id) = log::random_id() else { return };
            self.mesh
                .add_channel(tag, &id, &name, form.kind.id(), form.locked)
        };
        if self.command(sent, cx) {
            self.close(w, cx)
        }
    }
    /// Asks once more in place before doing something others will notice.
    pub(super) fn careful(
        &self,
        id: String,
        label: &str,
        ask: &str,
        cx: &mut Cx,
        f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
    ) -> Stateful<Div> {
        let sure = self.sure.as_ref() == Some(&id);
        button(
            SharedString::from(id.clone()),
            "",
            if sure { ask } else { label },
            if sure { RED } else { RAISED },
            cx,
            move |v, w, cx| {
                cx.stop_propagation();
                if v.sure.as_ref() == Some(&id) {
                    v.sure = None;
                    f(v, w, cx)
                } else {
                    v.sure = Some(id.clone())
                }
            },
        )
    }
}
