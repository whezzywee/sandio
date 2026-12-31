use super::*;

#[derive(Default)]
pub(super) struct Form {
    /// None while adding.
    pub id: Option<String>,
    pub voice: bool,
    pub locked: bool,
}

impl Room {
    pub(super) fn in_voice(&self, channel: &str) -> usize {
        self.voices.values().filter(|v| *v == channel).count()
            + usize::from(self.joined && self.voice.as_deref() == Some(channel))
    }
    fn channel_head(&self, voice: bool, cx: &mut Cx) -> Div {
        let room = self.level() >= 3 && self.open().is_some_and(|r| r.channels.len() < 50);
        row()
            .h(px(26.))
            .mt_3()
            .pl_2()
            .child(
                text(if voice { "Voice" } else { "Chat" }, 12., GRAY)
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_1(),
            )
            .when(room, |r| {
                r.child(round(
                    ("add-channel", usize::from(voice)),
                    "plus",
                    if voice {
                        "Add a voice channel"
                    } else {
                        "Add a chat channel"
                    },
                    24.,
                    (SIDE, GRAY),
                    cx,
                    move |v, w, cx| {
                        v.channel_form = Form {
                            voice,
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
        for voice in [false, true] {
            let group: Vec<_> = room
                .channels
                .iter()
                .enumerate()
                .filter(|(_, c)| (c.kind == "voice") == voice)
                .collect();
            if group.is_empty() && !admin {
                continue;
            }
            list = list.child(self.channel_head(voice, cx));
            for (i, c) in group {
                let here = if voice {
                    self.joined && self.voice.as_ref() == Some(&c.id)
                } else {
                    !self.on_stage() && self.channel.as_ref().is_some_and(|(_, id)| *id == c.id)
                };
                let unread = tag.is_some_and(|tag| {
                    self.feeds
                        .get(&(tag, c.id.clone()))
                        .is_some_and(|f| f.unread)
                });
                let id = c.id.clone();
                let edit = c.clone();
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
                        if voice { "voice" } else { "hash" },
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
                    .when(admin, |d| {
                        d.child(
                            round(
                                ("edit-channel", i),
                                "gear",
                                "Edit channel",
                                24.,
                                (PANEL, GRAY),
                                cx,
                                move |v, w, cx| {
                                    v.field = input::new(cx, "Channel name", &edit.name);
                                    v.channel_form = Form {
                                        id: Some(edit.id.clone()),
                                        voice: edit.kind == "voice",
                                        locked: edit.locked,
                                    };
                                    v.show(Panel::Channel, w, cx);
                                },
                            )
                            .invisible()
                            .group_hover("channel", |s| s.visible()),
                        )
                    })
                    .on_click(cx.listener(move |v, _, w, cx| {
                        // The row's gear opens the editor. Don't also open the channel.
                        if v.modal.is_some() {
                            return;
                        }
                        if !voice {
                            if v.on_stage() {
                                v.chat(w, cx);
                            }
                            v.select_text(Some(id.clone()), w, cx);
                        } else if v.joined && v.voice.as_ref() == Some(&id) {
                            v.collapsed = false;
                            v.neutral.focus(w, cx);
                        } else {
                            v.join_voice(id.clone(), w, cx);
                        }
                        cx.notify()
                    }));
                list = list.child(line);
                if voice {
                    list = list.child(self.voice_people(&c.id, cx));
                }
            }
        }
        list
    }
    /// Who is in a voice channel, right under its name.
    fn voice_people(&self, channel: &str, cx: &mut Cx) -> Div {
        let mut people = vec![];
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
                                match id {
                                    Some(id) if live => v.start_watch(id, w, cx),
                                    _ => v.show_person(id, w, cx),
                                }
                                cx.notify()
                            })),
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
                &[("hash", "Chat"), ("voice", "Voice")],
                usize::from(form.voice),
                cx,
                |v, i, _, _| v.channel_form.voice = i == 1,
            ));
        }
        body = body.child(option(
            "lock-channel",
            "lock",
            if form.voice {
                "Only moderators can join"
            } else {
                "Only moderators can write"
            },
            if form.voice {
                ""
            } else {
                "Everyone can still read it."
            },
            form.locked,
            cx,
            |v, _, _| v.channel_form.locked = !v.channel_form.locked,
        ));
        let last = !form.voice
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
                            let Some((tag, id)) = v.mesh.tag().zip(v.channel_form.id.clone())
                            else {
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
        let Some(tag) = self.mesh.tag() else { return };
        let form = &self.channel_form;
        let sent = if self.modal == Some(Panel::Rename) {
            self.mesh.rename_room(tag, &name)
        } else if let Some(id) = &form.id {
            self.mesh.edit_channel(tag, id, &name, form.locked)
        } else {
            let Some(id) = log::random_id() else { return };
            let kind = if form.voice { "voice" } else { "text" };
            self.mesh.add_channel(tag, &id, &name, kind, form.locked)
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
