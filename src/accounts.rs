//! More than one account on this PC, one of them open at a time. The first lives in the
//! Sandio folder itself, where it always was, and the others in folders below it.
use crate::{room::Config, trust};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

const LIST: &str = "accounts.json";
pub const MOST: usize = 8;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Accounts {
    /// Empty for the first account.
    pub active: String,
    pub list: Vec<String>,
    /// Deleted ones. Their files may still be open, so the next start removes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gone: Vec<String>,
}
impl Default for Accounts {
    fn default() -> Self {
        Self {
            active: String::new(),
            list: vec![String::new()],
            gone: vec![],
        }
    }
}
fn named(id: &str) -> bool {
    id.is_empty() || (id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}
pub fn folder(root: &Path, id: &str) -> PathBuf {
    if id.is_empty() {
        root.to_owned()
    } else {
        root.join("accounts").join(id)
    }
}
impl Accounts {
    pub fn load(root: &Path) -> Result<Self> {
        let data = match fs::read(root.join(LIST)) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let all: Self = serde_json::from_slice(&data)?;
        ensure!(
            all.list.contains(&all.active)
                && all.list.iter().chain(&all.gone).all(|id| named(id))
                && !all.gone.iter().any(|id| all.list.contains(id)),
            "Invalid list of accounts"
        );
        Ok(all)
    }
    fn save(&self, root: &Path) -> Result<()> {
        trust::write(&root.join(LIST), &serde_json::to_vec(self)?, false)
    }
    /// An empty account that keeps how this PC looks and sounds.
    pub fn add(mut self, root: &Path, like: &Config) -> Result<()> {
        ensure!(self.list.len() < MOST, "That is the most accounts one PC can have");
        let mut id = [0; 4];
        getrandom::fill(&mut id).map_err(|e| anyhow::anyhow!("{e}"))?;
        let id = crate::peer::hex(&id);
        let dir = folder(root, &id);
        fs::create_dir_all(&dir)?;
        let fresh = Config::default();
        Config {
            name: fresh.name,
            rooms: vec![],
            active: 0,
            profile: Default::default(),
            names: Default::default(),
            spatial: Default::default(),
            ..like.clone()
        }
        .save(&dir)?;
        self.list.push(id.clone());
        self.active = id;
        self.save(root)
    }
    pub fn switch(mut self, root: &Path, id: &str) -> Result<()> {
        ensure!(self.list.iter().any(|i| i == id), "Unknown account");
        self.active = id.to_owned();
        self.save(root)
    }
    /// Takes the open account off this PC. Another one opens next, or an empty one.
    pub fn remove(mut self, root: &Path) -> Result<()> {
        let id = std::mem::take(&mut self.active);
        self.list.retain(|i| *i != id);
        self.gone.push(id);
        if let Some(next) = self.list.first() {
            self.active = next.clone();
            return self.save(root);
        }
        // The first account's folder is free again, unless it is the one that goes.
        if self.gone.iter().any(String::is_empty) {
            let mut id = [0; 4];
            getrandom::fill(&mut id).map_err(|e| anyhow::anyhow!("{e}"))?;
            self.active = crate::peer::hex(&id);
            fs::create_dir_all(folder(root, &self.active))?;
        }
        self.list.push(self.active.clone());
        self.save(root)
    }
}
/// Everything an account writes. Received files stay, they belong to the person.
fn erase(dir: &Path) -> Result<()> {
    for name in [
        "communities",
        "looks",
        "emojis",
        "extras",
        "vaults",
        "Previews",
        "faces",
        "restored",
    ] {
        trust::remove_folder(&dir.join(name))?;
    }
    for name in [
        "config.json",
        "identity",
        "profile.own",
        "sent.json",
        "logs.json",
        "peer.log",
        "signed-out",
    ] {
        match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).context("Couldn’t remove an account");
            }
            _ => {}
        }
    }
    Ok(())
}
/// Before anything opens: finishes deleting and says which folder to use.
pub fn open(root: &Path) -> Result<PathBuf> {
    let mut all = Accounts::load(root)?;
    while let Some(id) = all.gone.last() {
        let dir = folder(root, id);
        if dir.try_exists()? {
            erase(&dir)?;
            if !id.is_empty() {
                // Stays when there are received files in it.
                let _ = fs::remove_dir(&dir);
            }
        }
        all.gone.pop();
        all.save(root)?;
    }
    Ok(folder(root, &all.active))
}

#[cfg(test)]
#[test]
fn accounts_are_added_switched_and_deleted() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let fill = |dir: &Path| {
        let key = trust::Book::open(dir).unwrap().identity;
        fs::create_dir_all(dir.join("communities/a")).unwrap();
        fs::create_dir_all(dir.join("Inbox")).unwrap();
        fs::write(dir.join("Inbox/photo.jpg"), b"x").unwrap();
        key
    };
    assert_eq!(open(root).unwrap(), root);
    let first = fill(root);
    let mut like = Config {
        name: "Sam".into(),
        scale: 125,
        ..Default::default()
    };
    like.add(crate::room::Room::create("Den").unwrap()).unwrap();
    like.save(root).unwrap();
    Accounts::load(root).unwrap().add(root, &like).unwrap();
    let second = open(root).unwrap();
    assert_ne!(second, root);
    let fresh = Config::load(&second).unwrap();
    assert!(fresh.rooms.is_empty() && fresh.name != "Sam" && fresh.scale == 125);
    assert_ne!(fill(&second), first);
    Accounts::load(root).unwrap().switch(root, "").unwrap();
    assert!(Accounts::load(root).unwrap().switch(root, "nope").is_err());
    assert_eq!(open(root).unwrap(), root);
    assert_eq!(Config::load(root).unwrap().name, "Sam");
    // Deleting the first one leaves the second one as it was.
    Accounts::load(root).unwrap().remove(root).unwrap();
    assert!(root.join("identity").exists());
    assert_eq!(open(root).unwrap(), second);
    assert!(!root.join("identity").exists() && !root.join("communities").exists());
    assert!(root.join("Inbox/photo.jpg").exists() && second.join("identity").exists());
    // After the last one there is an empty account in the usual place.
    Accounts::load(root).unwrap().remove(root).unwrap();
    assert_eq!(open(root).unwrap(), root);
    assert!(!second.join("identity").exists() && second.join("Inbox/photo.jpg").exists());
    // And when the only account is the first one, a new folder starts empty at once.
    trust::Book::open(root).unwrap();
    Accounts::load(root).unwrap().remove(root).unwrap();
    let third = open(root).unwrap();
    assert!(third != root && !third.join("identity").exists());
    assert!(!root.join("identity").exists());
    fs::write(root.join(LIST), br#"{"active":"../x","list":["../x"]}"#).unwrap();
    assert!(open(root).is_err());
}
