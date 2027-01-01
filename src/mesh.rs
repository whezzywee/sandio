//! The mesh: one encrypted link to every other person in the room. The UI
//! talks to the mesh, each link runs on its own thread, and media (voice,
//! screen frames) moves between threads without passing through the UI.
use crate::{
    files::{self, Incoming},
    lan::{BLOCK, Key, Link, Outbox, VideoSlot},
    peer,
    profile::Profile,
    room::Room,
    screen::{self, Host, Input, Picture, Preset, Quality, Viewer},
    spatial::Spatial,
    voice::{self, Call, Mixer},
};
use anyhow::{Context, Result, ensure};
use crossbeam_channel::{Sender, bounded, select, tick};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    net::{Ipv4Addr, SocketAddrV4},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub mod pairing;
pub type PeerId = u64;
pub type Events = async_channel::Sender<(u64, Event)>;
const VERSION: u32 = 4;
const BURST: usize = 32;

#[derive(Clone, Debug)]
pub struct Member {
    pub id: PeerId,
    pub name: String,
    pub ip: String,
    pub voice: bool,
    pub muted: bool,
    pub live: Option<Preset>,
}

#[derive(Serialize, Deserialize, Copy, Clone, Debug, PartialEq, Eq)]
pub enum CallSignal {
    Ring,
    Decline,
    Cancel,
}
pub enum Event {
    Calling(PeerId, CallSignal),
    Tested(PeerId, u64, f64),
    Addresses(Vec<Ipv4Addr>),
    Joined(Member),
    Left(PeerId),
    Renamed(PeerId, String),
    Profile(PeerId, Profile),
    RoomName(String),
    Note(String),
    Voice(PeerId, bool, bool),
    /// Our own call ended without us asking (device lost, no microphone).
    VoiceLost,
    DeviceError,
    Speaking(Option<PeerId>, bool),
    Live(PeerId, Option<Preset>),
    /// Our own share ended without us asking (F8, error).
    HostEnded(String),
    Viewers,
    /// The share we were watching ended.
    WatchEnded,
    Control(PeerId, bool),
    Paused(PeerId, bool),
    PortBusy,
    Devices,
    Picture,
    Cursor,
    Offer(PeerId, String, u64),
    Progress(PeerId, bool, String, u64, u64),
    Finish(PeerId, bool, String, bool),
}

pub enum Command {
    Fetch(u64, u64, Sender<Vec<u8>>),
    Measure(u64),
    Leave,
    Name(String),
    Profile(Profile),
    Calling(CallSignal),
    Voice(Option<String>, bool),
    Live(Option<Preset>),
    Watch(bool),
    PreferJpeg,
    Access(Option<u64>),
    Paused(bool),
    Input(u64, Option<Input>, Input),
    Send(PathBuf),
    Accept(bool),
    Cancel(bool),
}

#[derive(Serialize, Deserialize)]
enum Control {
    Hello {
        v: u32,
        instance: u64,
        #[serde(default)]
        media_v3: bool,
        #[serde(default)]
        media_v4: bool,
        #[serde(default)]
        video_feedback: bool,
        #[serde(default)]
        extras: bool,
        #[serde(default)]
        release: Option<crate::updates::Release>,
        name: String,
        room: String,
        voice: Option<String>,
        muted: bool,
        live: Option<Preset>,
    },
    Fetch(u64, u64, u64),
    Report(screen::Report),
    Ping,
    ProbeEnd(u64),
    ProbeAck(u64),
    Name(String),
    Profile(Profile),
    Calling(CallSignal),
    Voice(Option<String>, bool),
    Live(Option<Preset>),
    Watch(bool),
    PreferJpeg,
    Access(Option<u64>),
    Paused(bool),
    Input(u64, Input),
    Offer(u64, String, u64),
    Accept(u64),
    Ack(u64, u64),
    Cancel(u64, bool),
    Done(u64),
}

// One pending motion per control grant. Clicks take the preceding position
// with them so dragging, scrolling and release retain their order.
#[derive(Default)]
struct Motion {
    access: Option<u64>,
    latest: Option<Input>,
}
impl Motion {
    fn grant(&mut self, access: Option<u64>) {
        self.access = access;
        self.latest = None;
    }
    fn queue(&mut self, event: Input, cmd: &Sender<Command>) {
        let Some(serial) = self.access else { return };
        if matches!(event, Input::Move(..)) {
            self.latest = Some(event)
        } else {
            let _ = cmd.try_send(Command::Input(serial, self.latest.take(), event));
        }
    }
}
struct Peer {
    endpoint: Option<Arc<peer::Endpoint>>,
    key: Key,
    motion: Arc<Mutex<Motion>>,
    compatible: bool,
    generation: u64,
    cmd: Sender<Command>,
    out: Outbox,
    voice: Arc<Mutex<Option<String>>>,
}

pub struct Mesh {
    pub(crate) book: Mutex<crate::trust::Book>,
    requests: Mutex<Vec<pairing::Request>>,
    pub(crate) engine: peer::Client,
    pub(crate) seed: Key,
    approvals: Mutex<HashMap<(crate::trust::Tag, Key), Key>>,
    pub key: Key,
    pub dir: PathBuf,
    instance: u64,
    events: Events,
    room: RwLock<Option<Room>>,
    generation: AtomicU64,
    name: Mutex<String>,
    profile: Mutex<Profile>,
    peers: Mutex<HashMap<PeerId, Peer>>,
    published: Mutex<HashMap<u64, std::sync::Weak<crate::attachment::Local>>>,
    channel: Mutex<Option<String>>,
    devices: Mutex<Arc<voice::Devices>>,
    voice_stop: Mutex<Option<Arc<AtomicBool>>>,
    in_voice: AtomicBool,
    muted: AtomicBool,
    pub suppress: AtomicBool,
    pub updates: Arc<crate::updates::Updates>,
    deaf: AtomicBool,
    mixer: Arc<Mixer>,
    host: Mutex<Option<Arc<Host>>>,
    watching: Mutex<Option<(PeerId, Sender<screen::ReceivedFrame>)>>,
    picture: Mutex<Arc<Picture>>,
}

fn valid_channel(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
pub fn peer_id(key: &Key) -> PeerId {
    u64::from_le_bytes(key[..8].try_into().unwrap())
}
fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && crate::room::clean_name(s, "") == s
}

