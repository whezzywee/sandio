use super::*;

// Invalidate only the picture on each decoded frame or pointer movement.
// The room list, call controls and stream statistics change much less often.
#[derive(Default)]
pub(super) struct Playback {
    pub frame: Option<Arc<RenderImage>>,
    pub cursor: Option<(f32, f32)>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}
impl Render for Playback {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let bounds = self.bounds.clone();
        let mut view = div().relative().size_full().overflow_hidden();
        if let Some(frame) = &self.frame {
            view = view
                .child(
                    img(frame.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
                .child(
                    canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0()
                        .size_full(),
                );
            if let (Some((x, y)), Some(b)) = (self.cursor, self.bounds.get()) {
                let size = frame.size(0);
                let (w, h) = (u32::from(size.width) as f32, u32::from(size.height) as f32);
                let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
                let scale = (bw / w).min(bh / h);
                view = view.child(
                    pointer(22.)
                        .absolute()
                        .left(px((bw - w * scale) * 0.5 + x * w * scale - 3.))
                        .top(px((bh - h * scale) * 0.5 + y * h * scale - 2.)),
                );
            }
        }
        view
    }
}

impl Room {
    pub(super) fn share_options(&self, cx: &mut Cx) -> Div {
        let (w, h) = self.source.size;
        let app = self.source.target.process().is_some();
        let size = crate::screen::fit(w.max(1) as usize, h.max(1) as usize, self.pick);
        let display = row()
            .px_3()
            .py_2()
            .gap_3()
            .rounded(px(12.))
            .bg(rgb(SIDE))
            .child(if self.menu.is_none() {
                self.source_preview(self.source.target, 176.)
            } else {
                div().w(px(176.)).h(px(99.)).rounded(px(9.)).bg(rgb(BASE))
            })
            .child(
                col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(title(self.source.title.clone(), 16.).truncate())
                    .child(text(
                        if app {
                            "Only this window. Minimizing pauses the stream."
                        } else {
                            "Everyone in the room can watch this display."
                        },
                        13.,
                        GRAY,
                    )),
            )
            .child(text("Source", 13., GRAY))
            .child(
                self.arrow("confirm-source", false, false, RAISED, cx)
                    .rounded(px(9.))
                    .w(px(34.)),
            );
        let mut choices = row().gap_2();
        for (i, p) in Preset::ALL.into_iter().enumerate() {
            let chosen = p == self.pick;
            choices = choices.child(
                col()
                    .id(("quality", i))
                    .flex_1()
                    .gap_1()
                    .p_3()
                    .border_1()
                    .rounded(px(12.))
                    .cursor_pointer()
                    .border_color(rgb(if chosen { 0x8995ff } else { LINE }))
                    .bg(rgb(if chosen { 0x2c3055 } else { BASE }))
                    .hover(|s| s.border_color(rgb(LILAC)))
                    .child(
                        row()
                            .gap_2()
                            .child(icon(
                                ["wifi", "motion", "detail"][i],
                                19.,
                                if chosen { LILAC } else { GRAY },
                            ))
                            .child(title(["Low data", "Gaming", "Fine detail"][i], 14.))
                            .child(div().flex_1())
                            .child(
                                row()
                                    .size(px(16.))
                                    .rounded_full()
                                    .justify_center()
                                    .bg(rgb(if chosen { BLUE } else { LINE }))
                                    .when(chosen, |r| r.child(icon("check", 12., INK))),
                            ),
                    )
                    .child(row().mt_2().gap_2().child(title(p.name(), 21.)).child(text(
                        format!("{} FPS", p.fps()),
                        13.,
                        LILAC,
                    )))
                    .child(text(
                        format!("GPU target  ·  {} Mbps", p.gpu_mbps()),
                        12.,
                        GRAY,
                    ))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.pick = p;
                        cx.notify()
                    })),
            );
        }
        let note = if size == self.pick.size() {
            self.pick.hint().into()
        } else {
            format!("Your source limits the output to {} × {}.", size.0, size.1)
        };
        let mut busy = false;
        let result = match &self.probe {
            Some(t) if t.at.elapsed().as_secs() < 300 => {
                if t.values.len() >= t.count {
                    let speed = t.values.values().copied().fold(f64::INFINITY, f64::min);
                    let rec = if speed * 0.75 >= 32. { "1080p" } else { "720p" };
                    format!("Slowest link ≈ {speed:.0} Mbps. Try {rec}.")
                } else if t.at.elapsed().as_secs() < 5 {
                    busy = true;
                    "Testing connections…".into()
                } else {
                    "Test timed out. Try again.".into()
                }
            }
            _ => "Bitrate adapts as you share. CPU mode needs more bandwidth.".to_owned(),
        };
        col()
            .gap_3()
            .child(display)
            .when(self.live.is_none(), |r| {
                r.child(title("Choose a preset", 14.))
                    .child(choices)
                    .child(text(note, 13., LILAC))
            })
            .when(self.live.is_some(), |r| {
                r.child(text(
                    "Viewers stay connected. Switching ends remote control.",
                    13.,
                    LILAC,
                ))
            })
            .child(div().h(px(1.)).bg(rgb(LINE)))
            .child(
                row()
                    .gap_3()
                    .child(icon("voice", 21., LILAC))
                    .child(
                        col()
                            .flex_1()
                            .child(title(
                                if app {
                                    "Share app audio"
                                } else {
                                    "Share computer audio"
                                },
                                15.,
                            ))
                            .child(text(
                                if app {
                                    "Includes other tabs and windows of this app."
                                } else {
                                    "Games, videos and notifications. Voice chat is separate."
                                },
                                13.,
                                GRAY,
                            )),
                    )
                    .child(button(
                        "audio-choice",
                        if self.share_audio { "check" } else { "" },
                        if self.share_audio { "On" } else { "Off" },
                        if self.share_audio { BLUE } else { RAISED },
                        cx,
                        |v, _, _| v.share_audio = !v.share_audio,
                    )),
            )
            .child(
                row()
                    .gap_3()
                    .child(icon("signal", 20., GREEN))
                    .child(text(result, 13., GRAY).flex_1())
                    .when(!busy, |r| {
                        r.child(button(
                            "probe",
                            "",
                            "Test speed",
                            RAISED,
                            cx,
                            Self::test_lan,
                        ))
                    }),
            )
            .child(
                row()
                    .mt_2()
                    .justify_end()
                    .gap_2()
                    .child(button(
                        "cancel-share",
                        "",
                        "Cancel",
                        RAISED,
                        cx,
                        Self::close,
                    ))
                    .child(
                        button(
                            "go-live",
                            "screen",
                            if self.live.is_some() {
                                "Switch source"
                            } else {
                                "Start sharing"
                            },
                            BLUE,
                            cx,
                            Self::start_share,
                        )
                        .h(px(42.)),
                    ),
            )
    }
    pub(super) fn waiting(&self, paused: bool) -> Div {
        col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                row()
                    .justify_center()
                    .size(px(70.))
                    .rounded_full()
                    .bg(rgb(PANEL))
                    .child(icon(if paused { "lock" } else { "screen" }, 30., LILAC)),
            )
            .child(title(
                if paused {
                    "Sharing paused"
                } else {
                    "Connecting to screen…"
                },
                20.,
            ))
            .child(text(
                if paused {
                    "The picture will return when the host is back on their desktop."
                } else {
                    "Waiting for the first frame."
                },
                14.,
                GRAY,
            ))
    }
    pub(super) fn host_bar(&self, host: &crate::screen::Host, cx: &mut Cx) -> Div {
        let stats = *host.stats.lock().unwrap();
        let paused = host.paused.load(Ordering::Acquire);
        let watching = host.viewers().len();
        let control = host.controller();
        let audio = host.audio.load(Ordering::Acquire);
        let label = if paused {
            "Sharing paused".into()
        } else if let Some(id) = control {
            format!("{} has control", self.who(id))
        } else {
            format!("{watching} watching  ·  {}", self.live_source.title)
        };
        let detail = if paused {
            "Waiting for Windows".into()
        } else if watching == 0 {
            "Press F8 to stop sharing".into()
        } else if stats.width == 0 {
            "Starting video…".into()
        } else if host.delivery_delay().is_some_and(|d| d.as_millis() > 80) {
            format!("High delay  ·  {}  ·  Adapting", cadence(stats.fps))
        } else {
            format!(
                "{}  ·  {}p  ·  {}  ·  {:.1} Mbps",
                if stats.hardware { "NVENC" } else { "CPU" },
                stats.height,
                cadence(stats.fps),
                stats.mbps
            )
        };
        row()
            .gap_2()
            .h(px(68.))
            .px_4()
            .bg(linear_gradient(
                90.,
                linear_color_stop(rgb(0x331d2b), 0.),
                linear_color_stop(rgb(0x171922), 1.),
            ))
            .border_b_1()
            .border_color(rgb(0x432834))
            .child(if paused || self.config.reduce_motion {
                badge(if paused { "PAUSED" } else { "LIVE" }, paused).into_any_element()
            } else {
                badge("LIVE", false)
                    .with_animation(
                        "sharing-pulse",
                        Animation::new(Duration::from_millis(2200))
                            .repeat()
                            .with_max_fps(12.),
                        |d, t| d.opacity(0.84 + 0.16 * (t * std::f32::consts::TAU).cos()),
                    )
                    .into_any_element()
            })
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(title(label, 14.).truncate())
                    .child(text(detail, 12., GRAY).truncate()),
            )
            .child(
                button(
                    "stream-stats",
                    "signal",
                    "Stats",
                    0x293143,
                    cx,
                    Self::show_stats,
                )
                .px_2(),
            )
            .child(
                button(
                    "audio-host",
                    if audio { "voice" } else { "silent" },
                    if audio { "Audio on" } else { "Audio off" },
                    if audio { 0x25394a } else { RAISED },
                    cx,
                    |v, _, _| {
                        if let Some(h) = v.mesh.host() {
                            v.share_audio = !h.audio.fetch_xor(true, Ordering::AcqRel);
                        }
                    },
                )
                .px_2(),
            )
            .when(
                watching > 0 && !paused && host.target() == crate::sources::Target::Primary,
                |r| {
                    r.child(
                        button(
                            "grant",
                            "mouse",
                            if control.is_some() {
                                "Revoke control"
                            } else {
                                "Give control"
                            },
                            RAISED,
                            cx,
                            |v, w, cx| {
                                if v.mesh.host().is_some_and(|h| h.controller().is_some()) {
                                    v.mesh.grant(None)
                                } else {
                                    v.show(Panel::Control, w, cx)
                                }
                            },
                        )
                        .px_2(),
                    )
                },
            )
            .child(
                button(
                    "stop",
                    "stop",
                    "Stop sharing",
                    0xb7354b,
                    cx,
                    Self::stop_share,
                )
                .px_2()
                .rounded_r_none(),
            )
            .child(
                self.arrow("live-sources", false, false, 0xb7354b, cx)
                    .ml(px(-8.)),
            )
    }
    pub(super) fn video(&self, cx: &mut Cx) -> Div {
        let stats = *self.mesh.picture().stats.lock().unwrap();
        let name = self.who(self.watch.unwrap_or_default());
        let detail = if self.paused {
            "Waiting for host".into()
        } else if self.frame.is_none() {
            "Connecting…".into()
        } else if stats.width == 0 {
            "Receiving video".into()
        } else {
            format!(
                "{}p  ·  {}  ·  {:.1} Mbps  ·  {}",
                stats.height,
                cadence(stats.fps),
                stats.mbps,
                if self.mesh.picture().gpu_decode.load(Ordering::Acquire) {
                    "GPU · H.264"
                } else if stats.hardware {
                    "CPU · H.264"
                } else {
                    "JPEG"
                }
            )
        };
        let bar = row()
            .h(px(64.))
            .flex_none()
            .px_4()
            .gap_2()
            .bg(rgb(SIDE))
            .child(self.avatar(self.watch, &name, 38., self.talking.contains(&self.watch)))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .child(badge(
                                if self.paused { "PAUSED" } else { "LIVE" },
                                self.paused,
                            ))
                            .child(title(format!("{name}’s screen"), 15.).min_w_0().truncate()),
                    )
                    .child(text(detail, 12., GRAY).truncate()),
            )
            .child(
                row()
                    .gap_1()
                    .px_2()
                    .child(icon(
                        if self.control { "mouse" } else { "lock" },
                        15.,
                        if self.control { GREEN } else { GRAY },
                    ))
                    .child(text(
                        if self.control {
                            "You have control"
                        } else {
                            "View only"
                        },
                        13.,
                        if self.control { GREEN } else { GRAY },
                    )),
            )
            .child(self.chat_button(cx))
            .child(button("viewer-pip", "pop", "PiP", RAISED, cx, Self::pop_out).px_2())
            .child(button(
                "zoom",
                if self.expanded { "shrink" } else { "expand" },
                if self.expanded { "Restore" } else { "Expand" },
                RAISED,
                cx,
                |v, _, _| v.expanded = !v.expanded,
            ));
        col()
            .flex_1()
            .min_h_0()
            .bg(rgb(0x06070b))
            .child(bar)
            .child(self.screen_picture(cx))
            .child(self.stage_controls(cx))
    }
}

fn badge(label: &'static str, paused: bool) -> Div {
    text(label, 11., INK)
        .font_weight(FontWeight::BOLD)
        .flex_none()
        .bg(rgb(if paused { RAISED } else { 0xc53651 }))
        .rounded(px(5.))
        .px_2()
        .py(px(2.))
}
fn cadence(fps: f32) -> String {
    if fps < 0.5 {
        "Still".to_owned()
    } else {
        format!("{fps:.0} FPS")
    }
}
