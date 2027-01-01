use super::*;
use crate::spatial::{Mode, Spatial};

#[derive(Default)]
pub(super) struct LocalShare {
    target: Option<crate::sources::Target>,
    image: Option<Arc<RenderImage>>,
    visible: Arc<std::sync::atomic::AtomicBool>,
    clock: Rc<PreviewClock>,
}

#[derive(Default)]
struct PreviewClock {
    last: Cell<Option<Instant>>,
    busy: Cell<bool>,
}
impl PreviewClock {
    fn begin(&self, now: Instant) -> bool {
        if self.busy.get()
            || self
                .last
                .get()
                .is_some_and(|at| now.duration_since(at) < Duration::from_millis(500))
        {
            return false;
        }
        self.last.set(Some(now));
        self.busy.set(true);
        true
    }
}

impl LocalShare {
    pub(super) fn prepare(&mut self, target: Option<crate::sources::Target>, cx: &mut Cx) {
        self.visible.store(false, Ordering::Release);
        if target != self.target {
            if let Some(old) = self.image.take() {
                cx.drop_image(old, None);
            }
            *self = Self {
                target,
                ..Default::default()
            };
        }
    }
}

/// The slider for one person's loudness. The others belong to 3D sound.
pub(super) const VOLUME: usize = 9;
impl Room {
    fn preview_request(
        &self,
        host: Arc<crate::screen::Host>,
        cx: &mut Cx,
    ) -> impl IntoElement + use<> {
        let target = self.live_source.target;
        let visible = self.local_share.visible.clone();
        let clock = self.local_share.clock.clone();
        let room = cx.entity().downgrade();
        let allowed = self.modal.is_none();
        canvas(
            |_, _, _| {},
            move |bounds, _, w, cx| {
                if !allowed
                    || !w.is_visible()
                    || !w.is_window_active()
                    || !bounds.intersects(&w.content_mask().bounds)
                {
                    return;
                }
                visible.store(true, Ordering::Release);
                if !clock.begin(Instant::now()) {
                    return;
                }
                let demand = visible.clone();
                let task = cx.background_executor().spawn(async move {
                    let _runtime = crate::sources::Runtime::start();
                    if !demand.load(Ordering::Acquire)
                        || host.stop.load(Ordering::Acquire)
                        || host.target() != target
                    {
                        return None;
                    }
                    crate::screen::thumbnail(target).map(|(image, _)| image)
                });
                cx.spawn(async move |cx| {
                    let frame = task.await;
                    clock.busy.set(false);
                    if let Some(frame) = frame {
                        let _ = room.update(cx, |v, cx| {
                            if Arc::ptr_eq(&visible, &v.local_share.visible)
                                && visible.load(Ordering::Acquire)
                            {
                                if let Some(old) = v.local_share.image.replace(frame) {
                                    cx.drop_image(old, None);
                                }
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    fn share_tile(&self, host: Arc<crate::screen::Host>, active: bool, cx: &mut Cx) -> AnyElement {
        let viewers = host.viewers().len();
        let request = self.preview_request(host, cx);
        let chip = || {
            row()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(8.))
                .bg(rgb(BASE).opacity(0.87))
        };
        col()
            .id("local-share")
            .relative()
            .size_full()
            .overflow_hidden()
            .rounded(px(16.))
            .bg(rgb(BASE))
            .cursor_pointer()
            .when_some(self.local_share.image.clone(), |d, image| {
                d.child(stage::whole(image, px(16.)))
            })
            .child(request)
            .when(!active, |d| {
                d.child(
                    col()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .bg(rgb(BASE).opacity(0.91))
                        .child(title("You’re still sharing", 16.))
                        .child(text("This preview is paused to save power.", 13., GRAY)),
                )
            })
            .child(stage::badge("LIVE", false).absolute().top_3().right_3())
            .child(
                row()
                    .absolute()
                    .left_3()
                    .right_3()
                    .bottom_3()
                    .justify_between()
                    .gap_2()
                    .child(
                        chip().min_w_0().child(icon("screen", 16., INK)).child(
                            text(self.config.name.clone(), 13., INK)
                                .min_w_0()
                                .truncate(),
                        ),
                    )
                    .child(chip().flex_none().child(icon("eye", 16., INK)).child(text(
                        viewers.to_string(),
                        13.,
                        INK,
                    ))),
            )
            .on_click(cx.listener(|v, _, w, cx| v.show(Panel::Share, w, cx)))
            .into_any_element()
    }
}

/// A large round control with its name below it.
fn control(
    id: &'static str,
    sym: &str,
    name: &'static str,
    colors: (u32, u32),
    cx: &mut Cx,
    f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
) -> Div {
    col()
        .items_center()
        .gap(px(5.))
        .w(px(62.))
        .child(round(id, sym, name, 46., colors, cx, f))
        .child(text(name, 11.5, GRAY))
}
const PLAIN: (u32, u32) = (RAISED, INK);
const OFF: (u32, u32) = (MUTED, ROSE);
const LIT: (u32, u32) = (ACCENT, DARK);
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
    pub(super) fn chat_button(&self, cx: &mut Cx) -> Div {
        let news = self.unread > 0 && !self.side_chat;
        div()
            .relative()
            .child(round(
                "to-chat",
                "chat",
                if self.side_chat {
                    "Hide chat"
                } else {
                    "Chat next to this"
                },
                36.,
                if self.side_chat {
                    (RAISED, SAND)
                } else {
                    (PANEL, INK)
                },
                cx,
                |v, w, cx| {
                    v.side_chat = !v.side_chat;
                    v.unread = 0;
                    if v.side_chat {
                        if v.channel.is_none() {
                            v.first_text(w, cx)
                        }
                        v.scroll.scroll_to_bottom();
                        v.composer.focus_handle(cx).focus(w, cx)
                    }
                },
            ))
            .when(news, |d| {
                d.child(
                    row()
                        .absolute()
                        .top(px(-4.))
                        .right(px(-4.))
                        .min_w(px(18.))
                        .h(px(18.))
                        .px_1()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(ACCENT))
                        .child(
                            text(self.unread.min(99).to_string(), 11., DARK)
                                .font_weight(FontWeight::BOLD),
                        ),
                )
            })
    }
    /// How many people are being rung, and the name when it is one.
    fn ringing(&self) -> Option<String> {
        if self.outgoing.is_empty() {
            return None;
        }
        Some(match self.people(self.outgoing.iter()) {
            1 => self
                .outgoing
                .iter()
                .find_map(|id| self.by_id(*id))
                .map(|m| m.name.clone())
                .unwrap_or_else(|| self.who(*self.outgoing.iter().next().unwrap())),
            n => format!("{n} people"),
        })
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
        let mut name = self
            .voice_choice()
            .map_or("Voice".into(), |c| c.name.clone());
        let live = self.mesh.tag().filter(|_| self.apart());
        if let Some(room) = self.config.rooms.iter().find(|r| Some(r.tag()) == live) {
            name = format!("{name} · {}", room.name);
        }
        let ringing = self.ringing();
        col()
            .gap_2()
            .p_2()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(GREEN).opacity(0.25))
            .bg(rgb(GREEN).opacity(0.08))
            .child(
                row()
                    .id("dock-open")
                    .gap(px(9.))
                    .px_1()
                    .cursor_pointer()
                    .tooltip(tip("Back to the call"))
                    .child(equalizer(9001))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(title(name, 13.5).truncate())
                            .child(
                                text(
                                    ringing.map_or_else(
                                        || format!("In voice · {}", self.voice_time()),
                                        |who| format!("Calling {who}…"),
                                    ),
                                    12.,
                                    GREEN,
                                )
                                .truncate(),
                            ),
                    )
                    .child(icon("expand", 16., GRAY))
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.return_to_call(w, cx);
                        v.collapsed = false;
                        v.neutral.focus(w, cx);
                        cx.notify()
                    })),
            )
            .child({
                let muted = self.muted || self.deaf;
                let off = (MUTED, ROSE);
                let plain = (RAISED, INK);
                let cell = |b: Stateful<Div>| b.flex_1().w_auto().rounded(px(11.));
                row()
                    .gap(px(6.))
                    .child(cell(round(
                        "dock-mic",
                        if muted { "mute" } else { "mic" },
                        if muted { "Unmute" } else { "Mute" },
                        34.,
                        if muted { off } else { plain },
                        cx,
                        Self::toggle_mic,
                    )))
                    .child(cell(round(
                        "dock-deaf",
                        if self.deaf { "deaf" } else { "headphones" },
                        if self.deaf { "Hear others again" } else { "Stop hearing others" },
                        34.,
                        if self.deaf { off } else { plain },
                        cx,
                        Self::deafen,
                    )))
                    .child(cell(round(
                        "dock-share",
                        "screen",
                        "Share your screen",
                        34.,
                        plain,
                        cx,
                        |v, w, cx| v.show(Panel::Share, w, cx),
                    )))
                    .child(cell(round(
                        "hangup",
                        "hangup",
                        "Leave",
                        34.,
                        (RED, 0xffffff),
                        cx,
                        Self::toggle_voice,
                    )))
            })
    }
    /// The small arrow on the microphone that opens the list of devices.
    fn devices_arrow(&self, id: &'static str, cx: &mut Cx) -> Stateful<Div> {
        row()
            .id(id)
            .absolute()
            .top(px(28.))
            .right(px(3.))
            .size(px(20.))
            .justify_center()
            .rounded_full()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(RAISED)))
            .tooltip(tip("Choose microphone and speakers"))
            .child(icon("chevron", 13., INK))
            .on_click(cx.listener(|v, e: &ClickEvent, w, cx| {
                v.open_menu(e.position(), w, cx);
                cx.stop_propagation()
            }))
    }
    pub(super) fn stage_controls(&self, cx: &mut Cx) -> AnyElement {
        let muted = self.muted || self.deaf;
        let mut dock = row()
            .gap_1()
            .items_start()
            .px_3()
            .pt_3()
            .pb_2()
            .rounded(px(24.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .shadow_lg();
        if self.joined {
            dock = dock
                .child(
                    control(
                        "stage-mic",
                        if muted { "mute" } else { "mic" },
                        if muted { "Unmute" } else { "Mute" },
                        if muted { OFF } else { PLAIN },
                        cx,
                        Self::toggle_mic,
                    )
                    .relative()
                    .child(self.devices_arrow("stage-devices", cx)),
                )
                .child(control(
                    "stage-deaf",
                    if self.deaf { "deaf" } else { "headphones" },
                    if self.deaf { "Listen" } else { "Deafen" },
                    if self.deaf { OFF } else { PLAIN },
                    cx,
                    Self::deafen,
                ));
        } else {
            dock = dock.child(control(
                "stage-join",
                "headphones",
                "Join voice",
                (GREEN, 0x06281c),
                cx,
                Self::toggle_voice,
            ))
        }
        dock = if self.live.is_some() {
            dock.child(control(
                "stage-unshare",
                "stop",
                "Stop share",
                OFF,
                cx,
                Self::stop_share,
            ))
        } else {
            dock.child(control(
                "stage-share",
                "screen",
                "Share",
                PLAIN,
                cx,
                |v, w, cx| v.show(Panel::Share, w, cx),
            ))
        };
        if self.joined && self.config.spatial_sound {
            dock = dock.child(control(
                "spatial",
                "radar",
                "3D sound",
                if self.config.spatial.enabled {
                    LIT
                } else {
                    PLAIN
                },
                cx,
                |v, w, cx| v.show(Panel::Spatial, w, cx),
            ));
        }
        if self.viewing {
            dock = dock
                .child(control(
                    "stage-stream",
                    if self.stream_muted { "silent" } else { "voice" },
                    if self.stream_muted {
                        "Sound on"
                    } else {
                        "Sound off"
                    },
                    if self.stream_muted { OFF } else { PLAIN },
                    cx,
                    Self::mute_stream,
                ))
                .child(control(
                    "end-view",
                    "close",
                    "Stop",
                    PLAIN,
                    cx,
                    Self::stop_watch,
                ));
        }
        if self.joined {
            dock = dock.child(control(
                "stage-leave",
                "hangup",
                "Leave",
                (RED, 0xffffff),
                cx,
                Self::toggle_voice,
            ));
        }
        row()
            .flex_none()
            .justify_center()
            .pb_4()
            .pt_1()
            .child(self.enter_panel(("stage-controls", self.viewing as usize), dock))
            .into_any_element()
    }
    fn seat(
        &self,
        id: Option<PeerId>,
        name: String,
        muted: bool,
        face: f32,
        cx: &mut Cx,
    ) -> AnyElement {
        let active = self.talking.contains(&id) && !muted;
        let key = id.unwrap_or_default() as usize;
        let cover = self.look(id).map(|l| &l.cover);
        let live = id
            .and_then(|n| self.members.get(&n))
            .is_some_and(|m| m.live.is_some());
        let note = if id.is_some_and(|i| self.config.spatial.volume(i) == 0) {
            Some("Muted for you")
        } else if id.is_none() && self.deaf {
            Some("Not listening")
        } else {
            None
        };
        let ring = |alpha: f32, spread: f32, blur: f32| BoxShadow {
            color: rgb(GREEN).opacity(alpha).into(),
            offset: point(px(0.), px(0.)),
            blur_radius: px(blur),
            spread_radius: px(spread),
            inset: false,
        };
        // The picture moves while they talk. The waves around it say the rest.
        let portrait = match self.look(id) {
            Some(look) => Self::portrait(
                look.face.frame(active && !self.config.reduce_motion),
                face,
                false,
            ),
            None => self.avatar(id, &name, face, false),
        };
        let tile = col()
            .id(("caller", key))
            .size_full()
            .relative()
            .rounded(px(20.))
            .items_center()
            .justify_center()
            .bg(rgb(PANEL))
            .when(active, |d| {
                d.shadow(vec![ring(1., 2.5, 0.), ring(0.35, 4., 22.)])
            })
            .child(div().absolute().inset_0().opacity(0.5).child(self.cover(
                ("speaker-art", key),
                cover,
                20.,
            )))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(20.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x0c0c1166), 0.),
                        linear_color_stop(rgba(0x0c0c11d9), 1.),
                    )),
            )
            .child(if active {
                waves("speaker-waves", face * 1.75, face, GREEN, portrait).into_any_element()
            } else {
                row()
                    .size(px(face * 1.75))
                    .justify_center()
                    .child(portrait)
                    .into_any_element()
            })
            .child(
                row().absolute().left_3().right_3().bottom_3().child(
                    row()
                        .max_w_full()
                        .gap(px(7.))
                        .h(px(32.))
                        .px_3()
                        .rounded_full()
                        .bg(rgba(0x0c0c11d0))
                        .map(|d| {
                            if muted {
                                d.child(icon("mute", 15., ROSE))
                            } else if active {
                                d.child(equalizer(key))
                            } else {
                                d.child(icon("mic", 15., GRAY))
                            }
                        })
                        .child(title(name, 13.5).min_w_0().truncate())
                        .when(id.is_none(), |d| d.child(text("You", 12.5, GRAY)))
                        .children(note.map(|n| text(n, 12.5, ROSE))),
                ),
            )
            .when(live, |t| {
                t.child(
                    row()
                        .absolute()
                        .top_3()
                        .left_3()
                        .right_3()
                        .child(chip("LIVE", ROSE))
                        .child(div().flex_1())
                        .child(
                            button(
                                ("watch-in-call", key),
                                "screen",
                                "Watch screen",
                                ACCENT,
                                cx,
                                move |v, w, cx| {
                                    v.start_watch(id.unwrap(), w, cx);
                                    cx.stop_propagation()
                                },
                            )
                            .h(px(34.))
                            .rounded_full(),
                        ),
                )
            })
            .when(id.is_some(), |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.show_person(id, w, cx);
                        cx.notify()
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            v.open_person(id.unwrap(), false, e.position, w, cx)
                        }),
                    )
            });
        self.enter_panel(("seat", key), div().size_full().child(tile))
    }
    pub(super) fn call_stage(&self, w: &Window, cx: &mut Cx) -> Div {
        let mut people = vec![(None, self.config.name.clone(), self.muted || self.deaf)];
        people.extend(
            self.members
                .values()
                .filter(|m| m.voice && self.same_voice(m.id))
                .map(|m| (Some(m.id), m.name.clone(), m.muted)),
        );
        let mut rung = HashSet::new();
        let ringing: Vec<_> = self
            .outgoing
            .iter()
            .filter(|id| {
                let person = self.by_id(**id).map_or(String::new(), |m| m.key.clone());
                person.is_empty() || rung.insert(person)
            })
            .map(|id| {
                (
                    *id,
                    self.by_id(*id)
                        .map_or_else(|| self.who(*id), |m| m.name.clone()),
                )
            })
            .collect();
        let count = people.len() + ringing.len();
        let share = self.local_share.target.and_then(|_| self.mesh.host());
        let tiles = count + usize::from(share.is_some());
        let columns = match tiles {
            1 => 1,
            2..=4 => 2,
            _ => 3,
        };
        let rows = tiles.div_ceil(columns);
        let face = if rows == 1 { 104. } else { 68. };
        let mut seats: Vec<AnyElement> = people
            .into_iter()
            .map(|(id, name, muted)| self.seat(id, name, muted, face, cx))
            .collect();
        if let Some(host) = share {
            seats.insert(0, self.share_tile(host, w.is_window_active(), cx));
        }
        for (id, name) in ringing {
            let portrait = self.avatar(Some(id), &name, face, false);
            seats.push(
                self.enter_panel(
                    ("ringing", id),
                    col()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .rounded(px(20.))
                        .border_1()
                        .border_color(rgb(LINE))
                        .bg(rgb(SIDE))
                        .child(waves("ringing-waves", face * 1.9, face, ACCENT, portrait))
                        .child(title(name, 16.).truncate())
                        .child(text("Ringing…", 13.5, SAND)),
                ),
            );
        }
        let mut grid = col()
            .id("voice-grid")
            .flex_1()
            .min_h_0()
            .w_full()
            .p_4()
            .gap_3()
            .overflow_y_scroll();
        let mut seats = seats.into_iter();
        for _ in 0..rows {
            let mut line = row()
                .w_full()
                .gap_3()
                .min_h(px(170.))
                .flex_1()
                .justify_center();
            for seat in seats.by_ref().take(columns) {
                line = line.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .when(columns == 3, |d| d.max_w(relative(0.333)))
                        .child(seat),
                );
            }
            grid = grid.child(line);
        }
        let mut stage = col().flex_1().min_h_0().child(grid);
        if count == 1 {
            let alone = self.members.is_empty();
            stage = stage.child(
                row()
                    .pb_3()
                    .justify_center()
                    .gap_3()
                    .child(text(
                        if alone {
                            "You’re the first here."
                        } else {
                            "You’re the first in voice."
                        },
                        14.,
                        GRAY,
                    ))
                    .child(if alone {
                        button(
                            "call-invite",
                            "invite",
                            "Invite people",
                            RAISED,
                            cx,
                            |v, w, cx| v.show(Panel::Invite, w, cx),
                        )
                    } else {
                        button(
                            "ring-all",
                            "phone",
                            "Ring everyone",
                            RAISED,
                            cx,
                            |v, w, cx| v.call(None, w, cx),
                        )
                    }),
            );
        } else if !self.outgoing.is_empty() {
            stage = stage.child(row().pb_3().justify_center().child(button(
                "cancel-call",
                "close",
                "Stop ringing",
                RAISED,
                cx,
                |v, _, _| v.cancel_calls(),
            )));
        }
        stage.child(self.stage_controls(cx))
    }
    pub(super) fn stage_header(&self, cx: &mut Cx) -> Div {
        let voice = self
            .voice_choice()
            .map(|c| (c.name.clone(), self.in_voice(&c.id)));
        let (name, count) = voice.unwrap_or(("Voice".into(), 1));
        let channel = self.voice_choice().map(|c| c.id.clone());
        let words = channel.as_ref().and_then(|c| self.voice_status(c)).cloned();
        row()
            .h(px(58.))
            .flex_none()
            .gap(px(8.))
            .pl_4()
            .pr_3()
            .child(icon("voice", 20., GREEN))
            .child(title(name, 16.).min_w_0().truncate())
            .child(text(
                format!(
                    "{} · {}",
                    if count == 1 {
                        "Just you".into()
                    } else {
                        format!("{count} in voice")
                    },
                    self.voice_time()
                ),
                13.,
                GRAY,
            ).flex_none())
            .when_some(channel, |d, channel| {
                let set = words.is_some();
                d.child(
                    row()
                        .id("stage-status")
                        .min_w_0()
                        .h(px(30.))
                        .px_3()
                        .gap(px(6.))
                        .rounded_full()
                        .cursor_pointer()
                        .when(set, |d| d.bg(rgb(PANEL)))
                        .hover(|s| s.bg(rgb(RAISED)))
                        .tooltip(tip("What is this channel up to?"))
                        .child(icon("pencil", 13., GRAY))
                        .child(
                            text(
                                words.unwrap_or_else(|| "Set a status".into()),
                                13.,
                                if set { SAND } else { GRAY },
                            )
                            .min_w_0()
                            .truncate(),
                        )
                        .on_click(cx.listener(move |v, _, w, cx| {
                            v.edit_status(Some(channel.clone()), w, cx);
                            cx.notify()
                        })),
                )
            })
            .child(div().flex_1())
            .when(
                self.outgoing.is_empty() && self.members.values().any(|m| self.callable(m)),
                |d| {
                    d.child(round(
                        "call-room",
                        "phone",
                        "Ring everyone else",
                        36.,
                        (PANEL, INK),
                        cx,
                        |v, w, cx| v.call(None, w, cx),
                    ))
                },
            )
            .child(round(
                "game-overlay",
                "pop",
                "Small window over your game",
                36.,
                (PANEL, INK),
                cx,
                Self::pop_out,
            ))
            .child(self.chat_button(cx))
            .child(self.full_button(cx))
    }
    /// Fills the whole screen with the call or the stream, and goes back again.
    pub(super) fn full_button(&self, cx: &mut Cx) -> Stateful<Div> {
        round(
            "stage-full",
            if self.expanded { "shrink" } else { "expand" },
            if self.expanded { "Leave full screen" } else { "Full screen" },
            36.,
            if self.expanded { (RAISED, SAND) } else { (PANEL, INK) },
            cx,
            |v, _, _| {
                v.expanded = !v.expanded;
                if v.expanded {
                    v.side_chat = false
                }
            },
        )
    }
    /// The name on top of the chat next to a call. It opens the other channels.
    pub(super) fn chat_picker(&self, cx: &mut Cx) -> Stateful<Div> {
        let name = self.text_channel().map_or("Chat", |c| &c.name).to_owned();
        let other = self.open().is_some_and(|r| {
            let here = self.channel.as_ref().map(|(_, id)| id);
            let mut all = r.channels.iter().filter(|c| c.kind == "text" && Some(&c.id) != here);
            all.any(|c| {
                let key = self.tag().map(|t| (t, c.id.clone()));
                key.and_then(|k| self.feeds.get(&k)).is_some_and(|f| f.unread)
            })
        });
        row()
            .id("pick-chat")
            .min_w_0()
            .gap(px(7.))
            .px_2()
            .h(px(36.))
            .rounded(px(11.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(RAISED)))
            .tooltip(tip("Choose a channel"))
            .child(icon("hash", 18., GRAY))
            .child(title(name, 15.).min_w_0().truncate())
            .child(icon("chevron", 15., GRAY))
            .when(other, |d| d.child(dot(ACCENT)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|v, e: &ClickEvent, w, cx| {
                v.open_items(menus::Items::Chats, e.position(), w, cx)
            }))
    }
    pub(super) fn chats_menu(&self, mut card: Div, cx: &mut Cx) -> Div {
        let mut list = col().id("chats").max_h(px(360.)).overflow_y_scroll();
        let all = self.open().map_or(&[][..], |r| &r.channels);
        for (i, c) in all.iter().filter(|c| c.kind == "text").enumerate() {
            let here = self.channel.as_ref().is_some_and(|(_, id)| *id == c.id);
            let key = self.tag().map(|t| (t, c.id.clone()));
            let unread = key.and_then(|k| self.feeds.get(&k)).is_some_and(|f| f.unread);
            let id = c.id.clone();
            list = list.child(
                row()
                    .id(("chat-choice", i))
                    .h(px(38.))
                    .px_3()
                    .gap_3()
                    .rounded(px(11.))
                    .cursor_pointer()
                    .when(here, |d| d.bg(rgb(RAISED)))
                    .hover(|s| s.bg(rgb(RAISED)))
                    .child(icon("hash", 16., if here { SAND } else { GRAY }))
                    .child(
                        text(c.name.clone(), 14., if here || unread { INK } else { GRAY })
                            .when(unread, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .when(unread, |d| d.child(dot(ACCENT)))
                    .when(here, |d| d.child(icon("check", 15., SAND)))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.dismiss_menu(w, cx);
                        v.select_text(Some(id.clone()), w, cx);
                        v.composer.focus_handle(cx).focus(w, cx);
                        cx.stop_propagation();
                        cx.notify()
                    })),
            );
        }
        card = card.child(list);
        card
    }
    /// A voice channel's status goes when the last person does.
    pub(super) fn clear_voice_status(&mut self, channel: &str) {
        let Some(tag) = self.mesh.tag() else { return };
        let set = self
            .extras
            .get(&tag)
            .is_some_and(|e| e.voice.contains_key(channel));
        if set && !self.voices.values().any(|v| v == channel) {
            let _ = self
                .mesh
                .extra(tag, &format!("voice:{channel}"), "".into());
        }
    }
    fn slider_change(&mut self, i: usize, t: f32, cx: &mut Cx) {
        let t = t.clamp(0., 1.);
        if i == VOLUME {
            if let Some(id) = self.selected {
                // It stops by itself at the normal loudness.
                let level = (t * 40.).round() as u16 * 5;
                self.set_volume(id, level);
            }
            return cx.notify();
        }
        let s = &mut self.config.spatial;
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
    pub(super) fn slider(&self, i: usize, label: &str, value: String, t: f32, cx: &mut Cx) -> Div {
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
                    .child(text(value, 13., SAND)),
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
                            .child(div().bg(rgb(ACCENT)).w(relative(t)).h_full().rounded_full()),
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
            .bg(rgb(BASE));
        for i in 1..10 {
            let f = relative(i as f32 / 10.);
            map = map
                .child(div().absolute().left(f).h_full().w(px(1.)).bg(rgb(PANEL)))
                .child(div().absolute().top(f).w_full().h(px(1.)).bg(rgb(PANEL)));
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
                    .border_color(rgba(0xffab6e33)),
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
                    .child(icon("headphones", 29., SAND))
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
        let names = Mode::ALL.map(|m| format!("{m:?}"));
        let labels: Vec<_> = names.iter().map(|n| ("", n.as_str())).collect();
        let chosen = Mode::ALL.iter().position(|m| *m == s.mode).unwrap_or(0);
        let modes = segments("sound-mode", &labels, chosen, cx, |v, i, _, cx| {
            v.set_mode(Mode::ALL[i], cx)
        });
        let controls = col()
            .flex_1()
            .min_w_0()
            .gap_3()
            .px_2()
            .child(option(
                "spatial-enabled",
                "headphones",
                "3D sound",
                "Hear each voice from its own direction.",
                s.enabled,
                cx,
                |v, _, cx| {
                    v.config.spatial.enabled = !v.config.spatial.enabled;
                    v.sync_positions();
                    v.save(cx)
                },
            ))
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
        self.drop_panel(cx);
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
    /// Someone is calling. Floats over whatever is open without blocking it.
    pub(super) fn call_notice(&self, cx: &mut Cx) -> Option<Div> {
        let (id, _) = self.incoming?;
        let name = self
            .by_id(id)
            .map_or_else(|| self.who(id), |m| m.name.clone());
        let place = self
            .voices
            .get(&id)
            .and_then(|v| self.live_room()?.channels.iter().find(|c| c.id == *v));
        let place = place.map_or("Voice".into(), |c| c.name.clone());
        let portrait = self.avatar(Some(id), &name, 84., false);
        let card = col()
            .w(px(330.))
            .items_center()
            .px_5()
            .pb_5()
            .pt_2()
            .rounded(px(26.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(0x3a3a48))
            .shadow_2xl()
            .occlude()
            .child(waves("incoming-waves", 164., 84., GREEN, portrait))
            .child(title(name, 21.).max_w_full().truncate())
            .child(text(format!("is calling you to {place}"), 14., GRAY))
            .child(
                row()
                    .mt_5()
                    .gap_4()
                    .items_start()
                    .child(control(
                        "decline-call",
                        "hangup",
                        "Decline",
                        (RED, 0xffffff),
                        cx,
                        move |v, _, _| {
                            v.mesh.call_signal(id, CallSignal::Decline);
                            v.incoming = None;
                        },
                    ))
                    .child(control(
                        "answer-muted",
                        "mute",
                        "Join muted",
                        PLAIN,
                        cx,
                        |v, w, cx| {
                            v.muted = true;
                            v.mesh.mute(true);
                            v.toggle_voice(w, cx)
                        },
                    ))
                    .child(control(
                        "answer-call",
                        "phone",
                        "Answer",
                        (GREEN, 0x06281c),
                        cx,
                        Self::toggle_voice,
                    )),
            );
        Some(
            row()
                .absolute()
                .top(px(64.))
                .w_full()
                .justify_center()
                .child(self.enter_panel("incoming", card)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, PreviewClock};
    #[test]
    fn preview_never_queues_or_catches_up() {
        let clock = PreviewClock::default();
        let now = Instant::now();
        assert!(clock.begin(now));
        assert!(!clock.begin(now + Duration::from_secs(1)));
        clock.busy.set(false);
        assert!(clock.begin(now + Duration::from_secs(1)));
        clock.busy.set(false);
        assert!(!clock.begin(now + Duration::from_millis(1499)));
        assert!(clock.begin(now + Duration::from_millis(1500)));
    }
}
