use super::*;

// Invalidate only the picture on each decoded frame or pointer movement.
// The room list, call controls and stream statistics change much less often.
#[derive(Default)]
pub(super) struct Playback {
    pub frame: Option<Arc<RenderImage>>,
    pub cursor: Option<(f32, f32)>,
    pub radius: Pixels,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}
/// The complete picture, as large as fits. An `img` would insist on its own shape
/// and lose its lower edge in a wide, low space.
pub(super) fn whole(frame: Arc<RenderImage>, radius: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, w, _| {
            let area = ObjectFit::Contain.get_bounds(b, frame.size(0));
            let _ = w.paint_image(area, area, Corners::all(radius), frame.clone(), 0, false);
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}
impl Render for Playback {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let bounds = self.bounds.clone();
        let mut view = div().relative().size_full().overflow_hidden();
        if let Some(frame) = &self.frame {
            view = view.child(whole(frame.clone(), self.radius)).child(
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
        } else {
            format!(
                "{}  ·  {}p  ·  {}  ·  {:.1} Mbps  ·  {}",
                if stats.hardware { "NVENC" } else { "CPU" },
                stats.height,
                cadence(stats.fps),
                stats.mbps,
                match host.delivery_delay() {
                    Some(d) => format!("{} ms", d.as_millis()),
                    None => "still picture".into(),
                }
            )
        };
        let quiet = |b: Stateful<Div>| b.h(px(34.)).rounded_full();
        row()
            .mx_3()
            .mt_3()
            .gap_2()
            .p_2()
            .pl_3()
            .flex_none()
            .rounded(px(16.))
            .bg(rgb(ACCENT).opacity(0.1))
            .border_1()
            .border_color(rgb(ACCENT).opacity(0.28))
            .child(badge(if paused { "PAUSED" } else { "LIVE" }, paused))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .child(title(label, 14.).truncate())
                    .child(text(detail, 12., GRAY).truncate()),
            )
            .child(round(
                "audio-host",
                if audio { "voice" } else { "silent" },
                if audio {
                    "Stop sharing sound"
                } else {
                    "Share sound"
                },
                34.,
                if audio { (PANEL, INK) } else { (MUTED, ROSE) },
                cx,
                |v, _, _| {
                    if let Some(h) = v.mesh.host() {
                        v.share_audio = !h.audio.fetch_xor(true, Ordering::AcqRel);
                    }
                },
            ))
            .when(
                watching > 0 && !paused && host.target() == crate::sources::Target::Primary,
                |r| {
                    r.child(quiet(button(
                        "grant",
                        "mouse",
                        if control.is_some() {
                            "Take back control"
                        } else {
                            "Give control"
                        },
                        if control.is_some() { ACCENT } else { PANEL },
                        cx,
                        |v, w, cx| {
                            if v.mesh.host().is_some_and(|h| h.controller().is_some()) {
                                v.mesh.grant(None)
                            } else {
                                v.show(Panel::Control, w, cx)
                            }
                        },
                    )))
                },
            )
            .child(
                row()
                    .id("live-quality")
                    .h(px(34.))
                    .px_3()
                    .gap_2()
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(PANEL))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(RAISED)))
                    .child(icon("gear", 16., SAND))
                    .child(title(
                        format!("{} {}", self.pick.preset.name(), self.pick.fps),
                        13.,
                    ))
                    .on_click(cx.listener(|v, e: &ClickEvent, w, cx| {
                        v.open_items(menus::Items::Quality, e.position(), w, cx)
                    })),
            )
            .child(quiet(button(
                "live-sources",
                "pop",
                "Switch",
                PANEL,
                cx,
                |v, w, cx| v.show(Panel::Share, w, cx),
            )))
            .child(quiet(button(
                "stop",
                "stop",
                "Stop",
                RED,
                cx,
                Self::stop_share,
            )))
    }
    pub(super) fn waiting(&self, paused: bool) -> Div {
        let name = self
            .watch
            .map_or("their".into(), |id| format!("{}’s", self.who(id)));
        let middle = badge_icon(if paused { "lock" } else { "screen" }, 76., SAND);
        col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .child(if paused {
                middle.into_any_element()
            } else {
                waves("watch-waves", 190., 76., ACCENT, middle).into_any_element()
            })
            .child(title(
                if paused {
                    "Sharing is paused".into()
                } else {
                    format!("Connecting to {name} screen…")
                },
                20.,
            ))
            .child(text(
                if paused {
                    "The picture comes back as soon as they continue."
                } else {
                    "The picture usually starts within a few seconds."
                },
                14.,
                GRAY,
            ))
    }
    pub(super) fn video(&self, cx: &mut Cx) -> Div {
        let stats = *self.mesh.picture().stats.lock().unwrap();
        let name = self.who(self.watch.unwrap_or_default());
        let detail = if self.paused {
            "Paused by them".into()
        } else if self.frame.is_none() {
            "Connecting…".into()
        } else if stats.width == 0 {
            "Receiving video".into()
        } else {
            format!(
                "{} × {} · {} · {:.1} Mbps · {}",
                stats.width,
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
            .h(px(58.))
            .flex_none()
            .pl_4()
            .pr_3()
            .gap(px(8.))
            .child(self.avatar(self.watch, &name, 34., self.talking.contains(&self.watch)))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .child(
                        row()
                            .gap_2()
                            .child(title(format!("{name}’s screen"), 15.).min_w_0().truncate())
                            .child(badge(
                                if self.paused { "PAUSED" } else { "LIVE" },
                                self.paused,
                            ))
                            .when(self.control, |d| d.child(chip("You have control", GREEN))),
                    )
                    .child(text(detail, 12., GRAY).truncate()),
            )
            .child(round(
                "viewer-pip",
                "pop",
                "Small window",
                36.,
                (PANEL, INK),
                cx,
                Self::pop_out,
            ))
            .child(round(
                "zoom",
                if self.expanded { "shrink" } else { "expand" },
                if self.expanded {
                    "Show the panels"
                } else {
                    "Fill the window"
                },
                36.,
                (PANEL, INK),
                cx,
                |v, _, _| v.expanded = !v.expanded,
            ))
            .child(self.chat_button(cx))
            .child(round(
                "viewer-min",
                "down",
                "Keep watching later, go to chat",
                36.,
                (PANEL, INK),
                cx,
                Self::chat,
            ));
        col()
            .flex_1()
            .min_h_0()
            .child(bar)
            .child(self.screen_picture(cx))
            .child(div().h_3().flex_none())
            .child(self.stage_controls(cx))
    }
}

pub(super) fn badge(label: &'static str, paused: bool) -> Div {
    text(label, 11., INK)
        .font_weight(FontWeight::BOLD)
        .flex_none()
        .bg(rgb(if paused { RAISED } else { RED }))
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
