use super::*;
use chrono::{DateTime, Local, TimeZone};

fn when(ts: u64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ts.try_into().ok()?).single()
}

/// Where the chat was before its panel changed its size.
#[derive(Clone, Copy, Default)]
pub(super) struct Tail {
    size: Size<Pixels>,
    end: bool,
    moving: bool,
}
impl Room {
    pub(super) fn author(&self, line: &Message) -> String {
        if line.author.is_none() {
            return self.config.name.clone();
        }
        self.community()
            .and_then(|r| r.members.iter().find(|m| m.key == line.data.author))
            .map(|m| &m.name)
            .or_else(|| self.config.names.get(&line.data.author))
            .unwrap_or(&line.data.name)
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
        let Some((tag, seq)) = self.tag().zip(self.editing) else {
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
        let Some((tag, id)) = self.tag().zip(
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
    /// Floats over the message under the pointer.
    fn line_actions(&self, line: &Message, cx: &mut Cx) -> Option<Div> {
        if line.delivery.is_some() || line.data.deleted {
            return None;
        }
        let seq = line.seq;
        let own = line.author.is_none();
        let id = format!("delete-{seq}");
        let sure = self.sure.as_ref() == Some(&id);
        let body = line.data.body.clone();
        let edit = body.clone();
        let look = (PANEL, GRAY);
        Some(
            row()
                .absolute()
                .top(px(-13.))
                .right_3()
                .p(px(3.))
                .gap(px(1.))
                .rounded(px(12.))
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(LINE))
                .shadow_md()
                .when(!sure, |d| {
                    d.invisible().group_hover("message", |s| s.visible())
                })
                .when(!body.is_empty(), |r| {
                    r.child(round(
                        ("copy-line", seq),
                        "copy",
                        "Copy",
                        30.,
                        look,
                        cx,
                        move |v, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(body.clone()));
                            v.notify("Copied.", cx);
                        },
                    ))
                })
                .when(own, |r| {
                    r.child(round(
                        ("edit-line", seq),
                        "pencil",
                        "Edit",
                        30.,
                        look,
                        cx,
                        move |v, w, cx| {
                            v.editing = Some(seq);
                            v.field = input::new(cx, "Message", &edit);
                            v.show(Panel::EditMessage, w, cx)
                        },
                    ))
                })
                .when(self.may_delete(line), |r| {
                    if sure {
                        r.child(
                            self.careful(id, "", "Delete for everyone?", cx, move |v, _, cx| {
                                v.delete_line(seq, cx)
                            })
                            .h(px(30.)),
                        )
                    } else {
                        r.child(round(
                            ("delete-line", seq),
                            "trash",
                            "Delete",
                            30.,
                            look,
                            cx,
                            move |v, _, _| v.sure = Some(id.clone()),
                        ))
                    }
                }),
        )
    }
    /// Everything you can do with a message, right where it was clicked.
    pub(super) fn message_menu(&self, seq: usize, mut card: Div, cx: &mut Cx) -> Div {
        let Some(line) = self.lines().iter().find(|l| l.seq == seq) else {
            return card;
        };
        let body = line.data.body.clone();
        let edit = body.clone();
        let own = line.author.is_none();
        let settled = line.delivery.is_none() && !line.data.deleted;
        if !body.is_empty() {
            card = card.child(self.menu_line(
                "copy-text",
                "copy",
                "Copy text",
                INK,
                cx,
                move |v, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(body.clone()));
                    v.notify("Copied.", cx);
                },
            ));
        }
        card = card.children(self.media_lines(line, cx));
        if own && settled {
            card = card.child(self.menu_line(
                "edit-text",
                "pencil",
                "Edit message",
                INK,
                cx,
                move |v, w, cx| {
                    v.editing = Some(seq);
                    v.field = input::new(cx, "Message", &edit);
                    v.show(Panel::EditMessage, w, cx)
                },
            ));
        }
        let who = line.author;
        card = card.child(self.menu_line(
            "line-person",
            "users",
            if own { "Your profile" } else { "See profile" },
            INK,
            cx,
            move |v, w, cx| v.show_person(who, w, cx),
        ));
        if settled && self.may_delete(line) {
            card = card.child(Self::rule()).child(self.menu_careful(
                "delete-text",
                "trash",
                "Delete message",
                "Delete for everyone?",
                cx,
                move |v, _, cx| v.delete_line(seq, cx),
            ));
        }
        card
    }
    fn empty_channel(&self, cx: &mut Cx) -> Div {
        let alone = self.open().is_some_and(|r| r.members.len() < 2);
        if alone {
            return self.invitation(cx);
        }
        let name = self.text_channel().map_or("chat", |c| &c.name).to_owned();
        col()
            .gap_3()
            .items_center()
            .child(badge_icon("chat", 64., SAND))
            .child(title(format!("This is {name}"), 23.))
            .child(text(
                if self.members.is_empty() {
                    "Nobody else is online. Write anyway and they’ll get it when you’re both connected."
                } else {
                    "Say hello, or drop a picture anywhere on this page."
                },
                14.5,
                GRAY,
            ))
    }
    /// What people in this room are called in a mention, and whether that is this person.
    fn mentionable(&self) -> Vec<(String, bool)> {
        let me = self.mesh.person();
        let members = self.community().map_or(&[][..], |r| &r.members);
        members
            .iter()
            .map(|m| {
                let own = m.key == me;
                let name = if own {
                    &self.config.name
                } else {
                    self.real.get(&m.key).unwrap_or(&m.name)
                };
                (name.clone(), own)
            })
            .collect()
    }
    /// Text with links that open in the browser. A few emoji alone are shown large.
    fn body(&self, line: &Message, cx: &mut Cx) -> AnyElement {
        let body = &line.data.body;
        let short = body.chars().count() <= 8
            && body.chars().all(|c| {
                c.is_whitespace()
                    || matches!(c as u32, 0x200d | 0x2600..=0x27bf | 0xfe0f | 0x1f000..=0x1faff)
            });
        let color = if line.delivery.is_some() { GRAY } else { INK };
        if let Some(page) = self.with_emojis(line.seq, body, color, cx) {
            return page.into_any_element();
        }
        let links = links(body);
        let base = div()
            .text_size(px(if short { 54. } else { 15. }))
            .text_color(rgb(color))
            .line_height(px(if short { 68. } else { 22. }))
            .min_w_0();
        let named = mentions(body, &self.mentionable());
        if links.is_empty() && named.is_empty() {
            return base.child(body.clone()).into_any_element();
        }
        let call = |own: bool| HighlightStyle {
            color: Some(rgb(if own { DARK } else { SAND }).into()),
            background_color: Some(
                rgb(ACCENT).opacity(if own { 0.95 } else { 0.16 }).into(),
            ),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let style = HighlightStyle {
            color: Some(rgb(SAND).into()),
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                ..Default::default()
            }),
            ..Default::default()
        };
        let urls: Vec<_> = links.iter().map(|r| body[r.clone()].to_owned()).collect();
        base.child(
            InteractiveText::new(
                ("links", line.seq),
                StyledText::new(body.clone())
                    .with_highlights({
                        let mut all: Vec<_> = links.iter().map(|r| (r.clone(), style)).collect();
                        let apart = |r: &std::ops::Range<usize>| {
                            links.iter().all(|l| l.end <= r.start || r.end <= l.start)
                        };
                        let named = named.into_iter().filter(|(r, _)| apart(r));
                        all.extend(named.map(|(r, own)| (r, call(own))));
                        all.sort_by_key(|(r, _)| r.start);
                        all
                    }),
            )
            .on_click(links, move |i, _, cx| {
                cx.open_url(&urls[i]);
                cx.stop_propagation()
            }),
        )
        .into_any_element()
    }
    /// Messages on their way, while a channel opens.
    fn history_ghost(&self) -> AnyElement {
        let mut list = col().size_full().justify_end().gap_5().p_5();
        for i in 0..5usize {
            let bar = |k: usize, w: f32, h: f32| {
                ghost(
                    ("line-ghost", i * 3 + k),
                    div().w(relative(w)).h(px(h)).rounded_full(),
                )
            };
            list = list.child(
                row()
                    .gap_3()
                    .items_start()
                    .child(ghost(
                        ("face-ghost", i),
                        div().size(px(38.)).flex_none().rounded_full(),
                    ))
                    .child(col().flex_1().gap_2().child(bar(0, 0.16, 12.)).child(bar(
                        1,
                        0.4 + (i * 7 % 5) as f32 * 0.09,
                        14.,
                    ))),
            );
        }
        list.into_any_element()
    }
    pub(super) fn messages(&self, cx: &mut Cx) -> AnyElement {
        if self.lines().is_empty() {
            let ready = self.feed().is_some_and(log::Feed::ready);
            return col()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .justify_center()
                .items_center()
                .child(if ready {
                    self.enter_panel("empty", self.empty_channel(cx).px_6())
                } else {
                    self.history_ghost()
                })
                .into_any_element();
        }
        let feed = self.feed();
        let loading = feed.is_some_and(|f| f.loading.is_some());
        let more = feed.is_some_and(|f| f.more);
        let mut history = div()
            .size_full()
            .id("chat-log")
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .py_4()
            .on_scroll(cx.listener(|v, _, _, cx| {
                if v.scroll.offset().y > px(-120.) {
                    v.older(cx)
                }
                let away = v.scroll.max_offset().y + v.scroll.offset().y > px(420.);
                if away != v.away {
                    v.away = away;
                    cx.notify()
                }
            }));
        let people = self.mentionable();
        let mut day = None;
        let mut above: Option<&Message> = None;
        for (i, line) in self.lines().iter().enumerate() {
            let at = when(line.data.ts);
            let date = at.map(|t| t.date_naive());
            // One wrapper per line keeps scroll_to_item indexes equal to line indexes.
            let mut item = col().px_2();
            if i == 0 && more {
                item = item.child(row().justify_center().pb_2().child(if loading {
                    row()
                        .h(px(30.))
                        .gap_2()
                        .child(spinner("older-busy", 15., SAND))
                        .child(text("Loading earlier messages…", 13., GRAY))
                        .into_any_element()
                } else {
                    button("older", "", "Earlier messages", PANEL, cx, |v, _, cx| {
                        v.older(cx)
                    })
                    .h(px(30.))
                    .into_any_element()
                }));
            }
            let new_day = date.is_some() && date != day;
            if new_day {
                day = date;
                let today = Local::now().date_naive();
                let label = at.map_or(String::new(), |t| {
                    if date == Some(today) {
                        "Today".into()
                    } else if date == today.pred_opt() {
                        "Yesterday".into()
                    } else {
                        t.format("%A, %-d %B %Y").to_string()
                    }
                });
                item = item.child(
                    row().justify_center().pt_4().pb_2().child(
                        text(label, 12., GRAY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .px_3()
                            .py(px(3.))
                            .rounded_full()
                            .bg(rgb(PANEL)),
                    ),
                );
            }
            // Messages sent right after each other read as one.
            let joined = !new_day
                && above.is_some_and(|a| {
                    a.data.author == line.data.author
                        && line.data.ts.saturating_sub(a.data.ts) < 300_000
                });
            above = Some(line);
            let seq = line.seq;
            let name = self.author(line);
            // Someone who is only here on their phone still has their picture.
            let face = line.author.map(|a| match self.members.contains_key(&a) {
                true => a,
                false => self.holders(line).first().copied().unwrap_or(a),
            });
            let failed = match &line.delivery {
                Some(d) if d.attempts >= 3 && d.at <= Instant::now() => Some(true),
                Some(_) => Some(false),
                None => None,
            };
            let clock = at.map_or(String::new(), |t| t.format("%H:%M").to_string());
            let left = if joined {
                text(clock.clone(), 10.5, GRAY)
                    .w(px(40.))
                    .flex_none()
                    .pt(px(4.))
                    .text_center()
                    .invisible()
                    .group_hover("message", |s| s.visible())
                    .into_any_element()
            } else {
                div()
                    .id(("message-face", seq))
                    .flex_none()
                    .cursor_pointer()
                    .child(self.avatar(face, &name, 40., self.talking.contains(&line.author)))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.show_person(face, w, cx);
                        cx.stop_propagation();
                        cx.notify()
                    }))
                    .into_any_element()
            };
            let calls_me = !line.data.deleted
                && line.author.is_some()
                && line.data.body.contains('@')
                && mentions(&line.data.body, &people).iter().any(|(_, own)| *own);
            let chosen = matches!(
                self.menu.as_ref().and_then(|m| m.items.as_ref()),
                Some(menus::Items::Message(s)) if *s == seq
            );
            let message = div()
                .id(("message-row", seq))
                .group("message")
                .relative()
                .rounded(px(12.))
                .hover(|s| s.bg(rgba(0xffffff07)))
                .when(calls_me, |d| {
                    d.bg(rgb(ACCENT).opacity(0.09))
                        .border_l_2()
                        .border_color(rgb(ACCENT))
                })
                .when(chosen, |d| d.bg(rgba(0xffffff0d)))
                .when(!line.data.deleted, |d| {
                    d.on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                        v.open_items(menus::Items::Message(seq), e.position(), w, cx)
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            v.open_items(menus::Items::Message(seq), e.position, w, cx)
                        }),
                    )
                })
                .flex()
                .gap_3()
                .px_3()
                .py(px(if joined { 2. } else { 5. }))
                .when(!joined && !new_day, |d| d.mt(px(9.)))
                .child(left)
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .when(!joined, |d| {
                            d.child(
                                row()
                                    .gap_2()
                                    .h(px(20.))
                                    .child(self.named(format!("line-{seq}"), Some(&line.data.author), name, 14.5))
                                    .child(text(clock, 12., GRAY)),
                            )
                        })
                        .when(line.data.deleted, |d| {
                            d.child(text("Message deleted", 14., GRAY).italic())
                        })
                        .when(!line.data.body.is_empty(), |d| d.child(self.body(line, cx)))
                        .when_some(line.media.as_ref(), |d, media| {
                            d.child(self.media_card(line, media, cx))
                        })
                        .when(line.data.edited && !line.data.deleted, |d| {
                            d.child(text("Edited", 11.5, GRAY))
                        })
                        .when(failed == Some(false), |d| {
                            d.child(
                                row()
                                    .gap(px(5.))
                                    .child(spinner(("sending", seq), 12., GRAY))
                                    .child(text("Sending…", 12., GRAY)),
                            )
                        })
                        .when(failed == Some(true), |d| {
                            d.child(
                                row().gap_2().child(text("Not sent", 12.5, ROSE)).child(
                                    button(
                                        ("retry", seq),
                                        "",
                                        "Try again",
                                        RAISED,
                                        cx,
                                        move |v, _, cx| {
                                            v.retry_one(seq, cx);
                                            cx.stop_propagation()
                                        },
                                    )
                                    .h(px(26.)),
                                ),
                            )
                        }),
                )
                .children(self.line_actions(line, cx));
            item = item.child(if seq == self.seq {
                self.enter_panel(("message", seq), div().child(message))
            } else {
                message.into_any_element()
            });
            history = history.child(item);
        }
        let mut tail = self.tail.get();
        if !tail.moving {
            tail.end = self.scroll.max_offset().y + self.scroll.offset().y < px(64.);
            self.tail.set(tail);
        }
        let (scroll, tail) = (self.scroll.clone(), self.tail.clone());
        // Someone at the newest message stays there when the panel changes its size.
        let keep = canvas(
            move |b, w, _| {
                let old = tail.get();
                let moving = old.size != b.size;
                tail.set(Tail {
                    size: b.size,
                    moving,
                    ..old
                });
                if moving && old.end {
                    scroll.scroll_to_bottom();
                    w.request_animation_frame()
                }
            },
            |_, _, _, _| {},
        );
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(history)
            .child(keep.absolute().inset_0().size_full())
            .when(self.away, |d| {
                d.child(
                    row().absolute().bottom_2().w_full().justify_center().child(
                        self.enter_panel(
                            "latest",
                            div().child(
                                button(
                                    "to-latest",
                                    "down",
                                    "Latest messages",
                                    RAISED,
                                    cx,
                                    |v, _, _| {
                                        v.away = false;
                                        v.scroll.scroll_to_bottom()
                                    },
                                )
                                .rounded_full()
                                .shadow_lg(),
                            ),
                        ),
                    ),
                )
            })
            .into_any_element()
    }
}

