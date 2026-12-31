use super::*;
use crate::attachment::Local;

pub(super) struct Message {
    pub data: peer::Message,
    pub author: Option<PeerId>,
    pub seq: usize,
    pub media: Option<chat_media::Card>,
    pub delivery: Option<Delivery>,
}

pub(super) struct Delivery {
    pub request: Option<u64>,
    pub attempts: u8,
    pub at: Instant,
}

#[derive(Default)]
pub(super) struct Feed {
    pub lines: Vec<Message>,
    pub unread: bool,
    pub more: bool,
    pub loading: Option<u64>,
    pub draft: Option<(Entity<TextInput>, Option<PathBuf>)>,
    pub files: BTreeMap<String, Arc<Local>>,
    tail: Vec<String>,
    loaded: bool,
}

pub(super) fn random_id() -> Option<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(peer::hex(&bytes))
}

impl Feed {
    /// The first page is here, even when it is empty.
    pub fn ready(&self) -> bool {
        self.loaded
    }
    fn merge(
        &mut self,
        page: peer::Messages,
        older: bool,
        me: &str,
        seq: &mut usize,
        mut shelf: Option<(Tag, &mut shelf::Shelf)>,
    ) -> usize {
        let mut incoming = BTreeMap::new();
        for m in page.items {
            if peer::decode::<16>(&m.id).is_err()
                || peer::decode::<32>(&m.author).is_err()
                || m.body.len() > 8192
                || m.name.chars().count() > 32
            {
                continue;
            }
            incoming.insert(m.id.clone(), m);
        }
        let mut seen = HashSet::new();
        let order: Vec<_> = page
            .order
            .into_iter()
            .filter(|id| seen.insert(id.clone()))
            .collect();
        let mut news = 0;
        let mut previous = BTreeMap::new();
        let mut rest = Vec::new();
        let mut pending = Vec::new();
        for line in self.lines.drain(..) {
            if seen.contains(&line.data.id) {
                previous.insert(line.data.id.clone(), line);
            } else if line.delivery.is_some() {
                pending.push(line);
            } else {
                rest.push(line);
            }
        }
        let mut rows = Vec::new();
        for id in &order {
            let old = previous.remove(id);
            let Some(mut data) = incoming.remove(id) else {
                if let Some(line) = old {
                    rows.push(line);
                }
                continue;
            };
            let own = data.author == me;
            if !older && self.loaded && !own && !data.deleted && !self.tail.contains(id) {
                news += 1;
            }
            let author = if own { None } else { peer_id(&data.author) };
            if !own || data.deleted || data.media.is_none() {
                self.files.remove(id);
            }
            if data.deleted {
                if let Some((tag, shelf)) = &mut shelf {
                    shelf.forget(*tag, id)
                }
                data.body.clear();
                data.media = None;
            }
            let media = data.media.take().map(|info| {
                if own
                    && !self.files.contains_key(id)
                    && let Some((tag, shelf)) = &shelf
                    && let Some(file) = shelf.find(*tag, id, &info)
                {
                    self.files.insert(id.clone(), file);
                }
                let local = self.files.get(id).filter(|f| f.info.id == info.id).cloned();
                chat_media::Card::new(info, local)
            });
            let number = old.map(|m| m.seq).unwrap_or_else(|| {
                *seq += 1;
                *seq
            });
            rows.push(Message {
                data,
                author,
                seq: number,
                media,
                delivery: None,
            });
        }
        if older {
            self.more = page.more;
            rows.extend(rest);
        } else {
            // Retain a contiguous prefix when the moving tail rolls past it.
            let overlap = self.tail.iter().position(|id| seen.contains(id));
            if !page.more || overlap.is_none() {
                rest.clear();
                self.more = page.more;
            } else if let Some(first) = overlap {
                rest.retain(|m| !self.tail[first..].contains(&m.data.id));
            }
            self.tail = order;
            self.loaded = true;
            rest.append(&mut rows);
            rows = rest;
        }
        rows.extend(pending);
        self.lines = rows;
        news
    }

