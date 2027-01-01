//! A single-room workspace. All calls, streams and transfers are visible in the room.
use crate::{
    Args, Back, SendMessage,
    icons::{icon, pointer},
    input::{self, TextInput},
    lan,
    mesh::{CallSignal, Event, Member, Mesh, PeerId},
    peer,
    room::{self, Config, Room as NetworkRoom},
    screen::{Input as Remote, Preset, Quality},
    sources::Source,
    trust::Tag,
};
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashSet},
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

// Dusk over the lake from the welcome picture: deep ink with a warm sand light.
const BASE: u32 = 0x0c0c11;
const SIDE: u32 = 0x14141b;
const PANEL: u32 = 0x1c1c25;
const RAISED: u32 = 0x2a2a36;
const LINE: u32 = 0x262631;
const INK: u32 = 0xf7f4ef;
const GRAY: u32 = 0xa29daa;
const ACCENT: u32 = 0xffab6e;
/// Text and icons on the accent.
const DARK: u32 = 0x2b1406;
const SAND: u32 = 0xffc79b;
const GREEN: u32 = 0x5fdcaa;
const RED: u32 = 0xd93d5a;
/// Quiet red behind a muted microphone.
const MUTED: u32 = 0x4a202c;
const ROSE: u32 = 0xff9fae;
type Cx<'a> = Context<'a, Room>;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Panel {
    Person,
    Spatial,
    Settings,
    Invite,
    Devices,
    Phone,
    Backup,
    Look,
    Emojis,
    Rooms,
    Preferences,
    Share,
    Control,
    Leave,
    Help,
    Channel,
    Rename,
    EditMessage,
    Handover,
    Nickname,
    Status,
    Roles,
    Sticker,
    Delete,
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
    /// The same page in plain words, when the simple editor made it.
    about: Entity<TextInput>,
    about_color: usize,
    own_page: bool,
    status: Entity<TextInput>,
    /// The voice channel whose status is being written. None is this person's own.
    status_for: Option<String>,
    role_form: Option<roles::RoleForm>,
    sticker: Option<String>,
    /// The folder with all accounts of this PC, and what is known about each.
    root: PathBuf,
    accounts: Vec<settings::Known>,
    deleting: bool,
    /// Whose saved profile was looked for already.
    recalled: HashSet<PeerId>,
    /// The open page of the settings.
    page: usize,
    endpoints: Option<(Vec<crate::voice::Endpoint>, Vec<crate::voice::Endpoint>)>,
    /// Whether the window covers the screen for a call or a stream.
    full: bool,
    extras: BTreeMap<Tag, roles::Extras>,
    /// The names people gave themselves, by their key.
    real: BTreeMap<String, String>,
    faces: Vec<Arc<Image>>,
    themes: Vec<Arc<Image>>,
    selected: Option<PeerId>,
    picking: bool,
    attachment: Option<PathBuf>,
    playing: Option<chat_media::Active>,
    saving: Option<(usize, Arc<crate::attachment::Player>)>,
    preparing: bool,
    /// Join, create or sign in, on the first screen.
    start: usize,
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
    /// The open vault, instead of a chat channel.
    vault: Option<vault::View>,
    jobs: BTreeMap<(Tag, String), peer::Job>,
    vaults: vault::Library,
    members: BTreeMap<PeerId, Member>,
    talking: HashSet<Option<PeerId>>,
    addresses: Vec<Ipv4Addr>,
    port_busy: bool,
    offline: bool,
    dht: bool,
    relays: Entity<TextInput>,
    rooms: BTreeMap<Tag, peer::Community>,
    room_looks: BTreeMap<Tag, looks::RoomLook>,
    look_turns: BTreeMap<Tag, Arc<()>>,
    room_emojis: BTreeMap<Tag, Vec<emoji::Emoji>>,
    emoji_turns: BTreeMap<Tag, Arc<()>>,
    emoji_draft: Option<emoji::Draft>,
    /// Who has the room on screen open, while a call in another room holds the live links.
    here: HashSet<PeerId>,
    channel: Option<(Tag, String)>,
    feeds: BTreeMap<(Tag, String), log::Feed>,
    changes: BTreeMap<u64, (usize, Option<String>)>,
    voice: Option<String>,
    voices: BTreeMap<PeerId, String>,
    field: Entity<TextInput>,
    editing: Option<usize>,
    channel_form: channels::Form,
    person_key: Option<String>,
    linking: Option<phone::Linking>,
    backup: Option<backup::Backup>,
    /// The action waiting for a second click.
    sure: Option<String>,
    joined: bool,
    muted: bool,
    deaf: bool,
    seq: usize,
    scroll: ScrollHandle,
    tail: Rc<Cell<messages::Tail>>,
    transfers: BTreeMap<(PeerId, bool), FileTask>,
    live: Option<Preset>,
    pick: Quality,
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
    /// When this PC last looked for people who are missing.
    sought: Instant,
    viewing: bool,
    paused: bool,
    menu: Option<menus::Menu>,
    picker: Option<picker::Picker>,
    thumbs: Vec<picker::Thumbnail>,
    local_share: calls::LocalShare,
    stills: BTreeMap<String, pictures::Still>,
    shelf: shelf::Shelf,
    /// When this room was opened, to tell "still looking" from "nobody there".
    since: Instant,
    updating: updates::Updating,
    people_open: bool,
    side_chat: bool,
    /// Where the main area is, for panels that are dragged over it.
    desk: Rc<Cell<Option<Bounds<Pixels>>>>,
    drag: Option<panels::Drag>,
    /// The window's handle, once it is known, and the size already asked for.
    window: Option<isize>,
    scaled: Option<u16>,
    /// Scrolled up, away from the newest message.
    away: bool,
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
    svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" width="40" height="40"><path fill="black" d="M4 15Q4 4 15 4H37L29 13H14Q12 13 12 15Q12 16 14 16H27Q36 16 36 25Q36 36 25 36H3L11 27H26Q28 27 28 25Q28 24 26 24H13Q4 24 4 15Z"/></svg>"#).size(px(n)).text_color(rgb(SAND))
}
fn button(
    id: impl Into<ElementId>,
    sym: &str,
    label: &str,
    bg: u32,
    cx: &mut Cx,
    f: impl Fn(&mut Room, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    let fg = match bg {
        ACCENT => DARK,
        GREEN => 0x06281c,
        RED => 0xffffff,
        _ => INK,
    };
    row()
        .id(id)
        .flex_none()
        .gap(px(8.))
        .justify_center()
        .h(px(36.))
        .px(px(if label.is_empty() { 10. } else { 14. }))
        .rounded(px(11.))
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
        .py(px(5.))
        .rounded(px(13.))
        .border_1()
        .border_color(rgb(if field.focus_handle(cx).is_focused(w) {
            ACCENT
        } else {
            LINE
        }))
        .bg(rgb(BASE))
        .child(field.clone())
}
mod backup;
mod banner;
mod calls;
mod card;
mod channels;
mod chat_media;
mod community;
mod emoji;
mod faces;
mod log;
mod messages;
mod moderation;
mod phone;
use community::{peer_id, rank, route};
use kit::*;
use log::Message;
mod floating;
mod kit;
mod layout;
mod looks;
mod markup;
mod menus;
mod panels;
mod picker;
mod pictures;
mod profiles;
mod roles;
mod settings;
mod shelf;
mod stage;
mod updates;
mod vault;
use crate::profile::Profile;
use panels::Which;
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
        mesh.updates.skip(&config.skipped);
        mesh.updates
            .on_exit
            .store(config.auto_update, Ordering::Relaxed);
        mesh.set_devices(config.devices.clone());
        mesh.set_profile(config.profile.clone());
        Self::listen(&mesh, w, cx);
        // The app's own, because this window is gone by then when it is closed from outside.
        let updates = mesh.updates.clone();
        App::on_app_quit(cx, move |_| {
            updates.finish();
            async {}
        })
        .detach();
        cx.observe_window_activation(w, |_, _, cx| cx.notify())
            .detach();
        cx.observe_window_visibility(w, |_, _, _, cx| cx.notify())
            .detach();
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
                        v.tick_updates(cx);
                        v.retry_posts(cx);
                        v.seek();
                        if v.live.is_some()
                            || v.watch.is_some()
                            || v.joined
                            || v.modal == Some(Panel::Share)
                            || v.modal == Some(Panel::Phone)
                            || v.since.elapsed() < Duration::from_secs(28)
                            || v.community().is_some_and(|r| r.state != "open")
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
        let composer = input::new(cx, "Message this channel", "");
        let name = input::new(cx, "Your name", &config.name);
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let code = input::new(cx, "Enter room code", "");
        if config.room().is_some() {
            composer.focus_handle(cx).focus(w, cx)
        } else {
            name.focus_handle(cx).focus(w, cx)
        }
        let mut room = Self {
            mesh,
            looks: Default::default(),
            preview: mine.clone(),
            draft: config.profile.clone(),
            html: input::new(cx, "HTML", ""),
            css: input::new(cx, "CSS", ""),
            styling: false,
            edit_css: false,
            about: input::page(cx, "", ""),
            about_color: 0,
            own_page: false,
            status: input::new(cx, "", ""),
            status_for: None,
            role_form: None,
            sticker: None,
            root: args.root,
            accounts: vec![],
            deleting: false,
            recalled: Default::default(),
            page: 0,
            endpoints: None,
            full: false,
            extras: Default::default(),
            real: Default::default(),
            mine,
            faces,
            themes,
            selected: None,
            picking: false,
            attachment: None,
            playing: None,
            saving: None,
            preparing: false,
            start: 0,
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
            vault: None,
            jobs: Default::default(),
            vaults: Default::default(),
            address: input::new(cx, "Local IP address", ""),
            members: BTreeMap::new(),
            talking: HashSet::new(),
            addresses: vec![],
            port_busy: false,
            offline: false,
            dht: false,
            relays: input::new(
                cx,
                "Optional relay public keys",
                &config.relays.as_deref().unwrap_or_default().join(", "),
            ),
            rooms: Default::default(),
            room_looks: Default::default(),
            look_turns: Default::default(),
            room_emojis: Default::default(),
            emoji_turns: Default::default(),
            emoji_draft: None,
            here: Default::default(),
            channel: None,
            feeds: Default::default(),
            changes: Default::default(),
            voice: None,
            voices: Default::default(),
            field: input::new(cx, "Name", ""),
            editing: None,
            channel_form: Default::default(),
            person_key: None,
            linking: None,
            backup: None,
            sure: None,
            joined: false,
            muted: false,
            deaf: false,
            seq: 0,
            scroll: ScrollHandle::new(),
            tail: Default::default(),
            transfers: BTreeMap::new(),
            live: None,
            pick: Quality {
                preset: config.quality,
                fps: if config.smooth { 60 } else { 30 },
                limit: config.video_limit,
            },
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
            sought: Instant::now(),
            viewing: false,
            paused: false,
            menu: None,
            picker: None,
            thumbs: vec![],
            local_share: Default::default(),
            stills: Default::default(),
            shelf: shelf::Shelf::open(&args.home),
            since: Instant::now(),
            updating: Default::default(),
            people_open: true,
            side_chat: false,
            desk: Default::default(),
            drag: None,
            window: None,
            scaled: None,
            away: false,
            source: Source::default(),
            live_source: Source::default(),
            share_audio: true,
            stream_muted: false,
            note: None,
            note_id: 0,
            probe: None,
            round: 0,
            config,
        };
        if room.config.room().is_none() {
            room.find_accounts()
        }
        room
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
            .map(|m| format!("{}  ({})", m.name, route(&m.ip)))
            .unwrap_or_else(|| "Disconnected".into())
    }
    fn who(&self, id: PeerId) -> String {
        self.members
            .get(&id)
            .map(|m| m.name.clone())
            .or_else(|| self.by_id(id).map(|m| m.name.clone()))
            .unwrap_or("Guest".into())
    }
    fn event(&mut self, e: Event, cx: &mut Cx) {
        match e {
            Event::Devices => {
                if self.mesh.pairing().is_some()
                    && !self.apart()
                    && matches!(self.modal, Some(Panel::Invite | Panel::Help | Panel::Rooms))
                {
                    self.modal = None;
                }
            }
            Event::Calling(id, signal) => self.signal(id, signal, cx),
            Event::Profile(id, p) => {
                // Known faces stay for messages and for people who are away.
                while self.looks.len() >= 80
                    && let Some(old) = self
                        .looks
                        .keys()
                        .find(|k| !self.members.contains_key(k))
                        .copied()
                {
                    self.looks.remove(&old);
                }
                self.keep_face(id, &p, cx);
                self.looks
                    .insert(id, Look::load(&p, &self.faces, &self.themes));
                // The same person looks the same on all their devices. The newest change wins.
                // Older versions don't say when, so there the main device decides.
                let mine = &self.config.profile;
                if self.mine(id)
                    && p != *mine
                    && (p.changed > mine.changed
                        || p.changed == 0
                            && mine.changed == 0
                            && self.mesh.signed_in()
                            && peer_id(&self.mesh.person()) == Some(id)
                            && p != Profile::default())
                {
                    self.adopt(p, cx)
                }
            }
            Event::Joined(m) => {
                self.probe = None;
                self.members.insert(m.id, m);
                self.relabel();
                self.sync_positions();
            }
            Event::Left(id) => {
                self.probe = None;
                if self.playing.as_ref().is_some_and(|p| {
                    self.lines()
                        .iter()
                        .any(|line| line.seq == p.seq && line.author == Some(id))
                }) {
                    self.stop_media(cx);
                }
                self.members.remove(&id);
                self.voices.remove(&id);
                self.signal(id, CallSignal::Cancel, cx);
                self.signal(id, CallSignal::Decline, cx);
                self.sync_positions();
                self.talking.remove(&Some(id));
                self.transfers.retain(|(p, _), _| *p != id);
                if self.confirm == Some(id) {
                    self.confirm = None;
                }
            }
            Event::RoomName(s) => {
                let live = self.mesh.tag();
                if let Some(r) = self.config.rooms.iter_mut().find(|r| Some(r.tag()) == live) {
                    r.name = room::clean_name(&s, "Home");
                }
            }
            Event::Renamed(id, s) => {
                if let Some(m) = self.by_id(id).filter(|m| peer_id(&m.key) == Some(id)) {
                    self.real.insert(m.key.clone(), s.clone());
                }
                if let Some(m) = self.members.get_mut(&id) {
                    m.name = s
                }
                self.relabel();
            }
            Event::Addresses(ips) => {
                self.port_busy = false;
                self.addresses = ips;
            }
            Event::PortBusy => self.port_busy = true,
            Event::Note(s) => self.notify(s, cx),
            Event::Voice(id, on, mute) => {
                if on {
                    self.answered(id);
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
                self.voice = None;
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
                let status = if !ok {
                    s
                } else if out {
                    format!("Sent to {}   ·   {s}", self.who(id))
                } else {
                    format!("Saved from {}   ·   {s}", self.who(id))
                };
                self.notify(status, cx)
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
    /// The same person looks the same on all their devices.
    fn adopt(&mut self, p: Profile, cx: &mut Cx) {
        self.mine = Look::load(&p, &self.faces, &self.themes);
        self.mesh.set_profile(p.clone());
        self.config.profile = p;
        self.save(cx);
    }
    fn show(&mut self, p: Panel, w: &mut Window, cx: &mut Cx) {
        self.stop_linking();
        self.backup = None;
        self.menu = None;
        if p == Panel::Share {
            self.source = if self.live.is_some() {
                self.live_source.clone()
            } else {
                Source::default()
            };
            if let Some(host) = self.mesh.host() {
                self.share_audio = host.audio.load(Ordering::Acquire);
            }
            self.open_picker(cx);
        }
        self.modal = Some(p);
        self.sure = None;
        self.emoji_draft = None;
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
                let status = self.status_of(&self.mesh.person()).unwrap_or_default();
                self.status = input::new(cx, "What’s going on?", &status);
                cx.observe(&self.status, |_, _, cx| cx.notify()).detach();
                self.set_code(&self.draft.html.clone(), &self.draft.css.clone(), cx);
                self.preview = self.mine.clone();
                self.name.focus_handle(cx)
            }
            Panel::Channel
            | Panel::EditMessage
            | Panel::Rename
            | Panel::Nickname
            | Panel::Status => self.field.focus_handle(cx),
            Panel::Rooms => self.code.focus_handle(cx),
            Panel::Help => self.address.focus_handle(cx),
            _ => self.neutral.clone(),
        };
        focus.focus(w, cx);
    }
    fn close(&mut self, w: &mut Window, cx: &mut Cx) {
        self.stop_linking();
        self.backup = None;
        self.menu = None;
        self.modal = None;
        self.sure = None;
        self.confirm = None;
        if self.viewing {
            self.viewer.focus(w, cx)
        } else if self.on_stage() || self.vault.is_some() {
            self.neutral.focus(w, cx)
        } else if self.config.room().is_some() {
            self.composer.focus_handle(cx).focus(w, cx)
        } else if self.start == 2 {
            self.neutral.focus(w, cx)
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
    /// Shows the chosen room. A call, stream or transfer in another room goes on.
    fn switch(&mut self, w: &mut Window, cx: &mut Cx) {
        let live = self
            .mesh
            .tag()
            .filter(|tag| self.busy() && self.config.rooms.iter().any(|r| r.tag() == *tag));
        self.away = false;
        self.clear_stills(cx);
        self.stop_media(cx);
        self.since = Instant::now();
        self.unread = 0;
        self.recall_faces(cx);
        if live.is_some() {
            self.collapsed = true;
            self.viewing = false;
            self.expanded = false;
            self.here.clear();
            if let Some(room) = self.config.room().cloned()
                && self.mesh.saved_room(room.tag()).is_none()
            {
                let sent = self.mesh.add_room(&room);
                self.command(sent, cx);
            }
            let view = self.tag().filter(|tag| live != Some(*tag));
            let sent = self.mesh.view_room(view);
            self.command(sent, cx);
        } else {
            self.side_chat = false;
            self.select_text(None, w, cx);
            if let Some((_, task)) = self.saving.take() {
                task.cancel();
            }
            self.attachment = None;
            self.attach(cx);
        }
        self.first_text(w, cx);
        self.refresh_media();
        self.code.update(cx, |i, cx| i.reset(w, cx));
        self.note = None;
        self.close(w, cx);
        self.save(cx);
    }
    /// Live links move to the room on screen, and whatever ran in the old one ends.
    fn attach(&mut self, cx: &mut Cx) {
        self.cancel_calls();
        self.incoming = None;
        self.preparing = false;
        if self.apart() {
            let _ = self.mesh.view_room(None);
        }
        self.here.clear();
        self.mesh.set_room(self.config.room().cloned());
        self.mesh.set_name(self.config.name.clone());
        self.members.clear();
        self.call_since = None;
        self.voices.clear();
        self.voice = None;
        self.sync_positions();
        self.talking.clear();
        self.transfers.clear();
        self.probe = None;
        self.joined = false;
        self.live = None;
        self.since = Instant::now();
        self.clear_view(cx);
        self.refresh_media();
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
        if !self.draft.valid() {
            self.notify("That’s too much for one page. Keep it under 8 KB.", cx);
            return;
        }
        if !self.mesh.signed_in() {
            self.config.name = room::clean_name(&self.name.read(cx).content, &self.config.name);
        }
        if self.draft != self.config.profile {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_millis() as u64);
            self.draft.changed = now.max(self.config.profile.changed + 1);
        }
        self.config.profile = self.draft.clone();
        self.mine = Look::load(&self.config.profile, &self.faces, &self.themes);
        self.mesh.set_profile(self.config.profile.clone());
        self.mesh.set_name(self.config.name.clone());
        self.save(cx);
        let status = card::short(&self.status.read(cx).content);
        if self.config.room().is_some()
            && status != self.status_of(&self.mesh.person()).unwrap_or_default()
        {
            let sent = self.mesh.set_status(&status);
            self.command(sent, cx);
        }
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
            Some(Panel::Help) if self.relays.focus_handle(cx).is_focused(w) => {
                self.save_relays(w, cx)
            }
            Some(Panel::Help) => self.connect(w, cx),
            Some(Panel::Rename | Panel::Channel) => self.save_channel(w, cx),
            Some(Panel::EditMessage) => self.save_edit(w, cx),
            Some(Panel::Emojis) => self.save_emoji(w, cx),
            Some(Panel::Preferences) if self.styling => {
                let field = if self.edit_css { &self.css } else { &self.html };
                field.update(cx, |i, cx| i.newline(w, cx))
            }
            Some(Panel::Preferences) if self.about.focus_handle(cx).is_focused(w) => {
                self.about.update(cx, |i, cx| i.newline(w, cx))
            }
            Some(Panel::Preferences) => self.save_name(w, cx),
            Some(Panel::Nickname) => self.save_nickname(w, cx),
            Some(Panel::Status) => self.save_status(w, cx),
            Some(Panel::Roles) if self.role_form.is_some() => self.save_role(w, cx),
            Some(Panel::Rooms) if !self.mesh.signed_in() => self.enter(true, w, cx),
            Some(Panel::Phone) => self.link_code(w, cx),
            Some(Panel::Backup) => self.save_backup(w, cx),
            Some(_) => {}
            None if self.config.room().is_none() => {
                if self.start < 2 && !self.mesh.signed_in() {
                    self.enter(self.start == 0, w, cx)
                }
            }
            None if self.viewing && self.viewer.is_focused(w) => {
                self.remote(Remote::Key(13, false, false))
            }
            None if self.on_stage() && !self.side_chat => {}
            None if self.vault.is_some() && !self.on_stage() => self.submit_vault(w, cx),
            None => {
                let Some(key) = self.channel.clone().filter(|key| self.can_post(key)) else {
                    return;
                };
                let body = self.composer.read(cx).content.trim().to_owned();
                if body.len() > 8192 || body.contains('\0') {
                    self.notify("Use up to 8192 bytes of text.", cx);
                    return;
                }
                if self.attachment.is_some() && self.apart() {
                    self.notify(
                        "Files go out once your call ends. Text and vaults work right away.",
                        cx,
                    );
                    return;
                }
                if self
                    .attachment
                    .as_ref()
                    .is_some_and(|p| crate::attachment::kind(p).is_some())
                {
                    if self.preparing {
                        self.notify("Finishing your previous preview…", cx);
                        return;
                    }
                    if let Some(path) = self.attachment.take() {
                        self.share_media(path, key, body, cx);
                    }
                } else if !self.send_attachment(cx)
                    || (!body.is_empty() && !self.enqueue(key, body, None, cx))
                {
                    return;
                }
                self.composer.update(cx, |i, cx| i.reset(w, cx));
                self.composer.focus_handle(cx).focus(w, cx);
            }
        }
        cx.notify();
    }
    fn stage_file(&mut self, path: PathBuf, cx: &mut Cx) {
        self.attachment = Some(path);
        // The message box grows. Keep the newest message above it.
        if !self.away {
            self.scroll.scroll_to_bottom();
        }
        cx.notify()
    }
    fn pick_file(&mut self, _: &mut Window, cx: &mut Cx) {
        self.choose(Picker::File, cx)
    }
    fn send_attachment(&mut self, cx: &mut Cx) -> bool {
        let Some(path) = self.attachment.as_ref() else {
            return true;
        };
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
        if self.joined {
            if let Some(channel) = self.voice.clone() {
                self.clear_voice_status(&channel)
            }
            self.cancel_calls();
            self.talking.remove(&None);
            self.joined = false;
            self.call_since = None;
            self.voice = None;
            self.mesh.voice_channel(None);
            self.sync_positions();
            self.close(w, cx);
            return;
        }
        if self.incoming.is_some() {
            self.return_to_call(w, cx);
        }
        if let Some(channel) = self.voice_choice() {
            self.join_voice(channel.id.clone(), w, cx)
        } else {
            self.notify("No available voice channel.", cx)
        }
    }
    fn start_watch(&mut self, id: PeerId, w: &mut Window, cx: &mut Cx) {
        self.return_to_call(w, cx);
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
        self.keep_quality(cx);
        if !self.source.target.available() {
            self.notify("Source closed. Select another screen or window.", cx);
            return;
        }
        self.close_picker(cx);
        self.live_source = self.source.clone();
        self.mesh
            .go_live(self.pick, self.share_audio, self.source.target);
        self.live = Some(self.pick.preset);
        self.close(w, cx);
    }
    fn keep_quality(&mut self, cx: &mut Cx) {
        self.config.quality = self.pick.preset;
        self.config.smooth = self.pick.fps > 30;
        self.config.video_limit = self.pick.limit;
        self.save(cx);
    }
    /// Takes effect at once, also while people are watching.
    fn set_quality(&mut self, quality: Quality, cx: &mut Cx) {
        self.pick = quality;
        self.keep_quality(cx);
        if self.live.is_some() {
            self.live = Some(quality.preset);
            self.mesh.set_quality(quality);
        }
        cx.notify();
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
    fn invitation(&self, cx: &mut Cx) -> Div {
        let code = self.config.room().unwrap().code();
        col()
            .gap_4()
            .items_center()
            .text_center()
            .child(badge_icon("invite", 64., SAND))
            .child(
                col()
                    .gap_1()
                    .items_center()
                    .child(title("Bring your friends in", 23.))
                    .child(text(
                        "Send them this code privately. They choose Join a room and type it.",
                        14.5,
                        GRAY,
                    )),
            )
            .child(
                row()
                    .gap_4()
                    .pl_5()
                    .pr_2()
                    .py_2()
                    .rounded(px(16.))
                    .bg(rgb(BASE))
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(text(code, 20., SAND).font_family("Consolas"))
                    .child(button("copy", "copy", "Copy", ACCENT, cx, Self::copy_code)),
            )
            .child(text(
                "You’ll both see the same numbers before anyone gets in.",
                13.,
                GRAY,
            ))
    }
    fn notices(&self, cx: &mut Cx) -> Div {
        let mut area = col().flex_none();
        if self.community().is_some_and(|r| r.conflict) {
            area = area.child(
                text(
                    "Another community may use this code. The rooms stay separate.",
                    13.,
                    GRAY,
                )
                .px_4()
                .py_1(),
            );
        }
        if let Some(notice) = self.restored_notice(cx) {
            area = area.child(notice)
        }
        if self.members.is_empty() && self.open().is_some_and(|r| r.dropped) {
            area = area.child(
                row()
                    .gap_3()
                    .px_5()
                    .py_2()
                    .bg(rgb(PANEL))
                    .child(icon("leave", 18., SAND))
                    .child(
                        text(
                            "It looks like you were removed from this room. New messages won’t reach anyone.",
                            14.,
                            INK,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(button("dropped-leave", "", "Leave", RAISED, cx, |v, w, cx| {
                        v.show(Panel::Leave, w, cx)
                    })),
            );
        }
        if !self.apart()
            && let Some(p) = self.mesh.pairing()
        {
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
                    ACCENT,
                    cx,
                    move |v, _, cx| {
                        if v.mesh.answer(check, true).is_err() {
                            v.notify("Connection expired. Wait for the next check.", cx)
                        }
                    },
                ));
            }
            area = area.child(self.enter_panel(
                "approval",
                row()
                    .mx_3()
                    .mt_3()
                    .p_3()
                    .gap_3()
                    .rounded(px(18.))
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(ACCENT).opacity(0.35))
                    .child(badge_icon("invite", 44., SAND))
                    .child(
                        col()
                            .gap(px(2.))
                            .min_w_0()
                            .flex_1()
                            .child(
                                row()
                                    .gap_3()
                                    .child(title(p.label(), 20.).font_family("Consolas"))
                                    .child(chip(route(&p.ip), GRAY)),
                            )
                            .child(if p.accepted {
                                row()
                                    .gap_2()
                                    .child(spinner("approval-busy", 14., SAND))
                                    .child(text("Waiting for the other device to confirm…", 13.5, SAND))
                            } else {
                                text(
                                    "Does the other device show the same numbers? Compare them in a call before you approve.",
                                    13.5,
                                    GRAY,
                                )
                            }),
                    )
                    .child(actions),
            ));
        }
        if self.port_busy {
            area = area.child(
                text(
                    "Local discovery is busy. Close other copies of Sandio to retry.",
                    14.,
                    INK,
                )
                .mx_3()
                .mt_3()
                .px_4()
                .py_3()
                .rounded(px(14.))
                .bg(rgb(MUTED)),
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
                        && (!self.apart() || self.watch.is_some())
                        && (!self.on_stage() || !self.same_voice(m.id) || self.watch.is_some())
                })
                .take(if self.on_stage() { 1 } else { 2 })
            {
                let id = m.id;
                area = area.child(
                    self.enter_panel(
                        ("live-banner", id),
                        row()
                            .mx_3()
                            .mt_3()
                            .p_2()
                            .gap_3()
                            .rounded(px(16.))
                            .bg(rgb(PANEL))
                            .child(badge_icon("screen", 36., SAND))
                            .child(
                                title(format!("{} is sharing their screen", m.name), 14.)
                                    .flex_1()
                                    .truncate(),
                            )
                            .child(
                                button(
                                    ("watch-banner", id as usize),
                                    "",
                                    if self.watch == Some(id) {
                                        "Back to screen"
                                    } else {
                                        "Watch"
                                    },
                                    ACCENT,
                                    cx,
                                    move |v, w, cx| v.start_watch(id, w, cx),
                                )
                                .rounded_full(),
                            )
                            .when(self.watch == Some(id), |r| {
                                r.child(round(
                                    "stop-in-chat",
                                    "close",
                                    "Stop watching",
                                    34.,
                                    (PANEL, GRAY),
                                    cx,
                                    Self::stop_watch,
                                ))
                            }),
                    ),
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
                .mx_3()
                .mb_2()
                .bg(rgb(PANEL))
                .rounded(px(16.))
                .p(px(10.))
                .gap_3()
                .child(badge_icon(if out { "send" } else { "download" }, 40., SAND));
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
                    div().mt_2().h(px(5.)).rounded_full().bg(rgb(RAISED)).child(
                        div().h_full().rounded_full().bg(rgb(ACCENT)).with_spring(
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
                        ACCENT,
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
                body = self
                    .invitation(cx)
                    .when(self.level() >= 3, |d| {
                        d.child(self.careful(
                            "reset-invite".into(),
                            "Reset invite code",
                            "Stop the old code working?",
                            cx,
                            |v, _, cx| {
                                if let Some(tag) = v.tag() {
                                    v.command(v.mesh.reset_invite(tag), cx);
                                }
                            },
                        ))
                    })
                    .child(self.ban_list(cx));
                ""
            }
            Panel::Channel | Panel::Rename => {
                body = self.channel_editor(w, cx);
                if p == Panel::Rename {
                    "Rename room"
                } else if self.channel_form.id.is_some() {
                    "Edit channel"
                } else {
                    "Add channel"
                }
            }
            Panel::EditMessage => {
                body = body.child(entry(&self.field, w, cx)).child(button(
                    "save-message",
                    "check",
                    "Save changes",
                    ACCENT,
                    cx,
                    Self::save_edit,
                ));
                "Edit message"
            }
            Panel::Handover => {
                body = self.handover(cx);
                "Transfer ownership?"
            }
            Panel::Rooms if self.mesh.signed_in() => {
                body = body.child(text(
                    "This PC follows your main device. Join or create rooms there and they show up here by themselves.",
                    14.,
                    GRAY,
                ));
                "Add a room"
            }
            Panel::Rooms => {
                body = body
                    .child(text("Join a friend’s room with its code.", 14., GRAY))
                    .child(
                        row()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(entry(&self.code, w, cx)))
                            .child(
                                button("enter-room", "", "Join room", ACCENT, cx, |v, w, cx| {
                                    v.enter(true, w, cx)
                                })
                                .h(px(42.)),
                            ),
                    )
                    .child(div().h(px(1.)).my_1().bg(rgb(LINE)))
                    .child(choice(
                        "new-room",
                        "plus",
                        "Create a new room",
                        "You become its owner and get a code to share.",
                        cx,
                        |v, w, cx| v.enter(false, w, cx),
                    ));
                "Add a room"
            }
            Panel::Preferences => {
                body = self.edit_profile(w, cx);
                "Edit profile"
            }
            Panel::Person => {
                body = self.person_page(cx);
                ""
            }
            Panel::Sticker => {
                body = self.sticker_page(cx);
                ""
            }
            Panel::Nickname => {
                body = self.nickname_panel(w, cx);
                "Rename for yourself"
            }
            Panel::Status => {
                body = self.status_panel(w, cx);
                if self.status_for.is_some() {
                    "What is this channel up to?"
                } else {
                    "Your status"
                }
            }
            Panel::Roles => {
                body = self.roles_panel(w, cx);
                match &self.role_form {
                    Some(f) if f.fresh() => "New role",
                    Some(_) => "Change role",
                    None => "Roles",
                }
            }
            Panel::Spatial => {
                body = self.sound_panel(cx);
                "3D sound"
            }
            Panel::Devices => {
                let devices = self
                    .tag()
                    .map_or_else(Vec::new, |t| self.mesh.devices_in(t));
                body=body.child(text("These records are local. Forgetting a device does not remove its room membership.",14.,GRAY));
                let mut list = col()
                    .id("paired-list")
                    .overflow_y_scroll()
                    .max_h(px(314.))
                    .gap_2();
                if devices.is_empty() {
                    list = list.child(text("No devices saved yet.", 14., SAND).p_3())
                }
                for (i, d) in devices.into_iter().enumerate() {
                    let status = if d.blocked {
                        "Blocked"
                    } else if !self.apart()
                        && self
                            .members
                            .contains_key(&u64::from_le_bytes(d.key[..8].try_into().unwrap()))
                    {
                        "Connected"
                    } else {
                        "Known"
                    };
                    list = list.child(
                        row()
                            .gap_3()
                            .flex_none()
                            .bg(rgb(SIDE))
                            .rounded(px(14.))
                            .p_3()
                            .child(badge_icon("screen", 36., SAND))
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
                "Saved devices"
            }
            Panel::Phone => {
                body = self.phone_panel(w, cx);
                "Your devices"
            }
            Panel::Backup => {
                body = self.backup_panel(w, cx);
                self.backup_heading()
            }
            Panel::Look => {
                body = self.look_panel(cx);
                "Room picture and banner"
            }
            Panel::Emojis => {
                body = self.emoji_panel(w, cx);
                "Emojis"
            }
            Panel::Settings => {
                body = self.settings(w, cx);
                "Settings"
            }
            Panel::Delete => {
                body = self.delete_panel(cx);
                "Delete this account?"
            }
            Panel::Leave => {
                body = self.leave_dialog(cx);
                "Leave this room?"
            }
            Panel::Help => {
                let ips = self
                    .addresses
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("   ·   ");
                body=body.child(text("Open the same room on both PCs. Sandio can connect over the internet or a local network.",14.,GRAY))
                    .child(title("This PC’s local address",14.).mt_2())
                    .child(text(if ips.is_empty(){"No local address".into()}else{ips},16.,SAND))
                    .child(title("Connect on the local network",14.).mt_2())
                    .child(row().gap_2().child(div().flex_1().min_w_0().child(entry(&self.address,w,cx)))
                        .child(button("connect","","Connect",ACCENT,cx,Self::connect)))
                    .child(title("Relay keys · Optional",14.).mt_2())
                    .child(text("Separate public keys with commas. Relays are used only if a direct connection fails.",13.,GRAY))
                    .child(row().gap_2().child(div().flex_1().min_w_0().child(entry(&self.relays,w,cx)))
                        .child(button("relay-save","","Save",ACCENT,cx,Self::save_relays)));
                "Connection help"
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
        let whole = matches!(p, Panel::Person | Panel::Sticker);
        let card = col()
            .w(px(match p {
                Panel::Spatial => 842.,
                Panel::Preferences => 900.,
                Panel::Share => 800.,
                Panel::Settings => 780.,
                Panel::Person => 430.,
                _ => 520.,
            }))
            .p(px(if whole { 10. } else { 20. }))
            .gap_4()
            .rounded(px(if whole { 28. } else { 24. }))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .shadow_2xl()
            .when(!whole, |d| d.child(row().child(title(heading, 20.).flex_1()).child(round(
                "close-panel",
                "close",
                "Close",
                34.,
                (RAISED, GRAY),
                cx,
                Self::close,
            ))))
            .child(
                if matches!(
                    p,
                    Panel::Rooms
                        | Panel::Phone
                        | Panel::Help
                ) {
                    div()
                        .id("panel-content")
                        .max_h((w.viewport_size().height - px(150.)).min(px(660.)))
                        .overflow_y_scroll()
                        .child(body)
                        .into_any_element()
                } else {
                    body.into_any_element()
                },
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        div()
            .id("scrim")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x060609b8))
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
            .rounded(px(18.))
            .bg(rgb(0x050507))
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

        div().flex_1().min_h_0().mx_3().child(view)
    }
}
impl Render for Room {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.local_share.prepare(
            self.live
                .filter(|_| self.config.share_preview)
                .map(|_| self.live_source.target),
            cx,
        );
        self.fit_scale(w, cx);
        self.fill_screen(w, cx);
        kit::cover(self.menu.is_some(), self.modal.is_some());
        if self.apart() && !self.busy() {
            self.attach(cx);
        }
        if self.modal != Some(Panel::Share) {
            self.close_picker(cx);
        }
        let chatting = !self.on_stage() || self.side_chat;
        if chatting && self.open().is_some() {
            self.load_stills(cx);
        }
        if self.playing.as_ref().is_some_and(|p| {
            !chatting
                || (p.file.is_none()
                    && !self
                        .lines()
                        .iter()
                        .any(|m| m.seq == p.seq && m.media.is_some()))
        }) {
            self.stop_media(cx);
        }
        let main = if self.config.room().is_none() {
            self.welcome(w, cx)
        } else {
            let mut area = island().flex_1().min_w_0().h_full();
            let open = self.open().is_some();
            if open && self.on_stage() && !self.viewing {
                area = area.child(self.stage_header(cx));
            } else if open && !self.viewing && self.vault.is_none() {
                area = area.child(self.header(cx));
            }
            if open && self.presence().2 {
                area = area.child(div().px_4().child(beam("connecting")));
            }
            area = area.child(self.notices(cx));
            if chatting && open {
                self.unread = 0;
                if let Some(key) = &self.channel
                    && let Some(feed) = self.feeds.get_mut(key)
                {
                    feed.unread = false;
                }
            }
            if !open {
                area = area.child(self.room_status(cx));
            } else if self.viewing {
                area = area.child(self.video(cx));
            } else if self.on_stage() {
                area = area.child(self.call_stage(w, cx));
            } else if self.vault.is_some() {
                area = area.child(self.vault_page(w, cx).flex_1().min_h_0());
            } else {
                area = area
                    .child(self.messages(cx))
                    .child(self.transfers(cx))
                    .child(self.compose(w, cx));
            }
            let wide = w.viewport_size().width >= px(1040.);
            let squeezed = w.viewport_size().width < px(1100.);
            let side = if !open {
                None
            } else if self.on_stage() && self.side_chat {
                let head = row()
                    .h(px(58.))
                    .flex_none()
                    .gap_2()
                    .pl_2()
                    .pr_3()
                    .child(self.chat_picker(cx))
                    .child(div().flex_1())
                    .child(round(
                        "close-side",
                        "close",
                        "Hide chat",
                        34.,
                        (SIDE, GRAY),
                        cx,
                        |v, _, _| v.side_chat = false,
                    ));
                Some((
                    Which::Chat,
                    col()
                        .child(self.grip("move-chat", Which::Chat, head, cx))
                        .child(self.messages(cx))
                        .child(self.transfers(cx))
                        .child(self.compose(w, cx)),
                ))
            } else if !self.on_stage() && self.people_open && wide {
                Some((Which::People, self.people_panel(cx)))
            } else {
                None
            };
            let area = div().child(self.enter_panel(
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
                area.size_full(),
            ));
            let sidebar = !self.expanded && !(squeezed && self.side_chat && self.on_stage());
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .p_2()
                .when(!self.expanded, |d| d.pt_0())
                .when(sidebar, |d| {
                    d.child(self.sidebar(cx).h_full())
                        .child(self.side_handle(cx))
                })
                .child(self.desk(area, side, cx))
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
                if v.playing.as_ref().is_some_and(|p| p.wide)
                    && matches!(e.keystroke.key.as_str(), "left" | "right")
                {
                    v.step_media(e.keystroke.key == "right", cx);
                    cx.stop_propagation();
                }
                if e.keystroke.key == "a"
                    && e.keystroke.modifiers.control
                    && v.vault.is_some()
                    && !v.on_stage()
                    && v.modal.is_none()
                {
                    v.pick_all();
                    cx.stop_propagation();
                    cx.notify()
                }
                if e.keystroke.key == "tab"
                    && v.start == 0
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
                } else if v.playing.as_ref().is_some_and(|p| p.wide) {
                    v.close_lightbox(cx)
                } else if !v.on_stage() && v.vault.is_some() {
                    v.cancel_vault(w, cx)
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
                } else if v.writable() && v.modal.is_none() && (!v.on_stage() || v.side_chat) {
                    if v.apart() {
                        v.notify(
                            "Files go out once your call ends. Text and vaults work right away.",
                            cx,
                        )
                    } else if let [one] = paths.paths() {
                        v.stage_file(one.clone(), cx)
                    } else {
                        v.notify("Drop one file at a time.", cx)
                    }
                }
            }))
            .when(!self.expanded, |d| d.child(self.bar(cx)))
            .child(main)
            .when(self.playing.as_ref().is_some_and(|p| p.wide), |d| {
                d.child(self.lightbox(cx))
            })
            .children(self.drag_cover(cx))
            .children(self.update_card(cx))
            .children(self.call_notice(cx))
            .when_some(self.modal, |d, p| d.child(self.popup(p, w, cx)))
            .when_some(self.menu.as_ref(), |d, m| d.child(self.dropdown(m, w, cx)))
            .when_some(self.note.as_ref(), |d, s| {
                d.child(
                    row()
                        .absolute()
                        .bottom(px(if self.modal.is_none() { 98. } else { 20. }))
                        .w_full()
                        .justify_center()
                        .child(
                            self.enter_panel(
                                ("note", self.note_id),
                                row()
                                    .max_w(px(600.))
                                    .bg(rgb(RAISED))
                                    .border_1()
                                    .border_color(rgb(0x3a3a48))
                                    .rounded(px(16.))
                                    .px_5()
                                    .py_3()
                                    .shadow_xl()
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

impl Room {
    /// A call or a stream in full screen covers the whole monitor.
    fn fill_screen(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.expanded && !self.on_stage() {
            self.expanded = false
        }
        if self.full == self.expanded {
            return;
        }
        self.full = self.expanded;
        let want = self.full;
        cx.spawn_in(w, async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;
            let _ = cx.update(|w, _| {
                if w.is_fullscreen() != want {
                    w.toggle_fullscreen()
                }
            });
        })
        .detach()
    }
    /// Keeps the interface at the size that was chosen, also on another monitor.
    fn fit_scale(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(hwnd) = self.window.or_else(crate::scale::find) else {
            return;
        };
        self.window = Some(hwnd);
        let dpi = crate::scale::screen(hwnd).dpi(self.config.scale);
        let now = w.scale_factor();
        if (now - f32::from(dpi) / 96.).abs() < 0.005 {
            self.scaled = None;
            return;
        }
        if self.scaled.replace(dpi) == Some(dpi) {
            return;
        }
        // Outside of any update: Windows calls back into the window right away.
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;
            crate::scale::apply(hwnd, dpi, now)
        })
        .detach()
    }
}
