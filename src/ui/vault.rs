//! Vaults: folders that everyone in a room shares. Files stay on the devices that have
//! them and stream from there, until someone saves a copy.
use super::*;

/// The vault on screen instead of a chat channel.
pub(super) struct View {
    pub id: String,
    /// None at the top of the vault.
    pub folder: Option<String>,
    pub page: Option<peer::Page>,
    /// Goes up with every request, so a late answer is not mixed up with a new one.
    pub round: u64,
}
impl Room {
    pub(super) fn open_vault(&mut self, id: String, w: &mut Window, cx: &mut Cx) {
        self.select_text(None, w, cx);
        self.vault = Some(View {
            id,
            folder: None,
            page: None,
            round: 0,
        });
        self.neutral.focus(w, cx);
        self.load_vault(cx)
    }
    pub(super) fn load_vault(&mut self, cx: &mut Cx) {
        let Some((tag, view)) = self.tag().zip(self.vault.as_mut()) else {
            return;
        };
        view.round += 1;
        let round = view.round;
        let args = serde_json::json!({"vault": view.id, "folder": view.folder, "after": null, "limit": 100});
        let mesh = self.mesh.clone();
        cx.spawn(async move |this, cx| {
            let page = cx
                .background_executor()
                .spawn(async move { mesh.vault_page(tag, "list", args) })
                .await;
            let _ = this.update(cx, |v, cx| {
                let here = v.tag() == Some(tag);
                let Some(view) = v.vault.as_mut().filter(|view| here && view.round == round) else {
                    return;
                };
                match page {
                    Ok(page) => view.page = Some(page),
                    Err(e) => v.notify(e.to_string(), cx),
                }
                cx.notify()
            });
        })
        .detach()
    }
    /// Something changed in a vault, here or by someone else.
    pub(super) fn vault_event(&mut self, tag: Tag, news: peer::Vault, cx: &mut Cx) {
        if self.tag() == Some(tag) && self.vault.as_ref().is_some_and(|v| v.id == news.vault) {
            self.load_vault(cx)
        }
    }
    /// A file is being added or saved.
    pub(super) fn vault_job(&mut self, _tag: Tag, job: peer::Job, _cx: &mut Cx) {
        if matches!(job.state.as_str(), "adding" | "saving") {
            self.jobs.insert(job.id.clone(), job);
        } else {
            self.jobs.remove(&job.id);
        }
    }
    /// How many people can send these files right now, by hash.
    pub(super) fn vault_sources(&mut self, _tag: Tag, _files: Vec<(String, usize)>) {}
    /// The whole main area below the room's notices, with its own header.
    pub(super) fn vault_page(&self, _w: &Window, _cx: &mut Cx) -> Div {
        let mut list = col().flex_1().min_h_0().p_4();
        if let Some(page) = self.vault.as_ref().and_then(|v| v.page.as_ref()) {
            for item in &page.items {
                list = list.child(text(item.name.clone(), 14., INK));
            }
        }
        list
    }
    /// What can be done with one file or folder.
    pub(super) fn file_menu(&self, _id: &str, card: Div, _cx: &mut Cx) -> Div {
        card
    }
}
