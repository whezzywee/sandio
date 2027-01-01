//! One file with your account, rooms and chats, see peer/lib/backup.js. The engine encrypts
//! it with a password. This side only collects what the PC saves and puts it back.
use crate::{mesh::Mesh, peer, room, trust};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::Path};

const FOLDER: &str = "restored";
/// Written last. Without it, a restore never finished and is thrown away.
const READY: &str = "ready";

#[derive(Deserialize)]
struct SavedRoom {
    name: String,
    secret: String,
    key: Option<String>,
    enc: Option<String>,
    invite: Option<String>,
    #[serde(default)]
    joining: bool,
}
#[derive(Deserialize)]
struct Account {
    name: String,
    seed: String,
    old: String,
    #[serde(default)]
    rooms: Vec<SavedRoom>,
    active: Option<String>,
    devices: Option<Vec<trust::Linked>>,
    #[serde(default)]
    blocked: Vec<String>,
    /// Only from a PC.
    pcs: Option<Vec<trust::Device>>,
    settings: Option<Value>,
}

fn state(book: &trust::Book, seed: &[u8; 32], config: &room::Config) -> Result<Value> {
    let rooms: Vec<_> = config
        .rooms
        .iter()
        .map(|r| {
            json!({"id": peer::hex(&r.tag()), "name": r.name, "secret": peer::hex(&r.secret),
                "key": r.key, "enc": r.enc, "invite": r.invite.map(|i| peer::hex(&i)),
                "joining": r.joining})
        })
        .collect();
    let mut settings = serde_json::to_value(config)?;
    let map = settings.as_object_mut().context("Invalid settings")?;
    for own in ["rooms", "active", "name", "profile"] {
        map.remove(own);
    }
    let blocked: std::collections::BTreeSet<_> = book
        .devices()
        .iter()
        .filter(|d| d.blocked)
        .map(|d| peer::hex(&d.key))
        .collect();
    Ok(json!({
        "name": config.name, "seed": peer::hex(seed), "old": peer::hex(&book.identity),
        "rooms": rooms, "active": config.room().map(|r| peer::hex(&r.tag())),
        "devices": book.linked().unwrap_or_default(), "blocked": blocked,
        "pcs": book.devices(), "settings": settings,
    }))
}

/// Never call these from the interface's own thread. They take a few seconds.
pub fn create(mesh: &Mesh, file: &Path, password: &str) -> Result<u64> {
    let config = room::Config::load(&mesh.dir)?;
    let state = state(&mesh.book.lock().unwrap(), &mesh.seed, &config)?;
    let profile = mesh.dir.join("profile.part");
    fs::write(&profile, serde_json::to_vec(&config.profile)?)?;
    let made = mesh.engine.ask(json!({"c":"backup.create","file":file,
        "password":password,"state":state,"extra":{"profile":profile}}));
    let _ = fs::remove_file(&profile);
    Ok(made?["size"].as_u64().unwrap_or(0))
}
/// Gets everything ready in a folder of its own. The next start puts it in place.
pub fn open(mesh: &Mesh, file: &Path, password: &str) -> Result<()> {
    let into = mesh.dir.join(FOLDER);
    if into.try_exists()? {
        fs::remove_dir_all(&into)?;
    }
    let reply = mesh
        .engine
        .ask(json!({"c":"backup.open","file":file,"password":password,"into":into}))?;
    let done = prepare(&into, reply["state"].clone());
    if done.is_err() {
        let _ = fs::remove_dir_all(&into);
    }
    done.context("Couldn’t read this backup")
}
fn prepare(into: &Path, state: Value) -> Result<()> {
    let account: Account = serde_json::from_value(state)?;
    // A phone has none of this PC's settings.
    let mut config: room::Config = account
        .settings
        .and_then(|s| serde_json::from_value(s).ok())
        .unwrap_or_default();
    config.name = room::clean_name(&account.name, "Player");
    if let Ok(data) = fs::read(into.join("profile"))
        && let Ok(profile) = serde_json::from_slice::<crate::profile::Profile>(&data)
        && profile.valid()
    {
        config.profile = profile;
    }
    ensure!(account.rooms.len() <= 12, "Too many rooms");
    config.rooms = account
        .rooms
        .into_iter()
        .map(|r| {
            for key in [&r.key, &r.enc].into_iter().flatten() {
                peer::decode::<32>(key)?;
            }
            Ok(room::Room {
                name: room::clean_name(&r.name, "My room"),
                secret: peer::decode(&r.secret)?,
                key: r.key,
                enc: r.enc,
                invite: r.invite.as_deref().map(peer::decode).transpose()?,
                joining: r.joining,
            })
        })
        .collect::<Result<_>>()?;
    config.active = config
        .rooms
        .iter()
        .position(|r| Some(peer::hex(&r.tag())) == account.active)
        .unwrap_or(0);
    let mut pcs = account.pcs.unwrap_or_default();
    for key in &account.blocked {
        let key = peer::decode(key)?;
        for room in &config.rooms {
            if !pcs.iter().any(|d| d.room == room.tag() && d.key == key) {
                pcs.push(trust::Device {
                    room: room.tag(),
                    key,
                    ed25519: true,
                    name: "Blocked".into(),
                    address: None,
                    blocked: true,
                });
            }
        }
    }
    config.save(into)?;
    trust::Book::restore(
        into,
        peer::decode(&account.old)?,
        peer::decode(&account.seed)?,
        pcs,
        account.devices.unwrap_or_default(),
    )?;
    fs::write(into.join(READY), b"")?;
    Ok(())
}
/// Before anything opens the saved files. Starting again in the middle of it is fine.
pub fn finish(dir: &Path) -> Result<()> {
    let from = dir.join(FOLDER);
    if !from.try_exists()? {
        return Ok(());
    }
    if from.join(READY).try_exists()? {
        // Each one leaves the new folder when it is in place, so a second run skips it.
        for name in ["communities", "looks", "emojis", "extras"] {
            if from.join(name).try_exists()? {
                trust::remove_folder(&dir.join(name))?;
                fs::rename(from.join(name), dir.join(name))?;
            }
        }
        for name in ["logs.json", "config.json", "identity"] {
            if from.join(name).try_exists()? {
                fs::rename(from.join(name), dir.join(name))?;
            }
        }
    }
    fs::remove_dir_all(&from)?;
    Ok(())
}