    pub fn published(&self) -> impl Iterator<Item = &Arc<Local>> {
        self.files
            .iter()
            .filter(|(id, _)| {
                !self
                    .lines
                    .iter()
                    .any(|l| l.delivery.is_some() && l.data.id == **id)
            })
            .map(|(_, f)| f)
    }

    pub fn trim(&mut self) {
        let before = self.lines.len();
        self.lines
            .retain(|m| m.delivery.is_some() || self.tail.contains(&m.data.id));
        self.more |= self.lines.len() < before;
        self.loading = None;
    }
}

impl Room {
    pub(super) fn feed(&self) -> Option<&Feed> {
        self.feeds.get(self.channel.as_ref()?)
    }
    pub(super) fn lines(&self) -> &[Message] {
        self.feed().map_or(&[], |f| &f.lines)
    }
    pub(super) fn refresh_media(&self) {
        let live = self.mesh.tag();
        if let Some(room) = self.config.rooms.iter().find(|r| Some(r.tag()) == live) {
            let tag = room.tag();
            let open = self.rooms.get(&tag).is_some_and(|r| r.state == "open");
            self.mesh.publish_media(
                room,
                self.feeds
                    .iter()
                    .filter(|((t, _), _)| *t == tag && open)
                    .flat_map(|(_, feed)| feed.published()),
            );
        }
    }
    pub(super) fn messages_event(&mut self, n: Option<u64>, page: peer::Messages) {
        let Ok(tag) = peer::decode(&page.room) else {
            return;
        };
        if (self.mesh.tag() != Some(tag) && self.tag() != Some(tag))
            || !self.rooms.get(&tag).is_some_and(|r| {
                r.channels
                    .iter()
                    .any(|c| c.kind == "text" && c.id == page.channel)
            })
        {
            return;
        }
        let key = (tag, page.channel.clone());
        let active = self.channel.as_ref() == Some(&key);
        let stage = self.on_stage() && !self.side_chat;
        let feed = self.feeds.entry(key).or_default();
        if n.is_some() && n != feed.loading {
            return;
        }
        let first = !feed.loaded;
        let before = feed.lines.len();
        if n.is_some() {
            feed.loading = None;
        }
        let count = feed.merge(
            page,
            n.is_some(),
            &self.mesh.person(),
            &mut self.seq,
            Some((tag, &mut self.shelf)),
        );
        if !active {
            feed.unread |= count > 0;
            feed.trim();
        } else if n.is_some() {
            self.scroll
                .scroll_to_top_of_item(feed.lines.len().saturating_sub(before));
        } else {
            if stage {
                self.unread += count;
                feed.unread |= count > 0;
            }
            if first || self.scroll.max_offset().y + self.scroll.offset().y < px(64.) {
                self.scroll.scroll_to_bottom();
                if feed.lines.len() > 350 {
                    feed.trim();
                }
            }
        }
        self.refresh_media();
    }
    pub(super) fn older(&mut self, cx: &mut Cx) {
        let Some((tag, channel)) = &self.channel else {
            return;
        };
        let Some(feed) = self.feeds.get_mut(&(*tag, channel.clone())) else {
            return;
        };
        if !feed.more || feed.loading.is_some() {
            return;
        }
        let Some(cursor) = feed.lines.iter().find(|m| m.delivery.is_none()) else {
            return;
        };
        match self.mesh.history(*tag, channel, Some(&cursor.data.id), 50) {
            Ok(n) => feed.loading = Some(n),
            Err(e) => self.notify(e.to_string(), cx),
        }
        cx.notify();
    }

