//! Shared folders. The log holds names, while devices keep the actual files.
use super::*;
use crate::{
    attachment::{self, Player, Source},
    files,
};
use peer::{Item, Page};
use serde_json::{Value, json};
use std::{ops::Range, path::Path};

const CAPACITY: usize = 50_000;
const PAGE: usize = 200;

#[derive(Default)]
pub(super) struct Library {
    totals: BTreeMap<(Tag, String), peer::Vault>,
    online: BTreeMap<Tag, BTreeMap<String, usize>>,
    serial: u64,
    fetching: usize,
}

impl Library {
    pub(super) fn forget(&mut self, tag: Tag) {
        self.totals.retain(|(t, _), _| *t != tag);
        self.online.remove(&tag);
    }
}

enum Edit {
    Create,
    Rename(Item),
    Move(Item),
}

pub(super) struct View {
    pub id: String,
    pub folder: Option<String>,
    pub page: Option<Page>,
    pub round: u64,
    request: Arc<()>,
    search: Entity<TextInput>,
    name: Entity<TextInput>,
    query: String,
    grid: bool,
    width: usize,
    edit: Option<Edit>,
    loading: bool,
    dirty: bool,
    error: bool,
    watched: Vec<String>,
    asking: bool,
    thumbs: BTreeMap<String, pictures::Still>,
    scroll: UniformListScrollHandle,
}

impl View {
    fn item(&self, id: &str) -> Option<&Item> {
        self.page.as_ref()?.items.iter().find(|i| i.id == id)
    }
    fn moving(&self) -> Option<&Item> {
        match &self.edit {
            Some(Edit::Move(item)) => Some(item),
            _ => None,
        }
    }
    fn depth(&self) -> usize {
        self.page.as_ref().map_or(0, |p| p.trail.len())
    }
}

fn valid_item(item: &Item, vault: &str) -> bool {
    item.vault == vault
        && peer::decode::<16>(&item.id).is_ok()
        && item
            .parent
            .as_ref()
            .is_none_or(|p| peer::decode::<16>(p).is_ok())
        && peer::decode::<32>(&item.author).is_ok()
        && item.by.chars().count() <= 32
        && item.name.len() <= 210
        && (item.folder()
            || (item.kind == "file"
                && (1..=attachment::VAULT_LIMIT).contains(&item.size)
                && peer::decode::<32>(&item.hash).is_ok()))
}

fn append(page: &mut Page, mut next: Page) {
    page.items.append(&mut next.items);
    page.items.truncate(CAPACITY);
    page.next = if page.items.len() < CAPACITY {
        next.next
    } else {
        None
    };
    page.trail = next.trail;
    page.more = next.more;
}

fn may_remove(level: u8, own: bool, author: u8) -> bool {
    own || (level >= 2 && level > author)
}

