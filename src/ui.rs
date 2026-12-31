//! A single-room workspace. All calls, streams and transfers are visible in the room.
use crate::{
    Args, Back, SendMessage,
    icons::{icon, pointer},
    input::{self, TextInput},
    lan,
    mesh::{CallSignal, Event, Member, Mesh, PeerId},
    room::{self, Config, Room as NetworkRoom},
    screen::{Input as Remote, Preset},
    sources::Source,
};
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashSet, VecDeque},
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

const BASE: u32 = 0x15161c;
const SIDE: u32 = 0x101116;
const PANEL: u32 = 0x1e2029;
const RAISED: u32 = 0x282b36;
const LINE: u32 = 0x30323e;
const INK: u32 = 0xf4f5fb;
const GRAY: u32 = 0xa1a5b7;
const BLUE: u32 = 0x5865ec;
const LILAC: u32 = 0xadb5ff;
const GREEN: u32 = 0x5dd4ab;
const RED: u32 = 0xe34f62;
type Cx<'a> = Context<'a, Room>;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Panel {
    Person,
    Spatial,
    Settings,
    Invite,
    Devices,
    Rooms,
    Preferences,
    Share,
    Control,
    Leave,
    Help,
}
struct Message {
    media: Option<chat_media::Card>,
    author: Option<PeerId>,
    name: String,
    body: String,
    time: String,
    seq: usize,
    file: bool,
}
struct FileTask {
    name: String,
    size: u64,
    progress: Option<u64>,
}
struct Measurement {
    id: u64,
    count: usize,
    values: BTreeMap<PeerId, f64>,
    at: Instant,
}
pub struct Room {
    mesh: Arc<Mesh>,
    config: Config,
    art: Arc<Image>,
    looks: BTreeMap<PeerId, Look>,
    mine: Look,
    preview: Look,
    draft: Profile,
    html: Entity<TextInput>,
    css: Entity<TextInput>,
    styling: bool,
    edit_css: bool,
    try_motion: bool,
    faces: Vec<Arc<Image>>,
    themes: Vec<Arc<Image>>,
    selected: Option<PeerId>,
    picking: bool,
    attachment: Option<PathBuf>,
    playing: Option<chat_media::Active>,
    saving: Option<(usize, Arc<crate::attachment::Player>)>,
    preparing: bool,
    join_tab: bool,
    incoming: Option<(PeerId, Instant)>,
    outgoing: HashSet<PeerId>,
    ring_start: Option<Instant>,
    ring_tick: u64,
    auto_leave: bool,
    call_since: Option<Instant>,
    collapsed: bool,
    dragging: Option<PeerId>,
    slider: Option<usize>,
    modal: Option<Panel>,
    neutral: FocusHandle,
    name: Entity<TextInput>,
    code: Entity<TextInput>,
    composer: Entity<TextInput>,
    address: Entity<TextInput>,
    members: BTreeMap<PeerId, Member>,
    talking: HashSet<Option<PeerId>>,
    addresses: Vec<Ipv4Addr>,
    port_busy: bool,
    finding: bool,
    joined: bool,
    muted: bool,
    deaf: bool,
    lines: VecDeque<Message>,
    seq: usize,
    scroll: ScrollHandle,
    transfers: BTreeMap<(PeerId, bool), FileTask>,
    live: Option<Preset>,
    pick: Preset,
    confirm: Option<PeerId>,
    watch: Option<PeerId>,
    frame: Option<Arc<RenderImage>>,
    playback: Entity<stage::Playback>,
    floating: Rc<Cell<bool>>,
    unread: usize,
    rect: Rc<Cell<Option<Bounds<Pixels>>>>,
    viewer: FocusHandle,
    control: bool,
    expanded: bool,
    viewing: bool,
    paused: bool,
    menu: Option<menus::Menu>,
    source: Source,
    live_source: Source,
    share_audio: bool,
    stream_muted: bool,
    note: Option<String>,
    note_id: usize,
    probe: Option<Measurement>,
    round: u64,
}
fn row() -> Div {
    div().flex().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn text(s: impl Into<SharedString>, n: f32, c: u32) -> Div {
    div().text_size(px(n)).text_color(rgb(c)).child(s.into())
}
fn title(s: impl Into<SharedString>, n: f32) -> Div {
    text(s, n, INK).font_weight(FontWeight::SEMIBOLD)
}
fn dot(c: u32) -> Div {
    div().size(px(8.)).flex_none().rounded_full().bg(rgb(c))
}
fn equalizer(key: usize) -> Div {
    let mut bars = row().gap(px(2.)).h(px(16.));
    for i in 0..4 {
        bars = bars.child(
            div()
                .w(px(2.))
                .rounded_full()
                .bg(rgb(GREEN))
                .with_animation(
                    ("voice-level", key.wrapping_mul(4).wrapping_add(i)),
                    Animation::new(Duration::from_millis(470 + i as u64 * 68))
                        .repeat()
                        .with_max_fps(24.),
                    move |d, t| {
                        d.h(px(
                            4. + 10. * (t * std::f32::consts::PI + i as f32).sin().abs()
                        ))
                    },
                ),
        );
    }
    bars
}
fn reveal(id: impl Into<ElementId>, d: Div) -> AnyElement {
    d.relative()
        .with_animation(
            id,
            Animation::new(Duration::from_millis(210)).with_easing(ease_out_quint()),
            |d, t| d.opacity(t).top(px(9. * (1. - t))),
        )
        .into_any_element()
}
fn mark(n: f32) -> impl IntoElement {
    svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" width="40" height="40"><path fill="black" d="M4 15Q4 4 15 4H37L29 13H14Q12 13 12 15Q12 16 14 16H27Q36 16 36 25Q36 36 25 36H3L11 27H26Q28 27 28 25Q28 24 26 24H13Q4 24 4 15Z"/></svg>"#).size(px(n)).text_color(rgb(LILAC))
}
fn button(
    id: impl Into<ElementId>,
    sym: &str,
    label: &str,
    bg: u32,
    cx: &mut Cx,
    f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    let fg = if bg == BLUE || bg == RED {
        0xffffff
    } else {
        INK
    };
    row()
        .id(id)
        .flex_none()
        .gap(px(8.))
        .justify_center()
        .h(px(36.))
        .px(px(if label.is_empty() { 10. } else { 14. }))
        .rounded(px(8.))
        .bg(rgb(bg))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(bg).blend(rgba(0xffffff18))))
        .active(move |s| s.bg(rgb(bg).blend(rgba(0x00000025))))
        .when(!sym.is_empty(), |d| d.child(icon(sym, 17., fg)))
        .when(!label.is_empty(), |d| {
            d.child(text(label.to_owned(), 14., fg).font_weight(FontWeight::SEMIBOLD))
        })
        .on_click(cx.listener(move |v, _, w, cx| {
            f(v, w, cx);
            cx.notify()
        }))
}
fn entry(field: &Entity<TextInput>, w: &Window, cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .px_3()
        .py(px(3.))
        .rounded(px(9.))
        .border_1()
        .border_color(rgb(if field.focus_handle(cx).is_focused(w) {
            BLUE
        } else {
            LINE
        }))
        .bg(rgb(SIDE))
        .child(field.clone())
}
mod banner;
mod calls;
mod chat_media;
mod floating;
mod layout;
mod markup;
mod menus;
mod preview;
mod profiles;
mod stage;
use crate::profile::Profile;
use profiles::{Look, Picker};
fn pretty(n: u64) -> String {
    for (base, unit) in [(1 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")] {
        if n >= base {
            return format!("{:.1} {unit}", n as f64 / base as f64);
        }
    }
    format!("{n} B")
}
impl Room {
    fn enter_panel(&self, id: impl Into<ElementId>, d: Div) -> AnyElement {
        if self.config.reduce_motion {
            d.into_any_element()
        } else {
            reveal(id, d)
        }
    }
    pub fn new(args: Args, w: &mut Window, cx: &mut Cx) -> Self {
        let config = Config::load(&args.home).unwrap_or_else(|e| crate::trust::startup_error(e));
        let (tx, rx) = async_channel::bounded(256);
        let mesh = Mesh::new(&args.home, tx, config.room().cloned(), config.name.clone())
            .unwrap_or_else(|e| crate::trust::startup_error(e));
        cx.set_reduce_motion(config.reduce_motion);
        mesh.suppress
            .store(config.noise_suppression, Ordering::Relaxed);
        mesh.updates
            .enabled
            .store(config.lan_updates, Ordering::Relaxed);
        mesh.set_devices(config.devices.clone());
        mesh.set_profile(config.profile.clone());
        if !args.bench {
            lan::start(mesh.clone(), args.port);
            if let Some(a) = args.connect {
                mesh.connect(a)
            }
        }
        cx.spawn(async move |this, cx| {
            while let Ok((generation, ev)) = rx.recv().await {
                if this
                    .update(cx, |v, cx| {
                        if generation != v.mesh.generation()
                            && !matches!(ev, Event::Addresses(_) | Event::PortBusy)
                        {
                            return;
                        }
                        let refresh = !matches!(ev, Event::Cursor | Event::Picture)
                            || (matches!(ev, Event::Picture)
                                && (v.viewing || v.floating.get())
                                && v.frame.is_none());
                        v.event(ev, cx);
                        if refresh {
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this
                    .update(cx, |v, cx| {
                        v.tick_calls(cx);
                        if v.live.is_some()
                            || v.watch.is_some()
                            || v.joined
                            || v.modal == Some(Panel::Share)
                        {
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let faces = profiles::faces();
        let themes = profiles::themes();
        let mine = Look::load(&config.profile, &faces, &themes);
        let composer = input::new(cx, "Message everyone in this room", "");
        let name = input::new(cx, "Your name", &config.name);
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let code = input::new(cx, "Enter room code", "");
        if config.room().is_some() {
            composer.focus_handle(cx).focus(w, cx)
        } else {
            name.focus_handle(cx).focus(w, cx)
        }
        Self {
            mesh,
            looks: Default::default(),
            preview: mine.clone(),
            draft: config.profile.clone(),
            html: input::new(cx, "HTML", ""),
            css: input::new(cx, "CSS", ""),
            styling: false,
            edit_css: false,
            try_motion: false,
            mine,
            faces,
            themes,
            selected: None,
            picking: false,
            attachment: None,
            playing: None,
            saving: None,
            preparing: false,
            join_tab: true,
            incoming: None,
            outgoing: HashSet::new(),
            ring_start: None,
            ring_tick: 0,
            auto_leave: false,
            call_since: None,
            collapsed: false,
            dragging: None,
            slider: None,
            art: Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                include_bytes!("../assets/lake.svg").to_vec(),
            )),
            modal: None,
            neutral: cx.focus_handle(),
            name,
            code,
            composer,
            address: input::new(cx, "Local IP address", ""),
            members: BTreeMap::new(),
            talking: HashSet::new(),
            addresses: vec![],
            port_busy: false,
            finding: config.room().is_some(),
            joined: false,
            muted: false,
            deaf: false,
            lines: VecDeque::new(),
            seq: 0,
            scroll: ScrollHandle::new(),
            transfers: BTreeMap::new(),
            live: None,
            pick: config.quality,
            confirm: None,
            watch: None,
            frame: None,
            playback: cx.new(|_| stage::Playback::default()),
            floating: Default::default(),
            unread: 0,
            rect: Default::default(),
            viewer: cx.focus_handle(),
            control: false,
            expanded: false,
            viewing: false,
            paused: false,
            menu: None,
            source: Source::default(),
            live_source: Source::default(),
            share_audio: true,
            stream_muted: false,
            note: None,
            note_id: 0,
            probe: None,
            round: 0,
            config,
        }
    }
    fn notify(&mut self, s: impl Into<String>, cx: &mut Cx) {
        self.note = Some(s.into());
        self.note_id += 1;
        let id = self.note_id;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |v, cx| {
                if v.note_id == id {
                    v.note = None;
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn save(&mut self, cx: &mut Cx) {
        if self.config.save(&self.mesh.dir).is_err() {
            self.notify("Couldn’t save your settings.", cx)
        }
    }
    fn device(&self, id: PeerId) -> String {
        self.members
            .get(&id)
            .map(|m| format!("{}  ({})", m.name, m.ip))
            .unwrap_or_else(|| "Disconnected".into())
    }
    fn who(&self, id: PeerId) -> String {
        self.members
            .get(&id)
            .map(|m| m.name.clone())
            .unwrap_or("Guest".into())
    }
    fn add(&mut self, author: Option<PeerId>, name: String, body: String, file: bool) {
        self.seq += 1;
        if self.lines.len() == 250 {
            self.lines.pop_front();
        }
        self.lines.push_back(Message {
            media: None,
            author,
            name,
            body,
            file,
            seq: self.seq,
            time: chrono::Local::now().format("%H:%M").to_string(),
        });
        self.scroll.scroll_to_bottom();
    }
    fn event(&mut self, e: Event, cx: &mut Cx) {
        match e {
            Event::Devices => {
                if self.mesh.pairing().is_some()
                    && matches!(self.modal, Some(Panel::Invite | Panel::Help | Panel::Rooms))
                {
                    self.modal = None;
                }
                if self.mesh.pairing().is_some() {
                    self.finding = true;
                }
            }
            Event::Calling(id, signal) => self.signal(id, signal, cx),
            Event::Profile(id, p) => {
                self.looks
                    .insert(id, Look::load(&p, &self.faces, &self.themes));
            }
            Event::Joined(m) => {
                self.finding = false;
                self.probe = None;
                self.members.insert(m.id, m);
                self.sync_positions();
            }
            Event::Left(id) => {
                self.probe = None;
                if self.playing.as_ref().is_some_and(|p| {
                    self.lines
                        .iter()
                        .any(|line| line.seq == p.seq && line.author == Some(id))
                }) {
                    self.stop_media(cx);
                }
                self.members.remove(&id);
                self.finding = true;
                self.signal(id, CallSignal::Cancel, cx);
                self.signal(id, CallSignal::Decline, cx);
                self.looks.remove(&id);
                self.sync_positions();
                if self.selected == Some(id) {
                    self.selected = None;
                    if self.modal == Some(Panel::Person) {
                        self.modal = None;
                    }
                }
                self.talking.remove(&Some(id));
                self.transfers.retain(|(p, _), _| *p != id);
                if self.confirm == Some(id) {
                    self.confirm = None;
                }
            }
            Event::RoomName(s) => {
                if let Some(r) = self.config.rooms.get_mut(self.config.active)
                    && r.name.starts_with("Room ")
                    && r.name.len() == 9
                {
                    r.name = room::clean_name(&s, "Home");
                    self.save(cx);
                }
            }
            Event::Renamed(id, s) => {
                if let Some(m) = self.members.get_mut(&id) {
                    m.name = s
                }
            }
            Event::Addresses(ips) => {
                self.port_busy = false;
                self.addresses = ips;
            }
            Event::PortBusy => self.port_busy = true,
            Event::Note(s) => self.notify(s, cx),
            Event::Media(id, info) => {
                if self.on_stage() {
                    self.unread += 1;
                }
                self.post_media(Some(id), crate::attachment::Post { info, local: None });
            }
            Event::Text(id, s) => {
                if self.on_stage() {
                    self.unread += 1;
                }
                self.add(Some(id), self.who(id), s, false)
            }
            Event::Voice(id, on, mute) => {
                if on {
                    self.outgoing.remove(&id);
                    self.auto_leave = false;
                } else if self.incoming.is_some_and(|(p, _)| p == id) {
                    self.incoming = None
                }
                if self.outgoing.is_empty() {
                    self.ring_start = None
                }
                if let Some(m) = self.members.get_mut(&id) {
                    if !on || mute {
                        self.talking.remove(&Some(id));
                    }
                    m.voice = on;
                    m.muted = mute;
                    self.sync_positions()
                }
            }
            Event::Speaking(id, on) => {
                if on {
                    self.talking.insert(id);
                } else {
                    self.talking.remove(&id);
                }
            }
            Event::DeviceError => {
                self.config.devices = self.mesh.audio_devices().as_ref().clone();
                self.save(cx);
                self.notify(
                    "Couldn’t switch audio. Your previous devices are still connected.",
                    cx,
                );
            }
            Event::VoiceLost => {
                self.talking.remove(&None);
                self.cancel_calls();
                self.joined = false;
                self.call_since = None;
            }
            Event::Live(id, p) => {
                if let Some(m) = self.members.get_mut(&id) {
                    m.live = p
                }
            }
            Event::HostEnded(msg) => {
                self.live = None;
                if matches!(self.modal, Some(Panel::Control | Panel::Share)) {
                    self.menu = None;
                    self.modal = None
                }
                self.confirm = None;
                self.notify(msg, cx)
            }
            Event::Viewers => {
                if self
                    .mesh
                    .host()
                    .is_some_and(|h| h.paused.load(Ordering::Acquire))
                    && self.modal == Some(Panel::Control)
                {
                    self.modal = None;
                    self.confirm = None;
                }
            }
            Event::Paused(id, on) => {
                if self.watch == Some(id) {
                    self.paused = on;
                    if on {
                        self.control = false;
                        self.playback.update(cx, |p, cx| {
                            p.cursor = None;
                            p.frame = None;
                            cx.notify()
                        });
                        if let Some(frame) = self.frame.take() {
                            cx.drop_image(frame, None)
                        }
                    }
                }
            }
            Event::WatchEnded => {
                if self.mesh.watching().is_none() {
                    self.clear_view(cx)
                }
            }
            Event::Control(id, on) => {
                if self.watch != Some(id) {
                    return;
                }
                self.control = on;
                self.playback.update(cx, |p, cx| {
                    p.cursor = None;
                    cx.notify()
                });
                self.notify(
                    if on {
                        "Control granted. Click inside the screen to type."
                    } else {
                        "Back to view only."
                    },
                    cx,
                );
            }
            Event::Picture => {
                let p = self.mesh.picture();
                p.pending.store(false, Ordering::Release);
                if self.watch.is_some()
                    && !self.paused
                    && let Some(f) = p.frame.lock().unwrap().take()
                {
                    self.playback.update(cx, |layer, cx| {
                        layer.frame = Some(f.clone());
                        if self.viewing || self.floating.get() {
                            cx.notify()
                        }
                    });
                    if let Some(old) = self.frame.replace(f) {
                        cx.drop_image(old, None);
                    }
                }
            }
            Event::Cursor => {
                let p = self.mesh.picture();
                p.cursor_pending.store(false, Ordering::Release);
                if !self.control && !self.paused {
                    let point = *p.cursor.lock().unwrap();
                    self.playback.update(cx, |layer, cx| {
                        if layer.cursor != point {
                            layer.cursor = point;
                            if self.viewing || self.floating.get() {
                                cx.notify()
                            }
                        }
                    });
                }
            }
            Event::Offer(id, name, size) => {
                if self.on_stage() {
                    self.unread += 1;
                }
                self.transfers.insert(
                    (id, false),
                    FileTask {
                        name,
                        size,
                        progress: None,
                    },
                );
            }
            Event::Progress(id, out, name, done, size) => {
                self.transfers.insert(
                    (id, out),
                    FileTask {
                        name,
                        size,
                        progress: Some(done),
                    },
                );
            }
            Event::Finish(id, out, s, ok) => {
                self.transfers.remove(&(id, out));
                if ok {
                    let peer = self.who(id);
                    if out {
                        self.add(
                            None,
                            self.config.name.clone(),
                            format!("Sent to {peer}   ·   {s}"),
                            true,
                        )
                    } else {
                        self.add(Some(id), peer, format!("Saved   ·   {s}"), true)
                    }
                } else {
                    self.notify(s, cx)
                }
            }
            Event::Tested(id, round, mbps) => {
                if let Some(test) = &mut self.probe
                    && test.id == round
                {
                    test.values.insert(id, mbps);
                }
            }
        }
    }
    fn show(&mut self, p: Panel, w: &mut Window, cx: &mut Cx) {
        self.menu = None;
        if p == Panel::Share {
            self.source = if self.live.is_some() {
                self.live_source.clone()
            } else {
                Source::default()
            };
            self.pick = self.live.unwrap_or(self.config.quality);
            if let Some(host) = self.mesh.host() {
                self.share_audio = host.audio.load(Ordering::Acquire);
            }
        }
        self.modal = Some(p);
        self.slider = None;
        self.dragging = None;
        self.note = None;
        self.confirm = None;
        let focus = match p {
            Panel::Preferences => {
                if self.config.room().is_some() {
                    self.name = input::new(cx, "Your name", &self.config.name);
                    cx.observe(&self.name, |_, _, cx| cx.notify()).detach();
                }
                self.draft = self.config.profile.clone();
                self.styling = false;
                self.try_motion = false;
                self.set_code(&self.draft.html.clone(), &self.draft.css.clone(), cx);
                self.preview = self.mine.clone();
                self.name.focus_handle(cx)
            }
            Panel::Rooms => self.code.focus_handle(cx),
            Panel::Help => self.address.focus_handle(cx),
            _ => self.neutral.clone(),
        };
        focus.focus(w, cx);
    }
    fn close(&mut self, w: &mut Window, cx: &mut Cx) {
        self.menu = None;
        self.modal = None;
        self.confirm = None;
        if self.viewing {
            self.viewer.focus(w, cx)
        } else if self.on_stage() {
            self.neutral.focus(w, cx)
        } else if self.config.room().is_some() {
            self.composer.focus_handle(cx).focus(w, cx)
        } else {
            self.name.focus_handle(cx).focus(w, cx)
        }
    }
    fn clear_view(&mut self, cx: &mut Cx) {
        if let Some(f) = self.frame.take() {
            cx.drop_image(f, None)
        }
        self.watch = None;
        self.paused = false;
        self.stream_muted = false;
        self.control = false;
        self.viewing = false;
        self.playback.update(cx, |p, cx| {
            p.cursor = None;
            p.frame = None;
            cx.notify()
        });
        self.expanded = false;
        self.rect.set(None);
    }
    fn switch(&mut self, w: &mut Window, cx: &mut Cx) {
        self.cancel_calls();
        self.incoming = None;
        self.finding = true;
        self.stop_media(cx);
        if let Some((_, task)) = self.saving.take() {
            task.cancel();
        }
        self.preparing = false;
        self.mesh.set_room(self.config.room().cloned());
        self.mesh.set_name(self.config.name.clone());
        self.members.clear();
        self.looks.clear();
        self.attachment = None;
        self.call_since = None;
        self.sync_positions();
        self.lines.clear();
        self.talking.clear();
        self.transfers.clear();
        self.probe = None;
        self.joined = false;
        self.live = None;
        self.clear_view(cx);
        self.composer.update(cx, |i, cx| i.reset(w, cx));
        self.code.update(cx, |i, cx| i.reset(w, cx));
        self.note = None;
        self.close(w, cx);
        self.save(cx);
    }
    fn enter(&mut self, join: bool, w: &mut Window, cx: &mut Cx) {
        if self.config.room().is_none() {
            self.config.name = room::clean_name(&self.name.read(cx).content, "Guest");
        }
        let room = if join {
            let Some(room) = NetworkRoom::join(self.code.read(cx).content.trim()) else {
                self.notify("Check the code. It should have 16 letters and numbers.", cx);
                self.code.focus_handle(cx).focus(w, cx);
                return;
            };
            room
        } else {
            let Ok(r) = NetworkRoom::create(&format!("{}’s room", self.config.name)) else {
                self.notify("Couldn’t create the room.", cx);
                return;
            };
            r
        };
        if self.config.room().is_some_and(|r| r.secret == room.secret) {
            self.close(w, cx);
            return;
        }
        if let Err(e) = self.config.add(room) {
            self.notify(e.to_string(), cx);
            return;
        }
        self.switch(w, cx);
        self.finding = join;
    }
    fn copy_code(&mut self, _: &mut Window, cx: &mut Cx) {
        if let Some(r) = self.config.room() {
            cx.write_to_clipboard(ClipboardItem::new_string(r.code()));
            self.notify("Room code copied.", cx)
        }
    }
    fn save_name(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.picking {
            self.notify("Wait for the preview to finish loading.", cx);
            return;
        }
        self.draft.html = self.html.read(cx).content.trim().to_string();
        self.draft.css = self.css.read(cx).content.trim().to_string();
        if let Err(e) = markup::parse(&self.draft.html, &self.draft.css) {
            self.styling = true;
            self.notify(e, cx);
            return;
        }
        if !self.draft.valid() {
            self.notify("Shorten the profile or choose a smaller photo.", cx);
            return;
        }
        self.config.name = room::clean_name(&self.name.read(cx).content, &self.config.name);
        self.config.profile = self.draft.clone();
        self.mine = Look::load(&self.config.profile, &self.faces, &self.themes);
        self.mesh.set_profile(self.config.profile.clone());
        self.mesh.set_name(self.config.name.clone());
        self.save(cx);
        self.close(w, cx)
    }
    fn connect(&mut self, w: &mut Window, cx: &mut Cx) {
        let addr = self.address.read(cx).content.trim().to_owned();
        if let Ok(ip) = addr
            .parse::<SocketAddrV4>()
            .or_else(|_| addr.parse().map(|a| SocketAddrV4::new(a, lan::PORT)))
        {
            self.mesh.connect(ip);
            self.close(w, cx);
            self.notify("Connecting…", cx)
        } else {
            self.notify("Enter a local IPv4 address.", cx)
        }
    }
    fn submit(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.menu.is_some() {
            return;
        }
        if self.playing.as_ref().is_some_and(|p| p.wide) {
            return;
        }
        match self.modal {
            Some(Panel::Help) => self.connect(w, cx),
            Some(Panel::Preferences) if self.styling => {
                let field = if self.edit_css { &self.css } else { &self.html };
                field.update(cx, |i, cx| i.newline(w, cx))
            }
            Some(Panel::Preferences) => self.save_name(w, cx),
            Some(Panel::Rooms) => self.enter(true, w, cx),
            Some(_) => {}
            None if self.config.room().is_none() => self.enter(self.join_tab, w, cx),
            None if self.viewing => {
                if self.viewer.is_focused(w) {
                    self.remote(Remote::Key(13, false, false))
                }
            }
            None if self.on_stage() => {}
            None => {
                let s = self.composer.read(cx).content.trim().to_owned();
                if s.len() <= 8192 && !self.send_attachment(cx) {
                    return;
                }
                if s.is_empty() {
                    cx.notify();
                    return;
                }
                if s.len() > 8192 {
                    self.notify("Try sending a shorter message.", cx)
                } else if self.mesh.text(s.clone()) == 0 {
                    self.notify("Waiting for someone to join. Your draft is still here.", cx)
                } else {
                    self.add(None, self.config.name.clone(), s, false);
                    self.composer.update(cx, |i, cx| i.reset(w, cx));
                }
                self.composer.focus_handle(cx).focus(w, cx);
            }
        }
        cx.notify();
    }
    fn stage_file(&mut self, path: PathBuf, cx: &mut Cx) {
        self.attachment = Some(path);
        cx.notify()
    }
    fn pick_file(&mut self, _: &mut Window, cx: &mut Cx) {
        self.choose(Picker::File, cx)
    }
    fn send_attachment(&mut self, cx: &mut Cx) -> bool {
        let Some(path) = self.attachment.as_ref() else {
            return true;
        };
        if crate::attachment::kind(path).is_some() {
            if self.preparing {
                self.notify("Finishing your previous preview…", cx);
                return false;
            }
            if self.members.is_empty() {
                self.notify("Wait for someone to join before sharing.", cx);
                return false;
            }
            self.share_media(path.clone(), cx);
            return true;
        }
        if self.transfers.keys().any(|(_, out)| *out) {
            self.notify("Finish sending the current file first.", cx);
            return false;
        }
        if self.mesh.send_file(path.clone()) == 0 {
            self.notify(
                "Invite someone before sending. Your file is still attached.",
                cx,
            );
            return false;
        }
        self.attachment = None;
        true
    }
    fn inbox(&mut self, _: &mut Window, cx: &mut Cx) {
        let dir = self.mesh.dir.join("Inbox");
        if std::fs::create_dir_all(&dir).is_ok() {
            cx.open_with_system(&dir)
        } else {
            self.notify("Can’t open the inbox.", cx)
        }
    }
    fn toggle_mic(&mut self, _: &mut Window, _: &mut Cx) {
        if self.deaf {
            self.deaf = false;
            self.mesh.deafen(false);
            self.muted = false
        } else {
            self.muted = !self.muted;
        }
        if self.muted {
            self.talking.remove(&None);
        }
        self.mesh.mute(self.muted);
    }
    fn toggle_voice(&mut self, w: &mut Window, cx: &mut Cx) {
        let next = !self.joined;
        if !next {
            self.talking.remove(&None);
        }
        if self.joined {
            self.cancel_calls()
        } else {
            self.incoming = None;
        }
        self.joined = next;
        self.call_since = self.joined.then(Instant::now);
        self.collapsed = false;
        self.sync_positions();
        self.mesh.voice(self.joined);
        self.close(w, cx);
    }
    fn start_watch(&mut self, id: PeerId, w: &mut Window, cx: &mut Cx) {
        if self.watch != Some(id) {
            self.clear_view(cx);
            self.mesh.watch(Some(id));
            self.watch = Some(id);
        }
        self.viewing = true;
        self.viewer.focus(w, cx);
    }
    fn stop_watch(&mut self, w: &mut Window, cx: &mut Cx) {
        self.mesh.watch(None);
        self.clear_view(cx);
        self.close(w, cx);
    }
    fn start_share(&mut self, w: &mut Window, cx: &mut Cx) {
        self.config.quality = self.pick;
        self.save(cx);
        if !self.source.target.available() {
            self.notify("Source closed. Select another screen or window.", cx);
            return;
        }
        self.live_source = self.source.clone();
        self.mesh
            .go_live(self.pick, self.share_audio, self.source.target);
        self.live = Some(self.pick);
        self.close(w, cx);
    }
    fn stop_share(&mut self, w: &mut Window, cx: &mut Cx) {
        self.mesh.stop_live();
        self.live = None;
        self.close(w, cx);
    }
    fn remote(&self, event: Remote) {
        if self.control && self.viewing && self.modal.is_none() && self.menu.is_none() {
            self.mesh.input(event)
        }
    }
}

impl Room {
    fn bar(&self, cx: &mut Cx) -> Div {
        let mut b = row().h(px(38.)).flex_none().pl_4().bg(rgb(SIDE)).child(
            row()
                .flex_1()
                .h_full()
                .gap_2()
                .window_control_area(WindowControlArea::Drag)
                .child(mark(19.))
                .child(title("Sandio", 13.)),
        );
        if self.config.lan_updates
            && let Some(version) = self.mesh.updates.available()
        {
            b = b.child(
                button(
                    "restart-update",
                    "",
                    &format!("Restart for {version}"),
                    BLUE,
                    cx,
                    |v, _, cx| {
                        if v.joined
                            || v.live.is_some()
                            || v.watch.is_some()
                            || v.playing.is_some()
                            || v.saving.is_some()
                            || v.preparing
                            || !v.transfers.is_empty()
                        {
                            v.notify("Finish calls, streams and transfers before restarting.", cx);
                        } else if v.mesh.updates.restart().is_ok() {
                            cx.quit();
                        } else {
                            v.notify("Update failed. Close Sandio and run the installer.", cx);
                        }
                    },
                )
                .h(px(27.)),
            );
        }
        for id in ["min", "max", "close"] {
            b = b.child(
                row()
                    .id(id)
                    .h_full()
                    .w(px(45.))
                    .justify_center()
                    .hover(move |s| s.bg(rgb(if id == "close" { RED } else { PANEL })))
                    .child(icon(id, 16., GRAY))
                    .on_click(move |_, w, cx| match id {
                        "min" => w.minimize_window(),
                        "max" => w.zoom_window(),
                        _ => cx.quit(),
                    }),
            )
        }
        b
    }

    fn invitation(&self, cx: &mut Cx) -> Div {
        let code = self.config.room().unwrap().code();
        col()
            .gap_3()
            .items_center()
            .child(title("Invite someone to your room", 22.))
            .child(text(
                "Enter this code once on a new PC, then compare the pairing check.",
                14.,
                GRAY,
            ))
            .child(
                row()
                    .gap_4()
                    .rounded(px(10.))
                    .bg(rgb(SIDE))
                    .p_3()
                    .mt_2()
                    .child(text(code, 20., LILAC).font_family("Consolas"))
                    .child(button("copy", "copy", "Copy", RAISED, cx, Self::copy_code)),
            )
            .child(text(
                "Keep this code private. Paired PCs reconnect after updates.",
                13.,
                GRAY,
            ))
    }
    fn messages(&self, cx: &mut Cx) -> AnyElement {
        if self.lines.is_empty() {
            let body = if self.finding && self.members.is_empty() {
                col()
                    .items_center()
                    .gap_3()
                    .child(icon("radar", 32., LILAC))
                    .child(title("Looking for paired PCs…", 22.))
                    .child(text(
                        "Open Sandio on both PCs in this room. No need to enter the code again.",
                        14.,
                        GRAY,
                    ))
                    .child(
                        row()
                            .gap_2()
                            .child(button(
                                "new-code",
                                "",
                                "Paired PCs",
                                RAISED,
                                cx,
                                |v, w, cx| v.show(Panel::Devices, w, cx),
                            ))
                            .child(button(
                                "find-help",
                                "wifi",
                                "Connection help",
                                PANEL,
                                cx,
                                |v, w, cx| v.show(Panel::Help, w, cx),
                            )),
                    )
            } else if self.members.is_empty() {
                self.invitation(cx).child(
                    button(
                        "join-instead",
                        "",
                        "Join a different room",
                        PANEL,
                        cx,
                        |v, w, cx| v.show(Panel::Rooms, w, cx),
                    )
                    .mt_2(),
                )
            } else {
                col()
                    .gap_2()
                    .items_center()
                    .child(icon("chat", 32., LILAC))
                    .child(title(
                        if self.joined {
                            "Room chat"
                        } else {
                            "You’re connected"
                        },
                        22.,
                    ))
                    .child(text(
                        if self.joined {
                            "Your voice call stays connected while you chat."
                        } else {
                            "Write a message or join voice to start talking."
                        },
                        14.,
                        GRAY,
                    ))
            };
            return col()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .justify_center()
                .items_center()
                .child(self.enter_panel("empty", body))
                .into_any_element();
        }
        let mut history = div()
            .flex_1()
            .min_h_0()
            .id("chat-log")
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px_5()
            .py_4();
        for line in &self.lines {
            let body = line.body.clone();
            let message = div()
                .rounded(px(10.))
                .hover(|s| s.bg(rgba(0xffffff06)))
                .flex()
                .gap_3()
                .py_2()
                .child(div().id(("message-face", line.seq)).child(self.avatar(
                    line.author,
                    &line.name,
                    38.,
                    self.talking.contains(&line.author),
                )))
                .child(
                    col()
                        .gap(px(4.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            row()
                                .gap_3()
                                .child(title(line.name.clone(), 14.))
                                .child(text(line.time.clone(), 12., GRAY)),
                        )
                        .when_some(line.media.as_ref(), |d, media| {
                            d.child(self.media_card(line, media, false, cx))
                        })
                        .when(line.media.is_none(), |d| {
                            d.child(
                                row()
                                    .gap_2()
                                    .when(line.file, |r| r.child(icon("file", 18., LILAC)))
                                    .child(
                                        text(
                                            line.body.clone(),
                                            15.,
                                            if line.file { LILAC } else { INK },
                                        )
                                        .flex_1()
                                        .min_w_0()
                                        .id(("body", line.seq))
                                        .cursor_pointer()
                                        .on_click(
                                            cx.listener(move |v, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    body.clone(),
                                                ));
                                                v.notify("Copied.", cx);
                                            }),
                                        ),
                                    ),
                            )
                        }),
                );
            history = history.child(if line.seq == self.seq {
                self.enter_panel(("message", line.seq), message)
            } else {
                message.into_any_element()
            });
        }
        history.into_any_element()
    }

    fn notices(&self, cx: &mut Cx) -> Div {
        let mut area = col().flex_none();
        if self.incoming.is_some() || !self.outgoing.is_empty() {
            area = area.child(self.call_notice(cx));
        }
        if let Some(p) = self.mesh.pairing() {
            let check = p.check;
            let mut actions = row().gap_2().child(button(
                "block-pc",
                "",
                "Block",
                RAISED,
                cx,
                move |v, _, cx| {
                    if v.mesh.answer(check, false).is_err() {
                        v.notify("Couldn’t block this request.", cx)
                    }
                },
            ));
            if self.mesh.pending_count() > 1 {
                actions =
                    actions.child(button("next-pc", "", "Next", RAISED, cx, move |v, _, _| {
                        v.mesh.next_request(check)
                    }));
            }
            if !p.accepted {
                actions = actions.child(button(
                    "trust-pc",
                    "check",
                    "Numbers match",
                    BLUE,
                    cx,
                    move |v, _, cx| {
                        if v.mesh.answer(check, true).is_err() {
                            v.notify("Connection expired. Wait for the next check.", cx)
                        }
                    },
                ));
            }
            area = area.child(
                row()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .bg(rgb(0x242742))
                    .child(icon("wifi", 22., LILAC))
                    .child(
                        col()
                            .gap_1()
                            .min_w_0()
                            .flex_1()
                            .child(
                                row()
                                    .gap_3()
                                    .child(title(p.label(), 19.).font_family("Consolas"))
                                    .child(text(p.ip.to_string(), 13., GRAY)),
                            )
                            .child(text(
                                if p.accepted {
                                    "Waiting for the other PC to confirm…"
                                } else {
                                    "Compare these numbers on both PCs before pairing."
                                },
                                14.,
                                INK,
                            )),
                    )
                    .child(actions),
            );
        }
        if self.port_busy {
            area = area.child(
                text(
                    "Offline. Close other copies of Sandio. We’ll retry automatically.",
                    14.,
                    INK,
                )
                .px_5()
                .py_3()
                .bg(rgb(0x592734)),
            );
        }
        if self.live.is_some()
            && let Some(host) = self.mesh.host()
        {
            area = area.child(self.enter_panel("sharing-tools", self.host_bar(&host, cx)));
        }
        if !self.viewing {
            for m in self
                .members
                .values()
                .filter(|m| {
                    m.live.is_some()
                        && self.watch.is_none_or(|id| id == m.id)
                        && (!self.on_stage() || !m.voice || self.watch.is_some())
                })
                .take(if self.on_stage() { 1 } else { 2 })
            {
                let id = m.id;
                area = area.child(
                    row()
                        .gap_3()
                        .px_5()
                        .py_2()
                        .bg(rgb(0x212439))
                        .child(icon("screen", 18., LILAC))
                        .child(
                            title(format!("{} is sharing their screen", m.name), 14.)
                                .flex_1()
                                .truncate(),
                        )
                        .child(button(
                            ("watch-banner", id as usize),
                            "",
                            if self.watch == Some(id) {
                                "Back to screen"
                            } else {
                                "Watch"
                            },
                            BLUE,
                            cx,
                            move |v, w, cx| v.start_watch(id, w, cx),
                        ))
                        .when(self.watch == Some(id), |r| {
                            r.child(self.sound_button(cx)).child(button(
                                "stop-in-chat",
                                "close",
                                "Stop watching",
                                RAISED,
                                cx,
                                Self::stop_watch,
                            ))
                        }),
                );
            }
        }
        area
    }
    fn transfers(&self, cx: &mut Cx) -> AnyElement {
        let mut list = div()
            .id("transfers")
            .max_h(px(172.))
            .overflow_y_scroll()
            .flex_none();
        for (&(id, out), task) in &self.transfers {
            let mut bar = row()
                .mx_5()
                .mt_2()
                .bg(rgb(PANEL))
                .rounded_lg()
                .p_3()
                .gap_2()
                .child(icon("file", 18., LILAC));
            let who = self.who(id);
            let mut info = col().flex_1().min_w_0().child(
                title(task.name.clone(), 14.)
                    .truncate()
                    .text_ellipsis_middle(),
            );
            if let Some(n) = task.progress {
                let frac = n as f32 / task.size.max(1) as f32;
                let status = if out && n == 0 {
                    format!("Waiting for {who} to accept")
                } else {
                    format!("{}   ·   {} of {}", who, pretty(n), pretty(task.size))
                };
                info = info.child(text(status, 12., GRAY)).child(
                    div().mt_1().h(px(3.)).bg(rgb(LINE)).child(
                        div().h_full().bg(rgb(LILAC)).with_spring(
                            (if out { "up" } else { "down" }, id as usize),
                            SpringAnimation::new(SpringConfig::new(380., 34., 1.)).to(frac),
                            |d, v: f32| d.w(relative(v.clamp(0., 1.))),
                        ),
                    ),
                );
                bar = bar.child(info).child(button(
                    (if out { "cancel-up" } else { "cancel-down" }, id as usize),
                    "",
                    "Cancel",
                    RAISED,
                    cx,
                    move |v, _, _| v.mesh.cancel(id, out),
                ));
            } else {
                bar = bar
                    .child(info.child(text(
                        format!("From {who}   ·   {}", pretty(task.size)),
                        13.,
                        GRAY,
                    )))
                    .child(button(
                        ("skip", id as usize),
                        "",
                        "Decline",
                        RAISED,
                        cx,
                        move |v, _, _| v.mesh.accept(id, false),
                    ))
                    .child(button(
                        ("save", id as usize),
                        "download",
                        "Save",
                        BLUE,
                        cx,
                        move |v, _, _| v.mesh.accept(id, true),
                    ));
            }
            list = list.child(bar);
        }
        list.into_any_element()
    }
}

impl Room {
    fn test_lan(&mut self, _: &mut Window, cx: &mut Cx) {
        self.round += 1;
        let count = self.mesh.measure(self.round);
        if count == 0 {
            self.notify("Have another PC join the room to test the connection.", cx);
            return;
        }
        self.probe = Some(Measurement {
            id: self.round,
            count,
            at: Instant::now(),
            values: BTreeMap::new(),
        });
    }

    fn popup(&self, p: Panel, w: &Window, cx: &mut Cx) -> AnyElement {
        let mut body = col().gap_3();
        let heading = match p {
            Panel::Share => {
                body = self.share_options(cx);
                if self.live.is_some() {
                    "Switch shared source"
                } else {
                    "Share your screen"
                }
            }
            Panel::Invite => {
                body = self.invitation(cx);
                ""
            }
            Panel::Rooms => {
                let mut list = div().id("saved").max_h(px(156.)).overflow_y_scroll();
                for (i, r) in self.config.rooms.iter().enumerate() {
                    list = list.child(
                        button(
                            ("room", i),
                            if i == self.config.active {
                                "check"
                            } else {
                                "chat"
                            },
                            &r.name,
                            if i == self.config.active {
                                BLUE
                            } else {
                                RAISED
                            },
                            cx,
                            move |v, w, cx| {
                                if i == v.config.active {
                                    v.close(w, cx)
                                } else {
                                    v.config.active = i;
                                    v.switch(w, cx)
                                }
                            },
                        )
                        .w_full()
                        .justify_start()
                        .mb_1()
                        .overflow_hidden(),
                    );
                }
                body = body
                    .child(list)
                    .child(button(
                        "new-room",
                        "plus",
                        "Start a new room",
                        RAISED,
                        cx,
                        |v, w, cx| v.enter(false, w, cx),
                    ))
                    .child(title("Join with a code", 14.).mt_3())
                    .child(
                        row()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(entry(&self.code, w, cx)))
                            .child(button(
                                "enter-room",
                                "",
                                "Join room",
                                BLUE,
                                cx,
                                |v, w, cx| v.enter(true, w, cx),
                            )),
                    )
                    .child(text(
                        "Switching rooms ends calls and clears this chat.",
                        13.,
                        GRAY,
                    ));
                "Your rooms"
            }
            Panel::Preferences => {
                body = self.edit_profile(w, cx);
                "Edit profile"
            }
            Panel::Person => {
                body = self.person_card(cx);
                "Profile"
            }
            Panel::Spatial => {
                body = self.sound_panel(cx);
                "Spatial audio"
            }
            Panel::Devices => {
                let devices = self.mesh.devices();
                body=body.child(text("Paired PCs reconnect automatically in this room. Forget a PC to disconnect it and require a fresh check.",14.,GRAY));
                let mut list = col()
                    .id("paired-list")
                    .overflow_y_scroll()
                    .max_h(px(314.))
                    .gap_2();
                if devices.is_empty() {
                    list = list.child(
                        text(
                            "No saved PCs yet. Open Sandio on both PCs and compare the numbers.",
                            14.,
                            LILAC,
                        )
                        .p_3(),
                    )
                }
                for (i, d) in devices.into_iter().enumerate() {
                    let status = if d.blocked {
                        "Blocked"
                    } else if self
                        .members
                        .contains_key(&u64::from_le_bytes(d.key[..8].try_into().unwrap()))
                    {
                        "Connected"
                    } else {
                        "Paired"
                    };
                    list = list.child(
                        row()
                            .gap_3()
                            .flex_none()
                            .bg(rgb(SIDE))
                            .rounded_lg()
                            .p_3()
                            .child(icon("screen", 21., LILAC))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(title(d.name.clone(), 15.).truncate())
                                    .child(text(
                                        format!(
                                            "{status}   ·   {:02X}{:02X} {:02X}{:02X}",
                                            d.key[0], d.key[1], d.key[2], d.key[3]
                                        ),
                                        13.,
                                        GRAY,
                                    )),
                            )
                            .child(button(
                                ("forget-pc", i),
                                "",
                                if d.blocked { "Unblock" } else { "Forget" },
                                RAISED,
                                cx,
                                move |v, _, cx| {
                                    if v.mesh.forget_device(&d).is_err() {
                                        v.notify("Couldn’t update this PC.", cx)
                                    }
                                },
                            )),
                    );
                }
                body = body.child(list);
                "Paired PCs"
            }
            Panel::Settings => {
                body = self.settings(cx);
                "Settings"
            }
            Panel::Leave => {
                body = body
                    .child(text(
                        "You’ll need the code to rejoin. Saved files stay in your inbox.",
                        14.,
                        GRAY,
                    ))
                    .child(
                        row()
                            .gap_2()
                            .justify_end()
                            .child(button("cancel", "", "Cancel", RAISED, cx, Self::close))
                            .child(button("leave", "", "Leave room", RED, cx, |v, w, cx| {
                                if v.mesh
                                    .forget_room(v.config.rooms[v.config.active].tag())
                                    .is_err()
                                {
                                    v.notify("Couldn’t clear saved PCs for this room.", cx);
                                    return;
                                }
                                v.config.rooms.remove(v.config.active);
                                v.config.active = 0;
                                v.switch(w, cx)
                            })),
                    );
                "Leave this room?"
            }
            Panel::Help => {
                let ips = self
                    .addresses
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("   ·   ");
                body=body.child(text("Check that both PCs are updated, in the same saved room and on the same home network. Allow Sandio on private networks in Windows Firewall.",14.,GRAY))
                    .child(title("This PC’s local address",14.).mt_2())
                    .child(text(if ips.is_empty(){"No network found".into()}else{ips},16.,LILAC))
                    .child(title("Connect to another PC manually",14.).mt_2())
                    .child(row().gap_2().child(div().flex_1().min_w_0().child(entry(&self.address,w,cx)))
                        .child(button("connect","","Connect",BLUE,cx,Self::connect)));
                "Can’t see each other?"
            }
            Panel::Control => {
                let viewers = self.mesh.host().map(|h| h.viewers()).unwrap_or_default();
                if let Some(id) = self.confirm.filter(|id| viewers.contains(id)) {
                    body=body.child(text(format!("{} will be able to use your mouse and keyboard. Only allow someone you trust. Press F8 to stop sharing.",self.device(id)),15.,INK))
                        .child(button("allow","mouse","Allow control",RED,cx,move|v,w,cx|{v.mesh.grant(Some(id));v.close(w,cx)}))
                        .child(button("cancel","","Cancel",RAISED,cx,Self::close));
                    "Give control?"
                } else {
                    body = body.child(text(
                        "Choose someone who is watching your screen.",
                        14.,
                        GRAY,
                    ));
                    let mut list = div().id("viewers").max_h(px(300.)).overflow_y_scroll();
                    for id in viewers {
                        list = list.child(
                            button(
                                ("controller", id as usize),
                                "mouse",
                                &self.device(id),
                                RAISED,
                                cx,
                                move |v, _, _| v.confirm = Some(id),
                            )
                            .w_full()
                            .mb_1(),
                        );
                    }
                    body = body.child(list);
                    "Give control"
                }
            }
        };
        let card = col()
            .w(px(match p {
                Panel::Spatial => 842.,
                Panel::Preferences => 868.,
                Panel::Share => 648.,
                _ => 530.,
            }))
            .p_6()
            .gap_3()
            .rounded(px(16.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .shadow_xl()
            .child(row().child(title(heading, 21.).flex_1()).child(button(
                "close-panel",
                "close",
                "",
                PANEL,
                cx,
                Self::close,
            )))
            .child(if matches!(p, Panel::Preferences | Panel::Person) {
                div()
                    .id("panel-content")
                    .max_h(px(508.))
                    .overflow_y_scroll()
                    .child(body)
                    .into_any_element()
            } else {
                body.into_any_element()
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        div()
            .id("scrim")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000099))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, w, cx| {
                    v.close(w, cx);
                    cx.notify()
                }),
            )
            .child(self.enter_panel(("panel", p as usize), card))
            .into_any_element()
    }

    fn picture_rect(&self) -> Option<(Bounds<Pixels>, f32, f32, f32)> {
        let (frame, bounds) = (self.frame.as_ref()?, self.rect.get()?);
        let size = frame.size(0);
        let (w, h) = (u32::from(size.width) as f32, u32::from(size.height) as f32);
        let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let scale = (bw / w).min(bh / h);
        Some((
            bounds,
            (bw - w * scale) * 0.5,
            (bh - h * scale) * 0.5,
            scale,
        ))
    }
    fn pointer_at(&self, pos: Point<Pixels>) -> bool {
        if !self.control {
            return false;
        }
        let Some((bounds, ox, oy, scale)) = self.picture_rect() else {
            return false;
        };
        let size = self.frame.as_ref().unwrap().size(0);
        let (w, h) = (u32::from(size.width) as f32, u32::from(size.height) as f32);
        let x = (f32::from(pos.x - bounds.left()) - ox) / (w * scale);
        let y = (f32::from(pos.y - bounds.top()) - oy) / (h * scale);
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return false;
        }
        self.remote(Remote::Move(
            (x * 65535.).round() as u16,
            (y * 65535.).round() as u16,
        ));
        true
    }

    fn screen_picture(&self, cx: &mut Cx) -> Div {
        if self.paused {
            return self.waiting(true);
        }
        if self.frame.is_none() {
            return self.waiting(false);
        }
        let bounds = self.rect.clone();
        let mut view = div()
            .id("stage-view")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(0x050608))
            .track_focus(&self.viewer)
            .child(self.playback.clone())
            .child(
                canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
                    .size_full(),
            );
        if self.control {
            for (button, id) in [
                (MouseButton::Left, 1),
                (MouseButton::Middle, 2),
                (MouseButton::Right, 3),
            ] {
                view = view
                    .on_mouse_down(
                        button,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            if v.pointer_at(e.position) {
                                v.viewer.focus(w, cx);
                                v.remote(Remote::Button(id, true));
                            }
                        }),
                    )
                    .on_mouse_up(
                        button,
                        cx.listener(move |v, _, _, _| v.remote(Remote::Button(id, false))),
                    )
                    .on_mouse_up_out(
                        button,
                        cx.listener(move |v, _, _, _| v.remote(Remote::Button(id, false))),
                    );
            }
            view = view
                .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, _| {
                    v.pointer_at(e.position);
                }))
                .on_scroll(cx.listener(|v, e: &ScrollEvent, _, _| {
                    let delta = e.delta.pixel_delta(px(20.)).y;
                    if delta != px(0.) && v.pointer_at(e.position) {
                        v.remote(Remote::Wheel(delta > px(0.)));
                    }
                }))
                .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                    if let Some(input) = key_event(&e.keystroke) {
                        v.remote(input);
                        cx.stop_propagation();
                    }
                }));
        }

        div().flex_1().min_h_0().overflow_hidden().child(view)
    }
}
impl Render for Room {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        if self
            .playing
            .as_ref()
            .is_some_and(|p| self.on_stage() || self.lines.front().is_none_or(|m| m.seq > p.seq))
        {
            self.stop_media(cx);
        }
        let main = if self.config.room().is_none() {
            self.welcome(w, cx)
        } else {
            let mut area = col().flex_1().min_w_0().h_full();
            if !self.viewing {
                area = area.child(self.header(cx));
            }
            area = area.child(self.notices(cx));
            if self.viewing {
                area = area.child(self.video(cx));
            } else if self.on_stage() {
                area = area.child(self.call_stage(cx));
            } else {
                self.unread = 0;
                area = area
                    .child(self.messages(cx))
                    .child(self.transfers(cx))
                    .child(self.compose(w, cx));
            }
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .when(!self.expanded, |d| d.child(self.sidebar(cx)))
                .child(self.enter_panel(
                    (
                        "area",
                        if self.viewing {
                            2usize
                        } else if self.on_stage() {
                            1
                        } else {
                            0
                        },
                    ),
                    area,
                ))
        };
        col()
            .size_full()
            .relative()
            .bg(rgb(BASE))
            .font_family("Segoe UI")
            .text_color(rgb(INK))
            .track_focus(&self.neutral)
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| v.finish_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| v.finish_drag(cx)),
            )
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "tab"
                    && v.join_tab
                    && v.config.room().is_none()
                    && v.modal.is_none()
                {
                    if v.name.focus_handle(cx).is_focused(w) {
                        v.code.focus_handle(cx).focus(w, cx)
                    } else {
                        v.name.focus_handle(cx).focus(w, cx)
                    }
                    cx.stop_propagation();
                    cx.notify()
                }
            }))
            .on_action(cx.listener(|v, _: &SendMessage, w, cx| v.submit(w, cx)))
            .on_action(cx.listener(|v, _: &Back, w, cx| {
                if v.menu.is_some() {
                    v.dismiss_menu(w, cx)
                } else if v.modal.is_some() {
                    v.close(w, cx)
                } else if let Some(p) = v.playing.as_mut().filter(|p| p.wide) {
                    p.wide = false;
                    if p.seq == v.seq {
                        v.scroll.scroll_to_bottom();
                    }
                } else if v.expanded {
                    v.expanded = false
                } else if v.on_stage() {
                    v.chat(w, cx)
                } else {
                    v.note = None
                }
                cx.notify()
            }))
            .on_drop(cx.listener(|v, paths: &ExternalPaths, _, cx| {
                if v.modal == Some(Panel::Preferences) {
                    if let [one] = paths.paths()
                        && one.extension().is_some_and(|e| {
                            e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm")
                        })
                    {
                        v.styling = true;
                        v.import_page(one.clone(), cx);
                    } else {
                        v.notify("Drop one .html profile here.", cx);
                    }
                } else if v.config.room().is_some() && v.modal.is_none() && !v.on_stage() {
                    if let [one] = paths.paths() {
                        v.stage_file(one.clone(), cx)
                    } else {
                        v.notify("Drop one file at a time.", cx)
                    }
                }
            }))
            .child(self.bar(cx))
            .child(main)
            .when(self.playing.as_ref().is_some_and(|p| p.wide), |d| {
                d.child(self.lightbox(cx))
            })
            .when_some(self.modal, |d, p| d.child(self.popup(p, w, cx)))
            .when_some(self.menu.as_ref(), |d, m| d.child(self.dropdown(m, w, cx)))
            .when_some(self.note.as_ref(), |d, s| {
                d.child(
                    row()
                        .absolute()
                        .bottom(px(if self.modal.is_none() { 88. } else { 16. }))
                        .w_full()
                        .justify_center()
                        .child(
                            self.enter_panel(
                                ("note", self.note_id),
                                row()
                                    .max_w(px(600.))
                                    .bg(rgb(RAISED))
                                    .border_1()
                                    .border_color(rgb(LINE))
                                    .rounded_lg()
                                    .px_4()
                                    .py_2()
                                    .shadow_lg()
                                    .child(text(s.clone(), 14., INK)),
                            ),
                        ),
                )
            })
    }
}

fn key_event(key: &Keystroke) -> Option<Remote> {
    let m = key.modifiers;
    if m.alt || m.platform || key.key == "escape" {
        return None;
    }
    let vk = match key.key.as_str() {
        "backspace" => 8,
        "tab" => 9,
        "enter" => 13,
        "space" => 32,
        "pageup" => 33,
        "pagedown" => 34,
        "end" => 35,
        "home" => 36,
        "left" => 37,
        "up" => 38,
        "right" => 39,
        "down" => 40,
        "insert" => 45,
        "delete" => 46,
        s if m.control && s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            u16::from(s.as_bytes()[0].to_ascii_uppercase())
        }
        _ if !m.control => {
            let c = key.key_char.as_ref()?.chars().next()?;
            return (!c.is_control()).then_some(Remote::Text(c));
        }
        _ => return None,
    };
    Some(Remote::Key(vk, m.control, m.shift))
}
