//! A room's own emojis: in messages, in the picker next to the message box, and their list.
use super::*;
use profiles::Artwork;

#[derive(Clone)]
pub(super) struct Emoji {
    pub name: String,
    /// The person who added it.
    by: String,
    file: PathBuf,
    art: Artwork,
}
/// A new one, before it has a name.
pub(super) struct Draft {
    data: Vec<u8>,
    art: Artwork,
}
/// Enough for a quick answer. Windows has all of them under Win and a full stop.
const COMMON: [&str; 32] = [
    "😀", "😂", "🤣", "😊", "😍", "😘", "😎", "🤔", "😴", "😭", "😡", "🥳", "😱", "🙄", "😅", "🥺",
    "👍", "👎", "👏", "🙏", "💪", "👀", "👋", "🤝", "❤️", "🔥", "🎉", "✨", "💯", "💀", "✅", "❌",
];

#[derive(Debug, PartialEq, Eq)]
enum Piece<'a> {
    Word(&'a str),
    Emoji(&'a str),
}
/// Splits a line at every :name: that this room knows.
fn pieces<'a>(line: &'a str, known: impl Fn(&str) -> bool) -> Vec<Piece<'a>> {
    let mut all = vec![];
    let mut from = 0;
    let mut at = 0;
    while let Some(i) = line[at..].find(':').map(|i| at + i) {
        let rest = &line[i + 1..];
        let n = rest
            .bytes()
            .take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
            .count();
        if n > 0 && rest.as_bytes().get(n) == Some(&b':') && known(&rest[..n]) {
            all.extend(line[from..i].split_inclusive(' ').map(Piece::Word));
            all.push(Piece::Emoji(&rest[..n]));
            from = i + n + 2;
            at = from;
        } else {
            at = i + 1;
        }
    }
    all.extend(line[from..].split_inclusive(' ').map(Piece::Word));
    all
}
fn valid(name: &str) -> bool {
    (2..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
/// A file's name as an emoji's name.
fn tidy(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c)
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_')
        }
    }
    out.truncate(24);
    out.trim_matches('_').to_owned()
}

