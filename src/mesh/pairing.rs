use super::*;
use crate::trust::{Device, Tag};

#[derive(Clone)]
pub struct Request {
    pub check: [u8; 6],
    pub ip: String,
    pub accepted: bool,
    pub(super) key: Key,
    pub(super) generation: u64,
    decision: Sender<bool>,
}
impl Request {
    pub fn label(&self) -> String {
        numbers(self.check)
    }
}
/// The twelve digits that two people, or a person and their phone, compare.
pub fn numbers([a, b, c, d, e, f]: [u8; 6]) -> String {
    let digits = u64::from_be_bytes([0, 0, a, b, c, d, e, f]) % 1_000_000_000_000;
    format!(
        "{:04}  {:04}  {:04}",
        digits / 100000000,
        (digits / 10000) % 10000,
        digits % 10000
    )
}
struct Waiting<'a>(&'a Mesh, [u8; 6], u64);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0
            .requests
            .lock()
            .unwrap()
            .retain(|p| p.check != self.1 || p.generation != self.2);
        self.0.emit_at(self.2, Event::Devices);
    }
}

impl Mesh {
    pub fn pairing(&self) -> Option<Request> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .find(|p| p.generation == self.generation())
            .cloned()
    }
    pub fn pending_count(&self) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.generation == self.generation())
            .count()
    }
    pub fn next_request(&self, check: [u8; 6]) {
        let mut requests = self.requests.lock().unwrap();
        if let Some(i) = requests
            .iter()
            .position(|p| p.generation == self.generation() && p.check == check)
        {
            let req = requests.remove(i);
            requests.push(req)
        }
    }
    pub fn answer(&self, check: [u8; 6], yes: bool) -> Result<()> {
        let room = self.room.read().unwrap();
        let tag = room.as_ref().context("No room")?.tag();
        let mut requests = self.requests.lock().unwrap();
        let req = requests
            .iter_mut()
            .find(|p| p.check == check && p.generation == self.generation())
            .context("Request expired")?;
        ensure!(!req.accepted, "Already approved");
        if !yes {
            self.book.lock().unwrap().put(
                &self.dir,
                Device {
                    room: tag,
                    key: req.key,
                    ed25519: true,
                    name: format!("PC via {}", req.ip),
                    address: None,
                    blocked: true,
                },
            )?;
        }
        req.decision
            .try_send(yes)
            .map_err(|_| anyhow::anyhow!("Connection closed"))?;
        req.accepted = yes;
        Ok(())
    }
    pub fn devices(&self) -> Vec<Device> {
        self.tag().map_or_else(Vec::new, |tag| self.devices_in(tag))
    }
    pub fn devices_in(&self, tag: Tag) -> Vec<Device> {
        self.book.lock().unwrap().list(tag).cloned().collect()
    }
    pub fn forget_device(&self, d: &Device) -> Result<()> {
        let room = self.room.read().unwrap();
        self.book
            .lock()
            .unwrap()
            .forget(&self.dir, d.room, Some(d.key))?;
        if room.as_ref().map(Room::tag) == Some(d.room)
            && let Some(p) = self.peers.lock().unwrap().get(&peer_id(&d.key))
            && p.key == d.key
        {
            let _ = p.cmd.try_send(Command::Leave);
            if let Some(endpoint) = &p.endpoint {
                endpoint.close();
            }
        }
        Ok(())
    }
    pub fn forget_room(&self, tag: Tag) -> Result<()> {
        self.engine.forget(tag)?;
        self.approvals
            .lock()
            .unwrap()
            .retain(|(room, _), _| *room != tag);
        self.book.lock().unwrap().forget(&self.dir, tag, None)
    }
    pub(super) fn approve(
        &self,
        link: &Link,
        generation: u64,
        out: &Outbox,
        rx: &crossbeam_channel::Receiver<Vec<u8>>,
    ) -> Result<Tag> {
        let tag = self.tag().context("No active room")?;
        ensure!(generation == self.generation());
        let known = |key| -> Result<bool> {
            let book = self.book.lock().unwrap();
            let saved = book.find(tag, key);
            ensure!(!saved.is_some_and(|d| d.blocked), "Blocked");
            Ok(saved.is_some_and(|d| !d.ed25519))
        };
        known(link.peer)?;
        if let Some(owner) = self.engine.owner(tag, &link.peer) {
            // Blocking a person covers their other devices.
            known(owner)?;
        }
        if link.member {
            return Ok(tag);
        }
        let secret = self.book.lock().unwrap().identity;
        let old = prove(link, self.key, &secret, out, rx)?;
        let mut waiting = None;
        let automatic = known(old)?;
        if !automatic {
            let (decision, answers) = bounded(1);
            {
                let mut requests = self.requests.lock().unwrap();
                ensure!(generation == self.generation() && requests.len() < 12);
                ensure!(
                    !requests.iter().any(|p| p.generation == generation
                        && (p.key == link.peer || p.check == link.check))
                );
                requests.push(Request {
                    generation,
                    key: link.peer,
                    check: link.check,
                    ip: link.route.clone(),
                    accepted: false,
                    decision,
                });
            }
            waiting = Some(Waiting(self, link.check, generation));
            self.emit_at(generation, Event::Devices);
            let timeout = crossbeam_channel::after(Duration::from_secs(115));
            let pulse = tick(Duration::from_millis(200));
            loop {
                select! {
                    recv(answers)->answer=>{ensure!(answer?);break;}
                    recv(rx)->_=>anyhow::bail!("Unexpected packet during approval"),
                    recv(timeout)->_=>anyhow::bail!("Approval expired"),
                    recv(pulse)->_=>ensure!(!self.closed() && generation==self.generation()),
                }
            }
        }
        ensure!(generation == self.generation() && !self.closed());
        known(link.peer)?;
        ensure!(known(old)? || !automatic, "Pairing was forgotten");
        {
            let mut pending = self.approvals.lock().unwrap();
            ensure!(pending.len() < 512 || pending.contains_key(&(tag, link.peer)));
            pending.insert((tag, link.peer), old);
        }
        if let Err(e) = link.admit() {
            self.approvals.lock().unwrap().remove(&(tag, link.peer));
            return Err(e);
        }
        // The join protocol closes this channel on promotion. Never send Hello,
        // profile or media on a candidate link, even after local approval.
        let start = Instant::now();
        let retired = link.retired();
        while generation == self.generation()
            && !self.closed()
            && start.elapsed() < Duration::from_secs(120)
        {
            select! {
                recv(rx) -> packet => { ensure!(packet.is_err());break; }
                recv(retired) -> _ => break,
                default(Duration::from_millis(200)) => {}
            }
        }
        drop(waiting);
        Ok(tag)
    }
    pub(super) fn remember(&self, tag: Tag, key: Key, name: &str) -> Result<()> {
        let mut pending = self.approvals.lock().unwrap();
        let old = pending.get(&(tag, key)).copied();
        let mut book = self.book.lock().unwrap();
        let saved = book.find(tag, key);
        ensure!(!saved.is_some_and(|d| d.blocked), "Blocked");
        if old.is_none() && saved.is_none_or(|d| d.name == name) {
            return Ok(());
        }
        let device = Device {
            room: tag,
            key,
            ed25519: true,
            name: name.into(),
            address: None,
            blocked: false,
        };
        let result = book.admitted(&self.dir, device, old);
        if result.is_ok() {
            pending.remove(&(tag, key));
        }
        drop(book);
        drop(pending);
        if result.is_err() {
            self.note("Couldn't save the paired PC. Check your Sandio folder.");
        }
        result
    }
    pub(crate) fn community(self: &Arc<Self>, tag: Tag, room: Room, event: &peer::Community) {
        if event.state == "open" {
            for member in &event.members {
                if let Ok(key) = peer::decode(&member.key) {
                    let approved = self.approvals.lock().unwrap().contains_key(&(tag, key));
                    if approved {
                        let _ = self.remember(tag, key, &member.name);
                    }
                }
            }
        }
        let mut current = self.room.write().unwrap();
        if current.as_ref().map(Room::tag) != Some(tag) {
            return;
        }
        let renamed = current.as_ref().is_some_and(|r| r.name != room.name);
        *current = Some(room);
        let generation = self.generation();
        let lost = self
            .channel
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|id| !self.engine.channel(id));
        drop(current);
        if lost {
            self.voice_channel(None);
            self.emit_at(generation, Event::VoiceLost);
        }
        if renamed {
            self.emit_at(generation, Event::RoomName(event.name.clone()));
        }
    }
}

