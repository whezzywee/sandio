use super::*;
use crate::attachment::{Info, Kind, Local, Player, Post, Source};

pub(super) struct Card {
    pub post: Post,
    poster: Option<Arc<Image>>,
    /// Width by height, known before the picture itself is here.
    ratio: f32,
}
impl Card {
    pub fn new(info: Info, local: Option<Arc<Local>>) -> Self {
        let small = info.poster_size();
        let ratio = small
            .as_ref()
            .map_or(1.6, |(_, w, h)| *w as f32 / *h as f32);
        Self {
            post: Post { info, local },
            poster: small.map(|(b, ..)| Arc::new(Image::from_bytes(ImageFormat::Jpeg, b))),
            ratio,
        }
    }
}
pub(super) struct Active {
    pub file: Option<peer::Item>,
    pub seq: usize,
    pub wide: bool,
    session: Arc<Player>,
    view: Entity<stage::Playback>,
    finished: bool,
    ready: bool,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.session.cancel()
    }
}
impl Room {
    pub(super) fn share_media(
        &mut self,
        path: PathBuf,
        key: (Tag, String),
        body: String,
        cx: &mut Cx,
    ) {
        self.preparing = true;
        cx.spawn(async move |this, cx| {
            let path2 = path.clone();
            let file = cx
                .background_executor()
                .spawn(async move { Local::open(path2) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.preparing = false;
                let sent = match file {
                    Ok(file) => v.enqueue(key.clone(), body.clone(), Some(file), cx),
                    // Not a picture or clip Sandio can preview. Offer it as a file.
                    Err(_) => {
                        v.mesh.tag() == Some(key.0)
                            && v.mesh.send_file(path.clone()) > 0
                            && (body.is_empty() || v.enqueue(key.clone(), body.clone(), None, cx))
                    }
                };
                if !sent {
                    if v.channel.as_ref() == Some(&key) {
                        v.attachment.get_or_insert(path);
                        if !body.is_empty() && v.composer.read(cx).content.is_empty() {
                            v.composer = input::new(cx, "Message this channel", &body);
                        }
                    } else if let Some(feed) = v.feeds.get_mut(&key) {
                        // It waits in that channel.
                        let input = input::new(cx, "Message this channel", &body);
                        feed.draft = Some((input, Some(path)));
                    }
                    v.notify(
                        "Could not share this file. Check the original and the connection.",
                        cx,
                    );
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(super) fn stop_media(&mut self, cx: &mut Cx) {
        if let Some(p) = self.playing.take() {
            p.session.cancel();
            if let Some(frame) = p.view.read(cx).frame.clone() {
                cx.drop_image(frame, None)
            }
        }
    }
    /// Opens a picture or clip over the whole window.
    fn enlarge(&mut self, seq: usize, cx: &mut Cx) {
        if self.playing.as_ref().is_none_or(|p| p.seq != seq) {
            self.open_media(seq, false, cx);
        }
        if let Some(p) = &mut self.playing {
            p.wide = true;
            p.view.update(cx, |v, _| v.radius = px(0.))
        }
        cx.notify()
    }
    pub(super) fn close_lightbox(&mut self, cx: &mut Cx) {
        let still = self
            .lines()
            .iter()
            .find(|l| l.seq == self.playing.as_ref().map_or(0, |p| p.seq))
            .and_then(|l| l.media.as_ref())
            .is_none_or(|c| c.post.info.kind() == Kind::Image);
        if still {
            self.stop_media(cx)
        } else if let Some(p) = &mut self.playing {
            p.wide = false;
            p.view.update(cx, |v, _| v.radius = px(16.))
        }
        cx.notify()
    }
    /// The next or previous picture in this channel.
    pub(super) fn step_media(&mut self, forward: bool, cx: &mut Cx) {
        if let Some(seq) = self.beside(forward) {
            self.enlarge(seq, cx)
        }
    }
    fn beside(&self, forward: bool) -> Option<usize> {
        let seq = self.playing.as_ref().filter(|p| p.wide)?.seq;
        let lines = self.lines();
        let at = lines.iter().position(|l| l.seq == seq)?;
        let open = |l: &&Message| {
            l.media
                .as_ref()
                .is_some_and(|c| c.post.local.is_some() || !self.holders(l).is_empty())
        };
        if forward {
            lines[at + 1..].iter().find(open)
        } else {
            lines[..at].iter().rev().find(open)
        }
        .map(|l| l.seq)
    }
    fn open_media(&mut self, seq: usize, save: bool, cx: &mut Cx) {
        let Some(line) = self.lines().iter().find(|l| l.seq == seq) else {
            return;
        };
        let Some(card) = &line.media else { return };
        let session = Arc::new(Player::default());
        let src = Source::new(
            self.mesh.clone(),
            self.holders(line),
            card.post.clone(),
            session.clone(),
        );
        if save {
            if let Some((id, task)) = &self.saving {
                if *id == seq {
                    task.cancel();
                } else {
                    self.notify("Finish saving the current file first.", cx);
                }
                return;
            }
            self.saving = Some((seq, session.clone()));
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { src.save() })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    if v.saving
                        .as_ref()
                        .is_none_or(|(_, p)| !Arc::ptr_eq(p, &session))
                    {
                        return;
                    }
                    v.saving = None;
                    v.notify(
                        if result.is_ok() {
                            "Original saved in Received files."
                        } else if session.stop.load(Ordering::Acquire) {
                            "Save cancelled."
                        } else {
                            "Original unavailable. The sender may be offline or no longer have it."
                        },
                        cx,
                    );
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        self.play_source(seq, None, src, session, cx)
    }
    pub(super) fn play_source(
        &mut self,
        seq: usize,
        file: Option<peer::Item>,
        src: Source,
        session: Arc<Player>,
        cx: &mut Cx,
    ) {
        let wide = file.is_some()
            || self
                .playing
                .as_ref()
                .is_some_and(|p| p.seq == seq && p.wide);
        self.stop_media(cx);
        let view = cx.new(|_| {
            let mut view = stage::Playback::default();
            view.radius = px(if wide { 0. } else { 16. });
            view
        });
        self.playing = Some(Active {
            file,
            seq,
            wide,
            session: session.clone(),
            view,
            ready: false,
            finished: false,
        });
        let (tx, rx) = async_channel::bounded(2);
        let handle = cx.background_executor().spawn(async move { src.play(tx) });
        cx.spawn(async move |this, cx| {
            while let Ok(image) = rx.recv().await {
                let keep = this
                    .update(cx, |v, cx| {
                        let Some(p) = v
                            .playing
                            .as_mut()
                            .filter(|p| Arc::ptr_eq(&p.session, &session))
                        else {
                            return false;
                        };
                        p.view.update(cx, |layer, cx| {
                            if let Some(old) = layer.frame.replace(image) {
                                cx.drop_image(old, None);
                            }
                            cx.notify()
                        });
                        if !p.ready {
                            p.ready = true;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
            }
            let result = handle.await;
            let _ = this.update(cx, |v, cx| {
                let Some(p) = v
                    .playing
                    .as_mut()
                    .filter(|p| Arc::ptr_eq(&p.session, &session))
                else {
                    return;
                };
                if result.is_ok() && p.ready {
                    p.finished = true;
                    session.sound.stop();
                } else {
                    let message = match &p.file {
                        Some(_) if session.offline.load(Ordering::Acquire) => {
                            "Nobody who has this file is online. Try again later."
                        }
                        Some(item) if item.path.is_none() => {
                            "Can’t play this file. Try saving a copy."
                        }
                        Some(_) => "Can’t open this file. Check the copy on this PC.",
                        None => {
                            "Can’t open this. The sender may be offline or no longer have the file."
                        }
                    };
                    v.stop_media(cx);
                    v.notify(message, cx);
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn media_controls(&self, seq: usize, kind: Kind, wide: bool, cx: &mut Cx) -> Div {
        let mut bar = row().gap(px(6.));
        let Some(p) = self.playing.as_ref().filter(|p| p.seq == seq && p.ready) else {
            return bar;
        };
        let look = (0x15151d, INK);
        if kind != Kind::Image {
            let paused = p.session.paused.load(Ordering::Relaxed);
            let (sym, label) = if p.finished {
                ("play", "Play again")
            } else if paused {
                ("play", "Play")
            } else {
                ("pause", "Pause")
            };
            bar = bar.child(round(
                ("play-state", seq),
                sym,
                label,
                36.,
                look,
                cx,
                move |v, _, cx| {
                    if let Some(a) = &v.playing {
                        if a.finished {
                            if let Some(item) = a.file.clone() {
                                v.open_file(item, cx)
                            } else {
                                v.open_media(seq, false, cx)
                            }
                        } else {
                            a.session.paused.fetch_xor(true, Ordering::AcqRel);
                        }
                    }
                },
            ));
            if kind == Kind::Video && !p.finished {
                let muted = p.session.muted.load(Ordering::Relaxed);
                bar = bar.child(round(
                    ("clip-audio", seq),
                    if muted { "silent" } else { "voice" },
                    if muted { "Sound on" } else { "Sound off" },
                    36.,
                    look,
                    cx,
                    move |v, _, _| {
                        if let Some(a) = &v.playing {
                            a.session.muted.store(!muted, Ordering::Release);
                            a.session.sound.mute(!muted);
                        }
                    },
                ));
            }
        }
        if !wide {
            bar = bar
                .child(round(
                    ("zoom-media", seq),
                    "expand",
                    "Full screen",
                    36.,
                    look,
                    cx,
                    move |v, _, cx| v.enlarge(seq, cx),
                ))
                .child(round(
                    ("close-media", seq),
                    "close",
                    "Stop",
                    36.,
                    look,
                    cx,
                    |v, _, cx| v.stop_media(cx),
                ));
        }
        bar
    }
    fn save_button(&self, line: &Message, card: &Card, cx: &mut Cx) -> Option<Stateful<Div>> {
        let seq = line.seq;
        let saving = self.saving.as_ref().is_some_and(|(s, _)| *s == seq);
        if card.post.local.is_some() || (!saving && self.holders(line).is_empty()) {
            return None;
        }
        Some(round(
            ("save-media", seq),
            if saving { "stop" } else { "download" },
            if saving { "Stop saving" } else { "Save" },
            36.,
            (0x15151d, INK),
            cx,
            move |v, _, cx| v.open_media(seq, true, cx),
        ))
    }
    /// What a message's menu offers for its picture or clip.
    pub(super) fn media_lines(&self, line: &Message, cx: &mut Cx) -> Vec<Stateful<Div>> {
        let mut lines = vec![];
        let Some(card) = &line.media else {
            return lines;
        };
        let seq = line.seq;
        let there = card.post.local.is_some() || !self.holders(line).is_empty();
        if there || self.still(&line.data.id).is_some() {
            lines.push(
                self.menu_line("open-media", "expand", "Open", INK, cx, move |v, _, cx| {
                    v.enlarge(seq, cx)
                }),
            );
        }
        if there && card.post.local.is_none() {
            lines.push(self.menu_line(
                "keep-media",
                "download",
                "Save",
                INK,
                cx,
                move |v, _, cx| v.open_media(seq, true, cx),
            ));
        }
        lines
    }
    /// The best picture there is right now: the open one, the sharp one, or the small preview.
    fn art(&self, line: &Message, card: &Card, r: f32, wide: bool) -> Option<AnyElement> {
        let fit = if wide {
            ObjectFit::Contain
        } else {
            ObjectFit::Cover
        };
        if let Some(image) = self.still(&line.data.id) {
            if wide {
                return Some(stage::whole(image.clone(), px(r)).into_any_element());
            }
            return Some(
                img(image.clone())
                    .size_full()
                    .rounded(px(r))
                    .object_fit(fit)
                    .into_any_element(),
            );
        }
        let small = card.poster.as_ref()?;
        Some(
            img(small.clone())
                .size_full()
                .rounded(px(r))
                .object_fit(fit)
                .into_any_element(),
        )
    }
    pub(super) fn lightbox(&self, cx: &mut Cx) -> Div {
        let frame = col().occlude().absolute().inset_0().bg(rgba(0x08080cf5));
        let Some(active) = self.playing.as_ref() else {
            return frame;
        };
        let seq = active.seq;
        let (author, name, label, kind, save, preview) = if let Some(item) = &active.file {
            (
                peer_id(&item.author),
                item.by.clone(),
                format!("{}  ·  {}", item.name, pretty(item.size)),
                item.media().unwrap_or(Kind::Image),
                self.vault_save_button(item, cx),
                self.vault_art(item),
            )
        } else {
            let Some(line) = self.lines().iter().find(|l| l.seq == seq) else {
                return frame;
            };
            let Some(card) = &line.media else {
                return frame;
            };
            let info = &card.post.info;
            (
                line.author,
                self.author(line),
                format!("{}  ·  {}", info.name, pretty(info.size)),
                info.kind(),
                self.save_button(line, card, cx),
                self.art(line, card, 0., true),
            )
        };
        let head = row()
            .h(px(66.))
            .flex_none()
            .px_4()
            .gap_3()
            .child(self.avatar(author, &name, 36., false))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(title(name, 14.5).truncate())
                    .child(text(label, 12.5, GRAY).truncate()),
            )
            .children(save)
            .child(round(
                "close-lightbox",
                "close",
                "Close",
                36.,
                (0x15151d, INK),
                cx,
                |v, _, cx| v.close_lightbox(cx),
            ));
        let picture = if active.ready {
            div()
                .size_full()
                .child(active.view.clone())
                .into_any_element()
        } else {
            div()
                .size_full()
                .relative()
                .children(preview)
                .child(
                    row().absolute().bottom_4().w_full().justify_center().child(
                        row()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .rounded_full()
                            .bg(rgba(0x101016e0))
                            .child(spinner("opening", 16., SAND))
                            .child(text("Getting the full picture…", 13.5, INK)),
                    ),
                )
                .into_any_element()
        };
        let side = |id: &'static str,
                    sym: &'static str,
                    label: &'static str,
                    forward: bool,
                    cx: &mut Cx| {
            let there = self.beside(forward).is_some();
            row()
                .w(px(64.))
                .h_full()
                .flex_none()
                .justify_center()
                .when(there, |d| {
                    d.child(round(
                        id,
                        sym,
                        label,
                        44.,
                        (0x15151d, INK),
                        cx,
                        move |v, _, cx| v.step_media(forward, cx),
                    ))
                })
        };
        let left = side("media-back", "left", "Previous", false, cx);
        let right = side("media-next", "right", "Next", true, cx);
        let body = div()
            .id("lightbox-body")
            .flex_1()
            .min_h_0()
            .flex()
            .on_click(cx.listener(|v, _, _, cx| v.close_lightbox(cx)))
            .child(left)
            .child(
                div()
                    .id("lightbox-picture")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(div().absolute().inset_0().child(
                        self.enter_panel(("lightbox", seq), div().size_full().child(picture)),
                    )),
            )
            .child(right);
        frame.child(head).child(body).child(
            row()
                .h(px(62.))
                .flex_none()
                .justify_center()
                .child(self.media_controls(seq, kind, true, cx)),
        )
    }
    pub(super) fn media_card(&self, line: &Message, card: &Card, cx: &mut Cx) -> Div {
        let seq = line.seq;
        let info = &card.post.info;
        let kind = info.kind();
        // Fits the picture's own shape, never a fixed box around it.
        let ratio = card.ratio.clamp(0.45, 3.2);
        let (max_w, max_h): (f32, f32) = if kind == Kind::Image {
            (430., 340.)
        } else {
            (430., 300.)
        };
        let max_w = if self.on_stage() {
            max_w.min(240.)
        } else {
            max_w
        };
        let w = max_w.min(max_h * ratio);
        let h = w / ratio;
        let active = self.playing.as_ref().filter(|p| p.seq == seq && !p.wide);
        // The log keeps the thumbnail. The file itself stays where it was sent from.
        let online = card.post.local.is_some() || !self.holders(line).is_empty();
        let sharp = self.still(&line.data.id).is_some();
        let loading = matches!(
            self.stills.get(&line.data.id),
            Some(pictures::Still::Loading(_))
        );
        let opens = online || sharp;
        let pill = |sym: AnyElement, label: String| {
            row()
                .absolute()
                .bottom_2()
                .left_2()
                .gap(px(6.))
                .px(px(10.))
                .h(px(28.))
                .rounded_full()
                .bg(rgba(0x0c0c11d0))
                .child(sym)
                .child(text(label, 12.5, INK).font_weight(FontWeight::SEMIBOLD))
        };
        let mut frame = div()
            .id(("media-art", seq))
            .group("media")
            .relative()
            .w(px(w))
            .max_w_full()
            .h(px(h))
            .rounded(px(16.))
            .bg(rgb(PANEL))
            .overflow_hidden();
        if let Some(p) = active.filter(|p| p.ready) {
            frame = frame.child(
                div()
                    .size_full()
                    .rounded(px(16.))
                    .bg(rgb(0x000000))
                    .child(p.view.clone()),
            );
        } else {
            frame = frame.child(self.art(line, card, 16., false).unwrap_or_else(|| {
                col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .px_4()
                    // The play button sits in the middle of everything else.
                    .when(kind == Kind::Image, |d| {
                        d.child(icon("image", 30., GRAY))
                            .child(text(info.name.clone(), 13., GRAY).max_w_full().truncate())
                    })
                    .into_any_element()
            }));
            if opens {
                frame = frame
                    .cursor_pointer()
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if kind == Kind::Image {
                            v.enlarge(seq, cx)
                        } else {
                            v.open_media(seq, false, cx)
                        }
                        cx.stop_propagation();
                        cx.notify()
                    }));
            }
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(rgba(0xffffff14))
                    .group_hover("media", |s| s.bg(rgba(0xffffff0d))),
            );
            if active.is_some() {
                frame = frame.child(pill(
                    spinner(("opening-clip", seq), 15., SAND).into_any_element(),
                    "Opening…".into(),
                ));
            } else if !opens {
                frame = frame.child(pill(
                    icon("wifi", 14., GRAY).into_any_element(),
                    "Preview only".into(),
                ));
            } else if kind != Kind::Image {
                frame = frame
                    .child(
                        row().absolute().inset_0().justify_center().child(
                            row()
                                .size(px(60.))
                                .rounded_full()
                                .justify_center()
                                .bg(rgba(0x0c0c11c8))
                                .border_1()
                                .border_color(rgba(0xffffff30))
                                .child(icon("play", 26., INK)),
                        ),
                    )
                    .child(pill(
                        icon(if kind == Kind::Gif { "motion" } else { "live" }, 14., SAND)
                            .into_any_element(),
                        format!(
                            "{}  ·  {}",
                            if kind == Kind::Gif { "GIF" } else { "Video" },
                            pretty(info.size)
                        ),
                    ));
            } else if loading {
                frame = frame.child(pill(
                    spinner(("sharpening", seq), 14., SAND).into_any_element(),
                    pretty(info.size),
                ));
            }
        }
        let tools = row()
            .absolute()
            .top_2()
            .right_2()
            .gap(px(6.))
            .when(active.is_none(), |d| {
                d.invisible().group_hover("media", |s| s.visible())
            })
            .child(self.media_controls(seq, kind, false, cx))
            .when(active.is_none(), |d| {
                d.children(self.save_button(line, card, cx))
            });
        div().mt(px(5.)).mb(px(3.)).child(frame.child(tools))
    }
}