impl Mesh {
    pub fn new(dir: &Path, events: Events, room: Option<Room>, name: String) -> Result<Arc<Self>> {
        let mut instance = [0; 8];
        getrandom::fill(&mut instance).map_err(|e| anyhow::anyhow!("{e}"))?;
        let name = crate::room::clean_name(&name, "Player");
        let book = crate::trust::Book::open(dir)?;
        use blake2::{Blake2s256, Digest};
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let seed: Key = book.seed.unwrap_or_else(|| {
            Blake2s256::new()
                .chain_update(b"sandio/p2p-identity/v1")
                .chain_update(book.identity)
                .finalize()
                .into()
        });
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed)
            .map_err(|_| anyhow::anyhow!("Invalid device identity"))?;
        Ok(Arc::new(Self {
            key: pair.public_key().as_ref().try_into()?,
            seed,
            engine: peer::Client::new(crate::room::Config::load(dir)?, room.as_ref(), &name),
            book: Mutex::new(book),
            requests: Mutex::default(),
            approvals: Mutex::default(),
            dir: dir.to_owned(),
            instance: u64::from_le_bytes(instance),
            events,
            room: RwLock::new(room),
            generation: AtomicU64::new(1),
            name: Mutex::new(name),
            profile: Mutex::default(),
            peers: Mutex::default(),
            published: Mutex::default(),
            channel: Mutex::default(),
            devices: Mutex::default(),
            voice_stop: Mutex::default(),
            in_voice: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            suppress: AtomicBool::new(true),
            updates: crate::updates::Updates::open(),
            deaf: AtomicBool::new(false),
            mixer: Arc::default(),
            host: Mutex::default(),
            watching: Mutex::default(),
            picture: Mutex::default(),
        }))
    }

    fn emit(&self, event: Event) {
        self.emit_at(self.generation(), event);
    }
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
    fn emit_at(&self, generation: u64, event: Event) {
        let _ = self.events.send_blocking((generation, event));
    }
    pub fn note(&self, msg: impl Into<String>) {
        self.emit(Event::Note(msg.into()));
    }
    pub fn closed(&self) -> bool {
        self.events.is_closed()
    }
    pub fn port_busy(&self) {
        self.emit(Event::PortBusy);
    }
    pub fn addresses(&self, ips: Vec<Ipv4Addr>) {
        self.emit(Event::Addresses(ips));
    }
    pub fn tag(&self) -> Option<[u8; 8]> {
        self.room.read().unwrap().as_ref().map(Room::tag)
    }
    #[cfg(test)]
    pub fn online(&self) -> usize {
        self.peers.lock().unwrap().len()
    }
    pub fn measure(&self, round: u64) -> usize {
        self.broadcast(|| Command::Measure(round))
    }

    fn broadcast(&self, make: impl Fn() -> Command) -> usize {
        let peers = self.peers.lock().unwrap();
        peers
            .values()
            .filter(|p| p.generation == self.generation() && p.cmd.try_send(make()).is_ok())
            .count()
    }
    fn send_to(&self, id: PeerId, cmd: Command) -> bool {
        self.peers
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|p| p.generation == self.generation() && p.cmd.try_send(cmd).is_ok())
    }

    /// Switches rooms: everyone in the old room is disconnected.
    pub fn set_room(self: &Arc<Self>, room: Option<Room>) {
        self.voice(false);
        self.stop_live();
        self.watch(None);
        let mut current = self.room.write().unwrap();
        *current = room
            .as_ref()
            .and_then(|r| self.saved_room(r.tag()))
            .or_else(|| room.clone());
        self.published.lock().unwrap().clear();
        self.generation.fetch_add(1, Ordering::AcqRel);
        drop(current);
        for p in self.peers.lock().unwrap().values() {
            let _ = p.cmd.try_send(Command::Leave);
        }
        if let Err(e) = self.engine.activate(room.as_ref()) {
            self.note(e.to_string());
        }
    }
    pub fn set_name(&self, name: String) {
        if !valid_name(&name) {
            return;
        }
        *self.name.lock().unwrap() = name.clone();
        if let Err(e) = self.engine.name(&name) {
            self.note(e.to_string());
        }
        self.broadcast(|| Command::Name(name.clone()));
    }
    pub fn set_profile(&self, p: Profile) {
        if !p.valid() {
            return;
        }
        let file = self.dir.join("profile.own");
        let saved = serde_json::to_vec(&p)
            .map_err(anyhow::Error::from)
            .and_then(|data| crate::trust::write(&file, &data, false))
            .and_then(|_| self.engine.profile(&file, p.changed));
        if saved.is_err() {
            self.note("Couldn’t pass your picture on to your other devices.")
        }
        *self.profile.lock().unwrap() = p.clone();
        self.broadcast(|| Command::Profile(p.clone()));
    }
    pub fn place(&self, s: &Spatial, ids: &[PeerId]) {
        self.mixer.place(s.layout(ids))
    }
    pub fn connect(self: &Arc<Self>, addr: SocketAddrV4) {
        if let Err(e) = self.engine.dial(addr) {
            self.note(e.to_string());
        }
    }
    pub fn call_signal(&self, id: PeerId, signal: CallSignal) -> bool {
        self.peers.lock().unwrap().get(&id).is_some_and(|p| {
            p.compatible
                && p.generation == self.generation()
                && p.cmd.try_send(Command::Calling(signal)).is_ok()
        })
    }
    // Resolve fetches against the active log, including on links opened after the post.
    pub fn publish_media<'a>(
        &self,
        room: &Room,
        files: impl Iterator<Item = &'a Arc<crate::attachment::Local>>,
    ) {
        let current = self.room.read().unwrap();
        if current
            .as_ref()
            .is_some_and(|r| r.tag() == room.tag() && r.key == room.key)
        {
            *self.published.lock().unwrap() =
                files.map(|f| (f.info.id, Arc::downgrade(f))).collect();
        }
    }
    pub fn media_chunk(&self, id: u64, key: u64, offset: u64) -> Option<Vec<u8>> {
        let (tx, rx) = bounded(1);
        if !self.send_to(id, Command::Fetch(key, offset, tx)) {
            return None;
        }
        rx.recv_timeout(Duration::from_secs(6)).ok()
    }
    pub fn send_file(&self, path: PathBuf) -> usize {
        self.broadcast(|| Command::Send(path.clone()))
    }
    pub fn accept(&self, id: PeerId, yes: bool) {
        self.send_to(id, Command::Accept(yes));
    }
    pub fn cancel(&self, id: PeerId, outgoing: bool) {
        self.send_to(id, Command::Cancel(outgoing));
    }

    // Voice
    fn announce_voice(&self) {
        let channel = self.channel.lock().unwrap().clone();
        let muted = self.muted.load(Ordering::Acquire) || self.deaf.load(Ordering::Acquire);
        self.broadcast(|| Command::Voice(channel.clone(), muted));
    }
    pub fn voice(self: &Arc<Self>, on: bool) {
        self.voice_channel(on.then(|| "voice".into()));
    }
    pub fn voice_channel(self: &Arc<Self>, channel: Option<String>) {
        if channel.as_ref().is_some_and(|c| !self.engine.channel(c)) {
            self.note("Choose an available voice channel.");
            return;
        }
        let on = channel.is_some();
        let mut current = self.channel.lock().unwrap();
        if *current == channel {
            return;
        }
        *current = channel;
        self.in_voice.store(on, Ordering::Release);
        if let Some(stop) = self.voice_stop.lock().unwrap().take() {
            stop.store(true, Ordering::Release);
        }
        self.mixer.clear();
        if on {
            let stop = Arc::new(AtomicBool::new(false));
            *self.voice_stop.lock().unwrap() = Some(stop.clone());
            let mesh = self.clone();
            thread::spawn(move || mesh.run_voice(&stop));
        }
        drop(current);
        self.announce_voice();
    }
    pub fn mute(&self, muted: bool) {
        self.muted.store(muted, Ordering::Release);
        self.announce_voice();
    }
    pub fn deafen(&self, deaf: bool) {
        self.deaf.store(deaf, Ordering::Release);
        if deaf {
            self.mixer.clear();
        }
        self.announce_voice();
    }
    pub fn audio_devices(&self) -> Arc<voice::Devices> {
        self.devices.lock().unwrap().clone()
    }
    pub fn set_devices(&self, devices: voice::Devices) {
        self.picture().audio.route(devices.output.clone());
        *self.devices.lock().unwrap() = Arc::new(devices);
    }
    fn send_voice(&self, stop: &AtomicBool, packet: &[u8]) {
        let channel = self.channel.lock().unwrap();
        if channel.is_none() || stop.load(Ordering::Acquire) {
            return;
        }
        for p in self.peers.lock().unwrap().values() {
            if p.generation == self.generation() && *p.voice.lock().unwrap() == *channel {
                p.out.try_send(packet.to_vec());
            }
        }
    }
    fn run_voice(self: &Arc<Self>, stop: &AtomicBool) {
        let open = |devices: &voice::Devices| -> Result<_> {
            let (mic, frames) = bounded(8);
            let (fail, failed) = bounded(1);
            Ok((
                Call::start(devices, mic, self.mixer.clone(), fail)?,
                frames,
                failed,
            ))
        };
        let mut active = self.audio_devices();
        let mut filter = voice::NoiseFilter::default();
        let lost = |msg: &str| {
            let mut channel = self.channel.lock().unwrap();
            if !stop.load(Ordering::Acquire) && self.in_voice.swap(false, Ordering::AcqRel) {
                *channel = None;
                drop(channel);
                self.announce_voice();
                self.emit(Event::VoiceLost);
                self.note(msg);
            }
        };
        let Ok((mut call, mut frames, mut failed)) = open(&active) else {
            lost(
                "Can't open your microphone or speakers. Check Windows sound settings and mic permissions.",
            );
            return;
        };
        let (mut speaking, mut loud_at) = (false, Instant::now());
        while !stop.load(Ordering::Acquire) {
            let requested = self.audio_devices();
            if !Arc::ptr_eq(&requested, &active) {
                // Open the replacement before releasing the working streams.
                if let Ok(next) = open(&requested) {
                    drop(call);
                    (call, frames, failed) = next;
                    active = requested;
                    filter = voice::NoiseFilter::default();
                } else {
                    let mut current = self.devices.lock().unwrap();
                    if Arc::ptr_eq(&current, &requested) && !stop.load(Ordering::Acquire) {
                        *current = active.clone();
                        drop(current);
                        self.picture().audio.route(active.output.clone());
                        self.emit(Event::DeviceError);
                    }
                }
            }
            select! {
                recv(frames) -> f => {
                    let Ok(f) = f else { break };
                    if self.muted.load(Ordering::Acquire) || self.deaf.load(Ordering::Acquire) {
                        filter=voice::NoiseFilter::default();
                        if speaking {
                            self.emit(Event::Speaking(None, false));
                            speaking = false;
                        }
                        continue;
                    }
                    let f=filter.process(&f,self.suppress.load(Ordering::Relaxed));
                    if voice::loud(&f) {
                        loud_at = Instant::now();
                        if !speaking {
                            speaking = true;
                            self.emit(Event::Speaking(None, true));
                        }
                    }
                    self.send_voice(stop, &voice::encode(&f));
                }
                recv(failed) -> _ => {
                    lost("Audio device disconnected. Check your headset and join again.");
                    break;
                }
                default(Duration::from_millis(100)) => {}
            }
            if speaking && loud_at.elapsed() > Duration::from_millis(350) {
                speaking = false;
                self.emit(Event::Speaking(None, false));
            }
        }
        if speaking {
            self.emit(Event::Speaking(None, false));
        }
    }

    // Screen
    pub fn host(&self) -> Option<Arc<Host>> {
        self.host.lock().unwrap().clone()
    }
    pub fn picture(&self) -> Arc<Picture> {
        self.picture.lock().unwrap().clone()
    }
    pub fn go_live(
        self: &Arc<Self>,
        quality: Quality,
        audio: bool,
        target: crate::sources::Target,
    ) {
        if let Some(host) = self.host() {
            self.grant(None);
            self.set_quality(quality);
            host.audio.store(false, Ordering::Release);
            host.select(target);
            host.audio.store(audio, Ordering::Release);
            return;
        }
        self.stop_live();
        let host = Host::new(quality);
        host.select(target);
        host.audio.store(audio, Ordering::Release);
        let cursor_host = host.clone();
        thread::spawn(move || screen::cursor_worker(&cursor_host));
        let sound_host = host.clone();
        let audio_mesh = self.clone();
        thread::spawn(move || {
            crate::stream_audio::run(&sound_host, || {
                audio_mesh.note("Windows could not share system sound. Screen sharing is still on.")
            })
        });
        *self.host.lock().unwrap() = Some(host.clone());
        self.broadcast(|| Command::Live(Some(quality.preset.known())));
        let mesh = self.clone();
        thread::spawn(move || {
            let result = screen::capture(&host, |on| {
                if mesh.host().is_some_and(|h| Arc::ptr_eq(&h, &host)) {
                    mesh.broadcast(|| Command::Paused(on));
                    mesh.emit(Event::Viewers);
                }
            });
            host.stop.store(true, Ordering::Release);
            let mut current = mesh.host.lock().unwrap();
            if current.as_ref().is_some_and(|h| Arc::ptr_eq(h, &host)) {
                *current = None;
                drop(current);
                mesh.broadcast(|| Command::Live(None));
                mesh.emit(Event::HostEnded(match result {
                    Ok(()) => "You stopped sharing.".into(),
                    Err(e) => format!("Sharing stopped. {e}"),
                }));
            }
        });
    }
    /// Changes a running share. Viewers keep watching.
    pub fn set_quality(&self, quality: Quality) {
        let Some(host) = self.host() else { return };
        let before = host.quality().preset.known();
        host.set_quality(quality);
        let now = quality.preset.known();
        if now != before {
            self.broadcast(|| Command::Live(Some(now)));
        }
    }
    pub fn stop_live(&self) {
        if let Some(h) = self.host.lock().unwrap().take() {
            h.stop.store(true, Ordering::Release);
            self.broadcast(|| Command::Live(None));
        }
    }
    pub fn grant(&self, id: Option<PeerId>) {
        let Some(host) = self.host() else { return };
        let old = host.controller();
        let new = host.grant(id);
        if let Some(old) = old
            && new.is_none_or(|n| n.0 != old)
        {
            self.send_to(old, Command::Access(None));
        }
        if let Some((id, serial)) = new {
            self.send_to(id, Command::Access(Some(serial)));
        }
        if old.is_some() || new.is_some() {
            self.emit(Event::Viewers);
        }
    }
    pub fn watching(&self) -> Option<PeerId> {
        self.watching.lock().unwrap().as_ref().map(|w| w.0)
    }
    pub fn watch(self: &Arc<Self>, id: Option<PeerId>) {
        if let Some((old, _)) = self.watching.lock().unwrap().take() {
            self.send_to(old, Command::Watch(false));
        }
        self.picture().audio.stop();
        let picture = Arc::new(Picture::default());
        picture.audio.route(self.audio_devices().output.clone());
        *self.picture.lock().unwrap() = picture.clone();
        let Some(id) = id else { return };
        let (tx, rx) = bounded(3);
        *self.watching.lock().unwrap() = Some((id, tx));
        let events = self.events.clone();
        let generation = self.generation();
        let mesh = Arc::downgrade(self);
        thread::spawn(move || {
            screen::view(
                rx,
                picture,
                || events.send_blocking((generation, Event::Picture)).is_ok(),
                || {
                    if let Some(m) = mesh.upgrade()
                        && m.generation() == generation
                        && m.watching() == Some(id)
                    {
                        m.send_to(id, Command::PreferJpeg);
                    }
                },
            )
        });
        self.send_to(id, Command::Watch(true));
    }
    pub fn input(&self, input: Input) {
        if let Some(id) = self.watching()
            && let Some(p) = self.peers.lock().unwrap().get(&id)
            && p.generation == self.generation()
        {
            p.motion.lock().unwrap().queue(input, &p.cmd)
        }
    }
    fn end_watch(&self, id: PeerId) -> bool {
        let mut w = self.watching.lock().unwrap();
        if w.as_ref().is_some_and(|w| w.0 == id) {
            *w = None;
            self.picture().audio.stop();
            return true;
        }
        false
    }

    pub(crate) fn attach(self: &Arc<Self>, link: Link, generation: u64) {
        let id = peer_id(&link.peer);
        // Route upgrades can open a replacement before the old worker unwinds.
        let start = Instant::now();
        loop {
            let busy = {
                let peers = self.peers.lock().unwrap();
                match peers.get(&id) {
                    None => false,
                    Some(p)
                        if p.key == link.peer
                            && p.endpoint.as_ref().is_some_and(|e| e.closed()) =>
                    {
                        true
                    }
                    _ => return,
                }
            };
            if !busy {
                break;
            }
            if start.elapsed() >= Duration::from_secs(5) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        if generation == self.generation() && !self.closed() {
            let _ = self.run_peer(link, id, generation);
        }
    }
}

