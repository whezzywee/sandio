//! Sandio-Peer owns network sessions. Link ids and credit never survive a child restart.
use crate::{
    lan::{Key, Link},
    mesh::{Mesh, PeerId},
    room::{Config, Room},
    trust::Tag,
};
use anyhow::{Context, Result, bail, ensure};
use crossbeam_channel::{Receiver, Sender, bounded};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::OpenOptions,
    io::{self, Read, Seek, SeekFrom, Write},
    net::{Ipv4Addr, SocketAddrV4},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
        process::CommandExt,
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const MAX: usize = 1 << 20;
const WINDOW: usize = 256 << 10;
/// What the engine lets one person have on the way here.
const RECEIVE: usize = 4 * WINDOW;
const TIMEOUT: Duration = Duration::from_secs(30);
/// Long chats take a while to encrypt.
const BACKUP_TIMEOUT: Duration = Duration::from_secs(1800);
static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}
pub fn decode<const N: usize>(s: &str) -> Result<[u8; N]> {
    ensure!(
        s.len() == 2 * N && s.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid key length"
    );
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)?;
    }
    Ok(out)
}

#[derive(Clone, Debug, Deserialize)]
pub struct Network {
    pub lan: Vec<Ipv4Addr>,
    pub dht: bool,
    pub firewalled: bool,
    pub port_busy: bool,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Member {
    pub key: String,
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub devices: Vec<crate::trust::Linked>,
}
impl Member {
    /// Their PC first, then every device they linked. Each one has its own connection.
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.key).chain(self.devices.iter().map(|d| &d.key))
    }
}
#[derive(Clone, Debug, Deserialize)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub locked: bool,
}
#[derive(Clone, Deserialize)]
pub struct Community {
    pub room: String,
    pub state: String,
    pub key: Option<String>,
    pub enc: Option<String>,
    pub invite: Option<String>,
    pub name: String,
    pub role: Option<String>,
    pub members: Vec<Member>,
    pub bans: Vec<String>,
    pub channels: Vec<Channel>,
    /// Another community uses the same code. A claim by a peer, so it only warns.
    #[serde(default)]
    pub conflict: bool,
    /// A member says this PC was removed. Also only a warning.
    #[serde(default)]
    pub dropped: bool,
    /// After a restore: "waiting" until someone confirmed this copy, "replaced" in the old one.
    #[serde(default)]
    pub writes: Option<String>,
    pub error: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Message {
    pub id: String,
    pub author: String,
    pub name: String,
    pub body: String,
    pub ts: u64,
    pub edited: bool,
    pub deleted: bool,
    pub reply: Option<String>,
    #[serde(default, deserialize_with = "media")]
    pub media: Option<crate::attachment::Info>,
}
fn media<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<crate::attachment::Info>, D::Error> {
    let mut v = Value::deserialize(d)?;
    if let Some(id) = v["id"].as_str().and_then(|s| s.parse::<u64>().ok()) {
        v["id"] = json!(id);
    }
    Ok(serde_json::from_value::<crate::attachment::Info>(v)
        .ok()
        .filter(|i| i.valid()))
}
#[derive(Clone, Debug, Deserialize)]
pub struct Messages {
    pub room: String,
    pub channel: String,
    pub order: Vec<String>,
    pub items: Vec<Message>,
    pub more: bool,
}
pub enum Event {
    Ready(Key),
    Offline(String),
    Net(Network),
    Room(Community),
    Messages(Messages),
    History(u64, Messages),
    Reply(u64, Result<(), String>),
    Voice(PeerId, Option<String>, bool),
    Route(PeerId, String),
    Note(String),
    Pair(Pairing),
    Linked,
    /// This PC signed in from another device of the same person.
    Owner(String),
    /// The rooms of that device.
    Rooms(Vec<Room>),
    /// Another device of this person has a newer picture or banner.
    Profile(crate::profile::Profile),
    /// It was signed out there, or here.
    Unlinked,
    /// Who has another room open while a call holds the live connections.
    Online(Tag, Vec<String>),
    Look(Tag, Look),
    Emojis(Tag, Vec<Emoji>),
    /// Roles, statuses and what voice channels are about.
    Extras(Tag, Extras),
    Vault(Tag, Vault),
    Job(Tag, Job),
    /// How many people can send a file right now, by its hash.
    Sources(Tag, Vec<(String, usize)>),
}
/// A room's pictures, as files on this PC.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Look {
    pub icon: Option<PathBuf>,
    pub banner: Option<PathBuf>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Emoji {
    pub name: String,
    pub by: String,
    pub file: PathBuf,
}
/// A role that the people of a room made up.
#[derive(Clone, Debug, Deserialize)]
pub struct Role {
    pub id: String,
    pub name: String,
    pub color: u32,
    /// An emoji, or a small picture after "b64:".
    pub icon: String,
    pub at: u64,
}
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Extras {
    pub roles: Vec<Role>,
    /// Role ids by person.
    pub given: std::collections::BTreeMap<String, Vec<String>>,
    /// What a voice channel is about, by its id.
    pub voice: std::collections::BTreeMap<String, String>,
    pub status: std::collections::BTreeMap<String, String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Vault {
    pub vault: String,
    pub items: u64,
    pub size: u64,
}
/// A file on its way into a vault or onto this PC.
#[derive(Clone, Debug, Deserialize)]
pub struct Job {
    pub id: String,
    pub vault: String,
    pub name: String,
    pub state: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub done: u64,
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub error: Option<String>,
}
/// A file or folder in a vault.
#[derive(Clone, Debug, Deserialize)]
pub struct Item {
    pub id: String,
    pub vault: String,
    pub parent: Option<String>,
    pub kind: String,
    pub name: String,
    pub author: String,
    pub by: String,
    pub ts: u64,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub thumb: Option<String>,
    /// Where this PC keeps it, if it does.
    #[serde(default)]
    pub path: Option<PathBuf>,
}
impl Item {
    pub fn folder(&self) -> bool {
        self.kind == "folder"
    }
    pub fn media(&self) -> Option<crate::attachment::Kind> {
        (!self.folder())
            .then(|| crate::attachment::kind(std::path::Path::new(&self.name)))
            .flatten()
    }
}
#[derive(Clone, Debug, Deserialize)]
pub struct Crumb {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
}
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Page {
    pub items: Vec<Item>,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub trail: Vec<Crumb>,
    #[serde(default)]
    pub more: bool,
}
/// Linking a phone: numbers to compare, then done or ended.
#[derive(Clone, Debug, Deserialize)]
pub struct Pairing {
    pub state: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub check: String,
}

#[derive(Default)]
struct Settings {
    profile: Option<Value>,
    rooms: HashMap<Tag, Room>,
    creating: HashSet<Tag>,
    communities: HashMap<Tag, Community>,
    active: Option<Tag>,
    manual: HashSet<SocketAddrV4>,
    name: String,
    relays: Vec<String>,
    lan: bool,
    bootstrap: Option<Vec<String>>,
    session: Option<Arc<Session>>,
}
pub(crate) struct Client {
    state: Mutex<Settings>,
    events: Mutex<Option<async_channel::Sender<Event>>>,
}
fn saved(room: &Room) -> Value {
    let mut value = json!(room);
    value["id"] = json!(hex(&room.tag()));
    value["invite"] = json!(room.invite.map(|v| hex(&v)));
    value
}
impl Client {
    pub fn new(config: Config, active: Option<&Room>, name: &str) -> Self {
        let rooms = config
            .rooms
            .into_iter()
            .chain(active.cloned())
            .map(|r| (r.tag(), r))
            .collect();
        Self {
            state: Mutex::new(Settings {
                rooms,
                active: active.map(Room::tag),
                name: name.to_owned(),
                lan: true,
                ..Default::default()
            }),
            events: Mutex::default(),
        }
    }
    pub fn emit(&self, event: Event) {
        let mut events = self.events.lock().unwrap();
        if let Some(tx) = &*events
            && tx.try_send(event).is_err()
        {
            // A missing tail diff invalidates subsequent diffs. Require a fresh subscription.
            tx.close();
            *events = None;
        }
    }
    fn send(&self, command: Value) -> Result<u64> {
        self.state
            .lock()
            .unwrap()
            .session
            .as_ref()
            .context("Sandio-Peer is offline")?
            .command(command)
    }
    pub fn name(&self, name: &str) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        if name != s.name {
            s.name = name.into();
            if let Some(session) = &s.session {
                session.command(json!({"c":"name","name":name}))?;
            }
        }
        Ok(())
    }
    /// For this person's other devices. The engine reads the file when one asks for it.
    pub fn profile(&self, file: &std::path::Path, changed: u64) -> Result<()> {
        let command = json!({"c":"profile.set","file":file,"changed":changed});
        let mut s = self.state.lock().unwrap();
        s.profile = Some(command.clone());
        if let Some(session) = &s.session {
            session.command(command)?;
        }
        Ok(())
    }
    pub fn dial(&self, addr: SocketAddrV4) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        ensure!(s.manual.len() < 256, "Too many addresses");
        s.manual.insert(addr);
        if let Some(session) = &s.session {
            session.command(json!({"c":"dial","addr":addr}))?;
        }
        Ok(())
    }
    /// Asks and waits for the answer. Never call this from the interface's own thread.
    pub fn ask(&self, command: Value) -> Result<Value> {
        let (tx, rx) = bounded(1);
        self.state
            .lock()
            .unwrap()
            .session
            .as_ref()
            .context("Sandio-Peer is offline")?
            .request(command, Some(tx))?;
        rx.recv()
            .map_err(|_| anyhow::anyhow!("Sandio-Peer is offline"))?
            .map_err(|e| anyhow::anyhow!(e))
    }
    pub fn forget(&self, tag: Tag) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        let community = s.communities.get(&tag);
        ensure!(
            !community.is_some_and(|r| r.role.as_deref() == Some("owner") && r.members.len() > 1),
            "Make someone else the owner first"
        );
        if let Some(session) = &s.session {
            if !community.is_some_and(|r| r.state == "failed") {
                session.command(json!({"c":"room.leave","room":hex(&tag)}))?;
            }
        } else {
            ensure!(
                !s.rooms.get(&tag).is_some_and(|r| r.key.is_some()),
                "Sandio-Peer is offline"
            );
        }
        s.rooms.remove(&tag);
        s.communities.remove(&tag);
        s.creating.remove(&tag);
        Ok(())
    }
    /// The member a connection belongs to, when it comes from one of their other devices.
    pub fn owner(&self, tag: Tag, device: &Key) -> Option<Key> {
        let s = self.state.lock().unwrap();
        let device = hex(device);
        let members = &s.communities.get(&tag)?.members;
        let member = members
            .iter()
            .find(|m| m.devices.iter().any(|d| d.key == device))?;
        decode(&member.key).ok()
    }
    pub fn channel(&self, id: &str) -> bool {
        let s = self.state.lock().unwrap();
        s.active
            .and_then(|tag| s.communities.get(&tag))
            .is_some_and(|r| {
                r.state == "open" && r.channels.iter().any(|c| c.kind == "voice" && c.id == id)
            })
    }
    pub fn activate(&self, room: Option<&Room>) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        if let Some(r) = room
            && !s.rooms.contains_key(&r.tag())
        {
            s.add(r)?;
        }
        s.active = room.map(Room::tag);
        if let Some(session) = &s.session {
            session.command(json!({"c":"room.active","room":s.active.map(|tag|hex(&tag))}))?;
        }
        Ok(())
    }
}
impl Settings {
    fn add(&mut self, room: &Room) -> Result<Option<u64>> {
        ensure!(
            self.rooms.len() < 12 && !self.rooms.contains_key(&room.tag()),
            "Room already saved or room limit reached"
        );
        let creating = !room.joining && room.key.is_none();
        let n = self
            .session
            .as_ref()
            .map(|s| s.command(add(room, creating)))
            .transpose()?;
        if creating {
            self.creating.insert(room.tag());
        }
        self.rooms.insert(room.tag(), room.clone());
        Ok(n)
    }
}
fn add(room: &Room, create: bool) -> Value {
    json!({"c":if create {"room.create"} else {"room.add"}, "room":saved(room), "name":room.name})
}

