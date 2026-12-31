use super::*;
use crate::spatial::{Mode, Spatial};

fn action(
    id: &'static str,
    sym: &str,
    name: &'static str,
    bg: u32,
    cx: &mut Cx,
    f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    col()
        .id(id)
        .items_center()
        .justify_center()
        .gap_1()
        .h(px(58.))
        .px_2()
        .min_w(px(74.))
        .rounded(px(13.))
        .bg(rgb(bg))
        .hover(move |s| s.bg(rgb(bg).blend(rgba(0xffffff19))))
        .cursor_pointer()
        .relative()
        .active(|s| s.top(px(2.)).opacity(0.84))
        .child(icon(sym, 20., INK))
        .child(text(name, 12., INK).font_weight(FontWeight::SEMIBOLD))
        .on_click(cx.listener(move |v, _, w, cx| {
            f(v, w, cx);
            cx.notify()
        }))
}
fn hit_area(rect: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(move |bounds, _, _| rect.set(Some(bounds)), |_, _, _, _| {})
        .absolute()
        .inset_0()
        .size_full()
}
fn local(p: Point<Pixels>, bounds: Bounds<Pixels>) -> (f32, f32) {
    (
        f32::from(p.x - bounds.left()) / f32::from(bounds.size.width).max(1.),
        f32::from(p.y - bounds.top()) / f32::from(bounds.size.height).max(1.),
    )
}
impl Room {
    fn speakers(&self) -> Vec<PeerId> {
        self.members
            .iter()
            .filter(|(id, m)| m.voice && self.same_voice(**id))
            .map(|(id, _)| *id)
            .collect()
    }
    pub(super) fn sync_positions(&self) {
        self.mesh.place(&self.config.spatial, &self.speakers())
    }
    pub(super) fn on_stage(&self) -> bool {
        self.viewing || (self.joined && !self.collapsed)
    }
    pub(super) fn chat(&mut self, w: &mut Window, cx: &mut Cx) {
        self.viewing = false;
        self.expanded = false;
        self.collapsed = true;
        self.unread = 0;
        self.close(w, cx)
    }
    pub(super) fn chat_button(&self, cx: &mut Cx) -> Stateful<Div> {
        let label = if self.unread > 0 {
            format!("Chat ({})", self.unread)
        } else if !self.transfers.is_empty() {
            "Chat · Files".into()
        } else {
            "Chat".into()
        };
        button(
            "to-chat",
            "chat",
            &label,
            if self.unread > 0 { BLUE } else { RAISED },
            cx,
            Self::chat,
        )
    }
    pub(super) fn voice_time(&self) -> String {
        let secs = self.call_since.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
    pub(super) fn deafen(&mut self, _: &mut Window, _: &mut Cx) {
        self.deaf = !self.deaf;
        self.mesh.deafen(self.deaf);
        if self.deaf {
            self.talking.remove(&None);
        }
    }
    pub(super) fn voice_dock(&self, cx: &mut Cx) -> Div {
        let muted = self.muted || self.deaf;
        col()
            .gap_2()
            .p_2()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(0x28443e))
            .bg(linear_gradient(
                110.,
                linear_color_stop(rgb(0x16332e), 0.),
                linear_color_stop(rgb(0x161f26), 1.),
            ))
            .child(
                row()
                    .gap_2()
                    .px_1()
                    .py_1()
                    .child(icon("signal", 17., GREEN))
                    .child(
                        text(
                            if self.deaf {
                                "Deafened"
                            } else if muted {
                                "Mic muted"
                            } else {
                                "Voice connected"
                            },
                            14.,
                            if muted { 0xffa0a8 } else { GREEN },
                        )
                        .flex_1(),
                    )
                    .child(text(self.voice_time(), 12., GRAY)),
            )
            .child(
                row()
                    .gap_1()
                    .child(
                        button(
                            "mic",
                            if muted { "mute" } else { "mic" },
                            if muted { "Unmute" } else { "Mute" },
                            if muted { 0x743242 } else { RAISED },
                            cx,
                            Self::toggle_mic,
                        )
                        .flex_1()
                        .px_1()
                        .rounded_r_none(),
                    )
                    .child(
                        self.arrow(
                            "mic-devices",
                            true,
                            false,
                            if muted { 0x743242 } else { RAISED },
                            cx,
                        )
                        .ml(px(-4.)),
                    )
                    .child(button(
                        "deaf",
                        if self.deaf { "deaf" } else { "headphones" },
                        "",
                        if self.deaf { RED } else { RAISED },
                        cx,
                        Self::deafen,
                    ))
                    .child(button("hangup", "hangup", "Leave", RED, cx, Self::toggle_voice).px_2()),
            )
    }
    pub(super) fn stage_controls(&self, cx: &mut Cx) -> Div {
        let muted = self.muted || self.deaf;
        let mut dock = row()
            .gap_2()
            .justify_center()
            .flex_none()
            .h(px(84.))
            .bg(rgb(0x101116));
        if self.joined {
            dock = dock
                .child(
                    action(
                        "stage-mic",
                        if muted { "mute" } else { "mic" },
                        if muted { "Unmute" } else { "Mute" },
                        if muted { 0x793446 } else { RAISED },
                        cx,
                        Self::toggle_mic,
                    )
                    .rounded_r_none(),
                )
                .child(
                    self.arrow(
                        "stage-devices",
                        true,
                        true,
                        if muted { 0x793446 } else { RAISED },
                        cx,
                    )
                    .ml(px(-8.)),
                )
                .child(action(
                    "stage-deaf",
                    if self.deaf { "deaf" } else { "headphones" },
                    if self.deaf { "Listen" } else { "Deafen" },
                    if self.deaf { 0x793446 } else { RAISED },
                    cx,
                    Self::deafen,
                ))
                .child(action(
                    "spatial",
                    "radar",
                    "Spatial audio",
                    if self.config.spatial.enabled {
                        0x414d9a
                    } else {
                        RAISED
                    },
                    cx,
                    |v, w, cx| v.show(Panel::Spatial, w, cx),
                ));
        } else {
            dock = dock.child(action(
                "stage-join",
                "headphones",
                "Join voice",
                BLUE,
                cx,
                Self::toggle_voice,
            ))
        }
        if self.live.is_none() {
            dock = dock
                .child(
                    action(
                        "stage-share",
                        "screen",
                        "Share screen",
                        if self.viewing { RAISED } else { BLUE },
                        cx,
                        |v, w, cx| v.show(Panel::Share, w, cx),
                    )
                    .rounded_r_none(),
                )
                .child(
                    self.arrow(
                        "stage-sources",
                        false,
                        true,
                        if self.viewing { RAISED } else { BLUE },
                        cx,
                    )
                    .ml(px(-8.)),
                );
        }
        if self.joined {
            dock = dock.child(action(
                "stage-leave",
                "hangup",
                "Leave voice",
                0xb7354b,
                cx,
                Self::toggle_voice,
            ));
        }
        if self.viewing {
            dock = dock
                .child(div().mx_1().w(px(1.)).h(px(36.)).bg(rgb(LINE)))
                .child(action(
                    "stage-stream",
                    if self.stream_muted { "silent" } else { "voice" },
                    if self.stream_muted {
                        "Unmute stream"
                    } else {
                        "Mute stream"
                    },
                    if self.stream_muted { 0x793446 } else { RAISED },
                    cx,
                    Self::mute_stream,
                ))
                .child(action(
                    "end-view",
                    "close",
                    "Stop watching",
                    0x4d2433,
                    cx,
                    Self::stop_watch,
                ));
        }
        if self.config.reduce_motion {
            dock
        } else {
            div()
                .flex_none()
                .child(self.enter_panel(("stage-controls", self.viewing as usize), dock))
        }
    }
    pub(super) fn call_stage(&self, cx: &mut Cx) -> Div {
        let mut people = vec![(None, self.config.name.clone(), self.muted || self.deaf)];
        people.extend(
            self.members
                .values()
                .filter(|m| m.voice && self.same_voice(m.id))
                .map(|m| (Some(m.id), m.name.clone(), m.muted)),
        );
        let count = people.len();
        let columns = if count > 4 { 3 } else { count.min(2) };
        let rows = count.div_ceil(columns);
        let mut grid = col().gap_3().min_h_0().flex_1().p_4().bg(rgb(0x0b0c10));
        let mut tiles = col()
            .id("voice-grid")
            .gap_3()
            .size_full()
            .overflow_y_scroll();
        for group in people.chunks(columns) {
            let mut line = row()
                .w_full()
                .gap_3()
                .min_h(px(162.))
                .flex_1()
                .justify_center();
            for (id, name, muted) in group {
                let (id, muted) = (*id, *muted);
                let active = self.talking.contains(&id) && !muted;
                let key = id.unwrap_or_default() as usize;
                let cover = self.look(id).map(|l| &l.cover);
                let live = id
                    .and_then(|n| self.members.get(&n))
                    .is_some_and(|m| m.live.is_some());
                let status = if id.is_some_and(|i| self.config.spatial.volume(i) == 0) {
                    "Muted for you"
                } else if id.is_none() && self.deaf {
                    "Deafened"
                } else if muted {
                    "Muted"
                } else if active {
                    "Speaking"
                } else {
                    "In voice"
                };
                let color = if muted {
                    0xffa9ad
                } else if active {
                    GREEN
                } else {
                    0xc5c8d8
                };
                let label = if id.is_none() {
                    format!("{name}  ·  You")
                } else {
                    name.clone()
                };
                let face = if rows == 1 { 96. } else { 64. };
                let tile = col()
                    .id(("caller", key))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .rounded(px(16.))
                    .overflow_hidden()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .border_2()
                    .border_color(rgb(if active { GREEN } else { 0x252733 }))
                    .bg(rgb(PANEL))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(self.cover(("speaker-art", key), cover)),
                    )
                    .when(active && !self.config.reduce_motion, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(rgba(0x36deb052), 0.),
                                    linear_color_stop(rgba(0x36deb000), 0.9),
                                ))
                                .with_animation(
                                    ("speaker-light", key),
                                    Animation::new(Duration::from_millis(300))
                                        .with_easing(ease_out_quint()),
                                    |l, p| l.opacity(p),
                                ),
                        )
                    })
                    .child(div().absolute().inset_0().bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x0b0c1990), 0.),
                        linear_color_stop(rgba(0x090a12ed), 1.),
                    )))
                    .child(
                        div()
                            .id(("speaker-face", key))
                            .when(id.is_some(), |d| {
                                d.cursor_pointer().on_click(cx.listener(move |v, _, w, cx| {
                                    v.show_person(id, w, cx);
                                    cx.notify();
                                }))
                            })
                            .child(self.avatar(id, name, face, active)),
                    )
                    .child(
                        title(label, if rows == 1 { 20. } else { 15. })
                            .truncate()
                            .max_w(relative(0.88)),
                    )
                    .child(
                        row()
                            .gap_1()
                            .when(active && !self.config.reduce_motion, |d| {
                                d.child(equalizer(key))
                            })
                            .when(!active || self.config.reduce_motion, |d| {
                                d.child(icon(if muted { "mute" } else { "mic" }, 15., color))
                            })
                            .child(text(status, 13., color)),
                    )
                    .when(live, |t| {
                        t.child(
                            button(
                                ("watch-in-call", key),
                                "screen",
                                "Watch",
                                BLUE,
                                cx,
                                move |v, w, cx| v.start_watch(id.unwrap(), w, cx),
                            )
                            .absolute()
                            .top_2()
                            .right_2()
                            .h(px(30.))
                            .px_2(),
                        )
                    });
                line = line.child(if self.config.reduce_motion {
                    tile.into_any_element()
                } else {
                    tile.with_animation(
                        ("seat", key),
                        Animation::new(Duration::from_millis(235)).with_easing(ease_out_quint()),
                        |t, p| t.opacity(p).top(px((1. - p) * 10.)),
                    )
                    .into_any_element()
                });
            }
            tiles = tiles.child(line);
        }
        grid = grid.child(tiles);
        if count == 1 && self.outgoing.is_empty() {
            grid = grid.child(
                row()
                    .justify_center()
                    .gap_3()
                    .child(text(
                        if self.members.is_empty() {
                            "You’re the first here. Invite someone to your room."
                        } else {
                            "You’re the first in voice. Call the room to ring everyone."
                        },
                        14.,
                        GRAY,
                    ))
                    .when(self.members.is_empty(), |r| {
                        r.child(button(
                            "call-invite",
                            "invite",
                            "Invite",
                            RAISED,
                            cx,
                            |v, w, cx| v.show(Panel::Invite, w, cx),
                        ))
                    }),
            );
        }
        col()
            .flex_1()
            .min_h_0()
            .child(grid)
            .child(self.stage_controls(cx))
    }
    fn slider_change(&mut self, i: usize, t: f32, cx: &mut Cx) {
        let s = &mut self.config.spatial;
        let t = t.clamp(0., 1.);
        match i {
            0 => s.width = t,
            1 => s.room = (4. + 96. * t).round(),
            2 => s.distance = 0.15 + t * 0.85,
            _ => s.angle = (15. + t * 165.).round(),
        }
        s.enabled = true;
        self.sync_positions();
        cx.notify()
    }
    fn slider(&self, i: usize, label: &str, value: String, t: f32, cx: &mut Cx) -> Div {
        let rect = Rc::new(Cell::new(None));
        let down = rect.clone();
        let drag = rect.clone();
        let t = t.clamp(0., 1.);
        col()
            .gap_1()
            .child(
                row()
                    .child(title(label.to_owned(), 14.))
                    .child(div().flex_1())
                    .child(text(value, 13., LILAC)),
            )
            .child(
                row()
                    .id(("slider", i))
                    .w_full()
                    .h(px(21.))
                    .relative()
                    .cursor_pointer()
                    .child(
                        div()
                            .h(px(5.))
                            .w_full()
                            .bg(rgb(LINE))
                            .rounded_full()
                            .child(div().bg(rgb(BLUE)).w(relative(t)).h_full().rounded_full()),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(t))
                            .ml(px(-7.))
                            .size(px(15.))
                            .rounded_full()
                            .bg(rgb(INK))
                            .shadow_sm(),
                    )
                    .child(hit_area(rect))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            v.slider = Some(i);
                            if let Some(b) = down.get() {
                                v.slider_change(i, local(e.position, b).0, cx)
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                        if v.slider == Some(i)
                            && e.pressed_button == Some(MouseButton::Left)
                            && let Some(b) = drag.get()
                        {
                            v.slider_change(i, local(e.position, b).0, cx)
                        }
                    })),
            )
    }
    fn set_mode(&mut self, m: Mode, cx: &mut Cx) {
        let ids = self.speakers();
        let s = &mut self.config.spatial;
        if m == Mode::Manual {
            for (i, &id) in ids.iter().enumerate() {
                let pos = s.position(id, i, ids.len());
                s.manual.entry(id).or_insert(pos);
            }
        }
        s.mode = m;
        s.enabled = true;
        self.sync_positions();
        self.save(cx);
    }
    fn move_speaker(&mut self, id: PeerId, (x, y): (f32, f32), cx: &mut Cx) {
        if self.config.spatial.mode != Mode::Manual {
            self.set_mode(Mode::Manual, cx)
        }
        self.config.spatial.enabled = true;
        self.config.spatial.manual.insert(
            id,
            (
                ((x - 0.5) / 0.43).clamp(-1., 1.),
                ((0.78 - y) / 0.67).clamp(0., 1.),
            ),
        );
        self.sync_positions();
        cx.notify();
    }
    fn speaker_map(&self, cx: &mut Cx) -> impl IntoElement {
        let rect = Rc::new(Cell::new(None));
        let down = rect.clone();
        let drag = rect.clone();
        let ids = self.speakers();
        let s = &self.config.spatial;
        let mut map = div()
            .relative()
            .size(px(376.))
            .overflow_hidden()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(0x15171f));
        for i in 1..10 {
            let f = relative(i as f32 / 10.);
            map = map
                .child(
                    div()
                        .absolute()
                        .left(f)
                        .h_full()
                        .w(px(1.))
                        .bg(rgb(0x222532)),
                )
                .child(div().absolute().top(f).w_full().h(px(1.)).bg(rgb(0x222532)));
        }
        for r in [65., 132., 199., 266.] {
            map = map.child(
                div()
                    .absolute()
                    .left(px(187. - r))
                    .top(px(292. - r))
                    .size(px(2. * r))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(0x8188fa33)),
            )
        }
        map = map
            .child(hit_area(rect))
            .child(
                div()
                    .absolute()
                    .left(px(175.))
                    .top(px(280.))
                    .size(px(24.))
                    .rounded_full()
                    .bg(rgb(GREEN))
                    .border_2()
                    .border_color(rgb(0xb8ffdd)),
            )
            .child(title("You", 13.).absolute().left(px(175.)).top(px(310.)));
        let mut targets = Vec::new();
        for (i, &id) in ids.iter().enumerate() {
            let (x, y) = s.position(id, i, ids.len());
            let (x, y) = (0.5 + 0.43 * x, 0.78 - 0.67 * y);
            targets.push((id, x, y));
            let name = self.who(id);
            let tile = col()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .ml(px(-39.))
                .mt(px(-20.))
                .w(px(78.))
                .items_center()
                .cursor_pointer()
                .child(self.avatar(Some(id), &name, 40., self.talking.contains(&Some(id))))
                .child(
                    text(name, 12., INK)
                        .max_w(px(75.))
                        .truncate()
                        .bg(rgb(SIDE))
                        .px_1()
                        .rounded_md(),
                );
            map = map.child(tile);
        }
        if ids.is_empty() {
            map = map.child(
                col()
                    .absolute()
                    .top_8()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(icon("headphones", 29., LILAC))
                    .child(title("Waiting for speakers", 16.))
                    .child(text("People appear here when they join voice.", 13., GRAY)),
            )
        }
        map.id("spatial-map")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(b) = down.get() {
                        let (x, y) = local(e.position, b);
                        v.dragging = targets
                            .iter()
                            .map(|&(id, a, b)| (id, (x - a).hypot(y - b)))
                            .filter(|t| t.1 < 0.078)
                            .min_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|t| t.0);
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                if let Some(id) = v.dragging
                    && e.pressed_button == Some(MouseButton::Left)
                    && let Some(b) = drag.get()
                {
                    v.move_speaker(id, local(e.position, b), cx);
                }
            }))
    }
    pub(super) fn sound_panel(&self, cx: &mut Cx) -> Div {
        let s = &self.config.spatial;
        let mut modes = row().gap_1();
        for (i, m) in Mode::ALL.into_iter().enumerate() {
            modes = modes.child(
                button(
                    ("mode", i),
                    "",
                    &format!("{m:?}"),
                    if s.mode == m { BLUE } else { RAISED },
                    cx,
                    move |v, _, cx| v.set_mode(m, cx),
                )
                .flex_1()
                .px_1(),
            );
        }
        let controls = col()
            .flex_1()
            .min_w_0()
            .gap_3()
            .px_2()
            .child(
                row()
                    .gap_2()
                    .child(icon("headphones", 18., LILAC))
                    .child(title("Headphone mix", 16.))
                    .child(div().flex_1())
                    .child(button(
                        "spatial-enabled",
                        if s.enabled { "check" } else { "" },
                        if s.enabled { "On" } else { "Off" },
                        if s.enabled { BLUE } else { RAISED },
                        cx,
                        |v, _, cx| {
                            v.config.spatial.enabled = !v.config.spatial.enabled;
                            v.sync_positions();
                            v.save(cx)
                        },
                    )),
            )
            .child(self.slider(
                0,
                "Stereo width",
                format!("{:.0}%", s.width * 100.),
                s.width,
                cx,
            ))
            .child(self.slider(
                1,
                "Room size",
                format!("{:.0} m²", s.room),
                (s.room - 4.) / 96.,
                cx,
            ))
            .child(title("Placement", 14.))
            .child(modes)
            .when(s.mode != Mode::Manual, |d| {
                d.child(self.slider(
                    2,
                    "Distance",
                    format!("{:.0}%", s.distance * 100.),
                    (s.distance - 0.15) / 0.85,
                    cx,
                ))
            })
            .when(s.mode == Mode::Arc, |d| {
                d.child(self.slider(
                    3,
                    "Arc angle",
                    format!("{:.0}°", s.angle),
                    (s.angle - 15.) / 165.,
                    cx,
                ))
            })
            .child(div().flex_1())
            .child(button(
                "reset",
                "",
                "Reset to defaults",
                RAISED,
                cx,
                |v, _, cx| {
                    v.config.spatial = Spatial {
                        volumes: std::mem::take(&mut v.config.spatial.volumes),
                        ..Default::default()
                    };
                    v.sync_positions();
                    v.save(cx)
                },
            ));
        col()
            .gap_3()
            .child(
                row()
                    .gap_5()
                    .items_start()
                    .child(controls)
                    .child(self.speaker_map(cx)),
            )
            .child(text(
                "Drag a person to place them manually. Changes apply only to your headphones.",
                14.,
                GRAY,
            ))
    }
    pub(super) fn finish_drag(&mut self, cx: &mut Cx) {
        let save = self.slider.take().is_some() | self.dragging.take().is_some();
        if save {
            self.save(cx);
            cx.notify()
        }
    }
}

