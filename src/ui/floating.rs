//! Small window over a game: the call with its faces, or the stream. Shares the main
//! decoder and call session.
use super::*;

pub(super) struct Mini {
    room: WeakEntity<Room>,
    main: WindowHandle<Room>,
    pip: bool,
    lines: usize,
    open: Rc<Cell<bool>>,
}
impl Drop for Mini {
    fn drop(&mut self) {
        self.open.set(false);
    }
}
const ROW: usize = 6;
/// A few people fit in one row. The window grows by a row when more join.
fn dimensions(pip: bool, lines: usize) -> Size<Pixels> {
    if pip {
        size(px(430.), px(300.))
    } else {
        size(px(330.), px(96. + 62. * lines as f32))
    }
}
impl Room {
    /// Everyone in the call with this PC first, and whether they are muted.
    fn faces_here(&self) -> Vec<(Option<PeerId>, String, bool)> {
        let mut all = vec![];
        if self.joined {
            all.push((None, self.config.name.clone(), self.muted || self.deaf))
        }
        let here = self.members.values().filter(|m| m.voice && self.same_voice(m.id));
        all.extend(here.map(|m| (Some(m.id), m.name.clone(), m.muted)));
        all
    }
    pub(super) fn pop_out(&mut self, w: &mut Window, cx: &mut Cx) {
        let pip = self.viewing;
        let lines = self.faces_here().len().div_ceil(ROW).clamp(1, 3);
        if self.floating.replace(true) {
            for handle in cx
                .windows()
                .into_iter()
                .filter_map(|h| h.downcast::<Mini>())
            {
                let _ = handle.update(cx, move |m, win, cx| {
                    m.pip = pip;
                    win.resize(dimensions(pip, lines));
                    win.activate_window();
                    cx.notify();
                });
            }
            if pip {
                self.chat(w, cx);
            }
            return;
        }
        let Some(main) = w.window_handle().downcast::<Room>() else {
            self.floating.set(false);
            return;
        };
        let room = cx.entity();
        let open = self.floating.clone();
        let size = dimensions(pip, lines);
        let mut bounds = Bounds::centered(None, size, cx);
        if let Some(display) = w.display(cx) {
            let area = display.bounds();
            bounds.origin = point(area.right() - size.width - px(26.), area.top() + px(50.));
        }
        let task = cx.open_window(
            WindowOptions {
                kind: WindowKind::PopUp,
                focus: false,
                titlebar: Some(TitlebarOptions {
                    title: Some("Sandio mini".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                inactive_frame_interval: None,
                is_minimizable: false,
                is_resizable: false,
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|cx| {
                    cx.observe(&room, |_, _, cx| cx.notify()).detach();
                    Mini {
                        room: room.downgrade(),
                        main,
                        open,
                        pip,
                        lines,
                    }
                })
            },
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Ok(handle) = &result {
                // Windows gives a window of this kind a size of its own when it opens.
                let _ = handle.update(cx, |_, win, _| win.resize(size));
            }
            let _ = this.update(cx, |v, cx| {
                if result.is_err() {
                    v.floating.set(false);
                    v.notify("Couldn’t open the small window.", cx);
                }
            });
        })
        .detach();
        if pip {
            self.chat(w, cx);
        }
    }
}
#[derive(Clone, Copy)]
enum Action {
    Mic,
    Deaf,
    Leave,
    Sound,
    Stop,
    Return,
    Close,
    End,
}
impl Mini {
    fn control(
        &self,
        cx: &Context<Self>,
        act: Action,
        sym: &str,
        label: &'static str,
        (fill, ink): (u32, u32),
        n: f32,
    ) -> Stateful<Div> {
        let main = self.main;
        row()
            .id(("mini-action", act as usize))
            .size(px(n))
            .flex_none()
            .justify_center()
            .rounded_full()
            .bg(rgb(fill))
            .hover(move |s| s.bg(rgb(fill).blend(rgba(0xffffff20))))
            .cursor_pointer()
            .tooltip(tip(label))
            .child(icon(sym, n * 0.48, ink))
            .on_click(cx.listener(move |_, _, w, cx| {
                if matches!(act, Action::Close | Action::Return) {
                    w.remove_window();
                }
                if matches!(act, Action::Close) {
                    return;
                }
                cx.defer(move |cx| {
                    let _ = main.update(cx, move |v, w, cx| {
                        match act {
                            Action::Mic if v.joined => v.toggle_mic(w, cx),
                            Action::Deaf if v.joined => v.deafen(w, cx),
                            Action::Leave if v.joined => v.toggle_voice(w, cx),
                            Action::Sound if v.watch.is_some() => v.mute_stream(w, cx),
                            Action::Stop => v.stop_watch(w, cx),
                            Action::End => v.stop_share(w, cx),
                            Action::Return => {
                                w.activate_window();
                                v.return_to_call(w, cx);
                                if let Some(id) = v.watch {
                                    v.start_watch(id, w, cx)
                                } else if v.joined {
                                    v.collapsed = false;
                                    v.neutral.focus(w, cx);
                                }
                            }
                            _ => {}
                        }
                        cx.notify()
                    });
                });
            }))
    }
}
impl Render for Mini {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(entity) = self.room.upgrade() else {
            w.remove_window();
            return col();
        };
        let r = entity.read(cx);
        if (self.pip && (r.watch.is_none() || r.viewing))
            || (!self.pip && !r.joined && r.live.is_none())
        {
            w.remove_window();
            return col();
        }
        let faces = r.faces_here();
        let lines = faces.len().div_ceil(ROW).clamp(1, 3);
        if !self.pip && lines != self.lines {
            self.lines = lines;
            let size = dimensions(false, lines);
            w.on_next_frame(move |w, _| w.resize(size));
        }
        let plain = (RAISED, INK);
        let off = (MUTED, ROSE);
        let muted = r.muted || r.deaf;
        let heading = if self.pip {
            format!("{}’s screen", r.who(r.watch.unwrap_or_default()))
        } else {
            r.voice_choice()
                .filter(|_| r.joined)
                .map_or("Sharing your screen".into(), |c| c.name.clone())
        };
        let top = row()
            .h(px(44.))
            .flex_none()
            .pl_3()
            .pr_2()
            .gap(px(6.))
            .child(
                row()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .gap_2()
                    .window_control_area(WindowControlArea::Drag)
                    .child(icon(if self.pip { "screen" } else { "voice" }, 16., GREEN))
                    .child(title(heading, 13.5).min_w_0().truncate())
                    .when(r.joined, |d| d.child(text(r.voice_time(), 12.5, GRAY)))
                    .when(r.live.is_some(), |d| d.child(stage::badge("LIVE", false))),
            )
            .child(self.control(cx, Action::Return, "expand", "Open Sandio", (SIDE, GRAY), 28.))
            .child(self.control(cx, Action::Close, "close", "Hide", (SIDE, GRAY), 28.));
        let mut bottom = row().justify_center().gap(px(10.)).h(px(52.)).pb_2().flex_none();
        if r.joined {
            bottom = bottom
                .child(self.control(
                    cx,
                    Action::Mic,
                    if muted { "mute" } else { "mic" },
                    if muted { "Unmute" } else { "Mute" },
                    if muted { off } else { plain },
                    38.,
                ))
                .child(self.control(
                    cx,
                    Action::Deaf,
                    if r.deaf { "deaf" } else { "headphones" },
                    if r.deaf { "Listen again" } else { "Deafen" },
                    if r.deaf { off } else { plain },
                    38.,
                ));
        }
        if self.pip {
            let on = !r.stream_muted;
            bottom = bottom
                .child(self.control(
                    cx,
                    Action::Sound,
                    if on { "voice" } else { "silent" },
                    if on { "Turn its sound off" } else { "Turn its sound on" },
                    if on { plain } else { off },
                    38.,
                ))
                .child(self.control(cx, Action::Stop, "stop", "Stop watching", plain, 38.));
        } else if r.live.is_some() {
            bottom = bottom.child(self.control(cx, Action::End, "stop", "Stop sharing", off, 38.));
        }
        if r.joined {
            bottom = bottom.child(self.control(
                cx,
                Action::Leave,
                "hangup",
                "Leave",
                (RED, 0xffffff),
                38.,
            ));
        }
        let mut people = row().flex_wrap().justify_center().gap(px(6.)).px_3();
        for (id, name, silent) in faces.into_iter().take(ROW * 3) {
            let talking = r.talking.contains(&id) && !silent;
            people = people.child(
                div()
                    .id(("mini-face", id.unwrap_or_default() as usize))
                    .relative()
                    .p(px(4.))
                    .tooltip(tip(name.clone()))
                    .child(r.avatar(id, &name, 42., talking))
                    .when(silent, |d| {
                        d.child(
                            row()
                                .absolute()
                                .right_0()
                                .bottom_0()
                                .size(px(19.))
                                .justify_center()
                                .rounded_full()
                                .bg(rgb(SIDE))
                                .child(icon("mute", 12., ROSE)),
                        )
                    }),
            )
        }
        col()
            .size_full()
            .bg(rgb(SIDE))
            .font_family("Segoe UI")
            .text_color(rgb(INK))
            .border_1()
            .border_color(rgb(LINE))
            .child(top)
            .when(self.pip, |d| {
                d.child(
                    row()
                        .flex_1()
                        .min_h_0()
                        .mb_2()
                        .justify_center()
                        .bg(rgb(0x040507))
                        .when(r.frame.is_some() && !r.paused, |v| {
                            v.child(r.playback.clone())
                        })
                        .when(r.frame.is_none() || r.paused, |v| {
                            v.child(text(
                                if r.paused {
                                    "Sharing paused"
                                } else {
                                    "Connecting to the picture…"
                                },
                                14.,
                                GRAY,
                            ))
                        }),
                )
            })
            .when(!self.pip, |d| {
                d.child(row().flex_1().min_h_0().justify_center().child(people))
            })
            .child(bottom)
    }
}
