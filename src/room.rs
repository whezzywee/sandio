//! Local room tags stay stable across community upgrades and invite changes.
use anyhow::{Context, Result, ensure};
use blake2::{Blake2s256, Digest};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

/// Crockford base32, which skips I, L, O and U so codes read aloud cleanly.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Room {
    pub name: String,
    pub secret: [u8; 10],
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub enc: Option<String>,
    #[serde(default)]
    pub invite: Option<[u8; 10]>,
    #[serde(default)]
    pub joining: bool,
}

fn hash(label: &[u8], secret: &[u8]) -> [u8; 32] {
    let mut h = Blake2s256::new();
    h.update(label);
    h.update(secret);
    let mut out = [0; 32];
    out.copy_from_slice(&h.finalize());
    out
}

impl Room {
    pub fn create(name: &str) -> Result<Self> {
        let mut secret = [0; 10];
        getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("No randomness: {e}"))?;
        Ok(Self {
            name: clean_name(name, "My room"),
            secret,
            key: None,
            enc: None,
            invite: None,
            joining: false,
        })
    }
    pub fn join(code: &str) -> Option<Self> {
        let secret = parse(code)?;
        Some(Self {
            name: format!("Room {}", &format_code(&secret)[..4]),
            secret,
            key: None,
            enc: None,
            invite: None,
            joining: true,
        })
    }
    pub fn code(&self) -> String {
        format_code(self.invite.as_ref().unwrap_or(&self.secret))
    }
    #[cfg(test)]
    pub fn psk(&self) -> [u8; 32] {
        hash(b"sandio/room-psk/v3", &self.secret)
    }
    pub fn tag(&self) -> [u8; 8] {
        hash(b"sandio/beacon/v3", &self.secret)[..8]
            .try_into()
            .unwrap()
    }
}

pub fn format_code(secret: &[u8; 10]) -> String {
    let mut bits = 0u128;
    for b in secret {
        bits = bits << 8 | u128::from(*b);
    }
    let mut out = String::with_capacity(19);
    for i in 0..16 {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        let shift = (15 - i) * 5;
        out.push(ALPHABET[((bits >> shift) & 31) as usize] as char);
    }
    out
}