impl Mesh {
    /// Subscribe before starting the engine. History and command replies carry the request number.
    pub fn peer_events(&self) -> async_channel::Receiver<Event> {
        let (tx, rx) = async_channel::bounded(256);
        *self.engine.events.lock().unwrap() = Some(tx);
        rx
    }
    pub fn set_bootstrap(&self, nodes: Option<Vec<String>>) -> Result<()> {
        let mut s = self.engine.state.lock().unwrap();
        ensure!(
            s.session.is_none(),
            "Set bootstrap before starting Sandio-Peer"
        );
        if let Some(nodes) = &nodes {
            ensure!(
                nodes.len() <= 256
                    && nodes.iter().all(|addr| {
                        addr.split_once(':').is_some_and(|(host, port)| {
                            (1..=253).contains(&host.len())
                                && host
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
                                && port.parse::<u16>().is_ok_and(|p| p != 0)
                        })
                    }),
                "Invalid bootstrap address"
            );
        }
        s.bootstrap = nodes;
        Ok(())
    }
    pub fn network(&self, lan: bool, relays: Vec<String>) -> Result<u64> {
        ensure!(
            relays.len() <= 256 && relays.iter().all(|k| decode::<32>(k).is_ok()),
            "Invalid relay keys"
        );
        let mut s = self.engine.state.lock().unwrap();
        let n = s
            .session
            .as_ref()
            .context("Sandio-Peer is offline")?
            .command(json!({"c":"network","lan":lan,"relays":relays}))?;
        s.lan = lan;
        s.relays = relays;
        Ok(n)
    }
    pub fn saved_room(&self, tag: Tag) -> Option<Room> {
        self.engine.state.lock().unwrap().rooms.get(&tag).cloned()
    }
    pub fn add_room(&self, room: &Room) -> Result<u64> {
        let mut s = self.engine.state.lock().unwrap();
        ensure!(s.session.is_some(), "Sandio-Peer is offline");
        s.add(room)?.context("Sandio-Peer is offline")
    }
    pub fn upgrade_room(&self, tag: Tag, name: &str) -> Result<u64> {
        self.engine
            .send(json!({"c":"room.upgrade","room":hex(&tag),"name":name}))
    }
    pub fn leave_room(&self, tag: Tag) -> Result<u64> {
        self.engine.send(json!({"c":"room.leave","room":hex(&tag)}))
    }
    pub fn rename_room(&self, tag: Tag, name: &str) -> Result<u64> {
        self.engine
            .send(json!({"c":"room.name","room":hex(&tag),"name":name}))
    }
    pub fn reset_invite(&self, tag: Tag) -> Result<u64> {
        self.engine
            .send(json!({"c":"invite.reset","room":hex(&tag)}))
    }
    pub fn history(
        &self,
        tag: Tag,
        channel: &str,
        before: Option<&str>,
        limit: usize,
    ) -> Result<u64> {
        self.engine.send(
            json!({"c":"history","room":hex(&tag),"channel":channel,"before":before,"limit":limit}),
        )
    }
    pub fn post_message(
        &self,
        tag: Tag,
        channel: &str,
        id: &str,
        body: &str,
        media: Option<&crate::attachment::Info>,
        reply: Option<&str>,
    ) -> Result<u64> {
        let media = media.map(|info|json!({"id":info.id.to_string(),"size":info.size,"name":info.name,"poster":info.poster}));
        self.engine.send(json!({"c":"post","room":hex(&tag),"channel":channel,"id":id,"body":body,"media":media,"reply":reply}))
    }
    pub fn edit_message(&self, tag: Tag, id: &str, body: &str) -> Result<u64> {
        self.engine
            .send(json!({"c":"edit","room":hex(&tag),"id":id,"body":body}))
    }
    pub fn delete_message(&self, tag: Tag, id: &str) -> Result<u64> {
        self.engine
            .send(json!({"c":"delete","room":hex(&tag),"id":id}))
    }
    pub fn add_channel(
        &self,
        tag: Tag,
        id: &str,
        name: &str,
        kind: &str,
        locked: bool,
    ) -> Result<u64> {
        self.engine.send(json!({"c":"channel.add","room":hex(&tag),"id":id,"name":name,"kind":kind,"locked":locked}))
    }
    pub fn edit_channel(&self, tag: Tag, id: &str, name: &str, locked: bool) -> Result<u64> {
        self.engine
            .send(json!({"c":"channel.edit","room":hex(&tag),"id":id,"name":name,"locked":locked}))
    }
    pub fn remove_channel(&self, tag: Tag, id: &str) -> Result<u64> {
        self.engine
            .send(json!({"c":"channel.remove","room":hex(&tag),"id":id}))
    }
    pub fn set_role(&self, tag: Tag, key: &str, role: &str) -> Result<u64> {
        self.engine
            .send(json!({"c":"role","room":hex(&tag),"key":key,"role":role}))
    }
    pub fn remove_member(&self, tag: Tag, key: &str, ban: bool) -> Result<u64> {
        self.engine
            .send(json!({"c":"remove","room":hex(&tag),"key":key,"ban":ban}))
    }
    pub fn linked(&self) -> Vec<crate::trust::Linked> {
        let book = self.book.lock().unwrap();
        book.linked().unwrap_or_default().to_vec()
    }
    /// This person's key in every room. A PC signed in from a phone goes by the phone's.
    pub fn person(&self) -> String {
        let book = self.book.lock().unwrap();
        book.owner()
            .map_or_else(|| hex(&self.key), |o| o.key.clone())
    }
    /// True when another device of this person is the main one.
    pub fn signed_in(&self) -> bool {
        self.book.lock().unwrap().owner().is_some()
    }
    pub fn invite_device(&self, code: &[u8; 10], peer: Option<&str>) -> Result<u64> {
        self.engine
            .send(json!({"c":"device.invite","code":hex(code),"peer":peer}))
    }
    /// Signs this PC in from another device. That device always asks its person first.
    pub fn join_device(&self, code: &[u8; 10], name: &str, auto: bool) -> Result<u64> {
        self.engine
            .send(json!({"c":"device.join","code":hex(code),"name":name,"auto":auto}))
    }
    /// Reads another room while a call holds the live connections.
    pub fn view_room(&self, tag: Option<Tag>) -> Result<u64> {
        self.engine
            .send(json!({"c":"room.view","room":tag.map(|t| hex(&t))}))
    }
    pub fn set_look(&self, tag: Tag, kind: &str, data: Option<&[u8]>) -> Result<u64> {
        let mut command = json!({"c":"look","room":hex(&tag),"kind":kind,"data":null});
        if let Some(data) = data {
            // Too large for one message. The engine takes the file away.
            let path = self.dir.join(format!("look-{kind}.part"));
            std::fs::write(&path, data)?;
            command["file"] = json!(path);
        }
        self.engine.send(command)
    }
    pub fn add_emoji(&self, tag: Tag, name: &str, data: &[u8]) -> Result<u64> {
        let path = self.dir.join("emoji.part");
        std::fs::write(&path, data)?;
        self.engine
            .send(json!({"c":"emoji.add","room":hex(&tag),"name":name,"data":null,"file":path}))
    }
    pub fn remove_emoji(&self, tag: Tag, name: &str) -> Result<u64> {
        self.engine
            .send(json!({"c":"emoji.remove","room":hex(&tag),"name":name}))
    }
    /// Sets one of a room's small extras, see peer/lib/extras.js.
    pub fn extra(&self, tag: Tag, k: &str, v: Value) -> Result<u64> {
        self.engine
            .send(json!({"c":"extra","room":hex(&tag),"k":k,"v":v}))
    }
    /// What this person is up to, in every room.
    pub fn set_status(&self, text: &str) -> Result<u64> {
        self.engine.send(json!({"c":"status","text":text}))
    }
    /// Looks for the members of every room again.
    pub fn search(&self) -> Result<u64> {
        self.engine.send(json!({"c":"search"}))
    }
    /// Leaves every room for good before the account is erased. Answers when that is done.
    pub fn leave_account(&self) -> Result<()> {
        self.engine.ask(json!({"c":"account.leave"})).map(|_| ())
    }
    /// One command to a vault. The answer comes back here, so ask from another thread.
    pub fn vault(&self, tag: Tag, command: &str, mut args: Value) -> Result<Value> {
        args["c"] = json!(format!("vault.{command}"));
        args["room"] = json!(hex(&tag));
        self.engine.ask(args)
    }
    pub fn vault_page(&self, tag: Tag, command: &str, args: Value) -> Result<Page> {
        Ok(serde_json::from_value(self.vault(tag, command, args)?)?)
    }
    pub fn answer_device(&self, yes: bool) -> Result<u64> {
        self.engine.send(json!({"c":"device.answer","yes":yes}))
    }
    pub fn cancel_device(&self) -> Result<u64> {
        self.engine.send(json!({"c":"device.cancel"}))
    }
    pub fn unlink_device(&self, key: &str) -> Result<u64> {
        self.engine.send(json!({"c":"device.unlink","key":key}))
    }
    /// Goes on in a restored room that has nobody else in it.
    pub fn resume_room(&self, tag: Tag) -> Result<u64> {
        self.engine
            .send(json!({"c":"room.resume","room":hex(&tag)}))
    }
    pub fn unban(&self, tag: Tag, key: &str) -> Result<u64> {
        self.engine
            .send(json!({"c":"unban","room":hex(&tag),"key":key}))
    }
}