/// Removes a person from every shared table when their link closes.
struct Registered<'a> {
    mesh: &'a Mesh,
    generation: u64,
    id: PeerId,
}
impl Drop for Registered<'_> {
    fn drop(&mut self) {
        let (mesh, id) = (self.mesh, self.id);
        mesh.peers.lock().unwrap().remove(&id);
        mesh.mixer.remove(id);
        if let Some(h) = mesh.host() {
            h.remove_viewer(id);
            mesh.emit(Event::Viewers);
        }
        if mesh.end_watch(id) {
            mesh.emit(Event::WatchEnded);
        }
        mesh.emit_at(self.generation, Event::Left(id));
    }
}

struct Upload {
    file: File,
    id: u64,
    name: String,
    size: u64,
    sent: u64,
    ack: Option<u64>,
    finished: bool,
}
const WINDOW: u64 = 8 * BLOCK as u64;
impl Upload {
    fn open(path: PathBuf, id: u64) -> Result<Self> {
        let name = path
            .file_name()
            .context("Choose a file")?
            .to_string_lossy()
            .to_string();
        ensure!(
            files::safe_name(&name),
            "Rename this file to a simpler name first."
        );
        let file = File::open(path)?;
        let meta = file.metadata()?;
        ensure!(meta.is_file(), "Choose a single file.");
        Ok(Self {
            file,
            id,
            name,
            size: meta.len(),
            sent: 0,
            ack: None,
            finished: false,
        })
    }
    fn ready(&self, realtime: bool) -> bool {
        let window = if realtime { 16384 } else { WINDOW };
        !self.finished && self.ack.is_some_and(|ack| self.sent - ack < window)
    }
}
fn control(msg: &Control) -> Vec<u8> {
    let mut buf = vec![0];
    serde_json::to_writer(&mut buf, msg).expect("serializable");
    buf
}

