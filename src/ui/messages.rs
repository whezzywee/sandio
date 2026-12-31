use super::*;
use chrono::{DateTime, Local, TimeZone};

fn when(ts: u64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ts.try_into().ok()?).single()
}

impl Room {
    fn author(&self, line: &Message) -> String {
        if line.author.is_none() {
            return self.config.name.clone();
        }
        self.community()
            .and_then(|r| r.members.iter().find(|m| m.key == line.data.author))
            .map_or(&line.data.name, |m| &m.name)
            .clone()
    }
    /// The engine enforces this too. Here it only decides which buttons show.
    fn may_delete(&self, line: &Message) -> bool {
        let theirs = self
            .open()
            .and_then(|r| r.members.iter().find(|m| m.key == line.data.author))
            .map_or(0, |m| rank(&m.role));
        line.author.is_none() || (self.level() >= 2 && self.level() > theirs)
    }
    pub(super) fn save_edit(&mut self, w: &mut Window, cx: &mut Cx) {
        let body = self.field.read(cx).content.trim().to_owned();
        let Some((tag, seq)) = self.mesh.tag().zip(self.editing) else {
            return;
        };
        let Some(line) = self.lines().iter().find(|l| l.seq == seq) else {
            self.close(w, cx);
            return;
        };
        if body == line.data.body {
            self.close(w, cx);
            return;
        }
        if (body.is_empty() && line.media.is_none()) || body.len() > 8192 {
            self.notify("Use 1 to 8192 bytes of text.", cx);
            return;
        }
        match self.mesh.edit_message(tag, &line.data.id, &body) {
            Ok(n) => {
                self.changes.insert(n, (seq, Some(body)));
                self.close(w, cx)
            }
            Err(e) => self.notify(e.to_string(), cx),
        }
    }
    fn delete_line(&mut self, seq: usize, cx: &mut Cx) {
        let Some((tag, id)) = self.mesh.tag().zip(
            self.lines()
                .iter()
                .find(|l| l.seq == seq)
                .map(|l| l.data.id.clone()),
        ) else {
            return;
        };
        match self.mesh.delete_message(tag, &id) {
            Ok(n) => {
                self.changes.insert(n, (seq, None));
            }
            Err(e) => self.notify(e.to_string(), cx),
        }
    }
    fn line_actions(&self, line: &Message, cx: &mut Cx) -> Option<Div> {
        if line.delivery.is_some() || line.data.deleted {
            return None;
        }
        let seq = line.seq;
        let own = line.author.is_none();
        let id = format!("delete-{seq}");
        let sure = self.sure.as_ref() == Some(&id);
        let small = |b: Stateful<Div>| b.h(px(24.)).px_2();
        Some(
            row()
                .gap_1()
                .when(!sure, |d| {
                    d.invisible().group_hover("message", |s| s.visible())
                })
                .when(own, |r| {
                    let body = line.data.body.clone();
                    r.child(small(button(
                        ("edit-line", seq),
                        "",
                        "Edit",
                        RAISED,
                        cx,
                        move |v, w, cx| {
                            v.editing = Some(seq);
                            v.field = input::new(cx, "Message", &body);
                            v.show(Panel::EditMessage, w, cx)
                        },
                    )))
                })
                .when(self.may_delete(line), |r| {
                    r.child(small(self.careful(
                        id,
                        "Delete",
                        "Delete for everyone?",
                        cx,
                        move |v, _, cx| v.delete_line(seq, cx),
                    )))
                }),
        )
    }
    fn empty_channel(&self, cx: &mut Cx) -> Div {
        let alone = self.open().is_some_and(|r| r.members.len() < 2);
        if alone {
            return self.invitation(cx).child(
                button(
                    "join-instead",
                    "",
                    "Join a different room",
                    PANEL,
                    cx,
                    |v, w, cx| v.show(Panel::Rooms, w, cx),
                )
                .mt_2(),
            );
        }
        let name = self.text_channel().map_or("chat", |c| &c.name).to_owned();
        col()
            .gap_2()
            .items_center()
            .child(icon("chat", 32., LILAC))
            .child(title(format!("Welcome to {name}"), 22.))
            .child(text(
                if self.members.is_empty() {
                    "Nobody else is online. Write anyway and they’ll get it when you’re both connected."
                } else {
                    "Write a message or join voice to start talking."
                },
                14.,
                GRAY,
            ))
    }
    pub(super) fn messages(&self, cx: &mut Cx) -> AnyElement {
        if self.lines().is_empty() {
            return col()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .justify_center()
                .items_center()
                .child(self.enter_panel("empty", self.empty_channel(cx)))
                .into_any_element();
        }
        let feed = self.feed();
        let loading = feed.is_some_and(|f| f.loading.is_some());
        let more = feed.is_some_and(|f| f.more);
        let mut history = div()
            .flex_1()
            .min_h_0()
            .id("chat-log")
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px_5()
            .py_4()
            .on_scroll(cx.listener(|v, _, _, cx| {
                if v.scroll.offset().y > px(-120.) {
                    v.older(cx)
                }
            }));
        let mut day = None;
        for (i, line) in self.lines().iter().enumerate() {
            let at = when(line.data.ts);
            let date = at.map(|t| t.date_naive());
            // One wrapper per line keeps scroll_to_item indexes equal to line indexes.
            let mut item = col();
            if i == 0 && more {
                item = item.child(
                    row().justify_center().pb_2().child(
                        button(
                            "older",
                            "",
                            if loading {
                                "Loading…"
                            } else {
                                "Earlier messages"
                            },
                            PANEL,
                            cx,
                            |v, _, cx| v.older(cx),
                        )
                        .h(px(28.)),
                    ),
                );
            }
            if date.is_some() && date != day {
                day = date;
                let today = Local::now().date_naive();
                let label = at.map_or(String::new(), |t| {
                    if date == Some(today) {
                        "Today".into()
                    } else {
                        t.format("%A, %-d %B %Y").to_string()
                    }
                });
                item = item.child(
                    row()
                        .gap_3()
                        .py_2()
                        .child(div().flex_1().h(px(1.)).bg(rgb(LINE)))
                        .child(text(label, 12., GRAY))
                        .child(div().flex_1().h(px(1.)).bg(rgb(LINE))),
                );
            }
            let seq = line.seq;
            let name = self.author(line);
            // Someone who is only here on their phone still has their picture.
            let face = line.author.map(|a| match self.members.contains_key(&a) {
                true => a,
                false => self.holders(line).first().copied().unwrap_or(a),
            });
            let body = line.data.body.clone();
            let status = match &line.delivery {
                Some(d) if d.attempts >= 3 && d.at <= Instant::now() => Some(true),
                Some(_) => Some(false),
                None => None,
            };
            let message = div()
                .group("message")
                .rounded(px(10.))
                .hover(|s| s.bg(rgba(0xffffff06)))
                .flex()
                .gap_3()
                .py_2()
                .child(div().id(("message-face", seq)).child(self.avatar(
                    face,
                    &name,
                    38.,
                    self.talking.contains(&line.author),
                )))
                .child(
                    col()
                        .gap(px(4.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            row()
                                .gap_3()
                                .h(px(24.))
                                .child(title(name, 14.).truncate())
                                .child(text(
                                    at.map_or(String::new(), |t| t.format("%H:%M").to_string()),
                                    12.,
                                    GRAY,
                                ))
                                .when(line.data.edited && !line.data.deleted, |r| {
                                    r.child(text("edited", 12., GRAY))
                                })
                                .when(status == Some(false), |r| {
                                    r.child(text("Sending…", 12., GRAY))
                                })
                                .when(status == Some(true), |r| {
                                    r.child(text("Not sent", 12., 0xffa0a8)).child(
                                        button(
                                            ("retry", seq),
                                            "",
                                            "Try again",
                                            RAISED,
                                            cx,
                                            move |v, _, cx| v.retry_one(seq, cx),
                                        )
                                        .h(px(24.))
                                        .px_2(),
                                    )
                                })
                                .child(div().flex_1())
                                .children(self.line_actions(line, cx)),
                        )
                        .when(line.data.deleted, |d| {
                            d.child(text("Message deleted", 14., GRAY))
                        })
                        .when(!body.is_empty(), |d| {
                            d.child(
                                text(body.clone(), 15., INK)
                                    .min_w_0()
                                    .id(("body", seq))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            body.clone(),
                                        ));
                                        v.notify("Copied.", cx);
                                    })),
                            )
                        })
                        .when_some(line.media.as_ref(), |d, media| {
                            d.child(self.media_card(line, media, false, cx))
                        }),
                );
            item = item.child(if seq == self.seq {
                self.enter_panel(("message", seq), message)
            } else {
                message.into_any_element()
            });
            history = history.child(item);
        }
        history.into_any_element()
    }
}
