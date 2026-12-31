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
                self.reset_requests();
                self.retry_posts(cx);
                if let Some(keys) = &self.config.relays {
                    self.command(self.mesh.network(true, keys.clone()), cx);
                }
            }
            Event::Offline(_) => {
                self.offline = true;
                self.dht = false;
            }
            Event::Net(net) => self.dht = net.dht,
            Event::Room(info) => {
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
                let active = self.mesh.tag() == Some(tag);
                let open = info.state == "open";
                let invalid = replaced || !open;
                if active
                    && (invalid
                        || self
                            .channel
                            .as_ref()
                            .is_some_and(|(_, id)| !info.channels.iter().any(|c| c.id == *id)))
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
                if active {
                    if open && self.channel.is_none() {
                        self.first_text(w, cx);
                    }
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
    pub(super) fn community(&self) -> Option<&peer::Community> {
        self.rooms.get(&self.config.room()?.tag())
    }
    pub(super) fn open(&self) -> Option<&peer::Community> {
        self.community().filter(|r| r.state == "open")
    }
    pub(super) fn level(&self) -> u8 {
        self.open().and_then(|r| r.role.as_deref()).map_or(0, rank)
    }
    pub(super) fn can_post(&self, (tag, id): &(Tag, String)) -> bool {
        self.mesh.tag() == Some(*tag)
            && self.level() > 0
            && self.open().is_some_and(|r| {
                r.channels
                    .iter()
                    .any(|c| c.id == *id && c.kind == "text" && (!c.locked || self.level() >= 2))
            })
    }
    pub(super) fn writable(&self) -> bool {
        self.channel.as_ref().is_some_and(|key| self.can_post(key))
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
        self.channel = self.config.room().map(NetworkRoom::tag).zip(id);
        let draft = self.channel.as_ref().and_then(|key| {
            let feed = self.feeds.entry(key.clone()).or_default();
            feed.unread = false;
            feed.draft.take()
        });
        (self.composer, self.attachment) =
            draft.unwrap_or_else(|| (input::new(cx, "Message this channel", ""), None));
        self.scroll = ScrollHandle::new();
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
        let channels = &self.open()?.channels;
        let desired = if self.joined {
            self.voice.as_ref()
        } else if let Some((caller, _)) = self.incoming {
            Some(self.voices.get(&caller)?)
        } else {
            None
        };
        channels.iter().find(|c| {
            c.kind == "voice"
                && desired.is_none_or(|id| c.id == *id)
                && (!c.locked || self.level() >= 2)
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
        if self.joined && self.voice.as_ref() != Some(&id) {
            self.cancel_calls();
        }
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
    pub(super) fn connection(&self) -> &'static str {
        for kind in ["relay", "direct", "lan"] {
            if self.members.values().any(|m| m.ip == kind) {
                return route(kind);
            }
        }
        if self.offline {
            "Offline"
        } else if self.dht {
            "Online"
        } else {
            "Finding peers"
        }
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
