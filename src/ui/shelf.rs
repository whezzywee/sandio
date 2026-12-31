//! What this PC remembers about pictures between starts: where your own files are, and a
//! sharp copy of the pictures you have already seen.
use super::*;
use crate::attachment::{Info, Local};
use std::collections::VecDeque;

const SENT: usize = 2000;
const SEEN: usize = 400;

#[derive(serde::Serialize, serde::Deserialize)]
struct Sent {
    room: String,
    message: String,
    path: PathBuf,
    modified: u64,
}
pub(super) struct Shelf {
    list: PathBuf,
    folder: PathBuf,
    sent: Vec<Sent>,
    /// File names in the folder, oldest first.
    seen: VecDeque<String>,
}
fn name(tag: Tag, id: &str) -> String {
    format!("{}-{id}.jpg", peer::hex(&tag))
}
impl Shelf {
    pub fn open(home: &std::path::Path) -> Self {
        let list = home.join("sent.json");
        let folder = home.join("Previews");
        let sent = std::fs::read(&list)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| {
                let name = f.file_name().into_string().ok()?;
                let ours = name.ends_with(".jpg");
                ours.then(|| Some((f.metadata().ok()?.modified().ok()?, name)))?
            })
            .collect();
        files.sort();
        Self {
            list,
            folder,
            sent,
            seen: files.into_iter().map(|f| f.1).collect(),
        }
    }
    fn save(&self) {
        let Ok(bytes) = serde_json::to_vec(&self.sent) else {
            return;
        };
        let next = self.list.with_extension("new");
        if std::fs::write(&next, bytes).is_ok() {
            let _ = std::fs::rename(next, &self.list);
        }
    }
    /// Your file stays available to the room after a restart.
    pub fn remember(&mut self, tag: Tag, id: &str, file: &Local) {
        self.sent.push(Sent {
            room: peer::hex(&tag),
            message: id.to_owned(),
            path: file.path.clone(),
            modified: file.stamp(),
        });
        let extra = self.sent.len().saturating_sub(SENT);
        self.sent.drain(..extra);
        self.save()
    }
    /// The file of an earlier message, if it is still there and hasn't changed.
    pub fn find(&self, tag: Tag, id: &str, info: &Info) -> Option<Arc<Local>> {
        let s = self.sent.iter().rev().find(|s| s.message == id)?;
        if s.room != peer::hex(&tag) {
            return None;
        }
        Local::reopen(info, &s.path, s.modified).ok()
    }
    pub fn seen(&self, tag: Tag, id: &str) -> Option<PathBuf> {
        let name = name(tag, id);
        self.seen.contains(&name).then(|| self.folder.join(name))
    }
    pub fn place(&self, tag: Tag, id: &str) -> PathBuf {
        self.folder.join(name(tag, id))
    }
    pub fn keep(&mut self, tag: Tag, id: &str) {
        let name = name(tag, id);
        if !self.seen.contains(&name) {
            self.seen.push_back(name)
        }
        while self.seen.len() > SEEN {
            let old = self.seen.pop_front().unwrap();
            let _ = std::fs::remove_file(self.folder.join(old));
        }
    }
    /// A deleted message takes its picture with it.
    pub fn forget(&mut self, tag: Tag, id: &str) {
        let before = self.sent.len();
        self.sent.retain(|s| s.message != id);
        if self.sent.len() < before {
            self.save()
        }
        let name = name(tag, id);
        if let Some(i) = self.seen.iter().position(|n| *n == name) {
            self.seen.remove(i);
            let _ = std::fs::remove_file(self.folder.join(name));
        }
    }
    pub fn leave(&mut self, tag: Tag) {
        let room = peer::hex(&tag);
        self.sent.retain(|s| s.room != room);
        self.save();
        let folder = &self.folder;
        self.seen.retain(|name| {
            let gone = name.starts_with(&room);
            if gone {
                let _ = std::fs::remove_file(folder.join(name));
            }
            !gone
        });
    }
}

#[cfg(test)]
#[core::prelude::v1::test]
fn remembers_sent_files_and_seen_pictures() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("a.png");
    image::RgbaImage::from_pixel(64, 40, image::Rgba([9, 80, 200, 255]))
        .save(&path)
        .unwrap();
    let file = Local::open(path.clone()).unwrap();
    let (tag, other) = ([1; 8], [2; 8]);
    let mut shelf = Shelf::open(home.path());
    shelf.remember(tag, "m1", &file);
    std::fs::create_dir_all(home.path().join("Previews")).unwrap();
    std::fs::write(shelf.place(tag, "m2"), b"x").unwrap();
    std::fs::write(shelf.place(other, "m3"), b"x").unwrap();
    drop(shelf);

    let mut shelf = Shelf::open(home.path());
    let again = shelf.find(tag, "m1", &file.info).unwrap();
    assert_eq!(again.read(0).unwrap(), std::fs::read(&path).unwrap());
    assert!(shelf.find(other, "m1", &file.info).is_none());
    assert!(shelf.seen(tag, "m2").is_some() && shelf.seen(tag, "m3").is_none());
    shelf.forget(tag, "m2");
    assert!(shelf.seen(tag, "m2").is_none() && !shelf.place(tag, "m2").exists());
    shelf.leave(other);
    assert!(!shelf.place(other, "m3").exists());

    // A file that was replaced since is not the one that was shared.
    std::fs::write(&path, b"something else").unwrap();
    assert!(shelf.find(tag, "m1", &file.info).is_none());
    shelf.leave(tag);
    assert!(Shelf::open(home.path()).sent.is_empty());
}