#[cfg(test)]
#[test]
fn an_account_comes_back_whole() {
    let old = tempfile::tempdir().unwrap();
    let mut book = trust::Book::open(old.path()).unwrap();
    let mut config = room::Config {
        name: "Mo".into(),
        scale: 125,
        ..Default::default()
    };
    config.add(room::Room::create("One").unwrap()).unwrap();
    config.add(room::Room::create("Two").unwrap()).unwrap();
    config.rooms[1].key = Some("ab".repeat(32));
    config.rooms[1].enc = Some("cd".repeat(32));
    config.rooms[1].invite = Some([9; 10]);
    config.profile.face = 3;
    let phone = trust::Linked {
        key: "12".repeat(32),
        name: "Phone".into(),
    };
    book.link(old.path(), vec![phone.clone()]).unwrap();
    let pc = trust::Device {
        room: config.rooms[0].tag(),
        key: [5; 32],
        ed25519: true,
        name: "Lee".into(),
        address: None,
        blocked: true,
    };
    book.put(old.path(), pc).unwrap();
    let seed = [7; 32];
    let state = state(&book, &seed, &config).unwrap();

    let home = tempfile::tempdir().unwrap();
    let into = home.path().join(FOLDER);
    let ready = |state: Value| {
        fs::create_dir_all(into.join("communities/x")).unwrap();
        let profile = serde_json::to_vec(&config.profile).unwrap();
        fs::write(into.join("profile"), profile).unwrap();
        prepare(&into, state)
    };
    // What a first start left behind, and a restore that did not get to its end.
    let first = trust::Book::open(home.path()).unwrap().identity;
    fs::create_dir_all(home.path().join("communities/old")).unwrap();
    fs::create_dir_all(&into).unwrap();
    finish(home.path()).unwrap();
    assert!(!into.exists() && home.path().join("communities/old").exists());
    assert_eq!(trust::Book::open(home.path()).unwrap().identity, first);

    let mut bad = state.clone();
    bad["rooms"][0]["secret"] = "zz".into();
    assert!(ready(bad).is_err());
    fs::remove_dir_all(&into).unwrap();
    ready(state.clone()).unwrap();
    finish(home.path()).unwrap();
    finish(home.path()).unwrap();
    let back = trust::Book::open(home.path()).unwrap();
    assert!(back.identity == book.identity && back.seed == Some(seed));
    assert_eq!(back.linked(), Some(&[phone][..]));
    assert!(back.find(config.rooms[0].tag(), [5; 32]).unwrap().blocked);
    let loaded = room::Config::load(home.path()).unwrap();
    assert_eq!(loaded.rooms, config.rooms);
    assert!(loaded.active == 1 && loaded.name == "Mo" && loaded.scale == 125);
    assert_eq!(loaded.profile.face, 3);
    assert!(home.path().join("communities/x").exists());
    assert!(!home.path().join("communities/old").exists() && !into.exists());

    // From a phone: no PC settings, and blocked people count in every room.
    let phone = json!({"name": "Mo", "seed": "01".repeat(32), "old": "02".repeat(32),
        "rooms": state["rooms"], "active": null, "devices": [], "blocked": ["03".repeat(32)]});
    ready(phone).unwrap();
    finish(home.path()).unwrap();
    let back = trust::Book::open(home.path()).unwrap();
    assert_eq!(back.devices().len(), 2);
    assert_eq!(room::Config::load(home.path()).unwrap().active, 0);
}
