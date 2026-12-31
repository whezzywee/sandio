use super::*;
use crate::attachment::{Info, Kind, Local, Player, Post, Source};

pub(super) struct Card {
    pub post: Post,
    poster: Option<Arc<Image>>,
}
impl Card {
    pub fn new(info: Info, local: Option<Arc<Local>>) -> Self {
        let poster = info
            .thumbnail()
            .map(|b| Arc::new(Image::from_bytes(ImageFormat::Jpeg, b)));
        Self {
            post: Post { info, local },
            poster,
        }
    }
}
pub(super) struct Active {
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
        let generation = self.mesh.generation();
        self.preparing = true;
        cx.spawn(async move |this, cx| {
            let path2 = path.clone();
            let file = cx
                .background_executor()
                .spawn(async move { Local::open(path2) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.preparing = false;
                if generation != v.mesh.generation() {
                    return;
                }
                let sent = match file {
                    Ok(file) => v.enqueue(key.clone(), body.clone(), Some(file), cx),
                    // Not a picture or clip Sandio can preview. Offer it as a file.
                    Err(_) => {
                        v.mesh.send_file(path.clone()) > 0
                            && (body.is_empty() || v.enqueue(key.clone(), body.clone(), None, cx))
                    }
                };
                if !sent && v.channel.as_ref() == Some(&key) {
                    v.attachment.get_or_insert(path);
                    if !body.is_empty() && v.composer.read(cx).content.is_empty() {
                        v.composer = input::new(cx, "Message this channel", &body);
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
    fn open_media(&mut self, seq: usize, save: bool, cx: &mut Cx) {
        let Some(line) = self.lines().iter().find(|l| l.seq == seq) else {
            return;
        };
        let Some(card) = &line.media else { return };
        let session = Arc::new(Player::default());
        let src = Source::new(
            self.mesh.clone(),
            line.author,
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
        let wide = self
            .playing
            .as_ref()
            .is_some_and(|p| p.seq == seq && p.wide);
        self.stop_media(cx);
        if seq == self.seq {
            self.scroll.scroll_to_bottom();
        } else if let Some(i) = self.lines().iter().position(|l| l.seq == seq) {
            self.scroll.scroll_to_item(i);
        }
        let view = cx.new(|_| stage::Playback::default());
        self.playing = Some(Active {
            seq,
            wide,
            session: session.clone(),
            view,
            ready: false,
            finished: false,
        });
        let (tx, rx) = async_channel::bounded(2);
        let handle = std::thread::spawn(move || src.play(tx));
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
            let result = cx
                .background_executor()
                .spawn(async move { handle.join().is_ok_and(|r| r.is_ok()) })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Some(p) = v
                    .playing
                    .as_mut()
                    .filter(|p| Arc::ptr_eq(&p.session, &session))
                else {
                    return;
                };
                if result && p.ready {
                    p.finished = true;
                    session.sound.stop();
                } else {
                    v.stop_media(cx);
                    v.notify(
                        "Can’t open this. The sender may be offline or no longer have the file.",
                        cx,
                    );
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(super) fn lightbox(&self, cx: &mut Cx) -> Div {
        let mut frame = div()
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_center()
            .p_6()
            .bg(rgba(0x06070bef));
        if let Some(active) = self.playing.as_ref()
            && let Some(line) = self.lines().iter().find(|l| l.seq == active.seq)
            && let Some(card) = &line.media
        {
            frame =
                frame.child(self.enter_panel("lightbox", self.media_card(line, card, true, cx)));
        }
        frame
    }
    pub(super) fn media_card(&self, line: &Message, card: &Card, wide: bool, cx: &mut Cx) -> Div {
        let seq = line.seq;
        let info = &card.post.info;
        let kind = info.kind();
        let (tag, action) = match kind {
            Kind::Video => ("VIDEO", "Play"),
            Kind::Gif => ("GIF", "Play GIF"),
            Kind::Image => ("IMAGE", "Open"),
        };
        let active = self
            .playing
            .as_ref()
            .filter(|p| p.seq == seq && p.wide == wide);
        // The log keeps the thumbnail. The file itself stays on the author's PC.
        let online = card.post.local.is_some()
            || line.author.is_some_and(|id| self.members.contains_key(&id));
        let saving = self.saving.as_ref().is_some_and(|(s, _)| *s == seq);
        let mut bar = row()
            .gap_2()
            .px_3()
            .h(px(47.))
            .child(text(pretty(info.size), 12., GRAY).flex_1());
        if let Some(p) = active {
            if p.ready {
                bar = bar.child(
                    button(
                        ("zoom-media", seq),
                        "expand",
                        if wide { "Back to chat" } else { "" },
                        RAISED,
                        cx,
                        |v, _, cx| {
                            if let Some(active) = v.playing.as_mut() {
                                active.wide = !active.wide;
                                if active.seq == v.seq {
                                    v.scroll.scroll_to_bottom();
                                }
                                cx.notify()
                            }
                        },
                    )
                    .px_2()
                    .h(px(29.)),
                );
            }
            if kind != Kind::Image && p.ready {
                let paused = p.session.paused.load(Ordering::Relaxed);
                bar = bar.child(
                    button(
                        ("play-state", seq),
                        "",
                        if p.finished {
                            "Replay"
                        } else if paused {
                            "Resume"
                        } else {
                            "Pause"
                        },
                        RAISED,
                        cx,
                        move |v, _, cx| {
                            if let Some(a) = &v.playing {
                                if a.finished {
                                    v.open_media(seq, false, cx)
                                } else {
                                    a.session.paused.fetch_xor(true, Ordering::AcqRel);
                                }
                            }
                        },
                    )
                    .px_2()
                    .h(px(29.)),
                );
                if kind == Kind::Video && !p.finished {
                    let muted = p.session.muted.load(Ordering::Relaxed);
                    bar = bar.child(
                        button(
                            ("clip-audio", seq),
                            if muted { "silent" } else { "voice" },
                            "",
                            RAISED,
                            cx,
                            move |v, _, _| {
                                if let Some(a) = &v.playing {
                                    a.session.muted.store(!muted, Ordering::Release);
                                    a.session.sound.mute(!muted);
                                }
                            },
                        )
                        .h(px(29.)),
                    );
                }
            }
            bar = bar.child(
                button(("close-media", seq), "close", "", RAISED, cx, |v, _, cx| {
                    v.stop_media(cx)
                })
                .h(px(29.)),
            );
        }
        if line.author.is_some() && (online || saving) {
            bar = bar.child(
                button(
                    ("save-media", seq),
                    if saving { "stop" } else { "download" },
                    if saving { "Cancel" } else { "Save" },
                    RAISED,
                    cx,
                    move |v, _, cx| v.open_media(seq, true, cx),
                )
                .px_2()
                .h(px(29.)),
            );
        }
        let mut preview = row()
            .id(("media-art", seq))
            .relative()
            .justify_center()
            .when(wide, |d| d.flex_1().min_h_0())
            .when(!wide, |d| {
                d.h(px(if active.is_some() { 190. } else { 158. }))
            })
            .overflow_hidden()
            .bg(rgb(0x0d0f17));
        if let Some(p) = active {
            preview = if p.ready {
                preview.child(
                    self.enter_panel(("loaded", seq), div().size_full().child(p.view.clone())),
                )
            } else {
                preview.child(
                    row()
                        .gap_2()
                        .when(!self.config.reduce_motion, |d| d.child(equalizer(seq)))
                        .child(text("Opening…", 14., LILAC)),
                )
            };
        } else {
            if let Some(thumb) = &card.poster {
                preview = preview.child(
                    img(thumb.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                );
            }
            if online {
                preview = preview
                    .cursor_pointer()
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.open_media(seq, false, cx);
                        cx.notify()
                    }))
            }
            preview = preview.child(
                row()
                    .absolute()
                    .bg(rgba(0x121423e0))
                    .rounded_full()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .child(icon(
                        if kind == Kind::Image {
                            "expand"
                        } else {
                            "play"
                        },
                        16.,
                        INK,
                    ))
                    .child(title(
                        if online {
                            action
                        } else if line.author.is_none() {
                            "No longer shared"
                        } else {
                            "Sender offline"
                        },
                        14.,
                    )),
            );
        }
        col()
            .w_full()
            .when(wide, |d| d.h_full().max_w(px(1400.)))
            .when(!wide, |d| {
                d.max_w(px(if active.is_some() { 430. } else { 344. }))
            })
            .rounded(px(14.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .child(
                row()
                    .px_3()
                    .h(px(34.))
                    .gap_2()
                    .child(text(tag, 11., LILAC).font_weight(FontWeight::BOLD))
                    .child(title(info.name.clone(), 13.).flex_1().min_w_0().truncate()),
            )
            .child(
                div()
                    .id(("post", seq))
                    .flex()
                    .flex_col()
                    .when(wide, |d| d.flex_1().min_h_0())
                    .child(preview)
                    .child(bar.flex_none()),
            )
    }
}
