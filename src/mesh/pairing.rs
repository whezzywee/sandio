use super::*;
use crate::trust::{Device, Tag};

#[derive(Clone)]
pub struct Request {
    pub check: [u8; 6],
    pub ip: Ipv4Addr,
    pub accepted: bool,
    pub(super) key: Key,
    pub(super) generation: u64,
    decision: Sender<bool>,
}
impl Request {
    pub fn label(&self) -> String {
        let [a, b, c, d, e, f] = self.check;
        let digits = u64::from_be_bytes([0, 0, a, b, c, d, e, f]) % 1_000_000_000_000;
        format!(
            "{:04}  {:04}  {:04}",
            digits / 100000000,
            (digits / 10000) % 10000,
            digits % 10000
        )
    }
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
        if !yes {
            self.book.lock().unwrap().put(
                &self.dir,
                Device {
                    room: tag,
                    key: req.key,
                    name: format!("PC at {}", req.ip),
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
        let Some(tag) = self.tag() else { return vec![] };
        self.book.lock().unwrap().list(tag).cloned().collect()
    }
    pub fn saved_addresses(&self) -> Vec<SocketAddrV4> {
        self.devices()
            .into_iter()
            .filter(|d| !d.blocked)
            .filter_map(|d| d.address)
            .collect()
    }
    pub fn forget_device(&self, d: &Device) -> Result<()> {
        let room = self.room.read().unwrap();
        ensure!(room.as_ref().map(Room::tag) == Some(d.room));
        self.book
            .lock()
            .unwrap()
            .forget(&self.dir, d.room, Some(d.key))?;
        if let Some(p) = self.peers.lock().unwrap().get(&peer_id(&d.key))
            && p.key == d.key
        {
            let _ = p.socket.shutdown(std::net::Shutdown::Both);
        }
        Ok(())
    }
    pub fn forget_room(&self, tag: Tag) -> Result<()> {
        self.book.lock().unwrap().forget(&self.dir, tag, None)
    }
    // The first encrypted packet proves the far endpoint completed Noise with
    // this room's PSK. A beacon or an unconfirmed handshake cannot cause a prompt.
    pub(super) fn approve(
        &self,
        link: &Link,
        generation: u64,
        ip: Ipv4Addr,
        out: &Outbox,
        rx: &crossbeam_channel::Receiver<Vec<u8>>,
    ) -> Result<(Tag, bool)> {
        let tag = self.tag().context("No active room")?;
        ensure!(generation == self.generation());
        let known = match self.book.lock().unwrap().find(tag, link.peer) {
            Some(d) if d.blocked => anyhow::bail!("Blocked"),
            Some(_) => true,
            None => false,
        };
        out.send(vec![8, u8::from(known)])?;
        let reply = rx.recv_timeout(Duration::from_secs(5))?;
        if reply.first() == Some(&0) && !self.old_version.swap(true, Ordering::AcqRel) {
            self.emit_at(
                generation,
                Event::Note(
                    "Update Sandio on the other PC to pair. Keep your existing room.".into(),
                ),
            );
        }
        ensure!(matches!(reply.as_slice(), [8, 0 | 1]));
        if known && reply[1] == 1 {
            return Ok((tag, true));
        }
        let (decision, answers) = bounded(1);
        {
            let mut waiting = self.requests.lock().unwrap();
            ensure!(generation == self.generation() && waiting.len() < 12);
            ensure!(
                !waiting
                    .iter()
                    .any(|p| p.generation == generation && p.key == link.peer)
            );
            waiting.push(Request {
                generation,
                key: link.peer,
                check: link.check,
                ip,
                accepted: false,
                decision,
            });
        }
        let _guard = Waiting(self, link.check, generation);
        self.emit_at(generation, Event::Devices);
        let start = Instant::now();
        let pulse = tick(Duration::from_secs(1));
        let (mut local, mut remote) = (false, false);
        while !(local && remote) {
            ensure!(
                !self.closed()
                    && generation == self.generation()
                    && start.elapsed() < Duration::from_secs(120)
            );
            select! {
                recv(answers)->ok=>{
                    ensure!(ok? && !local);
                    local=true;out.send(vec![8,2])?;
                }
                recv(pulse)->_=>out.send(vec![8,0])?,
                recv(rx)->packet=>match packet?.as_slice(){
                    [8,0]=>{},
                    [8,2]=>remote=true,
                    _=>anyhow::bail!("Unexpected message during pairing")
                }
            }
        }
        Ok((tag, false))
    }
    pub(super) fn remember(
        &self,
        link: &Link,
        tag: Tag,
        generation: u64,
        name: &str,
        reconnect: bool,
    ) -> Result<()> {
        let room = self.room.read().unwrap();
        ensure!(room.as_ref().map(Room::tag) == Some(tag) && generation == self.generation());
        let mut book = self.book.lock().unwrap();
        let saved = book.find(tag, link.peer);
        ensure!(!saved.is_some_and(|d| d.blocked) && (!reconnect || saved.is_some()));
        let result = book.put(
            &self.dir,
            Device {
                room: tag,
                key: link.peer,
                name: name.into(),
                address: link.dialed.filter(|a| !a.ip().is_loopback()),
                blocked: false,
            },
        );
        drop(book);
        drop(room);
        if result.is_err() {
            self.emit_at(
                generation,
                Event::Note("Couldn’t save the paired PC. Check your Sandio folder.".into()),
            )
        }
        result
    }
}