struct Pending {
    command: String,
    room: Option<Tag>,
    channel: Option<String>,
    link: Option<u32>,
    answer: Option<Answer>,
    deadline: Instant,
}
type Answer = Sender<std::result::Result<Value, String>>;
struct Session {
    output: Sender<Vec<u8>>,
    pending: Mutex<HashMap<u64, Pending>>,
    failed: AtomicBool,
}
impl Session {
    fn expired(&self, now: Instant) -> Option<u64> {
        let mut pending = self.pending.lock().unwrap();
        // A vault answers late when it is busy. That says nothing about the engine.
        pending.retain(|_, p| p.answer.is_none() || now < p.deadline);
        let n = *pending.iter().find(|(_, p)| now >= p.deadline)?.0;
        pending.remove(&n);
        Some(n)
    }
    fn command(&self, cmd: Value) -> Result<u64> {
        self.request(cmd, None)
    }
    fn request(&self, mut cmd: Value, answer: Option<Answer>) -> Result<u64> {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        cmd["n"] = json!(n);
        let request = Pending {
            command: cmd["c"].as_str().context("Missing command")?.into(),
            room: cmd["room"]
                .as_str()
                .or_else(|| cmd["room"]["id"].as_str())
                .map(decode)
                .transpose()?,
            channel: cmd["channel"].as_str().map(str::to_owned),
            link: cmd["link"].as_u64().map(|n| n as u32),
            answer,
            deadline: Instant::now()
                + if cmd["c"].as_str().is_some_and(|c| c.starts_with("backup.")) {
                    BACKUP_TIMEOUT
                } else {
                    TIMEOUT
                },
        };
        let bytes = frame(0, 0, &serde_json::to_vec(&cmd)?)?;
        let mut pending = self.pending.lock().unwrap();
        ensure!(pending.len() < 512, "Too many pending commands");
        self.output
            .try_send(bytes)
            .map_err(|_| anyhow::anyhow!("Sandio-Peer is busy"))?;
        pending.insert(n, request);
        Ok(n)
    }
}