impl Room {
    fn vault_channel(&self) -> Option<&peer::Channel> {
        let id = &self.vault.as_ref()?.id;
        self.open()?
            .channels
            .iter()
            .find(|c| c.kind == "vault" && &c.id == id)
    }
    fn can_change(&self) -> bool {
        self.vault_channel()
            .is_some_and(|c| self.level() >= if c.locked { 2 } else { 1 })
    }
    fn can_remove(&self, item: &Item) -> bool {
        let author = self
            .open()
            .and_then(|r| r.members.iter().find(|m| m.key == item.author));
        self.can_change()
            && may_remove(
                self.level(),
                item.author == self.mesh.person(),
                author.map_or(0, |m| rank(&m.role)),
            )
    }
    pub(super) fn leave_vault(&mut self, cx: &mut Cx) {
        if let Some(view) = self.vault.take() {
            for thumb in view.thumbs.into_values() {
                if let pictures::Still::Ready(image) = &thumb {
                    cx.drop_image(image.clone(), None)
                }
            }
        }
        if matches!(
            self.menu.as_ref().and_then(|m| m.items.as_ref()),
            Some(menus::Items::File(_))
        ) {
            self.menu = None;
        }
    }
    pub(super) fn open_vault(&mut self, id: String, w: &mut Window, cx: &mut Cx) {
        self.select_text(None, w, cx);
        self.vault = Some(View {
            id,
            folder: None,
            page: None,
            round: 0,
            request: Arc::new(()),
            search: input::new(cx, "Search this vault", ""),
            name: input::new(cx, "Name", ""),
            query: String::new(),
            grid: true,
            width: 600,
            edit: None,
            loading: false,
            dirty: false,
            error: false,
            watched: vec![],
            asking: false,
            thumbs: Default::default(),
            scroll: Default::default(),
        });
        self.neutral.focus(w, cx);
        self.load_vault(cx)
    }
    fn browse(&mut self, folder: Option<String>, query: String, cx: &mut Cx) {
        let Some(view) = &mut self.vault else { return };
        view.folder = folder;
        view.search = input::new(cx, "Search this vault", &query);
        view.query = query;
        view.page = None;
        view.scroll = Default::default();
        view.loading = false;
        view.dirty = false;
        if view.moving().is_none() {
            view.edit = None;
        }
        self.load_vault(cx)
    }
    pub(super) fn load_vault(&mut self, cx: &mut Cx) {
        self.request_page(false, cx)
    }
    fn request_page(&mut self, more: bool, cx: &mut Cx) {
        let Some((tag, view)) = self.tag().zip(self.vault.as_mut()) else {
            return;
        };
        if view.loading {
            view.dirty |= !more;
            return;
        }
        let page = view.page.as_ref();
        let mut after = if more {
            let Some(cursor) = page.and_then(|p| p.next.clone()) else {
                return;
            };
            Some(cursor)
        } else {
            None
        };
        // Keep the part already scrolled through on a live refresh.
        let goal = if more {
            PAGE
        } else {
            page.map_or(PAGE, |p| p.items.len().max(PAGE))
        };
        self.vaults.serial += 1;
        let round = self.vaults.serial;
        view.round = round;
        view.request = Arc::new(());
        let request = Arc::downgrade(&view.request);
        view.loading = true;
        view.error = false;
        let (id, folder, query) = (view.id.clone(), view.folder.clone(), view.query.clone());
        let mesh = self.mesh.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut result = Page::default();
                    loop {
                        // Don't finish reloading thousands of items after leaving this folder.
                        anyhow::ensure!(request.upgrade().is_some());
                        let mut next = if query.is_empty() {
                            mesh.vault_page(
                                tag,
                                "list",
                                json!({"vault":id,"folder":folder,"after":after,"limit":PAGE}),
                            )?
                        } else {
                            mesh.vault_page(tag, "find", json!({"vault":id,"text":query}))?
                        };
                        anyhow::ensure!(
                            next.trail.len() <= 32 && next.items.iter().all(|i| valid_item(i, &id))
                        );
                        if next.next.is_some() {
                            anyhow::ensure!(!next.items.is_empty() && next.next != after);
                        }
                        for i in &mut next.items {
                            i.path = i.path.take().filter(|p| p.is_absolute());
                        }
                        append(&mut result, next);
                        if result.items.len() >= goal || result.next.is_none() || !query.is_empty()
                        {
                            break;
                        }
                        after = result.next.clone();
                    }
                    anyhow::Ok(result)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tag() != Some(tag) {
                    return;
                }
                let Some(view) = v.vault.as_mut().filter(|view| view.round == round) else {
                    return;
                };
                view.loading = false;
                match result {
                    Ok(page) if more => append(view.page.get_or_insert_default(), page),
                    Ok(page) => view.page = Some(page),
                    Err(_) => view.error = true,
                }
                if std::mem::take(&mut view.dirty) {
                    v.load_vault(cx);
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn vault_event(&mut self, tag: Tag, news: peer::Vault, cx: &mut Cx) {
        let here =
            self.tag() == Some(tag) && self.vault.as_ref().is_some_and(|v| v.id == news.vault);
        self.vaults.totals.insert((tag, news.vault.clone()), news);
        if here {
            self.load_vault(cx)
        }
    }
    pub(super) fn vault_job(&mut self, tag: Tag, job: peer::Job, cx: &mut Cx) {
        let key = (tag, job.id.clone());
        if matches!(job.state.as_str(), "adding" | "saving") {
            self.jobs.insert(key, job);
            return;
        }
        self.jobs.remove(&key);
        if self.tag() != Some(tag) {
            return;
        }
        if job.state == "failed"
            && let Some(error) = job.error.filter(|e| !e.is_empty())
        {
            self.notify(error, cx)
        } else if job.state == "saved" && self.vault.as_ref().is_some_and(|v| v.id == job.vault) {
            if let Some(item) = self
                .playing
                .as_mut()
                .and_then(|a| a.file.as_mut())
                .filter(|i| i.id == job.id)
            {
                item.path = job.path;
            }
            self.load_vault(cx)
        }
    }
    pub(super) fn vault_offline(&mut self) {
        self.vaults.online.clear();
        if let Some(view) = &mut self.vault {
            view.watched.clear();
        }
    }
    pub(super) fn vault_sources(&mut self, tag: Tag, files: Vec<(String, usize)>) {
        self.vaults
            .online
            .insert(tag, files.into_iter().take(500).collect());
    }
    fn visible_files(&mut self, range: Range<usize>, cx: &mut Cx) {
        if self.offline || self.on_stage() || self.playing.is_some() {
            return;
        }
        let Some((tag, view)) = self.tag().zip(self.vault.as_mut()) else {
            return;
        };
        let Some(page) = &view.page else { return };
        let end = range.end.min(page.items.len());
        let items = &page.items[range.start.min(end)..end];
        let more = end + 12 >= page.items.len() && !view.error && page.next.is_some();
        let ids: Vec<_> = items
            .iter()
            .filter(|i| !i.folder())
            .take(500)
            .map(|i| i.id.clone())
            .collect();
        if !view.asking && view.watched != ids {
            view.asking = true;
            view.watched = ids.clone();
            let mesh = self.mesh.clone();
            let id = view.id.clone();
            cx.spawn(async move |this, cx| {
                let _ = cx
                    .background_executor()
                    .spawn(async move { mesh.vault(tag, "who", json!({"ids":ids})) })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    if v.tag() == Some(tag)
                        && let Some(view) = &mut v.vault
                        && view.id == id
                    {
                        view.asking = false;
                        cx.notify()
                    }
                });
            })
            .detach();
        }
        if view.thumbs.len() > 72 {
            view.thumbs.retain(|hash, thumb| {
                if items.iter().any(|i| i.thumb.as_ref() == Some(hash))
                    || matches!(thumb, pictures::Still::Loading(_))
                {
                    return true;
                }
                if let pictures::Still::Ready(image) = thumb {
                    cx.drop_image(image.clone(), None)
                }
                false
            });
        }
        for item in items {
            if self.vaults.fetching >= 3 {
                break;
            }
            let Some(hash) = item.thumb.clone().filter(|h| peer::decode::<32>(h).is_ok()) else {
                continue;
            };
            if let Some(state) = view.thumbs.get(&hash)
                && !matches!(state,pictures::Still::Failed(t) if *t <= Instant::now())
            {
                continue;
            }
            self.vaults.fetching += 1;
            let session = Arc::new(Player::default());
            view.thumbs
                .insert(hash.clone(), pictures::Still::Loading(session.clone()));
            let mesh = self.mesh.clone();
            let id = item.id.clone();
            cx.spawn(async move |this, cx| {
                let image = cx
                    .background_executor()
                    .spawn(async move {
                        let reply = mesh.vault(tag, "thumb", json!({"id":id})).ok()?;
                        attachment::vault_thumb(Path::new(reply["path"].as_str()?))
                    })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    v.vaults.fetching -= 1;
                    if let Some(view) = &mut v.vault
                        && let Some(pictures::Still::Loading(p)) = view.thumbs.get(&hash)
                        && Arc::ptr_eq(&session, p)
                    {
                        let state = match image {
                            Some(image) => pictures::Still::Ready(image),
                            None => {
                                pictures::Still::Failed(Instant::now() + Duration::from_secs(20))
                            }
                        };
                        view.thumbs.insert(hash, state);
                    }
                    cx.notify()
                });
            })
            .detach();
        }
        if more {
            self.request_page(true, cx)
        }
    }
    fn vault_command(&self, op: &'static str, args: Value, cx: &mut Cx) {
        let Some(tag) = self.tag() else { return };
        let mesh = self.mesh.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { mesh.vault(tag, op, args) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tag() != Some(tag) {
                    return;
                }
                if let Err(e) = result {
                    v.notify(e.to_string(), cx)
                } else if op == "stop" {
                    v.load_vault(cx)
                }
            });
        })
        .detach()
    }
    fn pick_vault(&mut self, cx: &mut Cx) {
        let Some(view) = &self.vault else { return };
        if self.picking {
            return;
        }
        self.picking = true;
        let target = (self.tag(), view.id.clone(), view.folder.clone());
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add files".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = request.await;
            let _ = this.update(cx, |v, cx| {
                v.picking = false;
                if let Some(view) = &v.vault
                    && (v.tag(), view.id.clone(), view.folder.clone()) == target
                {
                    match picked {
                        Ok(Ok(Some(paths))) => v.add_paths(paths, cx),
                        Ok(Ok(None)) => (),
                        _ => v.notify("Couldn’t open the picker. Try dropping the files here.", cx),
                    }
                }
            });
        })
        .detach()
    }
    fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Cx) {
        let Some((tag, view)) = self.tag().zip(self.vault.as_ref()) else {
            return;
        };
        if !self.can_change()
            || view.edit.is_some()
            || !view.query.is_empty()
            || view.page.is_none()
        {
            self.notify("Open a folder you can add files to.", cx);
            return;
        }
        let vault = view.id.clone();
        let parent = view.folder.clone();
        let depth = view.depth();
        let mesh = self.mesh.clone();
        let free = CAPACITY.saturating_sub(
            self.vaults
                .totals
                .get(&(tag, vault.clone()))
                .map_or(0, |t| t.items as usize),
        );
        cx.spawn(async move |this, cx| {
            let (entries, mut skipped) = cx
                .background_executor()
                .spawn(async move { collect_paths(paths, parent, depth, free) })
                .await;
            let mut failed = HashSet::new();
            for entry in entries {
                if entry.parent.as_ref().is_some_and(|p| failed.contains(p)) {
                    failed.insert(entry.id);
                    skipped = true;
                    continue;
                }
                // The engine hashes additions in order. Keep its queue short even on large drops.
                loop {
                    match this.update(cx, |v, _| {
                        if v.offline || !v.rooms.contains_key(&tag) {
                            return None;
                        }
                        Some(v.jobs.values().filter(|j| j.state == "adding").count() < 16)
                    }) {
                        Ok(Some(true)) => break,
                        Ok(Some(false)) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(120))
                                .await
                        }
                        _ => return,
                    }
                }
                let mut args = json!({
                    "id":entry.id, "parent":entry.parent, "vault":vault, "name":entry.name
                });
                let op = if let Some(path) = entry.path {
                    args["path"] = json!(path);
                    let preview = cx
                        .background_executor()
                        .spawn(async move { attachment::vault_preview(&path) })
                        .await;
                    args["thumb"] = json!(preview);
                    let job = peer::Job {
                        id: entry.id.clone(),
                        vault: vault.clone(),
                        name: entry.name,
                        state: "adding".into(),
                        size: entry.size,
                        done: 0,
                        path: None,
                        error: None,
                    };
                    if this
                        .update(cx, |v, cx| {
                            v.vault_job(tag, job, cx);
                            cx.notify()
                        })
                        .is_err()
                    {
                        return;
                    }
                    "add"
                } else {
                    "folder"
                };
                let sender = mesh.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { sender.vault(tag, op, args) })
                    .await;
                if let Err(e) = result {
                    let _ = this.update(cx, |v, cx| {
                        v.jobs.remove(&(tag, entry.id.clone()));
                        if v.tag() == Some(tag) {
                            v.notify(e.to_string(), cx)
                        }
                    });
                    failed.insert(entry.id);
                }
            }
            if skipped {
                let _ = this.update(cx, |v, cx| {
                    if v.tag() == Some(tag) {
                        v.notify(
                            "Some items couldn’t be added. Check their names and sizes.",
                            cx,
                        )
                    }
                });
            }
        })
        .detach()
    }
    fn edit_file(&mut self, edit: Edit, w: &mut Window, cx: &mut Cx) {
        let Some(view) = &mut self.vault else { return };
        if let Edit::Move(item) = &edit {
            let parent = item.parent.clone();
            view.edit = Some(edit);
            self.browse(parent, String::new(), cx);
            self.neutral.focus(w, cx);
        } else {
            let name = if let Edit::Rename(item) = &edit {
                &item.name[..]
            } else {
                ""
            };
            view.name = input::new(cx, "Name", name);
            view.name.focus_handle(cx).focus(w, cx);
            view.edit = Some(edit);
        }
    }
    pub(super) fn cancel_vault(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(view) = &mut self.vault else { return };
        self.neutral.focus(w, cx);
        match view.edit.take() {
            Some(Edit::Move(item)) => self.browse(item.parent, String::new(), cx),
            None if !view.query.is_empty() => {
                let folder = view.folder.clone();
                self.browse(folder, String::new(), cx)
            }
            None => self.note = None,
            _ => (),
        }
        cx.notify()
    }
    pub(super) fn submit_vault(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(view) = &self.vault else { return };
        let Some(edit) = &view.edit else {
            let query = view.search.read(cx).content.trim().to_owned();
            if query.encode_utf16().count() > 100 {
                self.notify("Use a shorter search.", cx);
                return;
            }
            self.neutral.focus(w, cx);
            self.browse(view.folder.clone(), query, cx);
            return;
        };
        if !self.can_change() {
            self.notify("This vault is read-only.", cx);
            return;
        }
        let name = view.name.read(cx).content.trim().to_owned();
        if !matches!(edit, Edit::Move(_)) && !safe_name(&name) {
            self.notify("Choose a shorter name without special characters.", cx);
            return;
        }
        match edit {
            Edit::Create => {
                let Some(id) = log::random_id() else {
                    self.notify("Couldn’t create a folder.", cx);
                    return;
                };
                self.vault_command(
                    "folder",
                    json!({"id":id,"vault":view.id,"parent":view.folder,"name":name}),
                    cx,
                )
            }
            Edit::Rename(i) => {
                self.vault_command("edit", json!({"id":i.id,"parent":i.parent,"name":name}), cx)
            }
            Edit::Move(i) => {
                if view.page.is_none()
                    || view.folder == i.parent
                    || view
                        .page
                        .as_ref()
                        .is_some_and(|p| p.trail.iter().any(|f| f.id == i.id))
                {
                    self.notify("Choose another folder.", cx);
                    return;
                }
                self.vault_command(
                    "edit",
                    json!({"id":i.id,"parent":view.folder,"name":i.name}),
                    cx,
                )
            }
        }
        self.vault.as_mut().unwrap().edit = None;
        self.neutral.focus(w, cx);
        cx.notify()
    }
    fn save_file(&mut self, item: &Item, cx: &mut Cx) {
        let Some((tag, channel)) = self.tag().zip(self.vault_channel()) else {
            return;
        };
        if self.jobs.contains_key(&(tag, item.id.clone())) {
            self.vault_command("stop", json!({"id":item.id}), cx);
            return;
        }
        if !safe_name(&item.name) {
            self.notify("Rename this file before saving it on Windows.", cx);
            return;
        }
        let name = channel.name.clone();
        let id = item.id.clone();
        let mesh = self.mesh.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let dir = download_folder(&name)?;
                    mesh.vault(tag, "save", json!({"id":id,"dir":dir}))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tag() != Some(tag) {
                    return;
                }
                match result {
                    Err(e) => v.notify(e.to_string(), cx),
                    Ok(_) => v.load_vault(cx),
                }
            });
        })
        .detach()
    }
    pub(super) fn vault_save_button(&self, item: &Item, cx: &mut Cx) -> Option<Stateful<Div>> {
        if item.path.is_some() {
            return None;
        }
        let saving = self.jobs.contains_key(&(self.tag()?, item.id.clone()));
        let item = item.clone();
        Some(round(
            "save-file",
            if saving { "stop" } else { "download" },
            if saving {
                "Stop saving"
            } else {
                "Save to this PC"
            },
            36.,
            (PANEL, INK),
            cx,
            move |v, _, cx| v.save_file(&item, cx),
        ))
    }
    pub(super) fn vault_art(&self, item: &Item) -> Option<AnyElement> {
        let pictures::Still::Ready(image) =
            self.vault.as_ref()?.thumbs.get(item.thumb.as_ref()?)?
        else {
            return None;
        };
        Some(
            img(image.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        )
    }
    pub(super) fn open_file(&mut self, item: Item, cx: &mut Cx) {
        if item.folder() {
            self.browse(Some(item.id), String::new(), cx);
        } else if item.media().is_some() {
            let Some(tag) = self.tag() else { return };
            let session = Arc::new(Player::default());
            if let Some(src) = Source::vault(self.mesh.clone(), tag, &item, session.clone()) {
                self.play_source(0, Some(item), src, session, cx);
            }
        } else if let Some(path) = item.path {
            cx.reveal_path(&path)
        } else {
            self.notify("Save this file to your PC first.", cx)
        }
    }
    pub(super) fn file_menu(&self, id: &str, mut card: Div, cx: &mut Cx) -> Div {
        let Some(item) = self.vault.as_ref().and_then(|v| v.item(id)) else {
            return card.child(text("This item has moved.", 14., GRAY).p_2());
        };
        if item.folder() || item.media().is_some() {
            let file = item.clone();
            card = card.child(self.menu_line(
                "file-open",
                "expand",
                "Open",
                INK,
                cx,
                move |v, _, cx| v.open_file(file.clone(), cx),
            ))
        }
        if let Some(path) = item.path.clone() {
            card = card.child(self.menu_line(
                "file-show",
                "folder",
                "Show in folder",
                INK,
                cx,
                move |_, _, cx| cx.reveal_path(&path),
            ))
        } else if !item.folder() {
            let file = item.clone();
            let saving = self
                .tag()
                .is_some_and(|tag| self.jobs.contains_key(&(tag, file.id.clone())));
            card = card.child(self.menu_line(
                "file-save",
                if saving { "stop" } else { "download" },
                if saving {
                    "Stop saving"
                } else {
                    "Save to this PC"
                },
                INK,
                cx,
                move |v, _, cx| v.save_file(&file, cx),
            ))
        }
        if self.can_change() {
            let rename = item.clone();
            let mov = item.clone();
            card = card
                .child(Self::rule())
                .child(self.menu_line(
                    "file-rename",
                    "pencil",
                    "Rename",
                    INK,
                    cx,
                    move |v, w, cx| v.edit_file(Edit::Rename(rename.clone()), w, cx),
                ))
                .child(self.menu_line(
                    "file-move",
                    "move",
                    "Move to another folder",
                    INK,
                    cx,
                    move |v, w, cx| v.edit_file(Edit::Move(mov.clone()), w, cx),
                ));
            if self.can_remove(item) {
                let id = id.to_owned();
                card = card.child(self.menu_careful(
                    "file-remove",
                    "trash",
                    "Remove for everyone",
                    if item.folder() {
                        "Remove all contents?"
                    } else {
                        "Remove this file?"
                    },
                    cx,
                    move |v, _, cx| v.vault_command("remove", json!({"id":id}), cx),
                ))
            }
        }
        card
    }
    /// The open folder as an item of its own. None at the top of the vault.
    fn inside(&self) -> Option<Item> {
        let view = self.vault.as_ref()?;
        let trail = &view.page.as_ref()?.trail;
        let here = trail.last().filter(|_| view.query.is_empty())?;
        Some(Item {
            id: here.id.clone(),
            vault: view.id.clone(),
            parent: trail.iter().rev().nth(1).map(|c| c.id.clone()),
            kind: "folder".into(),
            name: here.name.clone(),
            author: here.author.clone(),
            by: here.author.clone(),
            ts: 0,
            size: 0,
            hash: String::new(),
            thumb: None,
            path: None,
        })
    }
    pub(super) fn open_space(&mut self, at: Point<Pixels>, w: &mut Window, cx: &mut Cx) {
        if self
            .vault
            .as_ref()
            .is_some_and(|v| v.edit.is_none() && v.page.is_some())
        {
            self.open_items(menus::Items::Folder, at, w, cx)
        }
    }
    /// What the empty space of a vault can do.
    pub(super) fn folder_menu(&self, mut card: Div, cx: &mut Cx) -> Div {
        let change = self.can_change();
        if change {
            card = card
                .child(self.menu_line(
                    "space-folder",
                    "folder",
                    "New folder",
                    INK,
                    cx,
                    |v, w, cx| v.edit_file(Edit::Create, w, cx),
                ))
                .child(
                    self.menu_line("space-files", "plus", "Add files", INK, cx, |v, _, cx| {
                        v.pick_vault(cx)
                    }),
                )
                .child(Self::rule());
        }
        let grid = self.vault.as_ref().is_some_and(|v| v.grid);
        card = card.child(self.menu_line(
            "space-view",
            if grid { "list" } else { "grid" },
            if grid {
                "Show as a list"
            } else {
                "Show as a grid"
            },
            INK,
            cx,
            move |v, _, _| {
                if let Some(view) = &mut v.vault {
                    view.grid = !grid
                }
            },
        ));
        let Some(here) = self.inside() else {
            return card;
        };
        let up = here.parent.clone();
        card = card.child(self.menu_line(
            "space-up",
            "left",
            "Back to the folder above",
            INK,
            cx,
            move |v, _, cx| v.browse(up.clone(), String::new(), cx),
        ));
        if !change {
            return card;
        }
        let rename = here.clone();
        card = card.child(Self::rule()).child(self.menu_line(
            "space-rename",
            "pencil",
            "Rename this folder",
            INK,
            cx,
            move |v, w, cx| v.edit_file(Edit::Rename(rename.clone()), w, cx),
        ));
        if self.can_remove(&here) {
            card = card.child(self.menu_careful(
                "space-remove",
                "trash",
                "Delete this folder",
                "Delete all contents?",
                cx,
                move |v, _, cx| {
                    v.browse(here.parent.clone(), String::new(), cx);
                    v.vault_command("remove", json!({"id":here.id}), cx)
                },
            ))
        }
        card
    }
    pub(super) fn double_open(&mut self, id: &str, cx: &mut Cx) {
        if let Some(item) = self.vault.as_ref().and_then(|view| view.item(id)).cloned() {
            self.open_file(item, cx)
        }
    }
    fn crumb_bar(&self, view: &View, name: &str, cx: &mut Cx) -> Div {
        let mut bar = row()
            .gap_1()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(icon("vault", 20., SAND));
        let trail = view.page.as_ref().map_or(&[][..], |p| p.trail.as_slice());
        let keep = (view.width / 150).clamp(1, 5);
        let skip = trail.len().saturating_sub(keep);
        let root = (None, name);
        let folders = trail
            .iter()
            .skip(skip)
            .map(|c| (Some(c.id.clone()), c.name.as_str()));
        for (n, (id, label)) in std::iter::once(root).chain(folders).enumerate() {
            if n != 0 {
                bar = bar.child(icon("right", 14., GRAY));
            }
            if n == 1 && skip != 0 {
                let up = trail[skip - 1].id.clone();
                bar = bar.child(round(
                    "up",
                    "more",
                    trail[skip - 1].name.clone(),
                    26.,
                    (PANEL, INK),
                    cx,
                    move |v, _, cx| v.browse(Some(up.clone()), String::new(), cx),
                ));
            }
            bar = bar.child(
                title(label.to_string(), 15.)
                    .id(("folder", n))
                    .min_w_0()
                    .truncate()
                    .px_1()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(RAISED)))
                    .tooltip(tip(label.to_string()))
                    .on_click(
                        cx.listener(move |v, _, _, cx| v.browse(id.clone(), String::new(), cx)),
                    ),
            );
        }
        if !view.query.is_empty() {
            bar = bar.child(text("Search results", 13., GRAY).truncate())
        }
        bar
    }
    fn vault_tools(&self, view: &View, w: &Window, cx: &mut Cx) -> Div {
        let mut tools = row().gap_2().flex_none().h(px(50.));
        if let Some(edit) = &view.edit {
            let (sym, label) = match edit {
                Edit::Move(i) => {
                    tools = tools.child(
                        text(format!("Move {}", i.name), 14., INK)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    );
                    ("move", "Move here")
                }
                Edit::Create | Edit::Rename(_) => {
                    tools = tools.child(div().flex_1().min_w_0().child(entry(&view.name, w, cx)));
                    (
                        "check",
                        if matches!(edit, Edit::Create) {
                            "Create"
                        } else {
                            "Rename"
                        },
                    )
                }
            };
            return tools
                .child(button(
                    "confirm-file",
                    sym,
                    label,
                    ACCENT,
                    cx,
                    |v, w, cx| v.submit_vault(w, cx),
                ))
                .child(round(
                    "cancel-file",
                    "close",
                    "Cancel",
                    34.,
                    (PANEL, INK),
                    cx,
                    |v, w, cx| v.cancel_vault(w, cx),
                ));
        }
        tools = tools
            .child(div().flex_1().min_w_0().child(entry(&view.search, w, cx)))
            .child(round(
                "find",
                "search",
                "Search",
                34.,
                (PANEL, SAND),
                cx,
                |v, w, cx| v.submit_vault(w, cx),
            ));
        if !view.query.is_empty() {
            tools = tools.child(round(
                "clear-find",
                "close",
                "Clear search",
                34.,
                (PANEL, INK),
                cx,
                |v, w, cx| v.cancel_vault(w, cx),
            ));
        } else if self.can_change() {
            let small = view.width < 490;
            tools = tools
                .child(
                    button(
                        "create-folder",
                        "folder",
                        if small { "" } else { "New folder" },
                        RAISED,
                        cx,
                        |v, w, cx| v.edit_file(Edit::Create, w, cx),
                    )
                    .tooltip(tip("New folder")),
                )
                .child(
                    button(
                        "add-files",
                        "plus",
                        if small { "" } else { "Add files" },
                        ACCENT,
                        cx,
                        |v, _, cx| v.pick_vault(cx),
                    )
                    .tooltip(tip("Add files")),
                );
        } else {
            tools = tools
                .child(icon("lock", 15., GRAY))
                .child(text("Read-only", 13., GRAY))
        }
        tools
    }
    fn job_row(&self, job: &peer::Job, cx: &mut Cx) -> Div {
        let id = job.id.clone();
        let state = if job.state == "saving" {
            "Saving"
        } else {
            "Adding"
        };
        let percent = progress(job.done, job.size);
        row()
            .h(px(38.))
            .px_2()
            .gap_2()
            .child(
                text(format!("{state}  {}", job.name), 13., INK)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(
                div()
                    .w(relative(0.23))
                    .h(px(4.))
                    .bg(rgb(RAISED))
                    .rounded_full()
                    .child(
                        div()
                            .h_full()
                            .w(relative(percent))
                            .bg(rgb(SAND))
                            .rounded_full(),
                    ),
            )
            .child(text(format!("{:.0}%", percent * 100.), 12., SAND))
            .child(round(
                SharedString::from(format!("stop-{id}")),
                "stop",
                "Stop",
                28.,
                (PANEL, INK),
                cx,
                move |v, _, cx| v.vault_command("stop", json!({"id":id}), cx),
            ))
    }
    fn file_tile(&self, tag: Tag, item: &Item, index: usize, cx: &mut Cx) -> Stateful<Div> {
        let view = self.vault.as_ref().unwrap();
        let grid = view.grid;
        let folder = item.folder();
        let mut art = row()
            .flex_none()
            .justify_center()
            .bg(rgb(BASE))
            .rounded(px(10.))
            .overflow_hidden()
            .when(grid, |d| d.w_full().h(px(104.)))
            .when(!grid, |d| d.size(px(44.)));
        if let Some(image) = self.vault_art(item) {
            art = art.child(image);
        } else {
            let sym = if folder {
                "folder"
            } else if item.media() == Some(attachment::Kind::Video) {
                "play"
            } else if item.media().is_some() {
                "image"
            } else {
                "file"
            };
            art = art.child(icon(
                sym,
                if grid { 34. } else { 21. },
                if folder { SAND } else { GRAY },
            ));
        }
        let by = if folder {
            format!("Folder  ·  {}", item.by)
        } else {
            format!("{}  ·  {}", pretty(item.size), item.by)
        };
        let mut info = col()
            .min_w_0()
            .when(!grid, |d| d.flex_1())
            .child(title(item.name.clone(), 14.).truncate())
            .child(text(by, 12.5, GRAY).truncate());
        let mut status = row().gap_1().min_w_0();
        let count = self
            .vaults
            .online
            .get(&tag)
            .and_then(|map| map.get(&item.hash));
        if let Some(job) = self.jobs.get(&(tag, item.id.clone())) {
            let label = if count == Some(&0) {
                "Waiting for someone to come online".to_owned()
            } else {
                format!("Saving {:.0}%", 100. * progress(job.done, job.size))
            };
            status = status.child(text(label, 12., SAND).truncate());
        } else if !folder {
            let label = match count {
                Some(0) | None if item.path.is_some() => None,
                Some(0) => Some("Offline".to_owned()),
                None if self.offline => Some("Offline".to_owned()),
                Some(n) => Some(format!("{n} online")),
                None => Some("Checking…".to_owned()),
            };
            if let Some(label) = label {
                status = status
                    .child(icon("wifi", 13., GRAY))
                    .child(text(label, 12., GRAY).truncate());
            }
        }
        if item.path.is_some() {
            status = status
                .child(icon("check", 14., GREEN))
                .child(text("On this PC", 12., GREEN).truncate());
        }
        let id = item.id.clone();
        let other = id.clone();
        let moving = view.moving();
        let disabled = moving.is_some_and(|m| !folder || m.id == id);
        let mut tile = if grid { col() } else { row() };
        tile = tile
            .flex_1()
            .min_w_0()
            .h_full()
            .p_2()
            .gap_2()
            .rounded(px(13.))
            .bg(rgb(PANEL))
            .child(art);
        if grid {
            info = info.child(status);
            tile = tile.child(info)
        } else {
            tile = tile.child(info).child(status)
        }
        // The name would cover the menu or the picture that a click opens.
        let covered = self.menu.is_some() || self.playing.is_some();
        let tile = tile
            .id(("vault-file", index))
            .when(!covered, |d| d.tooltip(tip(item.name.clone())));
        if disabled {
            return tile.opacity(0.45);
        }
        tile.cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .hover(|d| d.bg(rgb(RAISED)))
            .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                if folder {
                    v.browse(Some(id.clone()), String::new(), cx)
                } else {
                    v.open_items(menus::Items::File(id.clone()), e.position(), w, cx)
                }
            }))
            .when(moving.is_none(), |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        v.open_items(menus::Items::File(other.clone()), e.position, w, cx)
                    }),
                )
            })
    }
    fn vault_list(&self, tag: Tag, view: &View, count: usize, cx: &mut Cx) -> AnyElement {
        let cols = if view.grid {
            (view.width / 204).clamp(1, 12)
        } else {
            1
        };
        let height = if view.grid { 204. } else { 72. };
        let room = cx.entity();
        let round = view.round;
        // Layout measures a sample before it requests the actual visible rows.
        let visible = Rc::new(Cell::new(None));
        uniform_list(
            "vault-items",
            count.div_ceil(cols),
            move |rows: Range<usize>, _, cx| {
                let range = rows.start * cols..rows.end * cols;
                if visible.replace(Some(range)).is_none() {
                    let visible = visible.clone();
                    let room = room.clone();
                    cx.defer(move |cx| {
                        if let Some(range) = visible.take() {
                            room.update(cx, |v, cx| {
                                if v.vault.as_ref().is_some_and(|view| view.round == round) {
                                    v.visible_files(range, cx);
                                }
                            });
                        }
                    });
                }
                room.update(cx, |v, cx| {
                    let Some(page) = v.vault.as_ref().and_then(|v| v.page.as_ref()) else {
                        return vec![];
                    };
                    rows.map(|r| {
                        let mut line = row().w_full().h(px(height)).pb_2().gap_2();
                        for i in r * cols..(r + 1) * cols {
                            if let Some(item) = page.items.get(i) {
                                line = line.child(v.file_tile(tag, item, i, cx))
                            } else {
                                line = line.child(div().flex_1())
                            }
                        }
                        line
                    })
                    .collect::<Vec<_>>()
                })
            },
        )
        .track_scroll(&view.scroll)
        .flex_1()
        .min_h_0()
        .w_full()
        .into_any_element()
    }
    pub(super) fn vault_page(&self, w: &Window, cx: &mut Cx) -> Div {
        let Some((view, tag)) = self.vault.as_ref().zip(self.tag()) else {
            return col();
        };
        let name = self.vault_channel().map_or("Vault", |c| &c.name);
        let mut header = row()
            .gap_2()
            .flex_none()
            .child(self.crumb_bar(view, name, cx));
        for (grid, sym, label) in [(true, "grid", "Grid view"), (false, "list", "List view")] {
            let style = if grid == view.grid {
                (RAISED, SAND)
            } else {
                (SIDE, GRAY)
            };
            header = header.child(round(sym, sym, label, 32., style, cx, move |v, _, _| {
                if let Some(view) = &mut v.vault {
                    view.grid = grid;
                }
            }));
        }
        let room = cx.entity();
        let width = view.width;
        let mut body = col()
            .relative()
            .px_3()
            .py_2()
            .gap_2()
            .overflow_hidden()
            .on_drop(cx.listener(|v, paths: &ExternalPaths, _, cx| {
                v.add_paths(paths.paths().to_vec(), cx);
                cx.stop_propagation()
            }))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let measured = f32::from(bounds.size.width) as usize;
                        if measured != width {
                            let room = room.clone();
                            cx.defer(move |cx| {
                                room.update(cx, |v, cx| {
                                    if let Some(view) = &mut v.vault {
                                        view.width = measured;
                                        cx.notify()
                                    }
                                })
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .child(header)
            .child(self.vault_tools(view, w, cx));
        let mut jobs = self
            .jobs
            .iter()
            .filter(|((t, _), j)| *t == tag && j.vault == view.id)
            .peekable();
        if jobs.peek().is_some() {
            body = body.child(
                div()
                    .id("vault-jobs")
                    .max_h(px(84.))
                    .overflow_y_scroll()
                    .children(jobs.map(|(_, j)| self.job_row(j, cx))),
            );
        }
        let page = view.page.as_ref();
        let count = page.map_or(0, |p| p.items.len());
        let space = col().flex_1().min_h_0().w_full();
        let space = [MouseButton::Left, MouseButton::Right]
            .into_iter()
            .fold(space, |d, b| {
                d.on_mouse_down(
                    b,
                    cx.listener(|v, e: &MouseDownEvent, w, cx| v.open_space(e.position, w, cx)),
                )
            });
        if count > 0 {
            body = body.child(space.child(self.vault_list(tag, view, count, cx)));
        } else {
            let label = if view.error {
                "Couldn’t load these files."
            } else if view.loading {
                "Loading…"
            } else if !view.query.is_empty() {
                "No matching files."
            } else if view.moving().is_some() {
                "Choose Move here to use this folder."
            } else if self.can_change() {
                "Drop files or folders here."
            } else {
                "This folder is empty."
            };
            body = body.child(
                space
                    .gap_3()
                    .items_center()
                    .justify_center()
                    .child(icon("folder", 38., SAND))
                    .child(text(label, 14., GRAY)),
            );
        }
        // A full list leaves little empty space, so the strip below it counts too.
        let mut footer = [MouseButton::Left, MouseButton::Right].into_iter().fold(
            row().flex_none().gap_2().h(px(34.)),
            |d, b| {
                d.when(!view.error, |d| {
                    d.on_mouse_down(
                        b,
                        cx.listener(|v, e: &MouseDownEvent, w, cx| v.open_space(e.position, w, cx)),
                    )
                })
            },
        );
        if let Some(total) = self.vaults.totals.get(&(tag, view.id.clone())) {
            let unit = if total.items == 1 { "item" } else { "items" };
            footer = footer.child(
                text(
                    format!("{} {unit} · {}", total.items, pretty(total.size)),
                    12.5,
                    GRAY,
                )
                .truncate(),
            );
        }
        if self.offline {
            footer = footer.child(text("Offline", 13., ROSE));
        }
        if view.loading {
            footer = footer.child(spinner("loading-vault", 15., SAND));
        } else if view.error {
            footer = footer.child(button(
                "retry",
                "radar",
                "Try again",
                RAISED,
                cx,
                |v, _, cx| v.load_vault(cx),
            ));
        } else if page.is_some_and(|p| p.more) {
            footer = footer
                .child(text("Showing 200 matches. Narrow your search.", 12., SAND).truncate());
        }
        body.child(footer)
    }
}

fn progress(done: u64, size: u64) -> f32 {
    done.min(size) as f32 / size.max(1) as f32
}
fn safe_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    name.trim() == name
        && files::safe_name(name)
        && !matches!(
            stem.as_str(),
            "COM¹" | "COM²" | "COM³" | "LPT¹" | "LPT²" | "LPT³"
        )
}
fn vault_dir(name: &str) -> String {
    let name = room::clean_name(name, "Vault")
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    if safe_name(&name) {
        name
    } else {
        "Vault".into()
    }
}
fn linked(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
fn download_folder(name: &str) -> anyhow::Result<PathBuf> {
    let dirs =
        directories::UserDirs::new().ok_or_else(|| anyhow::anyhow!("Can’t find Downloads."))?;
    let mut dir = dirs
        .download_dir()
        .ok_or_else(|| anyhow::anyhow!("Can’t find Downloads."))?
        .to_owned();
    for part in ["Sandio", &vault_dir(name)] {
        dir.push(part);
        if let Ok(meta) = dir.symlink_metadata() {
            anyhow::ensure!(
                meta.is_dir() && !linked(&meta),
                "Choose a regular folder in Downloads."
            );
        }
    }
    Ok(dir)
}
struct Addition {
    id: String,
    parent: Option<String>,
    name: String,
    path: Option<PathBuf>,
    size: u64,
}
fn collect_paths(
    paths: Vec<PathBuf>,
    parent: Option<String>,
    depth: usize,
    free: usize,
) -> (Vec<Addition>, bool) {
    let mut list = Vec::new();
    let mut skipped = paths.len() > free;
    let mut todo: Vec<_> = paths
        .into_iter()
        .take(free)
        .map(|p| (p, parent.clone(), depth))
        .collect();
    while let Some((path, parent, depth)) = todo.pop() {
        let Some(name) = path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|n| safe_name(n))
        else {
            skipped = true;
            continue;
        };
        let Ok(meta) = path.symlink_metadata() else {
            skipped = true;
            continue;
        };
        if linked(&meta)
            || path.to_str().is_none()
            || depth > 32
            || (!meta.is_dir()
                && (!meta.is_file() || !(1..=attachment::VAULT_LIMIT).contains(&meta.len())))
        {
            skipped = true;
            continue;
        }
        let Some(id) = log::random_id() else {
            skipped = true;
            break;
        };
        if meta.is_dir() {
            let Ok(entries) = path.read_dir() else {
                skipped = true;
                continue;
            };
            for entry in entries {
                if list.len() + todo.len() + 1 >= free {
                    skipped = true;
                    break;
                }
                if let Ok(child) = entry {
                    todo.push((child.path(), Some(id.clone()), depth + 1))
                } else {
                    skipped = true
                }
            }
        }
        list.push(Addition {
            id,
            parent,
            name: name.to_owned(),
            path: meta.is_file().then_some(path),
            size: meta.len(),
        });
    }
    (list, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use std::fs;

    #[test]
    fn safe_download_components() {
        assert_eq!(vault_dir("Shared pictures"), "Shared pictures");
        for name in [
            "CON.txt",
            "LPT²",
            "CONOUT$",
            "..",
            "a.",
            "a ",
            "a:b",
            "../x",
            r"x\y",
            "x\u{202e}y",
            "",
        ] {
            assert!(!safe_name(name));
            let dir = vault_dir(name);
            assert!(safe_name(&dir));
            assert_eq!(Path::new(&dir).components().count(), 1);
        }
        assert!(!safe_name(&"é".repeat(106)));
    }

    #[test]
    fn nested_drop_keeps_parents_and_limits() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().join("top");
        let sub = top.join("inside");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("keep.txt"), "hello").unwrap();
        fs::write(top.join("empty.txt"), "").unwrap();
        let (items, skipped) = collect_paths(vec![top.clone()], Some("root".into()), 0, CAPACITY);
        assert!(skipped);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].parent.as_deref(), Some("root"));
        assert_eq!(items[1].parent.as_ref(), Some(&items[0].id));
        assert_eq!(items[2].parent.as_ref(), Some(&items[1].id));
        assert_eq!(items[2].size, 5);
        assert_eq!(items[2].path.as_ref(), Some(&sub.join("keep.txt")));
        let (items, skipped) = collect_paths(vec![top.clone()], None, 0, 1);
        assert!(skipped && items.len() == 1);
        assert!(collect_paths(vec![top], None, 33, 10).0.is_empty());
    }

    #[test]
    fn remove_only_own_or_lower_ranked() {
        assert!(may_remove(1, true, 1));
        assert!(!may_remove(1, false, 0));
        assert!(may_remove(2, false, 0));
        assert!(may_remove(2, false, 1));
        assert!(!may_remove(2, false, 2));
        assert!(!may_remove(3, false, 4));
    }

    #[test]
    fn pages_stop_at_capacity_and_reject_bad_sizes() {
        let mut item: Item = serde_json::from_value(json!({
            "id":"11".repeat(16),"vault":"a","name":"notes","kind":"file","author":"22".repeat(32),
            "by":"Jo","ts":1,"hash":"33".repeat(32),"size":1
        }))
        .unwrap();
        assert!(valid_item(&item, "a"));
        assert!(!valid_item(&item, "b"));
        item.size = u64::MAX;
        assert!(!valid_item(&item, "a"));
        item.size = 1;
        let mut page = Page::default();
        append(
            &mut page,
            Page {
                items: vec![item.clone(); CAPACITY - 1],
                next: Some("more".into()),
                ..Page::default()
            },
        );
        assert_eq!(page.next.as_deref(), Some("more"));
        append(
            &mut page,
            Page {
                items: vec![item; 2],
                next: Some("end".into()),
                ..Page::default()
            },
        );
        assert_eq!(page.items.len(), CAPACITY);
        assert_eq!(page.next, None);
        assert_eq!(progress(100, 0), 0.);
        assert_eq!(progress(u64::MAX, 2), 1.);
    }
}