    pub(super) fn enqueue(
        &mut self,
        key: (Tag, String),
        body: String,
        file: Option<Arc<Local>>,
        cx: &mut Cx,
    ) -> bool {
        if !self.can_post(&key) || body.len() > 8192 || body.contains('\0') {
            self.notify("This message can’t be sent here.", cx);
            return false;
        }
        let Some(id) = random_id() else {
            self.notify("Couldn’t create a message ID.", cx);
            return false;
        };
        let active = self.channel.as_ref() == Some(&key);
        let tag = key.0;
        let feed = self.feeds.entry(key).or_default();
        self.seq += 1;
        let media = file.map(|file| {
            self.shelf.remember(tag, &id, &file);
            feed.files.insert(id.clone(), file.clone());
            chat_media::Card::new(file.info.clone(), Some(file))
        });
        let data = peer::Message {
            id,
            author: self.mesh.person(),
            name: self.config.name.clone(),
            body,
            ts: chrono::Local::now().timestamp_millis().max(0) as u64,
            edited: false,
            deleted: false,
            reply: None,
            media: None,
        };
        feed.lines.push(Message {
            data,
            author: None,
            seq: self.seq,
            media,
            delivery: Some(Delivery {
                request: None,
                attempts: 0,
                at: Instant::now(),
            }),
        });
        if active {
            self.scroll.scroll_to_bottom();
        }
        self.retry_posts(cx);
        true
    }

    pub(super) fn retry_posts(&mut self, cx: &mut Cx) {
        let now = Instant::now();
        for ((tag, channel), feed) in &mut self.feeds {
            for m in &mut feed.lines {
                let Some(send) = &mut m.delivery else {
                    continue;
                };
                if send.at > now || send.attempts >= 3 {
                    continue;
                }
                send.request = self
                    .mesh
                    .post_message(
                        *tag,
                        channel,
                        &m.data.id,
                        &m.data.body,
                        m.media.as_ref().map(|c| &c.post.info),
                        None,
                    )
                    .ok();
                send.attempts += 1;
                send.at = now + Duration::from_secs(if send.request.is_some() { 32 } else { 3 });
                cx.notify();
            }
        }
    }

    pub(super) fn retry_one(&mut self, seq: usize, cx: &mut Cx) {
        if let Some(key) = &self.channel
            && self.can_post(key)
            && let Some(feed) = self.feeds.get_mut(key)
            && let Some(send) = feed
                .lines
                .iter_mut()
                .find(|m| m.seq == seq)
                .and_then(|m| m.delivery.as_mut())
        {
            send.attempts = 0;
            send.at = Instant::now();
            self.retry_posts(cx);
        }
    }