impl Room {
    pub(super) fn emojis(&self) -> &[Emoji] {
        self.tag()
            .and_then(|t| self.room_emojis.get(&t))
            .map_or(&[], Vec::as_slice)
    }
    pub(super) fn emoji_event(&mut self, tag: Tag, list: Vec<peer::Emoji>, cx: &mut Cx) {
        let turn = Arc::new(());
        let mine = Arc::downgrade(&turn);
        self.emoji_turns.insert(tag, turn);
        let old = self.room_emojis.get(&tag).cloned().unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move {
                    list.into_iter()
                        .filter(|e| valid(&e.name))
                        .filter_map(|e| {
                            let art = match old.iter().find(|o| o.file == e.file) {
                                Some(o) => o.art.clone(),
                                None => looks::load(Some(e.file.clone()))?,
                            };
                            Some(Emoji {
                                name: e.name,
                                by: e.by,
                                file: e.file,
                                art,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if mine.strong_count() > 0 {
                    v.room_emojis.insert(tag, list);
                    cx.notify()
                }
            });
        })
        .detach()
    }
    fn emoji(&self, id: impl Into<ElementId>, e: &Emoji, n: f32) -> Div {
        div()
            .relative()
            .size(px(n))
            .flex_none()
            .child(self.cover(id, Some(&e.art), n * 0.1))
    }
    /// A message with this room's emojis in it. None without any.
    pub(super) fn with_emojis(
        &self,
        seq: usize,
        body: &str,
        color: u32,
        cx: &mut Cx,
    ) -> Option<Div> {
        let all = self.emojis();
        if all.is_empty() || !body.contains(':') {
            return None;
        }
        let known = |name: &str| all.iter().any(|e| e.name == name);
        let lines: Vec<_> = body.split('\n').map(|l| pieces(l, known)).collect();
        let found = lines
            .iter()
            .flatten()
            .filter(|p| matches!(p, Piece::Emoji(_)))
            .count();
        if found == 0 {
            return None;
        }
        let alone = found <= 8
            && lines
                .iter()
                .flatten()
                .all(|p| matches!(p, Piece::Emoji(_)) || *p == Piece::Word(" "));
        // Alone they are stickers.
        let n = match found {
            1 if alone => 150.,
            2 | 3 if alone => 104.,
            _ if alone => 72.,
            _ => 26.,
        };
        let mut page = col().min_w_0().text_size(px(15.)).text_color(rgb(color));
        let mut k = 0;
        for line in &lines {
            let mut flow = row().flex_wrap().items_center().min_h(px(22.));
            for p in line {
                k += 1;
                match p {
                    Piece::Emoji(name) => {
                        let Some(e) = all.iter().find(|e| e.name == *name) else {
                            continue;
                        };
                        flow = flow.child(
                            div()
                                .id(("emoji", seq * 4096 + k))
                                .mx(px(1.))
                                .when(alone, |d| d.my(px(3.)).mr(px(6.)))
                                .rounded(px(12.))
                                .cursor_pointer()
                                .tooltip(tip(format!(":{name}:")))
                                .child(self.emoji(("emoji-art", seq * 4096 + k), e, n))
                                .on_click(cx.listener({
                                    let name = (*name).to_owned();
                                    move |v, _, w, cx| {
                                        v.sticker = Some(name.clone());
                                        v.show(Panel::Sticker, w, cx);
                                        cx.stop_propagation();
                                        cx.notify()
                                    }
                                })),
                        );
                    }
                    Piece::Word(word) => {
                        let bare = word.trim_end_matches(' ');
                        let gap = (word.len() - bare.len()) as f32 * 4.;
                        let url = messages::links(bare)
                            .first()
                            .map(|r| bare[r.clone()].to_owned());
                        let item = div()
                            .id(("word", seq * 4096 + k))
                            .mr(px(gap))
                            .max_w_full()
                            .line_height(px(22.))
                            .child(bare.to_owned());
                        flow = flow.child(match url {
                            Some(url) => item
                                .text_color(rgb(SAND))
                                .underline()
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    cx.open_url(&url);
                                    cx.stop_propagation()
                                }),
                            None => item,
                        });
                    }
                }
            }
            page = page.child(flow);
        }
        Some(page)
    }
    /// One emoji, as large as it gets.
    pub(super) fn sticker_page(&self, cx: &mut Cx) -> Div {
        let name = self.sticker.as_deref().unwrap_or_default();
        let Some(e) = self.emojis().iter().find(|e| e.name == name) else {
            return col().p_4().child(text("This emoji is gone.", 14., GRAY));
        };
        let by = if e.by == self.mesh.person() {
            "you".to_owned()
        } else {
            let members = self.open().map_or(&[][..], |r| &r.members);
            members
                .iter()
                .find(|m| m.key == e.by)
                .map_or("someone", |m| &m.name)
                .to_owned()
        };
        let typed = format!(":{}: ", e.name);
        col()
            .gap_3()
            .child(
                row()
                    .justify_center()
                    .p_4()
                    .rounded(px(18.))
                    .bg(rgb(SIDE))
                    .child(self.emoji("sticker-large", e, 340.)),
            )
            .child(
                row()
                    .gap_3()
                    .px_2()
                    .pb_1()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(title(format!(":{}:", e.name), 17.).truncate())
                            .child(text(format!("Added by {by}"), 13., GRAY).truncate()),
                    )
                    .when(self.writable(), |d| {
                        d.child(button(
                            "use-sticker",
                            "smile",
                            "Use it",
                            ACCENT,
                            cx,
                            move |v, w, cx| {
                                v.close(w, cx);
                                v.insert(&typed, 0, w, cx)
                            },
                        ))
                    })
                    .child(button("sticker-close", "", "Close", RAISED, cx, Self::close)),
            )
    }
    fn insert(&mut self, text: &str, replace: usize, w: &mut Window, cx: &mut Cx) {
        self.composer
            .update(cx, |c, cx| c.insert(text, replace, w, cx));
        cx.notify()
    }
    /// What fits the :na that is being typed.
    pub(super) fn emoji_hints(&self, cx: &mut Cx) -> Option<Div> {
        let typed = self.composer.read(cx).before().to_owned();
        let at = typed.rfind(':')?;
        let name = &typed[at + 1..];
        let fresh = typed[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || c == ':');
        if name.is_empty()
            || !fresh
            || name.contains(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        {
            return None;
        }
        let name = name.to_lowercase();
        let mut found: Vec<_> = self
            .emojis()
            .iter()
            .filter(|e| e.name.contains(&name))
            .cloned()
            .collect();
        found.sort_by_key(|e| !e.name.starts_with(&name));
        if found.is_empty() {
            return None;
        }
        let back = typed.len() - at;
        Some(row().px_1().pt_1().gap_1().overflow_hidden().children(
            found.into_iter().take(6).enumerate().map(|(i, e)| {
                let text_in = format!(":{}: ", e.name);
                row()
                    .id(("emoji-hint", i))
                    .h(px(32.))
                    .px_2()
                    .gap_2()
                    .rounded(px(10.))
                    .bg(rgb(RAISED))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(LINE)))
                    .child(self.emoji(("emoji-hint-art", i), &e, 22.))
                    .child(text(format!(":{}:", e.name), 13., INK))
                    .on_click(cx.listener(move |v, _, w, cx| v.insert(&text_in, back, w, cx)))
            }),
        ))
    }
    /// The list that opens next to the message box.
    pub(super) fn emoji_picker(&self, card: Div, cx: &mut Cx) -> Div {
        let mut own = row().flex_wrap().gap(px(2.));
        for (i, e) in self.emojis().iter().enumerate() {
            let text_in = format!(":{}: ", e.name);
            own = own.child(
                row()
                    .id(("pick-emoji", i))
                    .size(px(42.))
                    .justify_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(RAISED)))
                    .tooltip(tip(format!(":{}:", e.name)))
                    .child(self.emoji(("pick-emoji-art", i), e, 32.))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.dismiss_menu(w, cx);
                        v.insert(&text_in, 0, w, cx)
                    })),
            );
        }
        let mut usual = row().flex_wrap().gap(px(2.));
        for (i, c) in COMMON.into_iter().enumerate() {
            usual = usual.child(
                row()
                    .id(("pick-usual", i))
                    .size(px(42.))
                    .justify_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(RAISED)))
                    .text_size(px(24.))
                    .child(c)
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.dismiss_menu(w, cx);
                        v.insert(c, 0, w, cx)
                    })),
            );
        }
        let none = self.emojis().is_empty();
        card.child(
            row()
                .px_1()
                .child(title("This room’s emojis", 14.).flex_1())
                .child(
                    button("emoji-add", "plus", "Add", ACCENT, cx, |v, w, cx| {
                        v.show(Panel::Emojis, w, cx)
                    })
                    .h(px(30.)),
                ),
        )
        .child(if none {
            text(
                "None yet. Add pictures or GIFs that everyone here can use.",
                13.,
                GRAY,
            )
            .px_1()
            .into_any_element()
        } else {
            div()
                .id("own-emojis")
                .max_h(px(180.))
                .overflow_y_scroll()
                .child(own)
                .into_any_element()
        })
        .child(Self::rule())
        .child(usual)
    }
    pub(super) fn draft_emoji(&mut self, path: &std::path::Path, data: Vec<u8>, cx: &mut Cx) {
        let Some(art) = looks::art(data.clone()) else {
            return self.notify("Try another picture.", cx);
        };
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        self.field = input::new(cx, "Name, like party_cat", &tidy(stem));
        self.emoji_draft = Some(Draft { data, art });
        cx.notify()
    }
    pub(super) fn save_emoji(&mut self, w: &mut Window, cx: &mut Cx) {
        let name = self
            .field
            .read(cx)
            .content
            .trim()
            .trim_matches(':')
            .to_lowercase();
        let Some((tag, draft)) = self.tag().zip(self.emoji_draft.as_ref()) else {
            return;
        };
        if !valid(&name) {
            self.notify("Use 2 to 32 letters, numbers or _ for the name.", cx);
            return;
        }
        if self
            .emojis()
            .iter()
            .any(|e| e.name == name && e.by != self.mesh.person())
        {
            self.notify("This room already has an emoji with this name.", cx);
            return;
        }
        let sent = self.mesh.add_emoji(tag, &name, &draft.data);
        if self.command(sent, cx) {
            self.emoji_draft = None;
            self.neutral.focus(w, cx)
        }
    }
    pub(super) fn emoji_panel(&self, w: &Window, cx: &mut Cx) -> Div {
        let top = match &self.emoji_draft {
            Some(draft) => row()
                .gap_3()
                .child(
                    div()
                        .relative()
                        .size(px(56.))
                        .flex_none()
                        .child(self.cover("emoji-draft", Some(&draft.art), 8.)),
                )
                .child(div().flex_1().min_w_0().child(entry(&self.field, w, cx)))
                .child(button("emoji-save", "check", "Add", ACCENT, cx, Self::save_emoji))
                .child(round(
                    "emoji-cancel",
                    "close",
                    "Cancel",
                    34.,
                    (RAISED, INK),
                    cx,
                    |v, _, _| v.emoji_draft = None,
                )),
            None => row()
                .gap_3()
                .child(
                    text(
                        "Anyone in this room can add pictures and GIFs, and use them by typing :name: in a message.",
                        13.5,
                        GRAY,
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(if self.picking {
                    spinner("emoji-busy", 18., SAND).into_any_element()
                } else {
                    button("emoji-choose", "plus", "Choose", ACCENT, cx, |v, _, cx| {
                        v.choose(Picker::Emoji, cx)
                    })
                    .into_any_element()
                }),
        };
        let me = self.mesh.person();
        let members = self.open().map_or(&[][..], |r| &r.members);
        let mut list = col()
            .id("emoji-list")
            .gap_1()
            .max_h(px(360.))
            .overflow_y_scroll();
        for (i, e) in self.emojis().iter().enumerate() {
            let person = members.iter().find(|m| m.key == e.by);
            let own = e.by == me;
            let may =
                own || (self.level() >= 2 && self.level() > person.map_or(0, |m| rank(&m.role)));
            let name = e.name.clone();
            list = list.child(
                row()
                    .gap_3()
                    .p_2()
                    .rounded(px(12.))
                    .bg(rgb(SIDE))
                    .child(self.emoji(("emoji-line", i), e, 36.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(title(format!(":{}:", e.name), 14.).truncate())
                            .child(text(
                                format!(
                                    "Added by {}",
                                    if own {
                                        "you"
                                    } else {
                                        person.map_or("someone", |m| &m.name)
                                    }
                                ),
                                12.5,
                                GRAY,
                            )),
                    )
                    .when(may, |d| {
                        d.child(
                            self.careful(
                                format!("emoji-remove-{}", e.name),
                                "Remove",
                                "Remove it?",
                                cx,
                                move |v, _, cx| {
                                    if let Some(tag) = v.tag() {
                                        let sent = v.mesh.remove_emoji(tag, &name);
                                        v.command(sent, cx);
                                    }
                                },
                            )
                            .h(px(30.)),
                        )
                    }),
            );
        }
        col().gap_3().child(top).child(list)
    }
}

#[cfg(test)]
#[core::prelude::v1::test]
fn finds_emojis_in_text() {
    use Piece::*;
    let known = |n: &str| n == "cat" || n == "ok";
    assert_eq!(
        pieces("hi :cat: at 10:30:cat:ok:!", known),
        [
            Word("hi "),
            Emoji("cat"),
            Word(" "),
            Word("at "),
            Word("10:30"),
            Emoji("cat"),
            Word("ok:!")
        ]
    );
    assert_eq!(pieces(":dog: :", known), [Word(":dog: "), Word(":")]);
    assert_eq!(pieces(":ok::cat:", known), [Emoji("ok"), Emoji("cat")]);
    assert!(pieces("", known).is_empty());
    assert_eq!(tidy("My Party--Cat (2)"), "my_party_cat_2");
    assert!(valid(&tidy("IMG_2040")) && !valid("é") && !valid("a"));
}