pub fn parse(code: &str) -> Option<[u8; 10]> {
    let mut bits = 0u128;
    let mut n = 0;
    for c in code.chars() {
        let c = match c.to_ascii_uppercase() {
            '-' | ' ' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        let v = ALPHABET.iter().position(|&a| a as char == c)?;
        bits = bits << 5 | v as u128;
        n += 1;
        if n > 16 {
            return None;
        }
    }
    if n != 16 {
        return None;
    }
    let mut out = [0; 10];
    for (i, b) in out.iter_mut().enumerate() {
        *b = (bits >> ((9 - i) * 8)) as u8;
    }
    Some(out)
}

pub fn clean_name(name: &str, fallback: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(32)
        .collect();
    // The engine also counts the byte order mark as a space.
    let name = name.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if name.is_empty() {
        fallback.into()
    } else {
        name.into()
    }
}

/// Where the panels of the window are, see ui/panels.rs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Dock {
    Left,
    Right,
    Top,
    Bottom,
    Free,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub dock: Dock,
    /// Width at a side, height at the top or bottom.
    pub width: f32,
    pub height: f32,
    /// Left, top, width and height while it floats.
    pub free: [f32; 4],
}
impl Default for Place {
    fn default() -> Self {
        Self {
            dock: Dock::Right,
            width: 340.,
            height: 300.,
            free: [60., 60., 380., 460.],
        }
    }
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Panels {
    pub side: f32,
    pub chat: Place,
    pub people: Place,
}
impl Default for Panels {
    fn default() -> Self {
        Self {
            side: 256.,
            chat: Place::default(),
            people: Place {
                width: 244.,
                height: 260.,
                free: [60., 60., 280., 420.],
                ..Default::default()
            },
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub name: String,
    pub rooms: Vec<Room>,
    pub active: usize,
    pub devices: crate::voice::Devices,
    pub quality: crate::screen::Preset,
    /// Shares 60 pictures a second instead of 30.
    pub smooth: bool,
    /// The most megabits per second for each viewer. 0 is automatic.
    pub video_limit: u32,
    pub profile: crate::profile::Profile,
    pub spatial: crate::spatial::Spatial,
    pub reduce_motion: bool,
    pub noise_suppression: bool,
    pub lan_updates: bool,
    /// Looks for new versions on GitHub.
    pub web_updates: bool,
    /// Downloads them without asking and installs them when Sandio closes.
    pub auto_update: bool,
    /// The one version this person doesn't want to hear about.
    pub skipped: String,
    pub relays: Option<Vec<String>>,
    /// Whether calls offer 3D sound. Few people use it, so it stays out of the way.
    pub spatial_sound: bool,
    /// Shows your own shared screen in the call.
    pub share_preview: bool,
    /// Size of the interface in percent. 0 follows the screen.
    pub scale: u16,
    pub panels: Panels,
    /// What this person calls others, by their key. Nobody else sees it.
    pub names: std::collections::BTreeMap<String, String>,
}
impl Default for Config {
    fn default() -> Self {
        let user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .unwrap_or_default();
        Self {
            name: clean_name(&user, "Player"),
            rooms: vec![],
            active: 0,
            devices: Default::default(),
            quality: crate::screen::Preset::P1080,
            smooth: true,
            video_limit: 0,
            profile: Default::default(),
            spatial: Default::default(),
            reduce_motion: false,
            noise_suppression: true,
            lan_updates: true,
            web_updates: true,
            auto_update: true,
            skipped: String::new(),
            relays: None,
            spatial_sound: false,
            share_preview: true,
            scale: 0,
            panels: Default::default(),
            names: Default::default(),
        }
    }
}
// Room keys may arrive between any two UI saves. Serialize read-modify-write
// with those saves so a stale UI snapshot cannot roll a community back.
static SETTINGS: std::sync::Mutex<()> = std::sync::Mutex::new(());
impl Config {
    pub fn load(dir: &Path) -> Result<Self> {
        let _guard = SETTINGS.lock().unwrap();
        let (config, legacy) = Self::read(dir)?;
        if legacy {
            config.store(dir)?;
        }
        Ok(config)
    }
    fn read(dir: &Path) -> Result<(Self, bool)> {
        let input = match fs::read(dir.join("config.json")) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::default(), false));
            }
            Err(e) => return Err(e.into()),
        };
        let mut doc: serde_json::Value = serde_json::from_slice(&input)?;
        let legacy = doc.get("rooms").is_some_and(|r| r.is_array());
        if let Some(encoded) = doc.get("saved_rooms") {
            use base64::prelude::*;
            let data = BASE64_STANDARD.decode(encoded.as_str().context("Invalid room record")?)?;
            doc["rooms"] = serde_json::from_slice(&crate::trust::protect(&data, false)?)?;
        }
        let mut config: Self = serde_json::from_value(doc)?;
        config.active = config.active.min(config.rooms.len().saturating_sub(1));
        Ok((config, legacy))
    }
    pub fn save(&self, dir: &Path) -> Result<()> {
        let _guard = SETTINGS.lock().unwrap();
        let mut next = self.clone();
        let (stored, _) = Self::read(dir)?;
        for room in &mut next.rooms {
            if let Some(saved) = stored
                .rooms
                .iter()
                .find(|r| r.secret == room.secret && r.key.is_some())
            {
                *room = saved.clone();
            }
        }
        next.store(dir)
    }
    pub(crate) fn record(dir: &Path, room: &Room) -> Result<()> {
        let _guard = SETTINGS.lock().unwrap();
        let (mut config, _) = Self::read(dir)?;
        if let Some(saved) = config.rooms.iter_mut().find(|r| r.secret == room.secret) {
            if saved == room {
                return Ok(());
            }
            *saved = room.clone();
        } else {
            config.add(room.clone())?;
        }
        config.store(dir)
    }
    /// The rooms of a PC that signed in from another device follow that device.
    pub(crate) fn follow(dir: &Path, rooms: &[Room]) -> Result<()> {
        let _guard = SETTINGS.lock().unwrap();
        let (mut config, _) = Self::read(dir)?;
        let open = config.room().map(|r| r.secret);
        config.rooms = rooms.to_vec();
        config.active = rooms
            .iter()
            .position(|r| Some(r.secret) == open)
            .unwrap_or(0);
        config.store(dir)
    }
    fn store(&self, dir: &Path) -> Result<()> {
        use base64::prelude::*;
        fs::create_dir_all(dir)?;
        let mut doc = serde_json::to_value(self)?;
        let rooms = doc.as_object_mut().unwrap().remove("rooms").unwrap();
        doc["saved_rooms"] = BASE64_STANDARD
            .encode(crate::trust::protect(&serde_json::to_vec(&rooms)?, true)?)
            .into();
        crate::trust::write(
            &dir.join("config.json"),
            &serde_json::to_vec_pretty(&doc)?,
            false,
        )
        .context("Couldn't save settings")
    }
    pub fn room(&self) -> Option<&Room> {
        self.rooms.get(self.active)
    }
    pub fn add(&mut self, room: Room) -> Result<()> {
        if let Some(i) = self
            .rooms
            .iter()
            .position(|r| r.secret == room.secret || r.invite == Some(room.secret))
        {
            self.active = i;
            return Ok(());
        }
        ensure!(self.rooms.len() < 12, "Leave a room before adding another.");
        self.rooms.push(room);
        self.active = self.rooms.len() - 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_rooms_and_rotated_invites_survive_ui_saves() {
        let legacy: Room = serde_json::from_value(
            serde_json::json!({"name":"Room","secret":[1,2,3,4,5,6,7,8,9,10]}),
        )
        .unwrap();
        assert!(
            !legacy.joining
                && legacy.key.is_none()
                && legacy.enc.is_none()
                && legacy.invite.is_none()
        );
        let mut joining = Room::join(&legacy.code()).unwrap();
        assert!(joining.joining);
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::default();
        cfg.add(joining.clone()).unwrap();
        cfg.save(dir.path()).unwrap();
        assert!(Config::load(dir.path()).unwrap().room().unwrap().joining);
        joining.key = Some("ab".repeat(32));
        joining.enc = Some("cd".repeat(32));
        joining.invite = Some([11; 10]);
        joining.joining = false;
        Config::record(dir.path(), &joining).unwrap();
        cfg.save(dir.path()).unwrap();
        let saved = Config::load(dir.path()).unwrap();
        assert_eq!(saved.room(), Some(&joining));
        assert_eq!(joining.tag(), legacy.tag());
        assert_eq!(Room::join(&joining.code()).unwrap().secret, [11; 10]);
    }

    #[test]
    fn invite_codes_roundtrip() {
        let room = Room::create("Den").unwrap();
        let code = room.code();
        assert_eq!(code.len(), 19);
        assert_eq!(Room::join(&code).unwrap().secret, room.secret);
        let messy = code.to_lowercase().replace('-', " ").replace('0', "o");
        assert_eq!(Room::join(&messy).unwrap().secret, room.secret);
        assert!(Room::join("ABCD-EFGH").is_none());
        assert!(Room::join("ABCD-EFGH-JKMN-PQRS-T").is_none());
        assert!(Room::join("ABCD-EFGH-JKMN-PQRU").is_none());
        assert_ne!(room.psk()[..8], room.tag());
    }
}
