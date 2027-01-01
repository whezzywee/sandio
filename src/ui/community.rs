use super::*;
use peer::Event;

pub(super) fn peer_id(key: &str) -> Option<PeerId> {
    peer::decode(key).ok().map(|k| crate::mesh::peer_id(&k))
}

pub(super) fn rank(role: &str) -> u8 {
    match role {
        "owner" => 4,
        "admin" => 3,
        "moderator" => 2,
        "member" => 1,
        _ => 0,
    }
}

pub(super) fn route(s: &str) -> &'static str {
    match s {
        "lan" => "LAN",
        "direct" => "Direct",
        "relay" => "Relayed",
        _ => "Connecting",
    }
}

impl Room {
    pub(super) fn listen(mesh: &Mesh, w: &mut Window, cx: &mut Cx) {
        let mut rx = mesh.peer_events();
        cx.spawn_in(w, async move |this, cx| {
            loop {
                while let Ok(event) = rx.recv().await {
                    if this
                        .update_in(cx, |v, w, cx| {
                            v.peer_event(event, w, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let Ok(next) = this.update_in(cx, |v, w, cx| {
                    let next = v.mesh.peer_events();
                    if crate::trust::signed_out(&v.mesh.dir) {
                        v.signed_out(cx);
                        return next;
                    }
                    v.reset_requests();
                    v.mesh.set_room(None);
                    v.switch(w, cx);
                    cx.notify();
                    next
                }) else {
                    return;
                };
                rx = next;
            }
        })
        .detach();
    }

    fn reset_requests(&mut self) {
        self.changes.clear();
        for f in self.feeds.values_mut() {
            f.loading = None;
            for line in &mut f.lines {
                if let Some(send) = &mut line.delivery {
                    send.attempts = 0;
                    send.request = None;
                    send.at = Instant::now();
                }
            }
        }
    }

    fn peer_event(&mut self, event: Event, w: &mut Window, cx: &mut Cx) {
        match event {
            Event::Ready(_) => {
                self.offline = false;
                if self.apart() {
                    self.command(self.mesh.view_room(self.tag()), cx);
                }
                self.reset_requests();
                self.retry_posts(cx);
                if let Some(keys) = &self.config.relays {
                    self.command(self.mesh.network(true, keys.clone()), cx);
                }
            }
            Event::Offline(_) => {
                self.jobs.clear();
                self.vault_offline();
                self.linking = None;
                self.offline = true;
                self.dht = false;
            }
            Event::Net(net) => self.dht = net.dht,
            Event::Room(mut info) => {
                let Ok(tag) = peer::decode(&info.room) else {
                    return;
                };
                let Some(saved) = self.config.rooms.iter_mut().find(|r| r.tag() == tag) else {
                    return;
                };
                if let Some(room) = self.mesh.saved_room(tag) {
                    *saved = room;
                }
                let replaced = self
                    .rooms
                    .get(&tag)
                    .is_some_and(|r| r.key.is_some() && r.key != info.key);
                for m in &mut info.members {
                    self.real.insert(m.key.clone(), m.name.clone());
                    if let Some(name) = self.config.names.get(&m.key) {
                        m.name = name.clone()
                    }
                }
                let shown = self.tag() == Some(tag);
                let live = self.mesh.tag() == Some(tag);
                let open = info.state == "open";
                let invalid = replaced || !open;
                if shown
                    && (invalid
                        || self
                            .channel
                            .as_ref()
                            .is_some_and(|(_, id)| !info.channels.iter().any(|c| c.id == *id))
                        || self
                            .vault
                            .as_ref()
                            .is_some_and(|v| !info.channels.iter().any(|c| c.id == v.id)))
                {
                    self.select_text(None, w, cx);
                    self.modal = None;
                }
                self.feeds.retain(|(t, id), _| {
                    *t != tag
                        || (!invalid
                            && info
                                .channels
                                .iter()
                                .any(|c| c.id == *id && c.kind == "text"))
                });
                self.rooms.insert(tag, info);
                if shown {
                    self.recall_faces(cx)
                }
                if shown && open && self.channel.is_none() && self.vault.is_none() {
                    self.first_text(w, cx);
                }
                if live {
                    self.relabel();
                    if self.joined && self.voice_choice().is_none() {
                        self.toggle_voice(w, cx);
                    }
                    self.refresh_media();
                }
            }
            Event::Messages(m) => self.messages_event(None, m),
            Event::History(n, m) => self.messages_event(Some(n), m),
            Event::Reply(n, result) => self.reply(n, result.is_ok()),
            Event::Voice(id, channel, _) => {
                if let Some(channel) = channel {
                    self.voices.insert(id, channel);
                } else {
                    self.voices.remove(&id);
                }
                self.sync_positions();
            }
            Event::Linked => {}
            Event::Pair(p) => self.pair_event(p, w, cx),
            Event::Owner(name) => {
                self.config.name = name.clone();
                self.mesh.set_name(name);
                self.save(cx)
            }
            Event::Rooms(rooms) => self.follow_rooms(rooms, w, cx),
            Event::Profile(p) => {
                // The newest change wins. This PC may have a newer one by now.
                if p.changed > self.config.profile.changed {
                    self.adopt(p, cx)
                }
            }
            Event::Unlinked => self.signed_out(cx),
            Event::Online(tag, keys) => {
                if self.apart() && self.tag() == Some(tag) {
                    self.here = keys.iter().filter_map(|k| peer_id(k)).collect()
                }
            }
            Event::Look(tag, look) => self.look_event(tag, look, cx),
            Event::Emojis(tag, list) => self.emoji_event(tag, list, cx),
            Event::Extras(tag, e) => {
                let e = roles::Extras::read(e, self.extras.get(&tag));
                self.extras.insert(tag, e);
            }
            Event::Vault(tag, news) => self.vault_event(tag, news, cx),
            Event::Job(tag, job) => self.vault_job(tag, job, cx),
            Event::Sources(tag, files) => self.vault_sources(tag, files),
            // The generation-checked link stream already carries routes and notifications.
            Event::Route(..) | Event::Note(_) => {}
        }
    }

    pub(super) fn command(&mut self, result: anyhow::Result<u64>, cx: &mut Cx) -> bool {
        if let Err(e) = result {
            self.notify(e.to_string(), cx);
            false
        } else {
            true
        }
    }
    /// The room on screen. A call may be going on in another one, see apart().
    pub(super) fn tag(&self) -> Option<Tag> {
        self.config.room().map(NetworkRoom::tag)
    }
    pub(super) fn community(&self) -> Option<&peer::Community> {
        self.rooms.get(&self.tag()?)
    }
    /// The room that has the live links: calls, streams and files run there.
    pub(super) fn live_room(&self) -> Option<&peer::Community> {
        self.rooms
            .get(&self.mesh.tag()?)
            .filter(|r| r.state == "open")
    }
    /// Reading one room while a call goes on in another.
    pub(super) fn apart(&self) -> bool {
        let live = self.mesh.tag();
        live.is_some() && self.config.room().is_some() && live != self.tag()
    }
    pub(super) fn busy(&self) -> bool {
        self.joined || self.live.is_some() || self.watch.is_some() || !self.transfers.is_empty()
    }
    /// Back to the room the call is in.
    pub(super) fn return_to_call(&mut self, w: &mut Window, cx: &mut Cx) {
        if !self.apart() {
            return;
        }
        let live = self.mesh.tag();
        let Some(i) = self.config.rooms.iter().position(|r| Some(r.tag()) == live) else {
            return;
        };
        self.config.active = i;
        self.switch(w, cx)
    }
    /// Everything this PC kept in memory or in its picture folder for a room it left.
    pub(super) fn forget(&mut self, tag: Tag) {
        self.rooms.remove(&tag);
        self.room_looks.remove(&tag);
        self.look_turns.remove(&tag);
        self.room_emojis.remove(&tag);
        self.emoji_turns.remove(&tag);
        self.extras.remove(&tag);
        self.feeds.retain(|(t, _), _| *t != tag);
        self.jobs.retain(|(t, _), _| *t != tag);
        self.vaults.forget(tag);
        self.shelf.leave(tag);
    }
    fn follow_rooms(&mut self, rooms: Vec<NetworkRoom>, w: &mut Window, cx: &mut Cx) {
        let shown = self.tag();
        let mut gone = vec![];
        let known = |tag: &Tag| rooms.iter().any(|r| r.tag() == *tag);
        for room in &self.config.rooms {
            if !known(&room.tag()) {
                gone.push(room.tag())
            }
        }
        let lost = self.mesh.tag().is_some_and(|tag| !known(&tag));
        self.config.active = rooms
            .iter()
            .position(|r| Some(r.tag()) == shown)
            .unwrap_or(0);
        self.config.rooms = rooms;
        for tag in gone {
            self.forget(tag)
        }
        if lost || self.tag() != shown {
            self.switch(w, cx)
        }
    }
    pub(super) fn open(&self) -> Option<&peer::Community> {
        self.community().filter(|r| r.state == "open")
    }
    pub(super) fn level(&self) -> u8 {
        self.open().and_then(|r| r.role.as_deref()).map_or(0, rank)
    }
    pub(super) fn can_post(&self, (tag, id): &(Tag, String)) -> bool {
        let Some(room) = self.rooms.get(tag).filter(|r| r.state == "open") else {
            return false;
        };
        let level = room.role.as_deref().map_or(0, rank);
        level > 0
            && room.writes.is_none()
            && room
                .channels
                .iter()
                .any(|c| c.id == *id && c.kind == "text" && (!c.locked || level >= 2))
    }
    pub(super) fn writable(&self) -> bool {
        self.channel.as_ref().is_some_and(|key| self.can_post(key))
    }
    /// Which of the sender's connections may have this file. Their own phone counts too.
    pub(super) fn holders(&self, line: &Message) -> Vec<PeerId> {
        let Some(room) = self.community().filter(|_| !self.apart()) else {
            return vec![];
        };
        let author = room.members.iter().find(|m| m.key == line.data.author);
        author
            .into_iter()
            .flat_map(|m| m.keys())
            .filter_map(|k| peer_id(k))
            .filter(|id| self.members.contains_key(id))
            .collect()
    }
    /// The person and the name of the device, when this is not a person's PC.
    pub(super) fn other_device(&self, id: PeerId) -> Option<(&peer::Member, &str)> {
        let member = self.by_id(id)?;
        let device = member
            .devices
            .iter()
            .find(|d| peer_id(&d.key) == Some(id))?;
        Some((member, &device.name))
    }
    pub(super) fn mine(&self, id: PeerId) -> bool {
        self.by_id(id).is_some_and(|m| m.key == self.mesh.person())
    }
    /// This PC and everyone else who has the room open, however many devices they use.
    pub(super) fn online(&self) -> usize {
        if self.apart() {
            let me = self.mesh.person();
            let others = self.open().into_iter().flat_map(|r| &r.members);
            return 1 + others.filter(|m| m.key != me && self.reachable(m)).count();
        }
        1 + self.people(self.members.keys().filter(|id| !self.mine(**id)))
    }
    /// Some networks only let a device call out. Whoever comes online there later is found only
    /// by looking again, so this goes on while anyone is missing.
    pub(super) fn seek(&mut self) {
        if self.sought.elapsed() < Duration::from_secs(60) {
            return;
        }
        self.sought = Instant::now();
        let me = self.mesh.person();
        let others = self.open().into_iter().flat_map(|r| &r.members);
        if others
            .filter(|m| m.key != me)
            .any(|m| !self.members.keys().any(|id| m.keys().any(|k| peer_id(k) == Some(*id))))
        {
            let _ = self.mesh.search();
        }
    }
    /// How many people these connections belong to.
    pub(super) fn people<'a>(&self, ids: impl Iterator<Item = &'a PeerId>) -> usize {
        let of = |id: PeerId| self.by_id(id).and_then(|m| peer_id(&m.key)).unwrap_or(id);
        ids.map(|id| of(*id)).collect::<HashSet<_>>().len()
    }
    /// The same person's other connections.
    pub(super) fn siblings(&self, id: PeerId) -> Vec<PeerId> {
        let keys = self.by_id(id).into_iter().flat_map(|m| m.keys());
        keys.filter_map(|k| peer_id(k))
            .filter(|other| *other != id && self.members.contains_key(other))
            .collect()
    }
    /// Nobody rings their own phone, or someone who already answered on another device.
    pub(super) fn callable(&self, m: &Member) -> bool {
        !m.voice && !self.mine(m.id) && !self.siblings(m.id).iter().any(|id| self.members[id].voice)
    }
    /// One device answered, so the same person's others stop ringing.
    pub(super) fn answered(&mut self, id: PeerId) {
        self.outgoing.remove(&id);
        for other in self.siblings(id) {
            if self.outgoing.remove(&other) {
                self.mesh.call_signal(other, CallSignal::Cancel);
            }
        }
    }
    /// A phone next to its person's PC needs no row of its own until it is used for voice.
    pub(super) fn beside_pc(&self, id: PeerId) -> bool {
        let quiet = self.members.get(&id).is_some_and(|m| !m.voice);
        quiet
            && (self.mine(id)
                || self.other_device(id).is_some_and(|(m, _)| {
                    peer_id(&m.key).is_some_and(|id| self.members.contains_key(&id))
                }))
    }
    /// Names come over the link, but which device it is comes from the log.
    pub(super) fn relabel(&mut self) {
        let names: Vec<_> = self
            .members
            .keys()
            .filter_map(|&id| {
                if let Some((m, device)) = self.other_device(id) {
                    return Some((id, format!("{} ({device})", m.name)));
                }
                if let Some(m) = self.by_id(id)
                    && let Some(name) = self.config.names.get(&m.key).or(self.real.get(&m.key))
                {
                    return Some((id, name.clone()));
                }
                // On a PC that signed in from a phone, that phone.
                self.mine(id)
                    .then(|| (id, format!("{} (other device)", self.config.name)))
            })
            .collect();
        for (id, name) in names {
            if let Some(m) = self.members.get_mut(&id) {
                m.name = name;
            }
        }
    }
    pub(super) fn text_channel(&self) -> Option<&peer::Channel> {
        let (_, id) = self.channel.as_ref()?;
        self.open()?.channels.iter().find(|c| c.id == *id)
    }
    pub(super) fn first_text(&mut self, w: &mut Window, cx: &mut Cx) {
        let id = self
            .open()
            .and_then(|r| r.channels.iter().find(|c| c.kind == "text"))
            .map(|c| c.id.clone());
        self.select_text(id, w, cx)
    }
    pub(super) fn select_text(&mut self, id: Option<String>, w: &mut Window, cx: &mut Cx) {
        self.stop_media(cx);
        if let Some(old) = self.channel.take()
            && let Some(feed) = self.feeds.get_mut(&old)
        {
            feed.draft = Some((self.composer.clone(), self.attachment.take()));
            feed.trim();
        }
        self.attachment = None;
        self.leave_vault(cx);
        self.channel = self.tag().zip(id);
        let draft = self.channel.as_ref().and_then(|key| {
            let feed = self.feeds.entry(key.clone()).or_default();
            feed.unread = false;
            feed.draft.take()
        });
        (self.composer, self.attachment) =
            draft.unwrap_or_else(|| (input::new(cx, "Message this channel", ""), None));
        self.scroll = ScrollHandle::new();
        self.away = false;
        self.scroll.scroll_to_bottom();
        if self.modal.is_none() && !self.on_stage() {
            self.composer.focus_handle(cx).focus(w, cx)
        }
    }
    pub(super) fn same_voice(&self, id: PeerId) -> bool {
        self.voices
            .get(&id)
            .is_some_and(|v| self.voice_choice().is_some_and(|c| c.id == *v))
    }
    pub(super) fn voice_choice(&self) -> Option<&peer::Channel> {
        let room = if self.joined || self.incoming.is_some() {
            self.live_room()?
        } else {
            self.open()?
        };
        let level = room.role.as_deref().map_or(0, rank);
        let channels = &room.channels;
        let desired = if self.joined {
            self.voice.as_ref()
        } else if let Some((caller, _)) = self.incoming {
            Some(self.voices.get(&caller)?)
        } else {
            None
        };
        channels.iter().find(|c| {
            c.kind == "voice" && desired.is_none_or(|id| c.id == *id) && (!c.locked || level >= 2)
        })
    }
    pub(super) fn join_voice(&mut self, id: String, w: &mut Window, cx: &mut Cx) {
        if !self.open().is_some_and(|r| {
            r.channels
                .iter()
                .any(|c| c.id == id && c.kind == "voice" && (!c.locked || self.level() >= 2))
        }) {
            return;
        }
        // Like on any phone: answering somewhere else ends the first call.
        if self.apart() {
            self.attach(cx);
        }
        if self.joined
            && let Some(old) = self.voice.clone().filter(|v| *v != id)
        {
            self.cancel_calls();
            self.clear_voice_status(&old)
        }
        // Left behind by someone whose PC went away in the middle of it.
        self.clear_voice_status(&id);
        self.incoming = None;
        self.collapsed = false;
        self.viewing = false;
        self.expanded = false;
        self.joined = true;
        self.voice = Some(id);
        self.call_since = Some(Instant::now());
        self.mesh.voice_channel(self.voice.clone());
        self.sync_positions();
        self.close(w, cx)
    }
    pub(super) fn save_relays(&mut self, w: &mut Window, cx: &mut Cx) {
        let keys: Vec<_> = self
            .relays
            .read(cx)
            .content
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|k| !k.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        if keys.len() > 256 || keys.iter().any(|k| peer::decode::<32>(k).is_err()) {
            self.notify("Use 64 hexadecimal characters per relay key.", cx);
            return;
        }
        if self.command(self.mesh.network(true, keys.clone()), cx) {
            self.config.relays = (!keys.is_empty()).then_some(keys);
            self.save(cx);
            self.close(w, cx);
        }
    }
}