struct Flow {
    input: Option<Sender<Vec<u8>>>,
    available: usize,
    delivered: usize,
}
pub(crate) struct Endpoint {
    id: u32,
    session: Arc<Session>,
    flow: Mutex<Flow>,
    drain: Condvar,
}
impl Endpoint {
    fn new(id: u32, session: Arc<Session>) -> (Arc<Self>, Receiver<Vec<u8>>) {
        let (tx, rx) = bounded(1024);
        let flow = Flow {
            input: Some(tx),
            available: WINDOW,
            delivered: 0,
        };
        (
            Arc::new(Self {
                id,
                session,
                flow: Mutex::new(flow),
                drain: Condvar::new(),
            }),
            rx,
        )
    }
    pub fn closed(&self) -> bool {
        self.flow.lock().unwrap().input.is_none()
    }
    fn disconnect(&self) -> bool {
        let open = self.flow.lock().unwrap().input.take().is_some();
        self.drain.notify_all();
        open
    }
    pub fn close(&self) {
        if self.disconnect()
            && self
                .session
                .command(json!({"c":"link.close","link":self.id}))
                .is_err()
        {
            self.session.failed.store(true, Ordering::Release);
        }
    }
    pub fn admit(&self) -> Result<()> {
        ensure!(!self.closed());
        self.session.command(json!({"c":"admit","link":self.id}))?;
        Ok(())
    }
    pub fn send(&self, data: &[u8]) -> Result<()> {
        if data.first() == Some(&1) {
            self.voice(data);
            return Ok(());
        }
        let bytes = frame(1, self.id, data)?;
        let flow = self.flow.lock().unwrap();
        let (mut flow, _) = self
            .drain
            .wait_timeout_while(flow, Duration::from_secs(10), |f| {
                f.input.is_some() && f.available < data.len()
            })
            .unwrap();
        ensure!(
            flow.input.is_some() && flow.available >= data.len(),
            "Peer stopped reading"
        );
        flow.available -= data.len();
        drop(flow);
        self.session
            .output
            .send_timeout(bytes, Duration::from_secs(6))
            .map_err(|_| anyhow::anyhow!("Engine stalled"))
    }
    pub fn voice(&self, data: &[u8]) {
        // One spoken frame queues a packet for every listener at once.
        if !self.closed()
            && self.session.output.len() < 128
            && let Ok(bytes) = frame(2, self.id, data)
        {
            let _ = self.session.output.try_send(bytes);
        }
    }
    pub fn consumed(&self, n: usize) -> Result<()> {
        let mut flow = self.flow.lock().unwrap();
        ensure!(n > 0 && n <= flow.delivered && flow.input.is_some());
        flow.delivered -= n;
        drop(flow);
        let bytes = frame(3, self.id, &(n as u32).to_le_bytes())?;
        self.session
            .output
            .send_timeout(bytes, Duration::from_secs(6))
            .map_err(|_| anyhow::anyhow!("Engine stalled"))
    }
    fn receive(&self, kind: u8, data: &[u8]) -> Result<()> {
        let mut flow = self.flow.lock().unwrap();
        if flow.input.is_none() {
            return Ok(());
        }
        match kind {
            1 => {
                ensure!(data[0] != 1 && flow.delivered + data.len() <= RECEIVE);
                flow.delivered += data.len();
                ensure!(flow.input.as_ref().unwrap().try_send(data.to_vec()).is_ok());
            }
            2 => {
                let tx = flow.input.as_ref().unwrap();
                if tx.len() < 32 {
                    let _ = tx.try_send(data.to_vec());
                }
            }
            3 => {
                let bytes = u32::from_le_bytes(data.try_into()?) as usize;
                ensure!(bytes > 0 && flow.available + bytes <= WINDOW);
                flow.available += bytes;
                self.drain.notify_one();
            }
            _ => bail!("Invalid link packet"),
        }
        Ok(())
    }
}

fn valid(kind: u8, data: &[u8]) -> bool {
    match kind {
        0 => !data.is_empty() && data.len() < MAX,
        1 => (1..=65536).contains(&data.len()),
        2 => data.len() <= 1100 && data.first() == Some(&1),
        3 => {
            data.len() == 4
                && (1..=WINDOW as u32).contains(&u32::from_le_bytes(data.try_into().unwrap()))
        }
        _ => false,
    }
}
fn frame(kind: u8, id: u32, data: &[u8]) -> Result<Vec<u8>> {
    ensure!(valid(kind, data), "Invalid IPC packet");
    let n = data.len() + if kind == 0 { 1 } else { 5 };
    let mut buf = Vec::with_capacity(4 + n);
    buf.extend((n as u32).to_le_bytes());
    buf.push(kind);
    if kind != 0 {
        buf.extend(id.to_le_bytes());
    }
    buf.extend(data);
    Ok(buf)
}
fn read_frame(input: &mut impl Read) -> Result<Vec<u8>> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    ensure!((1..=MAX).contains(&len), "Invalid IPC length");
    let mut buf = vec![0; len];
    input.read_exact(&mut buf)?;
    let start = if buf[0] == 0 { 1 } else { 5 };
    ensure!(
        len >= start && valid(buf[0], &buf[start..]),
        "Invalid IPC frame"
    );
    Ok(buf)
}