impl Mesh {
    fn run_peer(self: &Arc<Self>, mut link: Link, id: PeerId, generation: u64) -> Result<()> {
        let (out, rx) = link.start()?;
        let tag = self.approve(&link, generation, &out, &rx)?;
        if !link.member {
            return Ok(());
        }
        let send = |msg: Control| out.send(control(&msg));
        let current = self.room.read().unwrap();
        ensure!(generation == self.generation());
        let community = current.as_ref().and_then(|r| r.key.clone());
        let room_name = current.as_ref().map(|r| r.name.clone());
        // A volunteer relay should not carry whole releases.
        let updates = link.route != "relay";
        send(Control::Hello {
            v: VERSION,
            instance: self.instance,
            media_v3: true,
            media_v4: true,
            video_feedback: true,
            extras: true,
            release: if updates { self.updates.offer() } else { None },
            name: self.name.lock().unwrap().clone(),
            room: room_name.unwrap_or_default(),
            voice: self.channel.lock().unwrap().clone(),
            muted: self.muted.load(Ordering::Acquire) || self.deaf.load(Ordering::Acquire),
            live: self.host().map(|h| h.quality().preset.known()),
        })?;
        drop(current);
        let deadline = Instant::now() + Duration::from_secs(6);
        let hello = loop {
            let data = rx.recv_deadline(deadline)?;
            link.consumed(&data)?;
            if data != [8, 0] && data.first() != Some(&1) {
                break data;
            }
            ensure!(Instant::now() < deadline);
        };
        ensure!(hello.first() == Some(&0));
        let Control::Hello {
            v,
            instance,
            media_v3,
            media_v4,
            video_feedback,
            extras,
            release,
            name,
            room: _,
            voice: remote_voice,
            muted,
            live,
        } = serde_json::from_slice(&hello[1..])?
        else {
            anyhow::bail!("Expected hello");
        };
        ensure!(v == VERSION && instance != self.instance && valid_name(&name));
        ensure!(remote_voice.as_deref().is_none_or(valid_channel));
        self.remember(tag, link.peer, &name)?;
        let (cmd, commands) = bounded(64);
        let motion = Arc::new(Mutex::new(Motion::default()));
        let mut pointer_tick = crossbeam_channel::never::<Instant>();
        let voice_flag = Arc::new(Mutex::new(remote_voice.clone()));
        let slot = Arc::new(VideoSlot::new(video_feedback));
        let mut reads = HashMap::<u64, (Sender<Vec<u8>>, Instant)>::new();
        let mut serial = 0u64;
        let mut reporting = Instant::now();
        let mut sending_screen = false;
        {
            let mut peers = self.peers.lock().unwrap();
            if peers.contains_key(&id) || generation != self.generation.load(Ordering::Acquire) {
                return Ok(());
            }
            peers.insert(
                id,
                Peer {
                    compatible: media_v3,
                    key: link.peer,
                    endpoint: link.endpoint.clone(),
                    motion: motion.clone(),
                    generation,
                    cmd,
                    out: out.clone(),
                    voice: voice_flag.clone(),
                },
            );
        }
        let _registered = Registered {
            mesh: self,
            id,
            generation,
        };
        self.engine.emit(peer::Event::Route(id, link.route.clone()));
        self.engine
            .emit(peer::Event::Voice(id, remote_voice.clone(), muted));
        self.emit_at(
            generation,
            Event::Joined(Member {
                id,
                name,
                ip: link.route.clone(),
                voice: remote_voice.is_some(),
                muted,
                live,
            }),
        );
        let send_profile = |mut p: Profile| -> Result<()> {
            if media_v4 {
                let bytes = serde_json::to_vec(&p)?;
                ensure!(bytes.len() <= crate::profile::PROFILE_LIMIT);
                let mut chunks = bytes.chunks(BLOCK).peekable();
                while let Some(chunk) = chunks.next() {
                    let mut packet = Vec::with_capacity(chunk.len() + 2);
                    packet.extend([7, u8::from(chunks.peek().is_none())]);
                    packet.extend_from_slice(chunk);
                    out.send(packet)?;
                }
            } else if media_v3 {
                if p.avatar.starts_with("R0lG") {
                    p.avatar.clear()
                }
                if p.banner.starts_with("R0lG") {
                    p.banner.clear()
                }
                if p.html.len() + p.css.len() > 2048 || serde_json::to_vec(&p)?.len() > 61000 {
                    p.html.clear();
                    p.css.clear();
                }
                send(Control::Profile(p))?;
            }
            Ok(())
        };
        let mut profile_bytes = Vec::new();
        let initial = self.profile.lock().unwrap().clone();
        send_profile(initial)?;
        let heartbeat = tick(Duration::from_secs(2));
        let fast = tick(Duration::from_millis(150));
        let mut assembler = screen::Assembler::default();
        let mut update = crate::updates::Exchange::new(
            self.updates.clone(),
            if updates { release } else { None },
        );
        let mut measuring: Option<(u64, Instant)> = None;
        let mut access: Option<u64> = None;
        let (mut speaking, mut loud_at) = (false, Instant::now());
        let mut upload: Option<Upload> = None;
        let mut offer: Option<(u64, String, u64)> = None;
        let mut download: Option<(u64, Incoming)> = None;
        let mut next_id = 0;
        let mut last_progress = [Instant::now(); 2];
        let inbox = self.dir.join("Inbox");
        let finish = |out: bool, msg: &str, ok: bool| {
            self.emit_at(generation, Event::Finish(id, out, msg.into(), ok));
        };
        loop {
            // Keep file traffic behind live media on the same connection.
            let realtime = sending_screen
                || self.in_voice.load(Ordering::Relaxed)
                || self.watching() == Some(id);
            let update_idle = || {
                !realtime
                    && self.host().is_none()
                    && self.watching().is_none()
                    && upload.is_none()
                    && download.is_none()
            };
            let wait = if upload.as_ref().is_some_and(|up| up.ready(realtime)) {
                Duration::ZERO
            } else {
                Duration::from_secs(3)
            };
            enum Action {
                Heartbeat,
                Motion,
                Fast,
                Command(Command),
                Packet(Vec<u8>),
                SendBlock,
            }
            let action = select! {
                recv(heartbeat) -> _ => Action::Heartbeat,
                recv(fast) -> _ => Action::Fast,
                recv(pointer_tick) -> _ => Action::Motion,
                recv(commands) -> c => Action::Command(c?),
                recv(rx) -> p => Action::Packet(p?),
                default(wait) => Action::SendBlock,
            };
            ensure!(generation == self.generation.load(Ordering::Acquire));
            ensure!(!self.closed() && !link.endpoint.as_ref().is_some_and(|e| e.closed()));
            match action {
                Action::Heartbeat => {
                    send(Control::Ping)?;
                }
                Action::Motion => {
                    if let Some(serial) = access
                        && out.hi.len() < 4
                    {
                        let mut m = motion.lock().unwrap();
                        if commands.is_empty()
                            && let Some(point) = m.latest.take()
                        {
                            drop(m);
                            send(Control::Input(serial, point))?;
                        }
                    }
                }
                Action::Fast => {
                    if extras
                        && reporting.elapsed() >= Duration::from_secs(1)
                        && self.watching() == Some(id)
                    {
                        let p = self.picture();
                        let secs = reporting.elapsed().as_secs_f32();
                        reporting = Instant::now();
                        send(Control::Report(screen::Report {
                            fps: p.updates.swap(0, Ordering::Relaxed) as f32 / secs,
                            mbps: p.bytes.swap(0, Ordering::Relaxed) as f32 * 8. / 1e6 / secs,
                            dropped: p.dropped.load(Ordering::Relaxed),
                        }))?;
                    }
                    if let Some(p) = update.request(update_idle()) {
                        out.send(p)?;
                    }
                    if speaking && loud_at.elapsed() > Duration::from_millis(350) {
                        speaking = false;
                        self.emit_at(generation, Event::Speaking(Some(id), false));
                    }
                }
                Action::Command(c) => match c {
                    Command::Measure(round) => {
                        // Time the viewer's acknowledgement, not the local socket buffer.
                        // Each receiver only replies with a small control packet.
                        measuring = Some((round, Instant::now()));
                        let mut block = vec![0; BLOCK];
                        block[0] = 5;
                        for _ in 0..BURST {
                            out.send(block.clone())?;
                        }
                        send(Control::ProbeEnd(round))?;
                    }
                    Command::Leave => return Ok(()),
                    Command::Name(s) => send(Control::Name(s))?,
                    Command::Profile(p) => send_profile(p)?,
                    Command::Calling(signal) => {
                        if media_v3 {
                            send(Control::Calling(signal))?
                        }
                    }
                    Command::Voice(on, muted) => send(Control::Voice(on, muted))?,
                    Command::Live(p) => {
                        if p.is_none() {
                            sending_screen = false;
                        }
                        send(Control::Live(p))?
                    }
                    Command::PreferJpeg => {
                        if media_v4 {
                            send(Control::PreferJpeg)?
                        }
                    }
                    Command::Watch(on) => {
                        reporting = Instant::now();
                        access = None;
                        motion.lock().unwrap().grant(None);
                        pointer_tick = crossbeam_channel::never();
                        assembler = screen::Assembler::default();
                        send(Control::Watch(on))?;
                    }
                    Command::Access(a) => send(Control::Access(a))?,
                    Command::Paused(on) => {
                        if on {
                            send(Control::Access(None))?
                        }
                        if media_v3 {
                            send(Control::Paused(on))?
                        }
                    }
                    Command::Input(serial, point, input) => {
                        if access == Some(serial) {
                            if let Some(p) = point {
                                send(Control::Input(serial, p))?;
                            }
                            send(Control::Input(serial, input))?;
                        }
                    }
                    Command::Fetch(key, offset, tx) => {
                        reads.retain(|_, (_, start)| start.elapsed() < Duration::from_secs(6));
                        if extras && reads.len() < 8 {
                            serial = serial.wrapping_add(1);
                            reads.insert(serial, (tx, Instant::now()));
                            send(Control::Fetch(key, offset, serial))?;
                        }
                    }
                    Command::Send(path) => {
                        if upload.is_some() {
                            self.note("Wait for the current file to finish, then send again.");
                            continue;
                        }
                        next_id += 1;
                        match Upload::open(path, next_id) {
                            Ok(up) => {
                                send(Control::Offer(up.id, up.name.clone(), up.size))?;
                                self.emit_at(
                                    generation,
                                    Event::Progress(id, true, up.name.clone(), 0, up.size),
                                );
                                upload = Some(up);
                            }
                            Err(e) => {
                                self.note(format!("Can't send file. {e}"));
                            }
                        }
                    }
                    Command::Accept(yes) => {
                        if let Some((xid, name, size)) = offer.take() {
                            if yes && let Ok(file) = Incoming::new(&inbox, name.clone(), size) {
                                download = Some((xid, file));
                                self.emit_at(generation, Event::Progress(id, false, name, 0, size));
                                send(Control::Accept(xid))?;
                            } else {
                                send(Control::Cancel(xid, true))?;
                                finish(
                                    false,
                                    if yes {
                                        "Couldn't save the file."
                                    } else {
                                        "File declined."
                                    },
                                    false,
                                );
                            }
                        }
                    }
                    Command::Cancel(true) => {
                        if let Some(up) = upload.take() {
                            send(Control::Cancel(up.id, false))?;
                            finish(true, "Send cancelled.", false);
                        }
                    }
                    Command::Cancel(false) => {
                        if let Some((xid, _)) = download.take() {
                            send(Control::Cancel(xid, true))?;
                            finish(false, "Download cancelled.", false);
                        }
                    }
                },
                Action::Packet(data) => {
                    link.consumed(&data)?;
                    ensure!(!data.is_empty());
                    match data[0] {
                        7 if media_v4 => {
                            ensure!(
                                data.len() > 2
                                    && data[1] <= 1
                                    && profile_bytes.len() + data.len() - 2
                                        <= crate::profile::PROFILE_LIMIT
                            );
                            profile_bytes.extend_from_slice(&data[2..]);
                            if data[1] == 1 {
                                if let Ok(p) = serde_json::from_slice::<Profile>(&profile_bytes)
                                    && p.valid()
                                {
                                    self.emit_at(generation, Event::Profile(id, p))
                                }
                                profile_bytes = Vec::new();
                            }
                            continue;
                        }
                        5 => continue,
                        crate::stream_audio::PACKET => {
                            if media_v3 && self.watching() == Some(id) {
                                let tx = self.events.clone();
                                self.picture().audio.push(&data,move||{
                                    let _=tx.try_send((generation,Event::Note("Cannot play stream audio. Check speakers, then toggle sound.".into())));
                                });
                            }
                            continue;
                        }
                        1 => {
                            let local = self.channel.lock().unwrap();
                            if local.is_some()
                                && *local == *voice_flag.lock().unwrap()
                                && let Some(frame) = voice::decode(&data)
                            {
                                if !self.deaf.load(Ordering::Acquire) {
                                    self.mixer.push(id, frame);
                                }
                                drop(local);
                                if voice::loud(&frame) {
                                    loud_at = Instant::now();
                                    if !speaking {
                                        speaking = true;
                                        self.emit_at(generation, Event::Speaking(Some(id), true));
                                    }
                                }
                            }
                            continue;
                        }
                        12 if extras && (9..=crate::attachment::PART + 9).contains(&data.len()) => {
                            if let Some((tx, _)) =
                                reads.remove(&u64::from_le_bytes(data[1..9].try_into()?))
                            {
                                let _ = tx.try_send(data[9..].to_vec());
                            }
                            continue;
                        }
                        10 | 11 if !updates => continue,
                        10 => {
                            if !update_idle() {
                                out.send(vec![11])?;
                            } else if let Some(block) = update.serve(&data) {
                                out.send(block)?;
                            }
                            continue;
                        }
                        11 if data.len() == 1 => {
                            update.retry_later();
                            continue;
                        }
                        11 => {
                            match update.accept(&data) {
                                Ok(true) => self
                                    .note("Verified LAN update ready. Restart from the title bar."),
                                Ok(false) => {
                                    if let Some(p) = update.request(update_idle()) {
                                        out.send(p)?;
                                    }
                                }
                                Err(_) => {
                                    self.note("Could not verify LAN update. Kept this version.")
                                }
                            }
                            continue;
                        }
                        9 if video_feedback && data.len() == 1 => {
                            slot.received();
                            continue;
                        }
                        3 => {
                            ensure!(data.len() >= 2);
                            let mut data = data;
                            if video_feedback && data[1] & 2 != 0 {
                                assembler = screen::Assembler::default();
                                data[1] &= !2;
                            } else if video_feedback && assembler.is_empty() {
                                // Ignore the tail of a picture from a previous watch.
                                if data[1] == 1 {
                                    out.send(vec![9])?;
                                }
                                continue;
                            }
                            let target = self
                                .watching
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|(who, tx)| (*who == id).then(|| tx.clone()));
                            if let Some(tx) = target {
                                if let Some(frame) = assembler.push(&data)? {
                                    let _ = tx.send(screen::ReceivedFrame {
                                        data: frame,
                                        receipt: video_feedback.then(|| out.hi.clone()),
                                    });
                                }
                            } else if video_feedback && data.get(1) == Some(&1) {
                                out.send(vec![9])?;
                            }
                            continue;
                        }
                        4 => {
                            if data.len() == 6 && access.is_none() && self.watching() == Some(id) {
                                let x = f32::from(u16::from_le_bytes([data[2], data[3]])) / 65535.;
                                let y = f32::from(u16::from_le_bytes([data[4], data[5]])) / 65535.;
                                let picture = self.picture();
                                *picture.cursor.lock().unwrap() = (data[1] == 1).then_some((x, y));
                                if !picture.cursor_pending.swap(true, Ordering::AcqRel) {
                                    self.emit_at(generation, Event::Cursor);
                                }
                            }
                            continue;
                        }
                        2 => {
                            ensure!(data.len() >= 9 && data.len() <= BLOCK + 9);
                            let xid = u64::from_le_bytes(data[1..9].try_into()?);
                            let Some((expected, file)) = &mut download else {
                                continue;
                            };
                            if *expected != xid {
                                continue;
                            }
                            let end = data.len() == 9;
                            if file.append(&data[9..]).is_err() || end && file.done != file.size {
                                download = None;
                                send(Control::Cancel(xid, true))?;
                                finish(false, "Download failed. Check free space.", false);
                            } else if end {
                                match download.take().unwrap().1.finish() {
                                    Ok(path) => {
                                        send(Control::Done(xid))?;
                                        let name = path.file_name().unwrap().to_string_lossy();
                                        finish(false, &name, true);
                                    }
                                    Err(_) => {
                                        send(Control::Cancel(xid, true))?;
                                        finish(false, "Couldn't save the file.", false);
                                    }
                                }
                            } else {
                                send(Control::Ack(xid, file.done))?;
                                if last_progress[0].elapsed() >= Duration::from_millis(100) {
                                    last_progress[0] = Instant::now();
                                    self.emit_at(
                                        generation,
                                        Event::Progress(
                                            id,
                                            false,
                                            file.name.clone(),
                                            file.done,
                                            file.size,
                                        ),
                                    );
                                }
                            }
                            continue;
                        }
                        0 => {}
                        _ => anyhow::bail!("Unknown packet"),
                    }
                    match serde_json::from_slice::<Control>(&data[1..])? {
                        Control::Fetch(key, offset, seq) => {
                            if extras {
                                let mut packet = vec![12];
                                packet.extend(seq.to_le_bytes());
                                let file = {
                                    let current = self.room.read().unwrap();
                                    ensure!(
                                        generation == self.generation()
                                            && current.as_ref().is_some_and(
                                                |r| r.tag() == tag && r.key == community
                                            )
                                    );
                                    self.published
                                        .lock()
                                        .unwrap()
                                        .get(&key)
                                        .and_then(|f| f.upgrade())
                                };
                                if let Some(file) = file
                                    && let Ok(data) = file.read(offset)
                                {
                                    packet.extend(data);
                                }
                                out.send(packet)?;
                            }
                        }
                        Control::ProbeEnd(round) => send(Control::ProbeAck(round))?,
                        Control::ProbeAck(round) => {
                            if let Some((r, started)) = measuring
                                && r == round
                            {
                                let bps = (BLOCK * BURST * 8) as f64
                                    / started.elapsed().as_secs_f64().max(0.0001);
                                measuring = None;
                                slot.calibrate(bps);
                                self.emit_at(generation, Event::Tested(id, r, bps / 1e6));
                            }
                        }
                        Control::Hello { .. } | Control::Ping => {}
                        Control::Profile(p) => {
                            if media_v3 && p.valid() {
                                self.emit_at(generation, Event::Profile(id, p));
                            }
                        }
                        Control::Name(n) => {
                            if valid_name(&n) {
                                self.emit_at(generation, Event::Renamed(id, n));
                            }
                        }
                        Control::Calling(signal) => {
                            if media_v3 {
                                self.emit_at(generation, Event::Calling(id, signal));
                            }
                        }
                        Control::Voice(channel, muted) => {
                            ensure!(channel.as_deref().is_none_or(valid_channel));
                            let on = channel.is_some();
                            *voice_flag.lock().unwrap() = channel.clone();
                            if !on || channel != *self.channel.lock().unwrap() {
                                self.mixer.remove(id);
                                if speaking {
                                    speaking = false;
                                    self.emit_at(generation, Event::Speaking(Some(id), false));
                                }
                            }
                            self.engine.emit(peer::Event::Voice(id, channel, muted));
                            self.emit_at(generation, Event::Voice(id, on, muted));
                        }
                        Control::Live(p) => {
                            if p.is_none() && self.end_watch(id) {
                                self.emit_at(generation, Event::WatchEnded);
                            }
                            self.emit_at(generation, Event::Live(id, p));
                        }
                        Control::PreferJpeg => {
                            if let Some(host) = self.host() {
                                host.fallback(id)
                            }
                        }
                        Control::Report(report) => {
                            if extras
                                && report.fps.is_finite()
                                && report.fps >= 0.
                                && report.mbps.is_finite()
                                && report.mbps >= 0.
                                && sending_screen
                                && let Some(host) = self.host()
                            {
                                host.report(id, report);
                            }
                        }
                        Control::Watch(on) => match self.host() {
                            Some(host) => {
                                sending_screen = on;
                                if on {
                                    host.add_viewer(Viewer {
                                        id,
                                        out: out.clone(),
                                        audio: media_v3,
                                        h264: media_v4,
                                        synced: Arc::default(),
                                        slot: slot.clone(),
                                    });
                                    if media_v3 && host.paused.load(Ordering::Acquire) {
                                        send(Control::Paused(true))?
                                    }
                                } else {
                                    host.remove_viewer(id);
                                }
                                self.emit_at(generation, Event::Viewers);
                            }
                            None if on => send(Control::Live(None))?,
                            None => {}
                        },
                        Control::Paused(on) => {
                            if self.watching() == Some(id) {
                                if on {
                                    self.picture().audio.stop();
                                    access = None;
                                    motion.lock().unwrap().grant(None);
                                    pointer_tick = crossbeam_channel::never();
                                }
                                self.emit_at(generation, Event::Paused(id, on));
                            }
                        }
                        Control::Access(a) => {
                            if self.watching() == Some(id) {
                                access = a;
                                motion.lock().unwrap().grant(a);
                                pointer_tick = if a.is_some() {
                                    tick(Duration::from_millis(5))
                                } else {
                                    crossbeam_channel::never()
                                };
                                self.emit_at(generation, Event::Control(id, a.is_some()));
                            }
                        }
                        Control::Input(serial, input) => {
                            if let Some(host) = self.host() {
                                host.inject(id, serial, input);
                            }
                        }
                        Control::Offer(xid, name, size) => {
                            if offer.is_none() && download.is_none() && files::safe_name(&name) {
                                offer = Some((xid, name.clone(), size));
                                self.emit_at(generation, Event::Offer(id, name, size));
                            } else {
                                send(Control::Cancel(xid, true))?;
                            }
                        }
                        Control::Accept(xid) => {
                            if let Some(up) = &mut upload
                                && up.id == xid
                                && up.ack.is_none()
                            {
                                up.ack = Some(0);
                            }
                        }
                        Control::Ack(xid, n) => {
                            if let Some(up) = &mut upload
                                && up.id == xid
                                && up.ack.is_some_and(|a| a <= n)
                                && n <= up.sent
                            {
                                up.ack = Some(n);
                            }
                        }
                        Control::Done(xid) => {
                            if upload.as_ref().is_some_and(|u| u.id == xid && u.finished) {
                                finish(true, &upload.take().unwrap().name, true);
                            }
                        }
                        Control::Cancel(xid, true) => {
                            if upload.as_ref().is_some_and(|u| u.id == xid) {
                                upload = None;
                                finish(true, "File declined or cancelled.", false);
                            }
                        }
                        Control::Cancel(xid, false) => {
                            if download.as_ref().is_some_and(|d| d.0 == xid)
                                || offer.as_ref().is_some_and(|o| o.0 == xid)
                            {
                                offer = None;
                                download = None;
                                finish(false, "Transfer cancelled.", false);
                            }
                        }
                    }
                }
                Action::SendBlock => {
                    if let Some(up) = &mut upload
                        && up.ready(realtime)
                    {
                        let chunk = if realtime { 8192 } else { BLOCK };
                        let len = (up.size - up.sent).min(chunk as u64) as usize;
                        let mut buf = vec![2; 9 + len];
                        buf[1..9].copy_from_slice(&up.id.to_le_bytes());
                        if up.file.read_exact(&mut buf[9..]).is_err() {
                            send(Control::Cancel(up.id, false))?;
                            upload = None;
                            finish(true, "File changed or couldn't be read.", false);
                        } else {
                            out.send(buf)?;
                            up.finished = len == 0;
                            up.sent += len as u64;
                            if last_progress[1].elapsed() >= Duration::from_millis(100) {
                                last_progress[1] = Instant::now();
                                self.emit_at(
                                    generation,
                                    Event::Progress(id, true, up.name.clone(), up.sent, up.size),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Node {
        mesh: Arc<Mesh>,
        rx: async_channel::Receiver<(u64, Event)>,
        _dir: tempfile::TempDir,
    }
    impl Node {
        fn new(name: &str, room: &Room) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let (events, rx) = async_channel::bounded(512);
            let mesh = Mesh::new(dir.path(), events, Some(room.clone()), name.into()).unwrap();
            Self {
                mesh,
                rx,
                _dir: dir,
            }
        }
        fn wait(&self, p: impl Fn(&Event) -> bool) {
            let start = Instant::now();
            loop {
                assert!(start.elapsed() < Duration::from_secs(8), "event timeout");
                if let Ok((_, ev)) = self.rx.try_recv()
                    && p(&ev)
                {
                    return;
                }
                thread::sleep(Duration::from_millis(3));
            }
        }
        fn id_of(&self, name: &str) -> PeerId {
            let start = Instant::now();
            loop {
                assert!(start.elapsed() < Duration::from_secs(8));
                if let Ok((_, Event::Joined(m))) = self.rx.try_recv()
                    && m.name == name
                {
                    return m.id;
                }
                thread::sleep(Duration::from_millis(3));
            }
        }
    }
    #[test]
    fn paired_update_waits_for_both_ends_to_be_idle() {
        let room = Room::create("Update test").unwrap();
        let (mut a, mut b) = (Node::new("Ana", &room), Node::new("Ben", &room));
        let temp = tempfile::tempdir().unwrap();
        let (old, new) = crate::updates::tests::sample(&temp);
        Arc::get_mut(&mut a.mesh).unwrap().updates = old.clone();
        Arc::get_mut(&mut b.mesh).unwrap().updates = new.clone();
        b.mesh.in_voice.store(true, Ordering::Release);
        link(&a, &b);
        a.id_of("Ben");
        b.id_of("Ana");
        thread::sleep(Duration::from_millis(370));
        assert!(old.available().is_none());
        a.mesh.in_voice.store(true, Ordering::Release);
        b.mesh.in_voice.store(false, Ordering::Release);
        thread::sleep(Duration::from_millis(370));
        assert!(old.available().is_none());
        a.mesh.in_voice.store(false, Ordering::Release);
        wait_for(|| old.available().is_some());
        assert_eq!(old.available().unwrap(), "0.8.0");
        assert!(new.available().is_none());
        a.mesh.set_room(None);
        b.mesh.set_room(None);
    }
    #[test]
    fn media_images_gifs_and_save_on_demand() {
        media_transfer(false);
    }
    #[test]
    #[ignore = "Set SANDIO_TEST_CLIP to a test video"]
    fn media_stream_mp4() {
        media_transfer(true);
    }
    fn media_transfer(video: bool) {
        use crate::attachment::*;
        use std::io::{Read, Seek, SeekFrom};
        let room = Room::create("Media").unwrap();
        let (a, b) = (Node::new("Ana", &room), Node::new("Ben", &room));
        link(&a, &b);
        a.id_of("Ben");
        let ana = b.id_of("Ana");
        assert!(b.mesh.media_chunk(ana, 123, 0).unwrap().is_empty());
        for kind in if video {
            vec![Kind::Video]
        } else {
            vec![Kind::Image, Kind::Gif]
        } {
            let path = match kind {
                Kind::Video => PathBuf::from(std::env::var_os("SANDIO_TEST_CLIP").unwrap()),
                Kind::Gif => {
                    let path = a.mesh.dir.join("talk.gif");
                    let data =
                        crate::profile::bytes(&crate::profile::sample_animation(false), false)
                            .unwrap();
                    std::fs::write(&path, data).unwrap();
                    path
                }
                Kind::Image => {
                    let path = a.mesh.dir.join("motion.png");
                    let mut rgb = image::RgbImage::new(600, 480);
                    getrandom::fill(rgb.as_mut()).unwrap();
                    rgb.save(&path).unwrap();
                    path
                }
            };
            let original = std::fs::read(&path).unwrap();
            let f = Local::open(path).unwrap();
            assert!(f.info.thumbnail().is_some());
            a.mesh.publish_media(&room, std::iter::once(&f));
            let post = Post {
                info: f.info.clone(),
                local: None,
            };
            let src = |p| Source::new(b.mesh.clone(), vec![77, ana], post.clone(), p);
            let mut reader = src(Arc::default());
            reader.seek(SeekFrom::End(-8)).unwrap();
            let mut tail = vec![];
            reader.read_to_end(&mut tail).unwrap();
            assert_eq!(tail, original[original.len() - 8..]);
            let (tx, rx) = async_channel::bounded(2);
            let session = Arc::new(Player::default());
            session.muted.store(true, Ordering::Release);
            let player = src(session.clone());
            let start = Instant::now();
            let t = thread::spawn(move || player.play(tx));
            let mut n = 0;
            let goal = match kind {
                Kind::Video => 36,
                Kind::Gif => 2,
                _ => 1,
            };
            while rx.recv_blocking().is_ok() {
                n += 1;
                if n == 1 {
                    println!("First frame {:?}", start.elapsed());
                }
                if n == goal {
                    session.cancel();
                    break;
                }
            }
            let result = t.join().unwrap();
            println!(
                "{kind:?} frames {n}, elapsed {:?}, result {result:?}",
                start.elapsed()
            );
            assert_eq!(n, goal);
            if kind != Kind::Gif {
                assert!(!b.mesh.dir.join("Inbox").exists());
            }
            let saved = src(Arc::default()).save().unwrap();
            assert_eq!(std::fs::read(saved).unwrap(), original);
            let later = Node::new("Cy", &room);
            link(&a, &later);
            a.id_of("Cy");
            let author = later.id_of("Ana");
            assert_eq!(
                later.mesh.media_chunk(author, f.info.id, 0).unwrap(),
                original[..PART.min(original.len())]
            );
            later.mesh.set_room(None);
            a.wait(|e| matches!(e, Event::Left(_)));
            drop(f);
            assert!(src(Arc::default()).read_exact(&mut [0; 16]).is_err());
        }
        a.mesh.set_room(None);
        b.mesh.set_room(None);
    }
    fn wait_for(ready: impl Fn() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "peer state timed out"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn link(a: &Node, b: &Node) {
        connect_pair(a, b);
        let start = Instant::now();
        loop {
            if let (Some(x), Some(y)) = (a.mesh.pairing(), b.mesh.pairing()) {
                assert_eq!(x.label(), y.label());
                a.mesh.answer(x.check, true).unwrap();
                b.mesh.answer(y.check, true).unwrap();
                wait_for(|| a.mesh.pairing().is_none() && b.mesh.pairing().is_none());
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "no pair prompt");
            thread::sleep(Duration::from_millis(5))
        }
    }
    fn connect_pair(a: &Node, b: &Node) {
        let (a, b) = (a.mesh.clone(), b.mesh.clone());
        let tag = a.tag().unwrap();
        assert_eq!(Some(tag), b.tag());
        let known = |a: &Mesh, b: &Mesh| a.book.lock().unwrap().find(tag, b.key).is_some();
        let member = known(&a, &b) && known(&b, &a);
        let (ga, gb) = (a.generation(), b.generation());
        thread::spawn(move || {
            if !member {
                let (mut left, mut right) = Link::pair(a.key, b.key);
                let (tx, rx) = bounded(2);
                let (_hold, ended) = bounded(0);
                left.approval = Some((tx.clone(), ended.clone()));
                right.approval = Some((tx, ended));
                left.member = false;
                right.member = false;
                // Keep the two approval workers separate from member traffic.
                let (a1, b1) = (a.clone(), b.clone());
                thread::spawn(move || a1.attach(left, ga));
                thread::spawn(move || b1.attach(right, gb));
                for _ in 0..2 {
                    if rx.recv_timeout(Duration::from_secs(6)).is_err() {
                        return;
                    }
                }
            }
            let (left, right) = Link::pair(a.key, b.key);
            thread::spawn(move || a.attach(left, ga));
            b.attach(right, gb);
        });
    }

    #[test]
    fn paired_restart_new_name_and_replacement_device() {
        use crate::room::Config;
        fn reopen(n: Node, name: &str) -> Node {
            let Node { mesh, rx, _dir } = n;
            let cfg = Config {
                name: name.into(),
                rooms: vec![mesh.room.read().unwrap().clone().unwrap()],
                ..Default::default()
            };
            cfg.save(_dir.path()).unwrap();
            let key = mesh.key;
            drop(rx);
            drop(mesh);
            let saved = Config::load(_dir.path()).unwrap();
            let (tx, rx) = async_channel::bounded(512);
            let mesh = Mesh::new(_dir.path(), tx, saved.room().cloned(), saved.name).unwrap();
            assert_eq!(mesh.key, key);
            Node { mesh, rx, _dir }
        }
        let room = Room::create("Den").unwrap();
        let (a, b) = (Node::new("Ana", &room), Node::new("Ben", &room));
        connect_pair(&a, &b);
        wait_for(|| a.mesh.pairing().is_some() && b.mesh.pairing().is_some());
        let check = a.mesh.pairing().unwrap().check;
        assert_eq!(check, b.mesh.pairing().unwrap().check);
        assert_eq!(
            a.mesh.broadcast(|| Command::Name("before pairing".into())),
            0
        );
        a.mesh.answer(check, true).unwrap();
        assert_eq!(a.mesh.online(), 0);
        assert!(a.mesh.devices().is_empty());
        b.mesh.answer(check, true).unwrap();
        let before = a.id_of("Ben");
        b.id_of("Ana");
        let a = reopen(a, "Ana");
        let b = reopen(b, "New name");
        connect_pair(&a, &b);
        assert_eq!(a.id_of("New name"), before);
        let aid = b.id_of("Ana");
        assert!(a.mesh.pairing().is_none() && b.mesh.pairing().is_none());
        assert_eq!(a.mesh.broadcast(|| Command::Name("after update".into())), 1);
        b.wait(|e| matches!(e,Event::Renamed(id,t) if *id==aid && t=="after update"));
        let stranger = Node::new("New name", &room);
        connect_pair(&a, &stranger);
        wait_for(|| a.mesh.pairing().is_some() && stranger.mesh.pairing().is_some());
        let new = a.mesh.pairing().unwrap().check;
        assert_ne!(check, new);
        assert!(a.mesh.answer(check, true).is_err());
        a.mesh.answer(new, false).unwrap();
        wait_for(|| a.mesh.pairing().is_none() && stranger.mesh.pairing().is_none());
        assert_eq!(stranger.mesh.online(), 0);
        assert_eq!(a.mesh.online(), 1);
        assert!(a.mesh.devices().iter().any(|d| d.blocked));
        let d = a.mesh.devices().into_iter().find(|d| !d.blocked).unwrap();
        a.mesh.forget_device(&d).unwrap();
        wait_for(|| a.mesh.online() == 0 && b.mesh.online() == 0);
        connect_pair(&a, &b);
        wait_for(|| a.mesh.pairing().is_some() && b.mesh.pairing().is_some());
        assert_eq!(a.mesh.online(), 0);
    }

    #[test]
    fn three_people_chat_voice_files_and_rooms() {
        let room = Room::create("Den").unwrap();
        let (a, b, c) = (
            Node::new("Ana", &room),
            Node::new("Ben", &room),
            Node::new("Cy", &room),
        );
        link(&a, &b);
        let ben = a.id_of("Ben");
        let ana = b.id_of("Ana");
        link(&a, &c);
        link(&b, &c);
        a.id_of("Cy");
        c.id_of("Ana");
        c.id_of("Ben");
        assert_eq!(a.mesh.online(), 2);
        assert_eq!(a.mesh.broadcast(|| Command::Name("hey 🎧".into())), 2);
        b.wait(|e| matches!(e, Event::Renamed(from, m) if *from == ana && m == "hey 🎧"));
        c.wait(|e| matches!(e, Event::Renamed(_, m) if m == "hey 🎧"));
        // Voice state is announced, not audio (no sound devices in CI).
        a.mesh.mute(true);
        b.mesh.set_name("Benny".into());
        a.wait(|e| matches!(e, Event::Renamed(id, n) if *id == ben && n == "Benny"));
        // A file goes to everyone; each person accepts on their own.
        let bytes: Vec<u8> = (0..1_500_007).map(|n| n as u8).collect();
        let source = a._dir.path().join("test.dat");
        std::fs::write(&source, &bytes).unwrap();
        assert_eq!(a.mesh.send_file(source), 2);
        b.wait(|e| matches!(e, Event::Offer(_, _, 1_500_007)));
        c.wait(|e| matches!(e, Event::Offer(_, _, 1_500_007)));
        b.mesh.accept(ana, true);
        b.wait(|e| matches!(e, Event::Finish(_, false, _, true)));
        assert_eq!(
            std::fs::read(b._dir.path().join("Inbox/test.dat")).unwrap(),
            bytes
        );
        // Leaving the room drops everyone.
        c.mesh.set_room(None);
        a.wait(|e| matches!(e, Event::Left(_)));
        assert_eq!(a.mesh.online(), 1);
    }

    #[test]
    fn audio_only_reaches_peers_in_the_same_channel() {
        let room = Room::create("Voice").unwrap();
        let (a, b) = (Node::new("Alice", &room), Node::new("Bob", &room));
        link(&a, &b);
        let bob = a.id_of("Bob");
        let alice = b.id_of("Alice");
        let announce = |m: &Mesh, channel: &str| {
            *m.channel.lock().unwrap() = Some(channel.into());
            m.announce_voice();
        };
        announce(&a.mesh, "voice");
        announce(&b.mesh, "other");
        a.wait(|e| matches!(e, Event::Voice(id,true,_) if *id==bob));
        b.wait(|e| matches!(e, Event::Voice(id,true,_) if *id==alice));
        let packet = voice::encode(&[3000; 320]);
        let stop = AtomicBool::new(false);
        // Check the outbound gate independently of the inbound gate.
        *b.mesh.channel.lock().unwrap() = Some("voice".into());
        a.mesh.send_voice(&stop, &packet);
        a.mesh.broadcast(|| Command::Name("marker".into()));
        b.wait(|event| {
            assert!(!matches!(event, Event::Speaking(Some(_), true)));
            matches!(event,Event::Renamed(_,s) if s=="marker")
        });
        announce(&b.mesh, "voice");
        a.wait(|e| matches!(e, Event::Voice(id,true,_) if *id==bob));
        a.mesh.send_voice(&stop, &packet);
        b.wait(|e| matches!(e,Event::Speaking(Some(id),true) if *id==alice));
        a.mesh.set_room(None);
        b.mesh.set_room(None);
    }

    #[test]
    fn call_signals_do_not_open_mics() {
        let room = Room::create("Den").unwrap();
        let (a, b) = (Node::new("A", &room), Node::new("B", &room));
        link(&a, &b);
        let ben = a.id_of("B");
        let ana = b.id_of("A");
        assert!(a.mesh.call_signal(ben, CallSignal::Ring));
        b.wait(|e| matches!(e,Event::Calling(id,CallSignal::Ring) if *id==ana));
        assert!(!b.mesh.in_voice.load(Ordering::Acquire));
        assert!(b.mesh.call_signal(ana, CallSignal::Decline));
        a.wait(|e| matches!(e, Event::Calling(_, CallSignal::Decline)));
        assert!(a.mesh.call_signal(ben, CallSignal::Cancel));
        b.wait(|e| matches!(e, Event::Calling(_, CallSignal::Cancel)));
    }

    #[test]
    fn fast_mouse_keeps_clicks_and_release() {
        let (tx, rx) = bounded(3);
        let mut m = Motion::default();
        m.queue(Input::Move(99, 99), &tx);
        assert!(m.latest.is_none());
        m.grant(Some(7));
        for x in 0..8000 {
            m.queue(Input::Move(x, 0), &tx)
        }
        m.queue(Input::Button(1, true), &tx);
        for x in 0..8000 {
            m.queue(Input::Move(0, x), &tx)
        }
        m.queue(Input::Button(1, false), &tx);
        assert_eq!(rx.len(), 2);
        assert!(matches!(
            rx.recv().unwrap(),
            Command::Input(7, Some(Input::Move(7999, 0)), Input::Button(1, true))
        ));
        assert!(matches!(
            rx.recv().unwrap(),
            Command::Input(7, Some(Input::Move(0, 7999)), Input::Button(1, false))
        ));
        m.queue(Input::Move(11, 22), &tx);
        m.grant(None);
        assert!(m.latest.is_none());
    }
    #[test]
    fn profile_at_join_and_after_edit() {
        let room = Room::create("Test").unwrap();
        let (a, b) = (Node::new("A", &room), Node::new("B", &room));
        a.mesh.set_profile(Profile {
            face: 2,
            theme: 3,
            ..Default::default()
        });
        link(&a, &b);
        let id = b.id_of("A");
        b.wait(|e| matches!(e,Event::Profile(who,p) if *who==id && p.face==2 && p.theme==3));
        let animation = crate::profile::sample_animation(true);
        a.mesh.set_profile(Profile {
            banner: animation.clone(),
            face: 5,
            ..Default::default()
        });
        b.wait(|e| matches!(e,Event::Profile(_,p) if p.face==5 && p.banner==animation));
    }
    #[test]
    fn switch_rooms_and_reconnect() {
        let first = Room::create("Den").unwrap();
        let second = Room::create("Loft").unwrap();
        let (a, b) = (Node::new("Ana", &first), Node::new("Ben", &first));
        link(&a, &b);
        a.id_of("Ben");
        b.id_of("Ana");
        let generation = a.mesh.generation();
        b.mesh.broadcast(|| Command::Name("sent in Den".into()));
        a.mesh.set_room(Some(second.clone()));
        assert_ne!(generation, a.mesh.generation());
        assert_eq!(a.mesh.broadcast(|| Command::Name("only in Loft".into())), 0);
        b.wait(|e| matches!(e, Event::Left(_)));
        a.wait(|e| matches!(e, Event::Left(_)));
        b.mesh.set_room(Some(second));
        link(&a, &b);
        a.id_of("Ben");
        b.id_of("Ana");
        assert_eq!(a.mesh.broadcast(|| Command::Name("new chat".into())), 1);
        b.wait(|e| matches!(e,Event::Renamed(_,msg) if msg=="new chat"));
    }

    #[test]
    fn simultaneous_room_measurement() {
        let room = Room::create("test").unwrap();
        let (a, b, c) = (
            Node::new("A", &room),
            Node::new("B", &room),
            Node::new("C", &room),
        );
        link(&a, &b);
        a.id_of("B");
        link(&a, &c);
        a.id_of("C");
        assert_eq!(a.mesh.measure(91), 2);
        for _ in 0..2 {
            a.wait(|e| matches!(e,Event::Tested(_,91,n) if *n>0.));
        }
        assert_eq!(a.mesh.broadcast(|| Command::Name("after".into())), 2);
        b.wait(|e| matches!(e,Event::Renamed(_,s) if s=="after"));
    }
    #[test]
    fn jpeg_feedback_survives_rewatch_and_file_transfer() {
        let room = Room::create("Den").unwrap();
        let (a, b) = (Node::new("A", &room), Node::new("B", &room));
        let host = Host::new(Preset::P720.into());
        *a.mesh.host.lock().unwrap() = Some(host.clone());
        link(&a, &b);
        let id = b.id_of("A");
        let canvas = screen::tests::scene(768, 512, 0.);
        let grid = screen::Grid::new(canvas.w, canvas.h);
        let encoded: Vec<_> = (0..grid.len())
            .map(|i| screen::encode_tile(&canvas, &grid, i, 90, true))
            .collect();
        let tiles: Vec<_> = encoded
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.as_slice()))
            .collect();
        let frame = Arc::new(screen::pack(&grid, &tiles));
        assert!(frame.len() > BLOCK);
        for round in 0..2 {
            b.mesh.watch(Some(id));
            wait_for(|| !host.viewers().is_empty());
            let v = host.first_viewer();
            if round == 0 {
                let file = a._dir.path().join("clip.bin");
                std::fs::write(&file, vec![42; 135_017]).unwrap();
                a.mesh.send_file(file);
                b.wait(|e| matches!(e, Event::Offer(_, _, 135_017)));
                b.mesh.accept(id, true);
            }
            let pic = b.mesh.picture();
            for _ in 0..6 {
                wait_for(|| v.slot.available());
                assert!(v.slot.queue(&v.out, frame.clone()));
                wait_for(|| pic.pending.swap(false, Ordering::AcqRel));
                assert!(pic.frame.lock().unwrap().take().is_some());
            }
            wait_for(|| v.slot.latency().is_some());
            if round == 0 {
                b.wait(|e| matches!(e, Event::Finish(_, false, _, true)));
                // Withhold UI pickup for two pictures, forcing the older one out.
                for _ in 0..2 {
                    wait_for(|| v.slot.available());
                    assert!(v.slot.queue(&v.out, frame.clone()));
                    wait_for(|| pic.pending.swap(false, Ordering::AcqRel));
                }
                wait_for(|| host.metrics(v.id).0.is_some_and(|m| m.dropped > 0));
                assert_eq!(host.metrics(v.id).0.unwrap().dropped, 1);
                assert_eq!(
                    std::fs::read(b._dir.path().join("Inbox/clip.bin")).unwrap(),
                    vec![42; 135_017]
                );
            }
            b.mesh.watch(None);
            wait_for(|| host.viewers().is_empty());
        }
        a.mesh.stop_live();
    }
    #[test]
    fn only_one_of_two_viewers_can_control() {
        let room = Room::create("Room").unwrap();
        let (a, b, c) = (
            Node::new("A", &room),
            Node::new("B", &room),
            Node::new("C", &room),
        );
        *a.mesh.host.lock().unwrap() = Some(Host::new(Preset::P1080.into()));
        let host = a.mesh.host().unwrap();
        link(&a, &b);
        let b_id = a.id_of("B");
        let a_id = b.id_of("A");
        link(&a, &c);
        let c_id = a.id_of("C");
        c.id_of("A");
        a.mesh.grant(Some(c_id));
        assert_eq!(host.controller(), None);
        b.mesh.watch(Some(a_id));
        a.wait(|e| matches!(e, Event::Viewers));
        c.mesh.watch(Some(a_id));
        a.wait(|e| matches!(e, Event::Viewers));
        assert_eq!(host.viewers().len(), 2);
        a.mesh.grant(Some(b_id));
        b.wait(|e| matches!(e, Event::Control(_, true)));
        a.mesh.grant(Some(c_id));
        b.wait(|e| matches!(e, Event::Control(_, false)));
        c.wait(|e| matches!(e, Event::Control(_, true)));
        assert_eq!(host.controller(), Some(c_id));
        c.mesh.watch(None);
        let start = Instant::now();
        while host.controller().is_some() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(host.viewers(), [b_id]);
        a.mesh.stop_live();
        b.wait(|e| matches!(e, Event::WatchEnded));
    }

    #[test]
    fn live_watch_and_control_permissions() {
        let room = Room::create("Den").unwrap();
        let (a, b) = (Node::new("Ana", &room), Node::new("Ben", &room));
        link(&a, &b);
        let ben = a.id_of("Ben");
        let ana = b.id_of("Ana");
        // Without a live share, a watch request is answered with "not live".
        b.mesh.watch(Some(ana));
        b.wait(|e| matches!(e, Event::WatchEnded));
        assert_eq!(b.mesh.watching(), None);
        *a.mesh.host.lock().unwrap() = Some(Host::new(Preset::P720.into()));
        a.mesh.broadcast(|| Command::Live(Some(Preset::P720)));
        b.wait(|e| matches!(e, Event::Live(id, Some(Preset::P720)) if *id == ana));
        b.mesh.watch(Some(ana));
        a.wait(|e| matches!(e, Event::Viewers));
        let host = a.mesh.host().unwrap();
        assert_eq!(host.viewers(), [ben]);
        a.mesh.grant(Some(ben));
        b.wait(|e| matches!(e, Event::Control(_, true)));
        assert_eq!(host.controller(), Some(ben));
        assert!(host.set_paused(true));
        a.mesh.broadcast(|| Command::Paused(true));
        b.wait(|e| matches!(e, Event::Paused(_, true)));
        assert!(host.controller().is_none());
        assert!(host.grant(Some(ben)).is_none());
        assert!(host.set_paused(false));
        a.mesh.broadcast(|| Command::Paused(false));
        b.wait(|e| matches!(e, Event::Paused(_, false)));
        assert_eq!(b.mesh.watching(), Some(ana));
        assert!(host.controller().is_none());
        a.mesh.grant(Some(ben));
        b.wait(|e| matches!(e, Event::Control(_, true)));
        a.mesh.grant(None);
        b.wait(|e| matches!(e, Event::Control(_, false)));
        b.mesh.watch(None);
        let start = Instant::now();
        while !host.viewers().is_empty() {
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "viewer never left"
            );
            thread::sleep(Duration::from_millis(3));
        }
        a.mesh.stop_live();
        b.wait(|e| matches!(e, Event::Live(_, None)));
    }

    #[test]
    #[ignore = "Requires an NVIDIA encoder on the main display. Synthetic textures only."]
    fn gpu_motion_feedback() {
        use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};
        let room = Room::create("Test").unwrap();
        let (a, b) = (Node::new("Alice", &room), Node::new("Bob", &room));
        let host = Host::new(Preset::P1080.into());
        *a.mesh.host.lock().unwrap() = Some(host.clone());
        link(&a, &b);
        b.mesh.watch(Some(b.id_of("Alice")));
        a.wait(|ev| matches!(ev, Event::Viewers));
        let v = host.first_viewer();
        let dx = crate::rubylight::Duplication::new().unwrap();
        let frames: Vec<_> = (0..8)
            .map(|i| {
                let c = screen::tests::scene(1920, 1080, i as f32 * 0.18);
                let mut tex = None;
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: 1920,
                    Height: 1080,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    ..Default::default()
                };
                let data = D3D11_SUBRESOURCE_DATA {
                    pSysMem: c.px.as_ptr().cast(),
                    SysMemPitch: 1920 * 4,
                    ..Default::default()
                };
                // SAFETY: one tightly packed BGRA texture, copied before c drops.
                unsafe {
                    dx.test_device()
                        .CreateTexture2D(&desc, Some(&data), Some(&mut tex))
                        .unwrap();
                }
                tex.unwrap()
            })
            .collect();
        let mut enc =
            crate::media::Encoder::new(&frames[0], Preset::P1080.into(), 32_000_000, 0).unwrap();
        let pic = b.mesh.picture();
        let events = b.rx.clone();
        let viewer = pic.clone();
        let reader = thread::spawn(move || {
            let mut times = vec![];
            while let Ok((_, event)) = events.recv_blocking() {
                match event {
                    Event::Picture => {
                        times.push(Instant::now());
                        viewer.pending.store(false, Ordering::Release);
                        viewer.frame.lock().unwrap().take();
                    }
                    Event::WatchEnded => break,
                    _ => {}
                }
            }
            times
        });
        let mut sent = 0;
        let mut first = true;
        let start = Instant::now();
        for n in 0..300 {
            let due = start + Duration::from_secs_f64(n as f64 / 60.);
            thread::sleep(due.saturating_duration_since(Instant::now()));
            if n == 90 {
                assert!(enc.set_rate(14_000_000));
            }
            if n == 180 {
                assert!(enc.set_rate(28_000_000));
            }
            if v.slot.available() {
                let frame = enc.frame(Some(&frames[n % frames.len()]), first).unwrap();
                assert!(v.slot.queue(&v.out, Arc::new(frame)));
                first = false;
                sent += 1;
            }
        }
        thread::sleep(Duration::from_millis(150));
        let (sample, latency, skipped) = host.metrics(v.id);
        let sample = sample.expect("No performance overlay data received");
        println!("Overlay {sample:?}; frame RTT {latency:?}; skipped {skipped}");
        assert!(sample.fps > 0. && sample.mbps > 0. && latency.is_some());
        a.mesh.stop_live();
        let times = reader.join().unwrap();
        let count = times.len();
        let mut gaps: Vec<_> = times
            .windows(2)
            .map(|p| (p[1] - p[0]).as_millis())
            .collect();
        let stats = *pic.stats.lock().unwrap();
        println!(
            "DXVA texture output: {}",
            pic.gpu_decode.load(Ordering::Acquire)
        );
        assert!(stats.hardware && count > 1);
        assert!(
            times[0] - start < Duration::from_millis(300),
            "Decoder startup buffered too many frames"
        );
        gaps.sort_unstable();
        println!(
            "1080p: {sent}/300 sent, {count} updates in {:.2}s. First picture {:?}. Frame gap p95 {} ms, max {:?}ms, last smoothed receipt {:?}, decoder {stats:?}",
            (times[count - 1] - start).as_secs_f32(),
            times[0] - start,
            gaps[gaps.len() * 95 / 100],
            gaps.last(),
            v.slot.latency()
        );
        assert!(v.slot.latency().is_some());
        drop(enc);
        let mut decoder = None;
        for level in [0, 1, 2, 0] {
            let mut enc =
                crate::media::Encoder::new(&frames[0], Preset::P1080.into(), 24_000_000, level)
                    .unwrap();
            let mut decoded = 0;
            for (i, texture) in frames.iter().enumerate() {
                let frame = enc.frame(Some(texture), i == 0).unwrap();
                if crate::media::Decoder::read(&mut decoder, &frame).unwrap() {
                    let mut canvas = screen::Canvas::new(0, 0);
                    decoder.as_ref().unwrap().copy_to(&mut canvas).unwrap();
                    assert_eq!((canvas.w, canvas.h), enc.size);
                    decoded += 1;
                }
            }
            assert!(decoded > 0);
            println!(
                "Resolution switch {:?}, {decoded} frames decoded, GPU {}",
                enc.size,
                decoder.as_ref().unwrap().accelerated
            );
        }
    }
    #[test]
    #[ignore = "Requires an interactive Windows desktop. No pixels are saved and no input is sent."]
    fn desktop_to_local_viewer() {
        for preset in Preset::ALL {
            test_stream(preset);
            thread::sleep(Duration::from_millis(250));
        }
    }
    fn test_stream(preset: Preset) {
        let room = Room::create("Den").unwrap();
        let (a, b) = (Node::new("Ana", &room), Node::new("Ben", &room));
        link(&a, &b);
        a.id_of("Ben");
        let ana = b.id_of("Ana");
        a.mesh.go_live(preset.into(), false, Default::default());
        b.wait(|e| matches!(e, Event::Live(_, Some(_))));
        b.mesh.watch(Some(ana));
        let start = Instant::now();
        let mut pictures = 0;
        // Give the capture worker its full five-second first-picture timeout.
        while start.elapsed() < Duration::from_secs(4)
            || (pictures == 0 && start.elapsed() < Duration::from_secs(8))
        {
            if let Ok((_, Event::HostEnded(message))) = a.rx.try_recv() {
                panic!("Desktop capture failed for {preset:?}: {message}");
            }
            if let Ok((_, Event::Picture)) = b.rx.try_recv() {
                pictures += 1;
                b.mesh.picture().pending.store(false, Ordering::Release);
            }
            thread::sleep(Duration::from_millis(2));
        }
        let picture = b.mesh.picture();
        let frame = picture.frame.lock().unwrap().clone().expect("a picture");
        assert!(frame.as_bytes(0).is_some_and(|b| !b.is_empty()));
        let stats = *a.mesh.host().unwrap().stats.lock().unwrap();
        println!(
            "{preset:?}: {pictures} pictures, host {stats:?}, viewer {:?}",
            *picture.stats.lock().unwrap()
        );
        a.mesh.stop_live();
        b.wait(|e| matches!(e, Event::WatchEnded));
        b.mesh.broadcast(|| Command::Name("still connected".into()));
        a.wait(|e| matches!(e, Event::Renamed(_, s) if s == "still connected"));
    }
}