fn proof(shared: &Key, side: bool, hash: &[u8], sender: &Key, receiver: &Key) -> Key {
    use blake2::{Blake2s256, Digest};
    Blake2s256::new()
        .chain_update(b"sandio/old-pair/v1")
        .chain_update(shared)
        .chain_update([u8::from(side)])
        .chain_update(hash)
        .chain_update(sender)
        .chain_update(receiver)
        .finalize()
        .into()
}

fn legacy(secret: &Key) -> Result<Box<dyn snow::types::Dh>> {
    use snow::resolvers::{CryptoResolver, DefaultResolver};
    let mut dh = DefaultResolver
        .resolve_dh(&snow::params::DHChoice::Curve25519)
        .context("X25519 unavailable")?;
    dh.set(secret);
    Ok(dh)
}

fn prove(
    link: &Link,
    key: Key,
    secret: &Key,
    out: &Outbox,
    rx: &crossbeam_channel::Receiver<Vec<u8>>,
) -> Result<Key> {
    let dh = legacy(secret)?;
    let send = |kind, bytes: &[u8]| out.send([&[8, kind][..], bytes].concat());
    let recv = |kind| -> Result<Key> {
        let packet = rx.recv_timeout(Duration::from_secs(8))?;
        link.consumed(&packet)?;
        ensure!(packet.len() == 34 && packet.starts_with(&[8, kind]));
        Ok(packet[2..].try_into()?)
    };
    send(3, dh.pubkey())?;
    let old = recv(3)?;
    // X25519 masks the high bit. Require canonical bytes for book lookups.
    let mut modulus = [255; 32];
    modulus[0] = 237;
    modulus[31] = 127;
    ensure!(old.iter().rev().lt(modulus.iter().rev()));
    let mut shared = [0; 32];
    dh.dh(&old, &mut shared)?;
    ensure!(shared != [0; 32]);
    send(
        4,
        &proof(&shared, link.initiator, &link.hash, &key, &link.peer),
    )?;
    let expected = proof(&shared, !link.initiator, &link.hash, &link.peer, &key);
    let actual = recv(4)?;
    #[allow(deprecated)]
    ring::constant_time::verify_slices_are_equal(&actual, &expected)
        .map_err(|_| anyhow::anyhow!("Invalid device proof"))?;
    Ok(old)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh(
        dir: &std::path::Path,
        room: &Room,
    ) -> (Arc<Mesh>, async_channel::Receiver<(u64, Event)>) {
        let (tx, rx) = async_channel::bounded(128);
        (
            Mesh::new(dir, tx, Some(room.clone()), "Test".into()).unwrap(),
            rx,
        )
    }
    fn save(m: &Mesh, key: Key, blocked: bool) {
        m.book
            .lock()
            .unwrap()
            .put(
                &m.dir,
                Device {
                    room: m.tag().unwrap(),
                    key,
                    name: "PC".into(),
                    ed25519: false,
                    blocked,
                    address: None,
                },
            )
            .unwrap();
    }
    #[test]
    fn legacy_pair_only_migrates_on_membership_and_blocks_stay() {
        let room = Room::create("Old room").unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let (left, _ra) = mesh(a.path(), &room);
        let (right, _rb) = mesh(b.path(), &room);
        let (mut x, mut y) = Link::pair(left.key, right.key);
        let (approve, approved) = bounded(2);
        let (close, closed) = bounded(0);
        for (m, other, link) in [(&left, &right, &mut x), (&right, &left, &mut y)] {
            let old = legacy(&other.book.lock().unwrap().identity).unwrap();
            save(m, old.pubkey().try_into().unwrap(), false);
            link.member = false;
            link.approval = Some((approve.clone(), closed.clone()));
        }
        let l = left.clone();
        let r = right.clone();
        let one = thread::spawn(move || l.attach(x, 1));
        let two = thread::spawn(move || r.attach(y, 1));
        for _ in 0..2 {
            approved.recv_timeout(Duration::from_secs(3)).unwrap();
        }
        assert!(left.pairing().is_none() && right.pairing().is_none());
        assert!(left.devices().iter().all(|d| d.key != right.key));
        drop(close);
        one.join().unwrap();
        two.join().unwrap();
        for (m, other) in [(&left, &right), (&right, &left)] {
            m.remember(room.tag(), other.key, "Friend").unwrap();
            let saved = crate::trust::Book::open(&m.dir).unwrap();
            let keys: Vec<_> = saved.list(room.tag()).map(|d| d.key).collect();
            assert_eq!(keys, [other.key]);
        }
        save(&left, right.key, true);
        let (mut x, _) = Link::pair(left.key, right.key);
        let (out, rx) = x.start().unwrap();
        assert!(left.approve(&x, 1, &out, &rx).is_err());
        assert!(left.remember(room.tag(), right.key, "Friend").is_err());
        assert!(left.devices()[0].blocked);
    }

    #[test]
    fn invalid_or_blocked_old_identity_never_prompts() {
        let room = Room::create("Old room").unwrap();
        let a = tempfile::tempdir().unwrap();
        let (mesh, _ra) = mesh(a.path(), &room);
        let other = [23; 32];
        let old = legacy(&[19; 32]).unwrap();
        save(&mesh, old.pubkey().try_into().unwrap(), true);
        for mode in 0..4 {
            let (mut x, mut y) = Link::pair(mesh.key, other);
            x.member = false;
            let (out, rx) = x.start().unwrap();
            let (tx, incoming) = y.start().unwrap();
            let public = if mode == 0 {
                &[0; 32][..]
            } else {
                old.pubkey()
            };
            tx.send([&[8, 3][..], public].concat()).unwrap();
            let mut shared = [0; 32];
            let local = legacy(&mesh.book.lock().unwrap().identity).unwrap();
            old.dh(local.pubkey(), &mut shared).unwrap();
            let mut tag = proof(&shared, false, &x.hash, &other, &mesh.key);
            if mode == 1 {
                tag[0] ^= 1;
            }
            if mode == 2 {
                x.hash[23] ^= 1;
            }
            tx.send([&[8, 4][..], &tag].concat()).unwrap();
            let error = mesh.approve(&x, 1, &out, &rx).unwrap_err();
            match mode {
                1 | 2 => assert_eq!(error.to_string(), "Invalid device proof"),
                3 => assert_eq!(error.to_string(), "Blocked"),
                _ => {}
            }
            assert!(mesh.pairing().is_none());
            assert_eq!(
                &incoming.recv_timeout(Duration::from_secs(1)).unwrap()[..2],
                &[8, 3]
            );
        }
        assert!(mesh.devices()[0].blocked);
    }
}