impl Room {
    pub(super) fn mute_stream(&mut self, _: &mut Window, _: &mut Cx) {
        self.stream_muted = !self.stream_muted;
        self.mesh.picture().audio.mute(self.stream_muted)
    }
    pub(super) fn sound_button(&self, cx: &mut Cx) -> Stateful<Div> {
        button(
            "viewer-audio",
            if self.stream_muted { "silent" } else { "voice" },
            if self.stream_muted {
                "Unmute stream"
            } else {
                "Mute stream"
            },
            if self.stream_muted { RED } else { RAISED },
            cx,
            Self::mute_stream,
        )
        .px_2()
    }
    pub(super) fn call(&mut self, target: Option<PeerId>, w: &mut Window, cx: &mut Cx) {
        let people: Vec<_> = self
            .members
            .values()
            .filter(|m| self.callable(m) && target.is_none_or(|id| m.id == id))
            .map(|m| m.id)
            .collect();
        if !self.joined {
            self.auto_leave = !self.members.keys().any(|id| self.same_voice(*id));
            self.toggle_voice(w, cx);
            if !self.joined {
                return;
            }
        }
        for id in people {
            if self.mesh.call_signal(id, CallSignal::Ring) {
                self.outgoing.insert(id);
            }
        }
        if self.outgoing.is_empty() {
            self.end_unanswered();
            self.notify("Couldn’t ring anyone. You can still join voice.", cx);
        } else {
            self.ring_start = Some(Instant::now())
        }
    }
    fn end_unanswered(&mut self) {
        self.ring_start = None;
        if self.auto_leave && !self.members.keys().any(|id| self.same_voice(*id)) {
            self.mesh.voice_channel(None);
            self.voice = None;
            self.joined = false;
            self.call_since = None;
        }
        self.auto_leave = false;
    }
    pub(super) fn cancel_calls(&mut self) {
        for id in self.outgoing.drain() {
            self.mesh.call_signal(id, CallSignal::Cancel);
        }
        self.end_unanswered()
    }
    pub(super) fn signal(&mut self, id: PeerId, signal: CallSignal, cx: &mut Cx) {
        match signal {
            CallSignal::Ring if self.joined || self.incoming.is_some() => {
                self.mesh.call_signal(id, CallSignal::Decline);
            }
            CallSignal::Ring => {
                self.incoming = Some((id, Instant::now()));
                self.ring_tick = 0;
                if !self.deaf {
                    crate::stream_audio::chime(self.config.devices.output.clone())
                }
            }
            CallSignal::Cancel => {
                if self.incoming.is_some_and(|(who, _)| who == id) {
                    self.incoming = None
                }
            }
            CallSignal::Decline => {
                let ringing = self.outgoing.contains(&id);
                self.answered(id);
                if ringing && self.outgoing.is_empty() {
                    self.end_unanswered();
                    self.notify("Call declined or disconnected.", cx)
                }
            }
        }
    }
    pub(super) fn tick_calls(&mut self, cx: &mut Cx) {
        if let Some((id, t)) = self.incoming {
            let elapsed = t.elapsed().as_secs();
            if elapsed >= 30 {
                self.incoming = None;
                self.notify(format!("Missed room call from {}", self.who(id)), cx)
            } else if elapsed / 5 > self.ring_tick {
                self.ring_tick = elapsed / 5;
                if !self.deaf {
                    crate::stream_audio::chime(self.config.devices.output.clone())
                }
            }
        }
        if self.ring_start.is_some_and(|t| t.elapsed().as_secs() >= 30) {
            self.cancel_calls();
            self.notify("Ringing stopped.", cx);
        }
    }
    pub(super) fn call_notice(&self, cx: &mut Cx) -> AnyElement {
        let bar = row()
            .mx_4()
            .mt_3()
            .p_3()
            .gap_3()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(0x404775))
            .bg(rgb(0x222640));
        if let Some((id, _)) = self.incoming {
            let name = self.who(id);
            self.enter_panel(
                "incoming",
                bar.child(self.avatar(Some(id), &name, 42., false))
                    .child(
                        col()
                            .gap_1()
                            .min_w_0()
                            .flex_1()
                            .child(title(format!("{name} is calling"), 16.).truncate())
                            .child(text("Room voice · Others can join", 13., GRAY)),
                    )
                    .child(button(
                        "decline-call",
                        "hangup",
                        "Decline",
                        RED,
                        cx,
                        move |v, _, _| {
                            v.mesh.call_signal(id, CallSignal::Decline);
                            v.incoming = None;
                        },
                    ))
                    .child(button(
                        "answer-muted",
                        "mute",
                        "Join muted",
                        RAISED,
                        cx,
                        |v, w, cx| {
                            v.muted = true;
                            v.mesh.mute(true);
                            v.toggle_voice(w, cx)
                        },
                    ))
                    .child(button(
                        "answer-call",
                        "phone",
                        "Answer",
                        0x187654,
                        cx,
                        Self::toggle_voice,
                    )),
            )
        } else if !self.outgoing.is_empty() {
            let label = match self.people(self.outgoing.iter()) {
                1 => self
                    .outgoing
                    .iter()
                    .find_map(|id| self.by_id(*id))
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| self.who(*self.outgoing.iter().next().unwrap())),
                n => format!("{n} people"),
            };
            bar.child(icon("phone", 18., GREEN))
                .child(title(format!("Calling {label}…"), 14.).flex_1().truncate())
                .child(button(
                    "cancel-call",
                    "",
                    "Stop ringing",
                    RAISED,
                    cx,
                    |v, _, _| v.cancel_calls(),
                ))
                .into_any_element()
        } else {
            div().into_any_element()
        }
    }
}
