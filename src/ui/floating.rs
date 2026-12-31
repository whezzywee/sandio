//! Small topmost GPUI window. Shares the main decoder and call session.
use super::*;
pub(super) struct Mini {
    room: WeakEntity<Room>,
    main: WindowHandle<Room>,
    pip: bool,
    open: Rc<Cell<bool>>,
}
impl Drop for Mini {
    fn drop(&mut self) {
        self.open.set(false);
    }
}

impl Room {
    pub(super) fn pop_out(&mut self, w: &mut Window, cx: &mut Cx) {
        let pip = self.viewing;
        if self.floating.replace(true) {
            for handle in cx
                .windows()
                .into_iter()
                .filter_map(|h| h.downcast::<Mini>())
            {
                let _ = handle.update(cx, move |m, win, cx| {
                    m.pip = pip;
                    win.resize(dimensions(pip));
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
        let size = dimensions(pip);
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
                    }
                })
            },
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |v, cx| {
                if result.is_err() {
                    v.floating.set(false);
                    v.notify("Couldn’t open the mini window.", cx);
                }
            });
        })
        .detach();
        if pip {
            self.chat(w, cx);
        }
    }
}
fn dimensions(pip: bool) -> Size<Pixels> {
    size(px(416.), px(if pip { 326. } else { 92. }))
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
        color: u32,
    ) -> Stateful<Div> {
        let main = self.main;
        row()
            .id(("mini-action", act as usize))
            .h(px(34.))
            .gap(px(6.))
            .px_3()
            .rounded_full()
            .bg(rgb(color))
            .hover(move |s| s.bg(rgb(color).blend(rgba(0xffffff20))))
            .cursor_pointer()
            .justify_center()
            .child(icon(sym, 15., INK))
            .when(!label.is_empty(), |r| r.child(text(label, 12., INK)))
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
        let muted = r.muted || r.deaf;
        let speaker = r
            .members
            .values()
            .find(|m| m.voice && r.same_voice(m.id) && !m.muted && r.talking.contains(&Some(m.id)));
        let title = if self.pip {
            format!("{}’s screen", r.who(r.watch.unwrap()))
        } else if let Some(m) = speaker {
            format!("{} is speaking", m.name)
        } else if r.live.is_some() {
            "Sharing screen  ·  F8 to stop".into()
        } else {
            format!("Room call   ·   {}", r.voice_time())
        };
        let top = row()
            .h(px(40.))
            .flex_none()
            .px_2()
            .gap_2()
            .child(
                row()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .gap_2()
                    .window_control_area(WindowControlArea::Drag)
                    .child(icon(if self.pip { "screen" } else { "signal" }, 17., GREEN))
                    .child(text(title, 13., INK).truncate()),
            )
            .child(self.control(cx, Action::Return, "expand", "Open", SIDE))
            .child(self.control(cx, Action::Close, "close", "", SIDE));
        let mut bottom = row().justify_center().gap_2().h(px(50.)).flex_none();
        if r.joined {
            bottom = bottom
                .child(self.control(
                    cx,
                    Action::Mic,
                    if muted { "mute" } else { "mic" },
                    if self.pip {
                        ""
                    } else if muted {
                        "Unmute"
                    } else {
                        "Mute"
                    },
                    if muted { MUTED } else { RAISED },
                ))
                .child(self.control(
                    cx,
                    Action::Deaf,
                    if r.deaf { "deaf" } else { "headphones" },
                    if self.pip {
                        ""
                    } else if r.deaf {
                        "Listen"
                    } else {
                        "Deafen"
                    },
                    if r.deaf { RED } else { RAISED },
                ))
                .child(self.control(cx, Action::Leave, "hangup", "Leave", RED));
        }
        if self.pip {
            bottom = bottom
                .child(self.control(
                    cx,
                    Action::Sound,
                    if r.stream_muted { "silent" } else { "voice" },
                    if r.stream_muted {
                        "Sound on"
                    } else {
                        "Sound off"
                    },
                    RAISED,
                ))
                .child(self.control(cx, Action::Stop, "stop", "Stop", MUTED));
        } else if r.live.is_some() {
            bottom = bottom.child(self.control(cx, Action::End, "stop", "Stop sharing", MUTED));
        }
        col()
            .size_full()
            .bg(rgb(SIDE))
            .font_family("Segoe UI")
            .border_1()
            .border_color(rgb(LINE))
            .child(top)
            .when(self.pip, |d| {
                d.child(
                    row()
                        .flex_1()
                        .min_h_0()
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
            .child(bottom)
    }
}