#[derive(Deserialize)]
struct Open {
    link: u32,
    room: String,
    peer: String,
    member: bool,
    check: String,
    hash: String,
    route: String,
    initiator: bool,
}
#[derive(Deserialize)]
struct Shared {
    name: String,
    secret: String,
    key: String,
    enc: String,
    invite: Option<String>,
}
struct Registry<'a> {
    mesh: &'a Arc<Mesh>,
    session: Arc<Session>,
    links: HashMap<u32, Arc<Endpoint>>,
    ready: bool,
}
impl Drop for Registry<'_> {
    fn drop(&mut self) {
        self.mesh.engine.state.lock().unwrap().session = None;
        for endpoint in self.links.values() {
            endpoint.disconnect();
        }
        for (n, _) in self.session.pending.lock().unwrap().drain() {
            self.mesh
                .engine
                .emit(Event::Reply(n, Err("Sandio-Peer disconnected".into())));
        }
    }
}
impl Registry<'_> {
    fn open(&mut self, open: Open) -> Result<()> {
        let mesh = self.mesh;
        let generation = mesh.generation();
        let peer = decode(&open.peer)?;
        let check = decode(&open.check)?;
        let hash = match open.hash.len() {
            128 => decode::<64>(&open.hash)?.to_vec(),
            64 => decode::<32>(&open.hash)?.to_vec(),
            _ => bail!("Invalid Noise hash"),
        };
        ensure!(matches!(open.route.as_str(), "direct" | "relay" | "lan"));
        ensure!(open.link > 0 && !self.links.contains_key(&open.link));
        let (endpoint, rx) = Endpoint::new(open.link, self.session.clone());
        if mesh.tag() != Some(decode(&open.room)?) || peer == mesh.key || self.links.len() >= 272 {
            endpoint.close();
            return Ok(());
        }
        self.links.insert(open.link, endpoint.clone());
        let link = Link {
            peer,
            check,
            hash,
            member: open.member,
            initiator: open.initiator,
            route: open.route,
            endpoint: Some(endpoint),
            incoming: Some(rx),
            #[cfg(test)]
            memory: None,
            #[cfg(test)]
            approval: None,
        };
        let mesh = mesh.clone();
        thread::Builder::new().spawn(move || mesh.attach(link, generation))?;
        Ok(())
    }
    fn receive(&mut self, buf: Vec<u8>) -> Result<()> {
        if buf[0] != 0 {
            let id = u32::from_le_bytes(buf[1..5].try_into()?);
            if let Some(link) = self.links.get(&id)
                && link.receive(buf[0], &buf[5..]).is_err()
            {
                link.close();
            }
            return Ok(());
        }
        let v: Value = serde_json::from_slice(&buf[1..])?;
        let mesh = self.mesh;
        let event = match v["e"].as_str() {
            Some("ready") => {
                ensure!(
                    decode::<32>(v["key"].as_str().context("Missing identity")?)? == mesh.key,
                    "Sandio-Peer identity mismatch"
                );
                self.ready = true;
                Event::Ready(mesh.key)
            }
            Some("net") => {
                let net: Network = serde_json::from_value(v)?;
                mesh.addresses(net.lan.clone());
                if net.port_busy {
                    mesh.port_busy();
                }
                Event::Net(net)
            }
            Some("note") => {
                let text = v["text"].as_str().context("Invalid note")?.to_owned();
                mesh.note(&text);
                Event::Note(text)
            }
            Some("room") => {
                let room: Community = serde_json::from_value(v)?;
                self.room(&room)?;
                Event::Room(room)
            }
            Some("messages") => Event::Messages(serde_json::from_value(v)?),
            Some("pair") => Event::Pair(serde_json::from_value(v)?),
            Some("devices") => {
                let list = serde_json::from_value(v["devices"].clone())?;
                if mesh.book.lock().unwrap().link(&mesh.dir, list).is_err() {
                    mesh.note("Couldn't save your linked devices. Check your Sandio folder.");
                }
                Event::Linked
            }
            Some("owner") => {
                let owner = serde_json::from_value(v.clone())?;
                if mesh.book.lock().unwrap().sign_in(&mesh.dir, owner).is_err() {
                    mesh.note("Couldn't save the sign-in. Check your Sandio folder.");
                }
                let name = crate::room::clean_name(v["name"].as_str().unwrap_or(""), "Player");
                mesh.engine.state.lock().unwrap().name = name.clone();
                Event::Owner(name)
            }
            Some("rooms") => return self.follow(serde_json::from_value(v["rooms"].clone())?),
            Some("unlinked") => {
                // The engine says this once. Write it down before the screen can miss it.
                if crate::trust::sign_out(&mesh.dir).is_err() {
                    mesh.note("Couldn't sign out. Check your Sandio folder.");
                }
                Event::Unlinked
            }
            Some("profile") => {
                let file = PathBuf::from(v["file"].as_str().context("Missing profile")?);
                let data = std::fs::read(&file);
                let _ = std::fs::remove_file(&file);
                let Ok(mut p) = serde_json::from_slice::<crate::profile::Profile>(&data?) else {
                    return Ok(());
                };
                if !p.valid() {
                    return Ok(());
                }
                p.changed = p.changed.max(v["changed"].as_u64().unwrap_or(1));
                Event::Profile(p)
            }
            Some("online") => {
                let Some(room) = v["room"].as_str() else {
                    return Ok(());
                };
                Event::Online(decode(room)?, serde_json::from_value(v["peers"].clone())?)
            }
            Some("look") => {
                let tag = decode(v["room"].as_str().context("Missing room")?)?;
                Event::Look(tag, serde_json::from_value(v)?)
            }
            Some("emojis") => {
                let tag = decode(v["room"].as_str().context("Missing room")?)?;
                Event::Emojis(tag, serde_json::from_value(v["list"].clone())?)
            }
            Some("extras") => {
                let tag = decode(v["room"].as_str().context("Missing room")?)?;
                Event::Extras(tag, serde_json::from_value(v)?)
            }
            Some("vault") => {
                let tag = decode(v["room"].as_str().context("Missing room")?)?;
                Event::Vault(tag, serde_json::from_value(v)?)
            }
            Some("vault.job") => {
                let tag = decode(v["room"].as_str().context("Missing room")?)?;
                Event::Job(tag, serde_json::from_value(v)?)
            }
            Some("vault.online") => {
                let tag = decode(v["room"].as_str().context("Missing room")?)?;
                Event::Sources(tag, serde_json::from_value(v["files"].clone())?)
            }
            Some("link.open") => {
                return self.open(serde_json::from_value(v).context(
                    "Incompatible Sandio-Peer.exe. Install the matching engine version.",
                )?);
            }
            Some("link.close") => {
                let id = serde_json::from_value::<u32>(v["link"].clone())?;
                if let Some(link) = self.links.remove(&id) {
                    link.disconnect();
                }
                return Ok(());
            }
            Some("reply") => return self.reply(v),
            _ => bail!("Unknown engine event"),
        };
        mesh.engine.emit(event);
        Ok(())
    }
    /// The main device decides which rooms this PC has.
    fn follow(&self, list: Vec<Shared>) -> Result<()> {
        let mesh = self.mesh;
        let mut rooms = vec![];
        for r in list {
            rooms.push(Room {
                name: r.name,
                secret: decode(&r.secret)?,
                key: Some(r.key),
                enc: Some(r.enc),
                invite: r.invite.as_deref().map(decode).transpose()?,
                joining: false,
            });
        }
        let mut news = vec![];
        {
            let mut s = mesh.engine.state.lock().unwrap();
            ensure!(mesh.book.lock().unwrap().owner().is_some(), "Not signed in");
            for r in &rooms {
                if !s.rooms.contains_key(&r.tag())
                    && let Some(c) = s.communities.get(&r.tag())
                {
                    news.push(c.clone());
                }
            }
            s.rooms = rooms.iter().map(|r| (r.tag(), r.clone())).collect();
            let known: HashSet<_> = s.rooms.keys().copied().collect();
            s.communities.retain(|tag, _| known.contains(tag));
        }
        if Config::follow(&mesh.dir, &rooms).is_err() {
            mesh.note("Couldn't save your rooms. Check your Sandio folder.");
        }
        mesh.engine.emit(Event::Rooms(rooms));
        // The engine opened these before it could say whose they are.
        for room in news {
            self.room(&room)?;
            mesh.engine.emit(Event::Room(room));
        }
        Ok(())
    }
    fn room(&self, event: &Community) -> Result<()> {
        let tag = decode(&event.room)?;
        let mesh = self.mesh;
        {
            let mut s = mesh.engine.state.lock().unwrap();
            if s.rooms.contains_key(&tag) || mesh.book.lock().unwrap().owner().is_some() {
                s.communities.insert(tag, event.clone());
            }
            if !s.rooms.contains_key(&tag) {
                return Ok(());
            }
        }
        if event.state == "failed" {
            mesh.note(format!(
                "Couldn't open {}. {}",
                event.name,
                event
                    .error
                    .as_deref()
                    .unwrap_or("Check the local community log.")
            ));
            return Ok(());
        }
        if let (Some(key), Some(enc)) = (&event.key, &event.enc) {
            decode::<32>(key)?;
            decode::<32>(enc)?;
            let mut s = mesh.engine.state.lock().unwrap();
            let Some(room) = s.rooms.get_mut(&tag) else {
                return Ok(());
            };
            room.key = Some(key.clone());
            room.enc = Some(enc.clone());
            room.invite = event.invite.as_deref().map(decode).transpose()?;
            room.name = event.name.clone();
            if event.state == "open" {
                room.joining = false;
            }
            let room = room.clone();
            s.creating.remove(&tag);
            drop(s);
            if Config::record(&mesh.dir, &room).is_err() {
                mesh.note("Couldn't save the community keys. Check your Sandio folder.");
            }
            mesh.community(tag, room, event);
        }
        Ok(())
    }
    fn reply(&mut self, mut v: Value) -> Result<()> {
        let n = v["n"].as_u64().context("Invalid reply")?;
        let Some(p) = self.session.pending.lock().unwrap().remove(&n) else {
            return Ok(());
        };
        let mesh = self.mesh;
        if let Some(answer) = p.answer {
            let result = if v["ok"] == true {
                Ok(v)
            } else {
                Err(v["error"].as_str().unwrap_or("Command failed").to_owned())
            };
            let _ = answer.try_send(result);
            return Ok(());
        }
        let result = if v["ok"] == true {
            match p.command.as_str() {
                "init" => ensure!(self.ready, "Sandio-Peer did not report its identity"),
                "history" => {
                    v["room"] = json!(hex(&p.room.context("Missing history room")?));
                    v["channel"] = json!(p.channel);
                    mesh.engine
                        .emit(Event::History(n, serde_json::from_value(v)?));
                }
                "room.leave" => {
                    if let Some(tag) = p.room {
                        let mut s = mesh.engine.state.lock().unwrap();
                        s.rooms.remove(&tag);
                        s.communities.remove(&tag);
                        s.creating.remove(&tag);
                        if s.active == Some(tag) {
                            s.active = None;
                        }
                    }
                }
                _ => {}
            }
            Ok(())
        } else {
            let error = v["error"].as_str().unwrap_or("Command failed").to_owned();
            if p.command == "init" {
                bail!("Engine initialization failed: {error}");
            }
            if matches!(p.command.as_str(), "room.add" | "room.create")
                && let Some(tag) = p.room
            {
                let mut s = mesh.engine.state.lock().unwrap();
                s.rooms.remove(&tag);
                s.creating.remove(&tag);
            }
            if let Some(id) = p.link
                && let Some(link) = self.links.get(&id)
            {
                link.close();
            }
            if p.command != "link.close" {
                mesh.note(&error);
            }
            Err(error)
        };
        mesh.engine.emit(Event::Reply(n, result));
        Ok(())
    }
}

