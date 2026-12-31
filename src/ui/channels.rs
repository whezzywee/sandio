use super::*;

#[derive(Default)]
pub(super) struct Form {
    /// None while adding.
    pub id: Option<String>,
    pub voice: bool,
    pub locked: bool,
}

impl Room {
    fn heading(label: String) -> Div {
        text(label, 12., GRAY).font_weight(FontWeight::BOLD)
    }
    pub(super) fn in_voice(&self, channel: &str) -> usize {
        self.voices.values().filter(|v| *v == channel).count()
            + usize::from(self.joined && self.voice.as_deref() == Some(channel))
    }
    pub(super) fn channel_list(&self, cx: &mut Cx) -> Div {
        let admin = self.level() >= 3;
        let mut list = col().gap(px(2.));
        let Some(room) = self.open() else { return list };
        let tag = self.config.room().map(NetworkRoom::tag);
        list = list.child(
            row()
                .mt_4()
                .mb_1()
                .px_2()
                .child(Self::heading("CHANNELS".into()))
                .child(div().flex_1())
                .when(admin && room.channels.len() < 50, |r| {
                    r.child(
                        button("add-channel", "plus", "", SIDE, cx, |v, w, cx| {
                            v.channel_form = Form::default();
                            v.field = input::new(cx, "Channel name", "");
                            v.show(Panel::Channel, w, cx)
                        })
                        .h(px(22.))
                        .px_1(),
                    )
                }),
        );
        for (i, c) in room.channels.iter().enumerate() {
            let voice = c.kind == "voice";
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
            let people = if voice { self.in_voice(&c.id) } else { 0 };
            let id = c.id.clone();
            let edit = c.clone();
            let color = if here || unread { INK } else { GRAY };
            list = list.child(
                row()
                    .id(("channel", i))
                    .group("channel")
                    .h(px(34.))
                    .px_2()
                    .gap_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .when(here, |d| d.bg(rgb(RAISED)))
                    .hover(|s| s.bg(rgb(PANEL)))
                    .child(icon(
                        if voice { "voice" } else { "hash" },
                        16.,
                        if voice && here { GREEN } else { color },
                    ))
                    .child(
                        text(c.name.clone(), 14., color)
                            .when(unread, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .when(c.locked, |d| d.child(icon("lock", 13., GRAY)))
                    .when(people > 0, |d| {
                        d.child(text(people.to_string(), 12., GREEN))
                    })
                    .when(unread, |d| d.child(dot(LILAC)))
                    .when(admin, |d| {
                        d.child(
                            button(
                                ("edit-channel", i),
                                "gear",
                                "",
                                PANEL,
                                cx,
                                move |v, w, cx| {
                                    v.field = input::new(cx, "Channel name", &edit.name);
                                    v.channel_form = Form {
                                        id: Some(edit.id.clone()),
                                        voice: edit.kind == "voice",
                                        locked: edit.locked,
                                    };
                                    v.show(Panel::Channel, w, cx);
                                    cx.stop_propagation()
                                },
                            )
                            .h(px(24.))
                            .px_1()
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
                    })),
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
                BLUE,
                cx,
                Self::save_channel,
            ));
        }
        let form = &self.channel_form;
        if form.id.is_none() {
            let mut kinds = row().p_1().gap_1().bg(rgb(SIDE)).rounded_lg();
            for (id, sym, label, voice) in [
                ("kind-text", "hash", "Text", false),
                ("kind-voice", "voice", "Voice", true),
            ] {
                let on = form.voice == voice;
                kinds = kinds.child(
                    button(
                        id,
                        sym,
                        label,
                        if on { RAISED } else { SIDE },
                        cx,
                        move |v, _, _| v.channel_form.voice = voice,
                    )
                    .flex_1(),
                );
            }
            body = body.child(kinds);
        }
        body = body.child(
            row()
                .gap_2()
                .child(icon("lock", 18., LILAC))
                .child(
                    title(
                        if form.voice {
                            "Only moderators and up can join"
                        } else {
                            "Only moderators and up can write"
                        },
                        14.,
                    )
                    .flex_1(),
                )
                .child(button(
                    "lock-channel",
                    "",
                    if form.locked { "On" } else { "Off" },
                    if form.locked { BLUE } else { RAISED },
                    cx,
                    |v, _, _| v.channel_form.locked = !v.channel_form.locked,
                )),
        );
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
                    BLUE,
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
