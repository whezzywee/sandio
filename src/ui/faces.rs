//! Friends look the same while they are away: this PC keeps the last profile of each.
use super::*;
use std::path::Path;

const MOST: usize = 200;

fn file(home: &Path, id: PeerId) -> PathBuf {
    home.join("faces").join(format!("{id:016x}.json"))
}
fn keep(home: &Path, id: PeerId, p: &Profile) -> anyhow::Result<()> {
    let path = file(home, id);
    let data = serde_json::to_vec(p)?;
    if std::fs::read(&path).is_ok_and(|old| old == data) {
        return Ok(());
    }
    let dir = home.join("faces");
    std::fs::create_dir_all(&dir)?;
    crate::trust::write(&path, &data, false)?;
    let mut all: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(|f| {
            let f = f.ok()?;
            Some((f.metadata().ok()?.modified().ok()?, f.path()))
        })
        .collect();
    all.sort();
    let extra = all.len().saturating_sub(MOST);
    for (_, old) in all.into_iter().take(extra) {
        std::fs::remove_file(old)?
    }
    Ok(())
}
fn recall(home: &Path, id: PeerId) -> Option<Profile> {
    let path = file(home, id);
    if path.metadata().ok()?.len() > 16 << 20 {
        return None;
    }
    let p: Profile = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    p.valid().then_some(p)
}
impl Room {
    pub(super) fn keep_face(&self, id: PeerId, p: &Profile, cx: &mut Cx) {
        let (home, p) = (self.mesh.dir.clone(), p.clone());
        cx.background_executor()
            .spawn(async move {
                let _ = keep(&home, id, &p);
            })
            .detach()
    }
    /// The saved profiles of everyone in the open room who hasn't been here yet.
    pub(super) fn recall_faces(&mut self, cx: &mut Cx) {
        let Some(room) = self.community() else { return };
        let missing: Vec<PeerId> = room
            .members
            .iter()
            .flat_map(|m| m.keys().filter_map(|k| peer_id(k)).collect::<Vec<_>>())
            .filter(|id| !self.looks.contains_key(id) && !self.recalled.contains(id))
            .take(80)
            .collect();
        if missing.is_empty() {
            return;
        }
        self.recalled.extend(&missing);
        let home = self.mesh.dir.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    let all = missing.into_iter();
                    all.filter_map(|id| Some((id, recall(&home, id)?)))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                for (id, p) in found {
                    let look = || Look::load(&p, &v.faces, &v.themes);
                    if !v.looks.contains_key(&id) && v.looks.len() < 80 {
                        let look = look();
                        v.looks.insert(id, look);
                    }
                }
                cx.notify()
            });
        })
        .detach()
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn profiles_of_friends_stay() {
    let home = tempfile::tempdir().unwrap();
    let p = Profile {
        html: "<p>Hi</p>".into(),
        changed: 7,
        ..Default::default()
    };
    assert!(recall(home.path(), 5).is_none());
    keep(home.path(), 5, &p).unwrap();
    keep(home.path(), 5, &p).unwrap();
    assert!(recall(home.path(), 5).unwrap() == p);
    for id in 10..10 + MOST as u64 {
        keep(home.path(), id, &p).unwrap();
    }
    assert_eq!(std::fs::read_dir(home.path().join("faces")).unwrap().count(), MOST);
    std::fs::write(file(home.path(), 6), b"{\"face\":99}").unwrap();
    assert!(recall(home.path(), 6).is_none());
}
