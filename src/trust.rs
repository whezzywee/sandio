//! Windows user-bound storage. Only complete, authenticated sessions can add a PC.
use crate::lan::Key;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, net::SocketAddrV4, path::Path};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::*,
    },
    core::PCWSTR,
};

pub fn protect(data: &[u8], seal: bool) -> Result<Vec<u8>> {
    ensure!(!data.is_empty());
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into()?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI borrows the input for the duration of the call, allocates
    // the result with LocalAlloc, and does not retain either Rust reference.
    unsafe {
        if seal {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )?;
        } else {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )?;
        }
        ensure!(!out.pbData.is_null());
        let value = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(value)
    }
}
pub fn write(path: &Path, data: &[u8], create: bool) -> Result<()> {
    let mut f =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing settings directory")?)?;
    f.write_all(data)?;
    f.as_file().sync_all()?;
    if create {
        f.persist_noclobber(path)?;
    } else {
        f.persist(path)?;
    }
    Ok(())
}
pub fn startup_error(_: anyhow::Error) -> ! {
    use windows::{Win32::UI::WindowsAndMessaging::*, core::w};
    // Keep unreadable credentials intact. Never silently replace a paired identity.
    unsafe {
        let _ = MessageBoxW(
            None,
            w!(
                "Sandio could not open your saved rooms or device identity. Use the Windows account that paired this PC and check access to your local Sandio folder. Your saved connections have not been reset."
            ),
            w!("Sandio • Saved connections"),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(1)
}
pub fn new_identity() -> Result<Key> {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(secret)
}

pub type Tag = [u8; 8];
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub room: Tag,
    pub key: Key,
    #[serde(default)]
    pub ed25519: bool,
    pub name: String,
    pub address: Option<SocketAddrV4>,
    pub blocked: bool,
}
/// Another device of this person, such as a phone. Room keys only ever go to these.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Linked {
    pub key: String,
    pub name: String,
}
/// The main device of this person, when this PC signed in from it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Owner {
    pub key: String,
    pub topic: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Book {
    pub identity: Key,
    /// From a backup. Other accounts derive it from the identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<Key>,
    devices: Vec<Device>,
    /// An empty list means that a device was linked once. The engine still answers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    linked: Option<Vec<Linked>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<Owner>,
}
impl Book {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join("identity");
        let existing = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let identity = match existing.as_deref() {
            Some(v) if v.len() == 32 => v.try_into()?,
            Some(v) => return Ok(serde_json::from_slice(&protect(v, false)?)?),
            None => new_identity()?,
        };
        let b = Self {
            identity,
            seed: None,
            devices: vec![],
            linked: None,
            owner: None,
        };
        let bytes = protect(&serde_json::to_vec(&b)?, true)?;
        if let Err(err) = write(&path, &bytes, existing.is_none()) {
            if existing.is_none() && path.is_file() {
                return Self::open(dir);
            }
            return Err(err);
        }
        Ok(b)
    }
    /// The account of a backup, in a folder that has none yet.
    pub fn restore(
        dir: &Path,
        identity: Key,
        seed: Key,
        devices: Vec<Device>,
        linked: Vec<Linked>,
    ) -> Result<()> {
        ensure!(devices.len() <= 512 && linked.len() <= 4, "Too many saved devices");
        let book = Self {
            identity,
            seed: Some(seed),
            devices,
            linked: Some(linked),
            owner: None,
        };
        let data = protect(&serde_json::to_vec(&book)?, true)?;
        write(&dir.join("identity"), &data, true)
    }
    pub fn devices(&self) -> &[Device] {
        &self.devices
    }
    pub fn list(&self, room: Tag) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(move |d| d.room == room)
    }
    pub fn find(&self, room: Tag, key: Key) -> Option<&Device> {
        self.list(room).find(|d| d.key == key)
    }
    pub fn linked(&self) -> Option<&[Linked]> {
        self.linked.as_deref()
    }
    pub fn owner(&self) -> Option<&Owner> {
        self.owner.as_ref()
    }
    pub fn sign_in(&mut self, dir: &Path, owner: Owner) -> Result<()> {
        let mut next = self.clone();
        next.owner = Some(owner);
        self.replace(dir, next)
    }
    pub fn link(&mut self, dir: &Path, devices: Vec<Linked>) -> Result<()> {
        let mut next = self.clone();
        next.linked = Some(devices);
        self.replace(dir, next)
    }
    fn change(&mut self, dir: &Path, edit: impl FnOnce(&mut Vec<Device>)) -> Result<()> {
        let mut next = self.clone();
        edit(&mut next.devices);
        ensure!(next.devices.len() <= 512, "Too many saved PCs");
        self.replace(dir, next)
    }
    fn replace(&mut self, dir: &Path, next: Self) -> Result<()> {
        if self.devices == next.devices && self.linked == next.linked && self.owner == next.owner {
            return Ok(());
        }
        write(
            &dir.join("identity"),
            &protect(&serde_json::to_vec(&next)?, true)?,
            false,
        )?;
        *self = next;
        Ok(())
    }
    pub fn admitted(&mut self, dir: &Path, device: Device, old: Option<Key>) -> Result<()> {
        for key in [Some(device.key), old].into_iter().flatten() {
            ensure!(
                !self.find(device.room, key).is_some_and(|d| d.blocked),
                "Blocked"
            );
        }
        self.change(dir, |v| {
            v.retain(|d| {
                d.room != device.room || ((d.ed25519 || Some(d.key) != old) && d.key != device.key)
            });
            v.push(device);
        })
    }
    pub fn put(&mut self, dir: &Path, device: Device) -> Result<()> {
        self.change(dir, |v| {
            if let Some(d) = v
                .iter_mut()
                .find(|d| d.room == device.room && d.key == device.key)
            {
                *d = device;
            } else {
                v.push(device)
            }
        })
    }
    pub fn forget(&mut self, dir: &Path, room: Tag, key: Option<Key>) -> Result<()> {
        self.change(dir, |v| {
            v.retain(|d| d.room != room || key.is_some_and(|k| d.key != k))
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::{Config, Room};

    #[test]
    fn upgrade_legacy_settings_and_identity_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let config = Config {
            rooms: vec![Room::create("One").unwrap(), Room::create("Two").unwrap()],
            active: 1,
            ..Default::default()
        };
        let cfg = path.join("config.json");
        fs::write(&cfg, serde_json::to_vec(&config).unwrap()).unwrap();
        let legacy = new_identity().unwrap();
        fs::write(path.join("identity"), legacy).unwrap();
        let loaded = Config::load(path).unwrap();
        assert_eq!(loaded.rooms, config.rooms);
        assert_eq!(loaded.active, 1);
        assert!(!fs::read_to_string(&cfg).unwrap().contains("\"secret\""));
        let mut book = Book::open(path).unwrap();
        assert_eq!(book.identity, legacy);
        assert_ne!(fs::read(path.join("identity")).unwrap(), legacy);
        let d = Device {
            room: loaded.room().unwrap().tag(),
            key: [23; 32],
            ed25519: false,
            address: Some("192.168.0.17:42638".parse().unwrap()),
            name: "Friend".into(),
            blocked: false,
        };
        book.put(path, d.clone()).unwrap();
        assert!(book.linked().is_none());
        let phone = Linked {
            key: "ab".repeat(32),
            name: "Phone".into(),
        };
        book.link(path, vec![phone.clone()]).unwrap();
        let mut book = Book::open(path).unwrap();
        assert_eq!(book.linked(), Some(&[phone][..]));
        book.link(path, vec![]).unwrap();
        let book = Book::open(path).unwrap();
        assert_eq!(book.linked(), Some(&[][..]));
        let owner = Owner {
            key: "cd".repeat(32),
            topic: "ef".repeat(32),
        };
        let mut book = book;
        assert!(book.owner().is_none());
        book.sign_in(path, owner.clone()).unwrap();
        let book = Book::open(path).unwrap();
        assert_eq!(book.owner(), Some(&owner));
        assert!(book.find(d.room, d.key) == Some(&d));
        let mut different_key = d.key;
        different_key[31] ^= 1;
        assert!(book.find(d.room, different_key).is_none());
        assert!(book.find(loaded.rooms[0].tag(), d.key).is_none());
        assert_eq!(Config::load(path).unwrap().room(), config.room());
        fs::write(&cfg, b"{broken").unwrap();
        assert!(Config::load(path).is_err());
        assert_eq!(fs::read(&cfg).unwrap(), b"{broken");
    }
}

const LEFT: &str = "signed-out";
/// Signed out of a PC that belonged to another device. The files are still in use now,
/// so the next start removes them and makes a new identity.
pub fn sign_out(dir: &Path) -> Result<()> {
    fs::write(dir.join(LEFT), b"")?;
    Ok(())
}
pub fn signed_out(dir: &Path) -> bool {
    dir.join(LEFT).exists()
}
/// The previous copy may need a moment to close its files.
pub fn remove_folder(folder: &Path) -> Result<()> {
    let start = std::time::Instant::now();
    while folder.try_exists()? {
        match fs::remove_dir_all(folder) {
            Ok(()) => {}
            Err(_) if start.elapsed().as_secs() < 15 => {
                std::thread::sleep(std::time::Duration::from_millis(200))
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
pub fn finish_sign_out(dir: &Path) -> Result<()> {
    if !dir.join(LEFT).try_exists()? {
        return Ok(());
    }
    for name in ["communities", "looks", "emojis", "extras", "vaults", "Previews", "faces"] {
        remove_folder(&dir.join(name))?;
    }
    crate::room::Config::follow(dir, &[])?;
    for name in ["sent.json", "logs.json", "identity", LEFT] {
        match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}
#[cfg(test)]
#[test]
fn signing_out_keeps_only_your_own_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let old = Book::open(path).unwrap().identity;
    finish_sign_out(path).unwrap();
    assert_eq!(Book::open(path).unwrap().identity, old);
    for name in ["communities/a", "vaults/b", "Inbox"] {
        fs::create_dir_all(path.join(name)).unwrap();
    }
    fs::write(path.join("Inbox/photo.jpg"), b"x").unwrap();
    let mut config = crate::room::Config::default();
    config
        .add(crate::room::Room::create("Den").unwrap())
        .unwrap();
    config.save(path).unwrap();
    sign_out(path).unwrap();
    finish_sign_out(path).unwrap();
    assert!(!path.join("communities").exists() && !path.join("vaults").exists());
    assert!(path.join("Inbox/photo.jpg").exists() && !path.join(LEFT).exists());
    assert!(crate::room::Config::load(path).unwrap().rooms.is_empty());
    assert_ne!(Book::open(path).unwrap().identity, old);
}