// The windows crate's JobObjects feature isn't enabled. This is the x64
// JOBOBJECT_EXTENDED_LIMIT_INFORMATION layout, zero except for LimitFlags.
#[repr(C)]
#[derive(Default)]
struct Limits {
    time: [i64; 2],
    flags: u32,
    padding: u32,
    basic: [u64; 5],
    io: [u64; 6],
    memory: [usize; 4],
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const (), name: *const u16) -> RawHandle;
    fn SetInformationJobObject(job: RawHandle, class: u32, info: *const Limits, size: u32) -> i32;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
}
fn job(child: &Child) -> io::Result<OwnedHandle> {
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;
    let limits = Limits {
        flags: KILL_ON_JOB_CLOSE,
        ..Default::default()
    };
    // SAFETY: the job is unnamed and non-inheritable. OwnedHandle closes the only
    // handle, and both the limits and child handle stay live through assignment.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let owner = OwnedHandle::from_raw_handle(raw);
        if SetInformationJobObject(raw, 9, &limits, size_of::<Limits>() as u32) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(owner)
    }
}
fn executable() -> Result<PathBuf> {
    let path = std::env::current_exe()?.with_file_name("Sandio-Peer.exe");
    if path.is_file() {
        return Ok(path);
    }
    #[cfg(any(debug_assertions, test))]
    if let Some(file) = std::env::var_os("SANDIO_PEER").map(PathBuf::from)
        && file.is_file()
    {
        return Ok(file.canonicalize()?);
    }
    bail!("Sandio-Peer.exe is missing. Reinstall Sandio to restore connections.")
}
fn log(mut input: impl Read, path: PathBuf, seed: Key) {
    let sensitive = hex(&seed);
    let mut buf = [0; 8192 + 64];
    let mut kept = 0;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
        .ok();
    let mut size = file
        .as_mut()
        .and_then(|f| f.seek(SeekFrom::End(0)).ok())
        .unwrap_or(0);
    if size > MAX as u64
        && let Some(f) = &mut file
    {
        let _ = f.set_len(0);
    }
    while let Ok(read) = input.read(&mut buf[kept..kept + 8192]) {
        let size_read = kept + read;
        if size_read == 0 {
            break;
        }
        // Even a diagnostic echo split across pipe reads must not expose init's seed.
        for i in 0..size_read.saturating_sub(63) {
            if buf[i..i + 64].eq_ignore_ascii_case(sensitive.as_bytes()) {
                buf[i..i + 64].fill(b'*');
            }
        }
        kept = if read == 0 {
            0
        } else {
            (1..=size_read.min(63))
                .rev()
                .find(|&k| {
                    buf[size_read - k..size_read].eq_ignore_ascii_case(&sensitive.as_bytes()[..k])
                })
                .unwrap_or(0)
        };
        let n = size_read - kept;
        let Some(f) = &mut file else { continue };
        if size + n as u64 > MAX as u64 {
            if f.set_len(0).and_then(|_| f.rewind()).is_err() {
                file = None;
                continue;
            }
            size = 0;
        }
        if f.write_all(&buf[..n]).is_err() {
            file = None;
        }
        size += n as u64;
        buf.copy_within(n..size_read, 0);
    }
}
fn run(mesh: &Arc<Mesh>, port: u16) -> Result<()> {
    let mut child = Command::new(executable()?)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not start Sandio-Peer.exe")?;
    let result = (|| {
        let _job = job(&child).context("Couldn't supervise Sandio-Peer.exe")?;
        let mut input = child.stdout.take().context("Missing engine output")?;
        let mut output = child.stdin.take().context("Missing engine input")?;
        let err = child.stderr.take().context("Missing engine diagnostics")?;
        let path = mesh.dir.join("peer.log");
        let seed = mesh.seed;
        thread::Builder::new().spawn(move || log(err, path, seed))?;
        let (tx, rx) = bounded(128);
        thread::Builder::new().spawn(move || {
            let mut input = io::BufReader::with_capacity(128 << 10, &mut input);
            loop {
                let frame = read_frame(&mut input);
                let done = frame.is_err();
                if tx.send(frame).is_err() || done {
                    break;
                }
            }
        })?;
        let (tx, frames) = bounded::<Vec<u8>>(320);
        let session = Arc::new(Session {
            output: tx,
            pending: Mutex::default(),
            failed: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&session);
        thread::Builder::new().spawn(move || {
            for frame in frames {
                if output.write_all(&frame).is_err() {
                    if let Some(s) = weak.upgrade() {
                        s.failed.store(true, Ordering::Release);
                    }
                    break;
                }
            }
        })?;
        let mut registry = Registry {
            mesh,
            session: session.clone(),
            links: HashMap::new(),
            ready: false,
        };
        let hints = crate::lan::saved_addresses(mesh);
        {
            let mut s = mesh.engine.state.lock().unwrap();
            let rooms: Vec<_> = s
                .rooms
                .values()
                .filter(|r| !s.creating.contains(&r.tag()))
                .map(saved)
                .collect();
            let active = s.active.map(|tag| hex(&tag));
            let mut init = json!({"c":"init","v":1,"home":mesh.dir,"seed":hex(&mesh.seed),
                "name":s.name,"port":port,"lan":s.lan,"relays":s.relays,"rooms":rooms,"active":active});
            if let Some(nodes) = &s.bootstrap {
                init["bootstrap"] = json!(nodes);
            }
            {
                let book = mesh.book.lock().unwrap();
                if let Some(owner) = book.owner() {
                    init["owner"] = json!(owner);
                } else if let Some(devices) = book.linked() {
                    init["devices"] = json!(devices);
                }
            }
            session.command(init)?;
            for tag in &s.creating {
                session.command(add(&s.rooms[tag], true))?;
            }
            for addr in s
                .manual
                .iter()
                .chain(hints.iter())
                .take(256)
                .filter(|_| s.lan)
            {
                session.command(json!({"c":"dial","addr":addr}))?;
            }
            if let Some(profile) = &s.profile {
                session.command(profile.clone())?;
            }
            s.session = Some(session.clone());
        }
        let mut checked = Instant::now();
        while !mesh.closed() {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(frame)) => registry.receive(frame)?,
                // The pipe ends after the engine's last words, so nothing is lost by
                // waiting for it instead of polling the process.
                Ok(Err(e)) => {
                    thread::sleep(Duration::from_millis(100));
                    match child.try_wait()? {
                        Some(status) => bail!("Engine exited ({status})"),
                        None => return Err(e),
                    }
                }
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                    bail!("Engine output closed")
                }
                Err(_) => {}
            }
            if checked.elapsed() >= Duration::from_millis(100) {
                checked = Instant::now();
                ensure!(
                    !session.failed.load(Ordering::Acquire),
                    "Engine input closed"
                );
                if let Some(n) = session.expired(checked) {
                    mesh.engine
                        .emit(Event::Reply(n, Err("Engine command timed out".into())));
                    bail!("Engine command timed out");
                }
            }
        }
        let _ = session.command(json!({"c":"quit"}));
        for _ in 0..20 {
            if child.try_wait()?.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}
pub fn start(mesh: Arc<Mesh>, port: u16) {
    let worker = mesh.clone();
    if thread::Builder::new()
        .spawn(move || {
            let mesh = worker;
            let mut delay = 1;
            while !mesh.closed() {
                let start = Instant::now();
                if let Err(e) = run(&mesh, port)
                    && !mesh.closed()
                {
                    if start.elapsed() > Duration::from_secs(60) {
                        delay = 1;
                    }
                    let note = format!("Sandio-Peer is offline. {e:#} Retrying in {delay}s.");
                    mesh.engine.emit(Event::Offline(note.clone()));
                    mesh.addresses(vec![]);
                    mesh.note(note);
                    for _ in 0..delay * 10 {
                        if mesh.closed() {
                            return;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                    delay = (delay * 2).min(30);
                }
            }
        })
        .is_err()
    {
        mesh.note("Could not start the Sandio-Peer supervisor.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_and_credit_are_bounded_per_link() {
        let (output, rx) = bounded(16);
        let session = Arc::new(Session {
            output,
            pending: Mutex::default(),
            failed: AtomicBool::new(false),
        });
        let (a, inbox) = Endpoint::new(7, session.clone());
        let (b, _) = Endpoint::new(8, session);
        let packet = vec![3; 65536];
        for _ in 0..4 {
            a.send(&packet).unwrap();
            let bytes = rx.recv().unwrap();
            let data = read_frame(&mut &bytes[..]).unwrap();
            assert_eq!(&data[..5], &[1, 7, 0, 0, 0]);
            assert_eq!(&data[5..], packet);
            a.receive(1, &data[5..]).unwrap();
        }
        assert_eq!(a.flow.lock().unwrap().available, 0);
        // The other side may have four windows on the way, and nothing more.
        for _ in 4..RECEIVE / packet.len() {
            a.receive(1, &packet).unwrap();
        }
        assert!(a.receive(1, &[9]).is_err());
        assert!(b.receive(3, &1u32.to_le_bytes()).is_err());
        b.send(&[9]).unwrap();
        assert_eq!(rx.recv().unwrap(), frame(1, 8, &[9]).unwrap());
        a.voice(&[1, 4]);
        assert_eq!(rx.recv().unwrap(), frame(2, 7, &[1, 4]).unwrap());
        a.consumed(inbox.recv().unwrap().len()).unwrap();
        let credit = rx.recv().unwrap();
        assert_eq!(credit, frame(3, 7, &65536u32.to_le_bytes()).unwrap());
        a.receive(3, &credit[9..]).unwrap();
        a.send(&packet).unwrap();
        a.disconnect();
        assert!(a.send(&[9]).is_err());
        for bytes in [
            &[0, 0, 0, 0][..],
            &[0xff; 4],
            &[2, 0, 0, 0, 1, 0],
            &[1, 0, 0, 0, 4],
            &[6, 0, 0, 0, 2, 0, 0, 0, 0, 9],
        ] {
            assert!(read_frame(&mut &bytes[..]).is_err());
        }
        assert!(frame(1, 0, &vec![1; 65537]).is_err());
        assert!(frame(2, 0, &[1; 1101]).is_err());
        assert!(frame(3, 0, &[0; 4]).is_err());
        assert!(frame(0, 0, &vec![0; MAX]).is_err());
    }

    #[test]
    fn replies_are_correlated_and_expire_once() {
        let (output, rx) = bounded(2);
        let session = Arc::new(Session {
            output,
            pending: Mutex::default(),
            failed: AtomicBool::new(false),
        });
        let dir = tempfile::tempdir().unwrap();
        let (tx, _ui) = async_channel::bounded(8);
        let mesh = Mesh::new(dir.path(), tx, None, "Tester".into()).unwrap();
        let events = mesh.peer_events();
        let mut registry = Registry {
            mesh: &mesh,
            session: session.clone(),
            links: HashMap::new(),
            ready: true,
        };
        let first = session.command(json!({"c":"name","name":"Alice"})).unwrap();
        let second = session.command(json!({"c":"name","name":"Bob"})).unwrap();
        for n in [first, second] {
            let data = rx.recv().unwrap();
            let value: Value = serde_json::from_slice(&data[5..]).unwrap();
            assert_eq!(value["n"], n);
        }
        registry
            .reply(json!({"n":second,"ok":false,"error":"Rejected"}))
            .unwrap();
        assert!(
            matches!(events.try_recv(),Ok(Event::Reply(n,Err(e))) if n==second && e=="Rejected")
        );
        assert!(session.expired(Instant::now()).is_none());
        assert_eq!(session.expired(Instant::now() + TIMEOUT), Some(first));
        registry.reply(json!({"n":first,"ok":true})).unwrap();
        assert!(events.is_empty());
    }

    #[test]
    fn capped_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("peer.log");
        log(&vec![7; MAX + 100][..], path.clone(), [0; 32]);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 100);
        let seed = [171; 32];
        let data = format!("{}{}!", " ".repeat(8170), hex(&seed));
        log(data.as_bytes(), path.clone(), seed);
        assert!(
            std::fs::read(path)
                .unwrap()
                .ends_with(format!("{}!", "*".repeat(64)).as_bytes())
        );
    }

    #[test]
    #[ignore = "Requires the compiled Sandio-Peer.exe and piped process creation"]
    fn engine_process() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, ui) = async_channel::bounded(64);
        let mesh = Mesh::new(dir.path(), tx, None, "Tester".into()).unwrap();
        mesh.set_bootstrap(Some(vec![])).unwrap();
        mesh.engine.state.lock().unwrap().lan = false;
        let events = mesh.peer_events();
        start(mesh.clone(), 0);
        let wait = |f: &dyn Fn(&Event) -> bool| {
            let start = Instant::now();
            loop {
                if let Ok(e) = events.try_recv() {
                    if f(&e) {
                        return;
                    }
                    match e {
                        // Offline follows and says why.
                        Event::Reply(_, Err(error)) if error.ends_with("disconnected") => {}
                        Event::Offline(error) | Event::Reply(_, Err(error)) => panic!("{error}"),
                        _ => {}
                    }
                }
                assert!(start.elapsed() < Duration::from_secs(10), "Engine timeout");
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&|e| matches!(e,Event::Ready(k) if *k==mesh.key));
        let room = Room::create("Engine test").unwrap();
        let tag = room.tag();
        mesh.set_room(Some(room));
        wait(
            &|e| matches!(e,Event::Room(r) if r.state=="open" && r.role.as_deref()==Some("owner")),
        );
        let n = mesh
            .add_channel(tag, "stage", "Stage", "voice", false)
            .unwrap();
        wait(&|e| matches!(e,Event::Reply(id,Ok(())) if *id==n));
        let id = "aa".repeat(16);
        mesh.post_message(tag, "general", &id, "Testing", None, None)
            .unwrap();
        wait(&|e| matches!(e,Event::Messages(m) if m.items.iter().any(|i|i.id==id)));
        mesh.reset_invite(tag).unwrap();
        wait(&|e| matches!(e,Event::Room(r) if r.invite.is_some()));
        let cfg = Config::load(dir.path()).unwrap();
        let r = cfg.room().unwrap();
        assert!(r.key.is_some() && r.enc.is_some() && r.invite.is_some());
        mesh.engine.send(json!({"c":"quit"})).unwrap();
        wait(&|e| matches!(e, Event::Offline(_)));
        wait(&|e| matches!(e, Event::Ready(_)));
        let n = mesh.history(tag, "general", None, 10).unwrap();
        wait(&|e| matches!(e,Event::History(i,m) if *i==n && m.order==[id.clone()]));
        ui.close();
        wait_for_shutdown(&mesh);
    }
    #[test]
    #[ignore = "Requires Sandio-Peer.exe, Node and a loopback HyperDHT testnet"]
    fn engine_process_pair() {
        use std::io::BufRead;
        let mut network = Command::new("node")
            .args([
                "-e",
                r#"
                require('./peer/node_modules/hyperdht/testnet')(3).then(net=>{
                    console.log(net.bootstrap[0].port)
                    process.stdin.on('end',()=>net.destroy()).resume()
                })
            "#,
            ])
            .creation_flags(0x08000000)
            .stdout(Stdio::piped())
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut port = String::new();
        io::BufReader::new(network.stdout.take().unwrap())
            .read_line(&mut port)
            .unwrap();
        let port: u16 = port.trim().parse().unwrap();
        let make = |name: &str| {
            let dir = tempfile::tempdir().unwrap();
            let (tx, rx) = async_channel::bounded(256);
            let m = Mesh::new(dir.path(), tx, None, name.into()).unwrap();
            let events = m.peer_events();
            m.set_bootstrap(Some(vec![format!("127.0.0.1:{port}")]))
                .unwrap();
            m.engine.state.lock().unwrap().lan = false;
            start(m.clone(), 0);
            (dir, m, rx, events)
        };
        let (_da, a, ra, ea) = make("Alice");
        let (_db, b, rb, eb) = make("Bob");
        let until = |ready: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !ready() {
                for stream in [&ea, &eb] {
                    while let Ok(e) = stream.try_recv() {
                        if matches!(&e, Event::Reply(_, Err(e)) if e.ends_with("disconnected")) {
                            continue;
                        }
                        if let Event::Offline(error) | Event::Reply(_, Err(error)) = e {
                            panic!("{error}");
                        }
                    }
                }
                assert!(start.elapsed() < Duration::from_secs(15), "Pair timeout");
                thread::sleep(Duration::from_millis(10));
            }
        };
        until(&|| {
            a.engine.state.lock().unwrap().session.is_some()
                && b.engine.state.lock().unwrap().session.is_some()
        });
        let room = Room::create("Test").unwrap();
        let tag = room.tag();
        a.set_room(Some(room.clone()));
        until(&|| a.engine.channel("voice"));
        let wrong = Room::create("Different").unwrap();
        b.set_room(Room::join(&wrong.code()));
        until(&|| {
            b.engine
                .state
                .lock()
                .unwrap()
                .communities
                .contains_key(&wrong.tag())
        });
        assert!(a.pairing().is_none() && b.pairing().is_none());
        b.set_room(Room::join(&room.code()));
        until(&|| a.pairing().is_some() && b.pairing().is_some());
        let check = a.pairing().unwrap().check;
        assert_eq!(b.pairing().unwrap().check, check);
        a.answer(check, true).unwrap();
        assert_eq!(a.online(), 0);
        b.answer(check, true).unwrap();
        until(&|| a.online() == 1 && b.online() == 1);
        assert!(a.devices().iter().any(|d| d.key == b.key));
        assert!(b.devices().iter().any(|d| d.key == a.key));
        assert!(!Config::load(&b.dir).unwrap().room().unwrap().joining);
        a.measure(1);
        until(&|| matches!(ra.try_recv(), Ok((_, crate::mesh::Event::Tested(_, 1, _)))));
        b.set_room(None);
        until(&|| a.online() == 0 && b.online() == 0);
        b.set_room(Room::join(&room.code()));
        until(&|| a.online() == 1 && b.online() == 1);
        assert!(a.pairing().is_none() && b.pairing().is_none());
        a.remove_member(tag, &hex(&b.key), true).unwrap();
        until(&|| a.online() == 0 && b.online() == 0);
        ra.close();
        rb.close();
        wait_for_shutdown(&a);
        wait_for_shutdown(&b);
        drop(network.stdin.take());
        assert!(network.wait().unwrap().success());
    }

    fn wait_for_shutdown(mesh: &Mesh) {
        let start = Instant::now();
        while mesh.engine.state.lock().unwrap().session.is_some() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(20));
        }
    }
}