    pub(super) fn reply(&mut self, n: u64, ok: bool) {
        for feed in self.feeds.values_mut() {
            if feed.loading == Some(n) {
                feed.loading = None;
            }
            if let Some(line) = feed
                .lines
                .iter_mut()
                .find(|l| l.delivery.as_ref().is_some_and(|s| s.request == Some(n)))
            {
                if ok {
                    line.delivery = None;
                } else if let Some(send) = &mut line.delivery {
                    send.request = None;
                    send.at = Instant::now() + Duration::from_secs(2);
                }
                break;
            }
        }
        if let Some((seq, edit)) = self.changes.remove(&n)
            && ok
        {
            for feed in self.feeds.values_mut() {
                if let Some(m) = feed.lines.iter_mut().find(|m| m.seq == seq) {
                    if let Some(body) = edit {
                        if !m.data.deleted {
                            m.data.body = body;
                            m.data.edited = true;
                        }
                    } else {
                        m.data.deleted = true;
                        m.data.body.clear();
                        m.media = None;
                        feed.files.remove(&m.data.id);
                    }
                    break;
                }
            }
        }
        self.refresh_media();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui exports a `test` macro of its own.
    use core::prelude::v1::test;

    fn me() -> String {
        "aa".repeat(32)
    }
    fn message(n: u8, body: &str) -> peer::Message {
        peer::Message {
            id: format!("{n:032x}"),
            author: "bb".repeat(32),
            name: "Ben".into(),
            body: body.into(),
            ts: n as u64,
            edited: false,
            deleted: false,
            reply: None,
            media: None,
        }
    }
    fn page(order: std::ops::Range<u8>, items: Vec<peer::Message>, more: bool) -> peer::Messages {
        peer::Messages {
            room: String::new(),
            channel: String::new(),
            order: order.map(|n| format!("{n:032x}")).collect(),
            items,
            more,
        }
    }
    fn all(range: std::ops::Range<u8>, more: bool) -> peer::Messages {
        let items = range.clone().map(|n| message(n, "hi")).collect();
        page(range, items, more)
    }
    fn times(feed: &Feed) -> Vec<u64> {
        feed.lines.iter().map(|l| l.data.ts).collect()
    }
    fn pending(data: peer::Message, seq: usize) -> Message {
        Message {
            data,
            author: None,
            seq,
            media: None,
            delivery: Some(Delivery {
                request: Some(1),
                attempts: 1,
                at: Instant::now(),
            }),
        }
    }

    #[test]
    fn tail_updates_and_older_pages_stay_in_order() {
        let (mut feed, mut seq) = (Feed::default(), 0);
        assert_eq!(
            feed.merge(all(10..20, true), false, &me(), &mut seq, None),
            0
        );
        assert_eq!(feed.merge(all(5..10, true), true, &me(), &mut seq, None), 0);
        assert!(feed.more);
        // The tail moves on by two and only carries what changed.
        let next = page(12..22, vec![message(20, "new"), message(21, "new")], true);
        assert_eq!(feed.merge(next, false, &me(), &mut seq, None), 2);
        assert_eq!(times(&feed), (5..22).collect::<Vec<_>>());
        let seqs: HashSet<_> = feed.lines.iter().map(|l| l.seq).collect();
        assert_eq!(seqs.len(), feed.lines.len());
        // Reaching the start turns the button off.
        feed.merge(all(1..5, false), true, &me(), &mut seq, None);
        assert!(!feed.more);
        assert_eq!(times(&feed), (1..22).collect::<Vec<_>>());
        feed.trim();
        assert_eq!(times(&feed), (12..22).collect::<Vec<_>>());
        assert!(feed.more);
    }

    #[test]
    fn a_gap_drops_lines_that_no_longer_touch_the_tail() {
        let (mut feed, mut seq) = (Feed::default(), 0);
        feed.merge(all(1..5, false), false, &me(), &mut seq, None);
        feed.merge(all(50..60, true), false, &me(), &mut seq, None);
        assert_eq!(times(&feed), (50..60).collect::<Vec<_>>());
        assert!(feed.more);
    }

    #[test]
    fn a_sent_line_becomes_its_log_entry_once() {
        let (mut feed, mut seq) = (Feed::default(), 7);
        feed.merge(all(1..3, false), false, &me(), &mut seq, None);
        let mut mine = message(9, "mine");
        mine.author = me();
        let mut waiting = message(8, "waiting");
        waiting.author = me();
        feed.lines.push(pending(mine.clone(), 20));
        feed.lines.push(pending(waiting, 21));
        // Another update must not lose or reorder unsent lines.
        assert_eq!(
            feed.merge(
                page(1..4, vec![message(3, "hi")], false),
                false,
                &me(),
                &mut seq,
                None
            ),
            1
        );
        assert_eq!(times(&feed), [1, 2, 3, 9, 8]);
        let mut done = page(1..4, vec![mine], false);
        done.order.push(format!("{:032x}", 9));
        assert_eq!(feed.merge(done, false, &me(), &mut seq, None), 0);
        assert_eq!(times(&feed), [1, 2, 3, 9, 8]);
        assert!(feed.lines[3].delivery.is_none() && feed.lines[3].seq == 20);
        assert!(feed.lines[4].delivery.is_some());
    }

    #[test]
    fn edits_deletions_and_bad_records() {
        let (mut feed, mut seq) = (Feed::default(), 0);
        feed.merge(all(1..4, false), false, &me(), &mut seq, None);
        let mut edit = message(2, "changed");
        edit.edited = true;
        let mut gone = message(3, "must vanish");
        gone.deleted = true;
        assert_eq!(
            feed.merge(
                page(1..4, vec![edit, gone], false),
                false,
                &me(),
                &mut seq,
                None
            ),
            0
        );
        assert_eq!(feed.lines[1].data.body, "changed");
        assert!(feed.lines[2].data.deleted && feed.lines[2].data.body.is_empty());
        let mut bad = message(4, "x");
        bad.author = "nope".into();
        let huge = message(5, &"x".repeat(8193));
        feed.merge(
            page(1..6, vec![bad, huge], false),
            false,
            &me(),
            &mut seq,
            None,
        );
        assert_eq!(times(&feed), [1, 2, 3]);
    }
}