/// Every @name in a message. The longest name that fits wins.
fn mentions(body: &str, names: &[(String, bool)]) -> Vec<(std::ops::Range<usize>, bool)> {
    let mut found = vec![];
    let mut from = 0;
    while let Some(i) = body[from..].find('@').map(|i| from + i) {
        let rest = &body[i + 1..];
        let whole = |n: &str| {
            !n.is_empty()
                && rest.starts_with(n)
                && !rest[n.len()..].starts_with(|c: char| c.is_alphanumeric())
        };
        let best = names.iter().filter(|(n, _)| whole(n)).max_by_key(|(n, own)| (n.len(), *own));
        from = i + 1;
        if let Some((name, own)) = best {
            from += name.len();
            found.push((i..from, *own))
        }
    }
    found
}
/// Web addresses in a message, as ranges of its text.
pub(super) fn links(body: &str) -> Vec<std::ops::Range<usize>> {
    let mut found = vec![];
    let mut from = 0;
    while let Some(i) = body[from..].find("http").map(|i| from + i) {
        let rest = &body[i..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"'))
            .unwrap_or(rest.len());
        let url = rest[..end].trim_end_matches(['.', ',', ')', '!', '?', ';', ':', '\'']);
        let host = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"));
        if host.is_some_and(|h| !h.is_empty()) {
            found.push(i..i + url.len());
        }
        from = i + end.max(4);
    }
    found
}

#[cfg(test)]
#[core::prelude::v1::test]
fn finds_mentions_in_text() {
    let names = [("Sam".to_owned(), true), ("Sam Lee".to_owned(), false), (String::new(), false)];
    assert_eq!(
        mentions("@Sam, ask @Sam Lee or @Samuel @", &names),
        [(0..4, true), (10..18, false)]
    );
}
#[cfg(test)]
#[core::prelude::v1::test]
fn finds_links_in_text() {
    let see = |s: &str| {
        links(s)
            .into_iter()
            .map(|r| s[r].to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        see("Look (https://a.example/x?y=1), or http://b.example."),
        ["https://a.example/x?y=1", "http://b.example"]
    );
    assert!(see("http https:// httpé javascript:alert(1) file:///c:/x").is_empty());
}
