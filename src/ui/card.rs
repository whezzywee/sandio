//! A person's card: their pictures, name, status, roles and page, and what to do with them.
use super::*;
use crate::markup::Page;

pub(super) struct Who {
    /// None is this person themself.
    pub id: Option<PeerId>,
    pub name: String,
    /// Their own name, when this app shows another one.
    pub real: Option<String>,
    pub here: bool,
    pub status: Option<String>,
    pub chips: Vec<AnyElement>,
}
impl Room {
    /// The card without buttons. The editor shows the same one.
    pub(super) fn profile_card(&self, who: Who, look: &Look, page: &Page, most: f32) -> Div {
        let ink = page.profile.1.color.map_or(rgb(INK), rgba);
        let soft = ink.opacity(0.68);
        let talking = self.talking.contains(&who.id);
        let moving = !self.config.reduce_motion && (talking || who.id.is_none());
        let plain = page.profile.0.bg.is_none();
        let card = col()
            .relative()
            .w_full()
            .rounded(px(20.))
            .overflow_hidden()
            .when(plain, |d| {
                d.bg(linear_gradient(
                    170.,
                    linear_color_stop(rgb(0x332745), 0.),
                    linear_color_stop(rgb(SIDE), 0.8),
                ))
            });
        let mut dress = page.profile.0.clone();
        if dress.round == 0. {
            dress.round = 20.
        }
        let card = markup::dressed(&dress, card);
        let ring = if page.avatar == Default::default() {
            div().rounded_full().border_4().border_color(rgb(0x241c33))
        } else {
            markup::dressed(&page.avatar, div()).rounded_full()
        };
        let face = div()
            .relative()
            .flex_none()
            .child(ring.child(Self::portrait(look.face.frame(moving), 92., talking)))
            .child(
                div()
                    .absolute()
                    .right(px(5.))
                    .bottom(px(5.))
                    .size(px(22.))
                    .rounded_full()
                    .border_4()
                    .border_color(rgb(0x1b1626))
                    .bg(rgb(if who.here { GREEN } else { 0x6a6576 })),
            );
        let status = who.status.filter(|s| !s.is_empty()).map(|s| {
            let bubble = div()
                .mb(px(6.))
                .max_w(px(260.))
                .px_3()
                .py(px(7.))
                .rounded(px(15.))
                .rounded_bl(px(4.))
                .bg(rgba(0x0c0a14d8))
                .border_1()
                .border_color(rgba(0xffffff1f))
                .text_size(px(13.5))
                .text_color(rgb(INK))
                .line_height(px(19.));
            markup::heading(&page.status, bubble).child(s)
        });
        let chips = (!who.chips.is_empty())
            .then(|| row().flex_wrap().gap(px(6.)).mt(px(6.)).children(who.chips));
        card.child(
            div()
                .relative()
                .h(px(142.))
                .flex_none()
                .overflow_hidden()
                // Round only at the top: the lower corners are cut off.
                .child(
                    div()
                        .relative()
                        .h(px(162.))
                        .child(self.cover("profile-cover", Some(&look.cover), 20.)),
                ),
        )
        .child(
            col()
                .relative()
                .px(px(18.))
                .mt(px(-52.))
                .child(row().items_end().gap_3().child(face).children(status))
                .child(
                    markup::heading(&page.name, div().mt(px(8.)).min_w_0())
                        .when(page.name.1.color.is_none(), |d| d.text_color(ink))
                        .child(who.name),
                )
                .children(who.real.map(|n| div().text_size(px(13.)).text_color(soft).child(n)))
                .children(chips),
        )
        .child(if markup::empty(page) {
            div().h(px(18.)).into_any_element()
        } else {
            div()
                .id("profile-page")
                .mt_3()
                .px(px(18.))
                .pb(px(18.))
                .max_h(px(most))
                .overflow_y_scroll()
                .text_color(ink)
                .child(markup::body(page, self.config.reduce_motion))
                .into_any_element()
        })
    }
    /// A person's look, also when only another device of theirs was here.
    pub(super) fn any_look(&self, id: Option<PeerId>) -> Option<&Look> {
        self.look(id).or_else(|| {
            let keys = self.by_id(id?)?.keys();
            keys.filter_map(|k| peer_id(k)).find_map(|id| self.looks.get(&id))
        })
    }
    fn action(
        id: &'static str,
        sym: &str,
        name: &'static str,
        cx: &mut Cx,
        f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
    ) -> Stateful<Div> {
        col()
            .id(id)
            .flex_1()
            .items_center()
            .gap(px(5.))
            .py(px(10.))
            .rounded(px(14.))
            .bg(rgb(RAISED))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(LINE)))
            .child(icon(sym, 19., SAND))
            .child(text(name, 12.5, INK).font_weight(FontWeight::MEDIUM))
            .on_click(cx.listener(move |v, _, w, cx| {
                f(v, w, cx);
                cx.notify()
            }))
    }
    /// What opens when a picture is clicked.
    pub(super) fn person_page(&self, cx: &mut Cx) -> Div {
        let id = self.selected;
        let me = id.is_none() || id.is_some_and(|id| self.mine(id));
        let member = self.target();
        let key = if me { Some(self.mesh.person()) } else { member.map(|m| m.key.clone()) };
        let name = if me {
            self.config.name.clone()
        } else {
            member.map_or_else(|| self.who(id.unwrap_or_default()), |m| m.name.clone())
        };
        let live = id.and_then(|id| self.members.get(&id)).filter(|_| !self.apart());
        let role = if me {
            self.open().and_then(|r| r.role.clone())
        } else {
            member.map(|m| m.role.clone())
        };
        let nobody = Look::load(&Profile::default(), &self.faces, &self.themes);
        let look = self.any_look(if me { None } else { id }).unwrap_or(&nobody);
        let who = Who {
            id: if me { None } else { id },
            real: key
                .as_ref()
                .filter(|k| self.config.names.contains_key(*k))
                .and_then(|k| self.real.get(k))
                .map(|n| format!("Goes by {n}")),
            here: me || live.is_some() || member.is_some_and(|m| self.reachable(m)),
            status: key.as_ref().and_then(|k| self.status_of(k)),
            chips: key.as_ref().map_or_else(Vec::new, |k| self.chips_of(k, role.as_deref())),
            name,
        };
        let mut actions = row().w_full().gap_2();
        if me {
            actions = actions
                .child(Self::action("card-edit", "pencil", "Edit profile", cx, |v, w, cx| {
                    v.show(Panel::Preferences, w, cx)
                }))
                .child(Self::action("card-status", "smile", "Set a status", cx, |v, w, cx| {
                    v.edit_status(None, w, cx)
                }));
        } else if let Some(id) = id {
            if self.writable() && member.is_some() {
                actions = actions.child(Self::action("card-mention", "at", "Mention", cx, move |v, w, cx| {
                    v.mention(id, w, cx)
                }));
            }
            if live.is_some_and(|m| self.callable(m)) && self.outgoing.is_empty() {
                actions = actions.child(Self::action("card-call", "phone", "Call", cx, move |v, w, cx| {
                    v.close(w, cx);
                    v.call(Some(id), w, cx)
                }));
            }
            if live.is_some_and(|m| m.live.is_some()) {
                actions = actions.child(Self::action("card-watch", "screen", "Watch", cx, move |v, w, cx| {
                    v.close(w, cx);
                    v.start_watch(id, w, cx)
                }));
            }
            if member.is_some() {
                actions = actions.child(Self::action("card-rename", "pencil", "Rename", cx, |v, w, cx| {
                    v.rename_person(w, cx)
                }));
            }
        }
        col()
            .relative()
            .gap_3()
            .child(self.profile_card(who, look, &look.page, 300.))
            .child(actions)
            .child(
                round(
                    "close-panel",
                    "close",
                    "Close",
                    34.,
                    (0x17131f, INK),
                    cx,
                    Self::close,
                )
                .absolute()
                .top_3()
                .right_3(),
            )
    }
    /// Writes their name into the message box of the open channel.
    pub(super) fn mention(&mut self, id: PeerId, w: &mut Window, cx: &mut Cx) {
        let Some(m) = self.by_id(id) else { return };
        // Others know them by their own name.
        let name = self.real.get(&m.key).unwrap_or(&m.name).clone();
        self.close(w, cx);
        if self.vault.is_some() || self.channel.is_none() {
            self.first_text(w, cx)
        }
        if self.on_stage() {
            self.side_chat = true;
            self.scroll.scroll_to_bottom()
        }
        let gap = self.composer.read(cx).before().ends_with(|c: char| !c.is_whitespace());
        let text = format!("{}@{name} ", if gap { " " } else { "" });
        self.composer.update(cx, |c, cx| c.insert(&text, 0, w, cx));
        cx.notify()
    }
    pub(super) fn rename_person(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(m) = self.target() else { return };
        let name = self.config.names.get(&m.key).cloned().unwrap_or_default();
        let real = self.real.get(&m.key).unwrap_or(&m.name).clone();
        self.field = input::new(cx, &real, &name);
        self.show(Panel::Nickname, w, cx)
    }
    pub(super) fn save_nickname(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(key) = self.target().map(|m| m.key.clone()) else {
            return self.close(w, cx);
        };
        let name = room::clean_name(&self.field.read(cx).content, "");
        if name.is_empty() {
            self.config.names.remove(&key);
        } else {
            self.config.names.insert(key, name);
        }
        for room in self.rooms.values_mut() {
            for m in &mut room.members {
                if let Some(name) = self.config.names.get(&m.key).or(self.real.get(&m.key)) {
                    m.name = name.clone()
                }
            }
        }
        self.relabel();
        self.save(cx);
        self.close(w, cx)
    }
    pub(super) fn nickname_panel(&self, w: &Window, cx: &mut Cx) -> Div {
        col()
            .gap_3()
            .child(text(
                "Only you see this name. Leave it empty to go back to their own.",
                14.,
                GRAY,
            ))
            .child(entry(&self.field, w, cx))
            .child(row().justify_end().child(button(
                "save-nickname",
                "check",
                "Save",
                ACCENT,
                cx,
                Self::save_nickname,
            )))
    }
    // ---- Statuses ----
    pub(super) fn status_of(&self, key: &str) -> Option<String> {
        self.tag()
            .and_then(|t| self.extras.get(&t))
            .and_then(|e| e.status.get(key))
            .or_else(|| self.extras.values().find_map(|e| e.status.get(key)))
            .cloned()
    }
    pub(super) fn voice_status(&self, channel: &str) -> Option<&String> {
        self.extras.get(&self.tag()?)?.voice.get(channel)
    }
    /// Their own status, or what a voice channel is about.
    pub(super) fn edit_status(&mut self, channel: Option<String>, w: &mut Window, cx: &mut Cx) {
        let now = match &channel {
            Some(c) => self.voice_status(c).cloned(),
            None => self.status_of(&self.mesh.person()),
        };
        self.field = input::new(
            cx,
            if channel.is_some() { "What are you up to here?" } else { "What’s going on?" },
            &now.unwrap_or_default(),
        );
        self.status_for = channel;
        self.show(Panel::Status, w, cx)
    }
    pub(super) fn save_status(&mut self, w: &mut Window, cx: &mut Cx) {
        let words = short(&self.field.read(cx).content);
        let sent = match (&self.status_for, self.tag()) {
            (Some(c), Some(tag)) => self.mesh.extra(tag, &format!("voice:{c}"), words.into()),
            (Some(_), None) => return,
            (None, _) => self.mesh.set_status(&words),
        };
        if self.command(sent, cx) {
            self.close(w, cx)
        }
    }
    pub(super) fn status_panel(&self, w: &Window, cx: &mut Cx) -> Div {
        let voice = self.status_for.is_some();
        let ideas: &[&str] = if voice {
            &["Movie night 🍿", "Ranked, be nice", "Just talking", "Music 🎧"]
        } else {
            &["Playing 🎮", "Busy right now", "Listening to music 🎧", "Back in a bit"]
        };
        let mut quick = row().flex_wrap().gap_2();
        for (i, idea) in ideas.iter().enumerate() {
            let idea = *idea;
            quick = quick.child(
                button(("status-idea", i), "", idea, RAISED, cx, move |v, w, cx| {
                    v.field = input::new(cx, "", idea);
                    v.field.focus_handle(cx).focus(w, cx)
                })
                .h(px(32.))
                .rounded_full(),
            );
        }
        col()
            .gap_3()
            .child(text(
                if voice {
                    "Everyone sees it under the channel’s name until the last person leaves."
                } else {
                    "Your friends see it next to your picture."
                },
                14.,
                GRAY,
            ))
            .child(entry(&self.field, w, cx))
            .child(quick)
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(button("clear-status", "", "Clear", RAISED, cx, |v, w, cx| {
                        v.field = input::new(cx, "", "");
                        v.save_status(w, cx)
                    }))
                    .child(button("save-status", "check", "Save", ACCENT, cx, Self::save_status)),
            )
    }
}
/// The engine takes up to 80 letters.
pub(super) fn short(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    s.trim()
        .chars()
        .take(80)
        .collect::<String>()
        .trim_end()
        .to_owned()
}
