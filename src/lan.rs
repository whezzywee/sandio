//! Discovery sends only a protocol marker and an opaque room tag. Names, chat
//! and media travel inside Noise XXpsk3, keyed by the room's invite code.
use crate::mesh::Mesh;
use anyhow::{Context, Result, ensure};
use crossbeam_channel::{Receiver, Sender, bounded, select};
use if_addrs::{IfAddr, IfOperStatus};
use snow::{Builder, StatelessTransportState};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub const PORT: u16 = 42638;
const BEACON: &[u8] = b"sandio-room-4";
const ANY: Ipv4Addr = Ipv4Addr::UNSPECIFIED;
/// Largest plaintext in one encrypted frame. Video and files are chunked to this.
pub const BLOCK: usize = 48 * 1024;
pub type Key = [u8; 32];

fn builder() -> Builder<'static> {
    Builder::new("Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s".parse().unwrap())
}

pub fn new_identity() -> Result<Key> {
    Ok(builder()
        .generate_keypair()?
        .private
        .as_slice()
        .try_into()?)
}
#[cfg(test)]
pub fn identity(dir: &std::path::Path) -> Result<Key> {
    Ok(crate::trust::Book::open(dir)?.identity)
}
fn write_frame(stream: &mut TcpStream, data: &[u8]) -> Result<()> {
    let mut buf = Vec::with_capacity(data.len() + 2);
    buf.extend(u16::try_from(data.len())?.to_be_bytes());
    buf.extend_from_slice(data);
    stream.write_all(&buf)?;
    Ok(())
}
fn read_frame(stream: &mut TcpStream) -> Result<Vec<u8>> {
    let mut len = [0; 2];
    stream.read_exact(&mut len)?;
    let mut data = vec![0; u16::from_be_bytes(len) as usize];
    stream.read_exact(&mut data)?;
    Ok(data)
}

/// Socket writes can finish long before playback. Bound outstanding frames,
/// including the one being decoded, on each ordered connection.
#[derive(Default)]
struct Delivery {
    outstanding: std::collections::VecDeque<Instant>,
    latency: Option<(Duration, Instant)>,
}
#[derive(Default)]
pub struct VideoSlot {
    pub skipped: std::sync::atomic::AtomicU64,
    pub busy: AtomicBool,
    delivery: Option<Mutex<Delivery>>,
    rate: Mutex<(f64, u32)>,
    measured: Mutex<Option<(f64, Instant)>>,
}
impl VideoSlot {
    pub fn new(feedback: bool) -> Self {
        Self {
            delivery: feedback.then(Mutex::default),
            ..Self::default()
        }
    }
    pub fn available(&self) -> bool {
        !self.busy.load(Ordering::Acquire)
            && self
                .delivery
                .as_ref()
                .is_none_or(|d| d.lock().unwrap().outstanding.len() < 3)
    }
    pub fn queue(self: &Arc<Self>, out: &Outbox, data: Arc<Vec<u8>>) -> bool {
        if self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        let mut delivery = self.delivery.as_ref().map(|d| d.lock().unwrap());
        if delivery.as_ref().is_some_and(|d| d.outstanding.len() >= 3)
            || out
                .video
                .try_send(VideoJob {
                    data,
                    slot: self.clone(),
                })
                .is_err()
        {
            self.busy.store(false, Ordering::Release);
            return false;
        }
        if let Some(d) = &mut delivery {
            d.outstanding.push_back(Instant::now());
        }
        true
    }
    pub fn received(&self) {
        if let Some(d) = &self.delivery {
            let mut d = d.lock().unwrap();
            if let Some(start) = d.outstanding.pop_front() {
                let delay = start.elapsed();
                let now = Instant::now();
                let smoothed = d
                    .latency
                    .filter(|(_, at)| now.duration_since(*at) < Duration::from_secs(1))
                    .map_or(delay, |(prev, _)| (prev * 3 + delay) / 4);
                d.latency = Some((smoothed, now));
            }
        }
    }
    pub fn latency(&self) -> Option<Duration> {
        let d = self.delivery.as_ref()?.lock().unwrap();
        d.latency
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(1))
            .map(|(t, _)| t)
            .max(d.outstanding.front().map(Instant::elapsed))
    }
    fn finish(&self, bytes: usize, took: Duration) {
        // Small frames finish inside the socket buffer and say nothing about the link.
        if bytes >= 96 * 1024 {
            let bps = bytes as f64 * 8. / took.as_secs_f64().max(1e-4);
            let mut r = self.rate.lock().unwrap();
            r.0 = if r.1 == 0 { bps } else { r.0 * 0.7 + bps * 0.3 };
            r.1 += 1;
        }
        self.busy.store(false, Ordering::Release);
    }
    /// Observed bits per second, once a few large frames have been timed.
    pub fn calibrate(&self, bps: f64) {
        *self.measured.lock().unwrap() = Some((bps, Instant::now()));
    }
    pub fn throughput(&self) -> Option<f64> {
        let r = self.rate.lock().unwrap();
        let active = (r.1 >= 2).then_some(r.0);
        self.measured
            .lock()
            .unwrap()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(300))
            .map(|(bps, _)| bps.min(active.unwrap_or(f64::INFINITY)))
            .or(active)
    }
}
pub struct VideoJob {
    pub data: Arc<Vec<u8>>,
    pub slot: Arc<VideoSlot>,
}

#[derive(Clone)]
pub struct Outbox {
    pub hi: Sender<Vec<u8>>,
    pub video: Sender<VideoJob>,
}
impl Outbox {
    pub fn send(&self, packet: Vec<u8>) -> Result<()> {
        self.hi
            .send_timeout(packet, Duration::from_secs(6))
            .map_err(|_| anyhow::anyhow!("Connection closed"))
    }
    /// For audio and cursor updates: drop instead of waiting on a busy link.
    pub fn try_send(&self, packet: Vec<u8>) {
        let _ = self.hi.try_send(packet);
    }
}

pub struct Link {
    pub peer: Key,
    pub check: [u8; 6],
    pub dialed: Option<SocketAddrV4>,
    pub stream: TcpStream,
    cipher: Arc<StatelessTransportState>,
}
impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}
impl Link {
    pub fn open(mut stream: TcpStream, initiator: bool, key: &Key, psk: &[u8; 32]) -> Result<Self> {
        // Accepted Windows sockets can inherit the listener's nonblocking mode.
        stream.set_nonblocking(false)?;
        stream.set_ttl(1)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(4)))?;
        stream.set_write_timeout(Some(Duration::from_secs(6)))?;
        let b = builder()
            .prologue(BEACON)?
            .local_private_key(key)?
            .psk(3, psk)?;
        let mut hs = if initiator {
            b.build_initiator()?
        } else {
            b.build_responder()?
        };
        let mut buf = [0; 512];
        while !hs.is_handshake_finished() {
            if hs.is_my_turn() {
                let n = hs.write_message(&[], &mut buf)?;
                write_frame(&mut stream, &buf[..n])?;
            } else {
                let data = read_frame(&mut stream)?;
                ensure!(data.len() <= buf.len());
                hs.read_message(&data, &mut buf)?;
            }
        }
        let peer = hs
            .get_remote_static()
            .context("Missing device key")?
            .try_into()?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let dialed = match stream.peer_addr()? {
            SocketAddr::V4(a) if initiator => Some(a),
            _ => None,
        };
        Ok(Self {
            check: hs.get_handshake_hash()[..6].try_into()?,
            dialed,
            peer,
            stream,
            cipher: Arc::new(hs.into_stateless_transport_mode()?),
        })
    }
    /// Starts the reader and writer threads. Control and audio jump ahead of
    /// queued video chunks so a big frame never stalls a voice call.
    pub fn start(&self) -> Result<(Outbox, Receiver<Vec<u8>>)> {
        let (tx, rx) = bounded(64);
        let mut stream = self.stream.try_clone()?;
        let cipher = self.cipher.clone();
        thread::spawn(move || {
            for nonce in 0.. {
                let Ok(packet) = read_frame(&mut stream) else {
                    break;
                };
                let mut data = vec![0; packet.len()];
                let Ok(n) = cipher.read_message(nonce, &packet, &mut data) else {
                    break;
                };
                data.truncate(n);
                if tx.send(data).is_err() {
                    break;
                }
            }
        });
        let (hi, hi_rx) = bounded(256);
        let (video, video_rx) = bounded(1);
        let stream = self.stream.try_clone()?;
        let cipher = self.cipher.clone();
        thread::spawn(move || {
            let _ = write_loop(stream, &cipher, &hi_rx, &video_rx);
        });
        Ok((Outbox { hi, video }, rx))
    }
}

fn write_loop(
    mut stream: TcpStream,
    cipher: &StatelessTransportState,
    hi: &Receiver<Vec<u8>>,
    video: &Receiver<VideoJob>,
) -> Result<()> {
    let mut nonce = 0u64;
    let mut buf = vec![0u8; u16::MAX as usize];
    let mut send = |stream: &mut TcpStream, data: &[u8]| -> Result<()> {
        let n = cipher.write_message(nonce, data, &mut buf)?;
        nonce += 1;
        write_frame(stream, &buf[..n])
    };
    let mut job: Option<(VideoJob, usize, Instant)> = None;
    let result = (|| loop {
        while let Ok(p) = hi.try_recv() {
            send(&mut stream, &p)?;
        }
        if let Some((j, offset, started)) = &mut job {
            let len = j.data.len();
            let end = (*offset + BLOCK).min(len);
            let mut packet = Vec::with_capacity(2 + end - *offset);
            // New peers can identify a new picture after switching streams
            // mid-packet. Older peers expect only the final-chunk flag.
            let start = j.slot.delivery.is_some() && *offset == 0;
            packet.extend([3, u8::from(end == len) | (u8::from(start) << 1)]);
            packet.extend_from_slice(&j.data[*offset..end]);
            send(&mut stream, &packet)?;
            *offset = end;
            if end == len {
                j.slot.finish(len, started.elapsed());
                job = None;
            }
            continue;
        }
        select! {
            recv(hi) -> p => send(&mut stream, &p?)?,
            recv(video) -> j => job = Some((j?, 0, Instant::now())),
        }
    })();
    if let Some((j, ..)) = job {
        j.slot.busy.store(false, Ordering::Release);
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    result
}

#[derive(Clone, Copy)]
struct Network {
    ip: Ipv4Addr,
    mask: Ipv4Addr,
}
fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}
impl Network {
    fn accepts(&self, other: Ipv4Addr) -> bool {
        local(other)
            && self.ip != other
            && (self.ip & self.mask) == (other & self.mask)
            && other != (self.ip | !self.mask)
            && other != (self.ip & self.mask)
    }
}
fn networks() -> Vec<Network> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|iface| {
            let IfAddr::V4(v4) = iface.addr else {
                return None;
            };
            if iface.is_p2p
                || iface.oper_status != IfOperStatus::Up
                || !local(v4.ip)
                || v4.prefixlen < 8
                || v4.prefixlen > 30
                || iface.mac_addr.is_none()
                || ["vpn", "tun", "tailscale", "zerotier", "wireguard"]
                    .iter()
                    .any(|s| iface.name.to_lowercase().contains(s))
            {
                return None;
            }
            Some(Network {
                ip: v4.ip,
                mask: v4.netmask,
            })
        })
        .collect()
}

/// Opens a connection in the background and hands it to the mesh.
pub fn dial(mesh: &Arc<Mesh>, addr: SocketAddrV4) {
    if !addr.ip().is_loopback() && !networks().iter().any(|n| n.accepts(*addr.ip())) {
        mesh.dialed(addr, false);
        return;
    }
    let Some((psk, generation)) = mesh.keys() else {
        return;
    };
    if !mesh.begin_dial(*addr.ip()) {
        return;
    }
    let mesh = mesh.clone();
    thread::spawn(move || {
        let link = TcpStream::connect_timeout(&SocketAddr::V4(addr), Duration::from_millis(900))
            .map_err(anyhow::Error::from)
            .and_then(|s| Link::open(s, true, &mesh.key, &psk));
        mesh.end_dial(*addr.ip());
        let joined = match link {
            Ok(link) => mesh.attach(link, *addr.ip(), generation),
            Err(_) => false,
        };
        mesh.dialed(addr, joined);
    });
}

pub fn start(mesh: Arc<Mesh>, port: u16) {
    launch(mesh, port, ANY);
}

fn launch(mesh: Arc<Mesh>, port: u16, bind: Ipv4Addr) {
    thread::spawn(move || {
        let mut warned = false;
        while !mesh.closed() {
            if mesh.tag().is_none() {
                thread::sleep(Duration::from_millis(250));
                continue;
            }
            match discover(&mesh, port, bind) {
                Ok(()) => {
                    warned = false;
                    continue;
                }
                Err(e) if !warned => {
                    mesh.port_busy();
                    mesh.note(format!("{e} Retrying automatically."));
                    warned = true;
                }
                Err(_) => {}
            }
            thread::sleep(Duration::from_secs(3));
        }
    });
}
fn discover(mesh: &Arc<Mesh>, port: u16, bind: Ipv4Addr) -> Result<()> {
    let tcp = TcpListener::bind((bind, port)).context("Can't listen. Is Sandio already open?")?;
    let udp = UdpSocket::bind((bind, port))
        .context("Discovery port is busy. Close the other copy of Sandio.")?;
    tcp.set_nonblocking(true)?;
    udp.set_nonblocking(true)?;
    udp.set_broadcast(true)?;
    udp.set_ttl(1)?;
    let mut networks_now = Vec::new();
    let mut last: Option<Instant> = None;
    let mut previous = None;
    let mut last_room = None;
    let mut redial = None;
    loop {
        if mesh.closed() || mesh.tag().is_none() {
            return Ok(());
        }
        let keys = mesh.keys();
        let beacon = mesh.tag().map(|tag| [BEACON, &tag].concat());
        if last_room != mesh.tag() {
            last_room = mesh.tag();
            last = None;
            redial = None;
        }
        if last.is_none_or(|t| t.elapsed() >= Duration::from_millis(1500)) {
            networks_now = if bind.is_loopback() {
                vec![]
            } else {
                networks()
            };
            let ips: Vec<_> = networks_now.iter().map(|n| n.ip).collect();
            if previous.as_ref() != Some(&ips) {
                mesh.addresses(ips.clone());
                previous = Some(ips);
            }
            if let Some(beacon) = &beacon {
                for n in &networks_now {
                    let _ = udp.send_to(beacon, (n.ip | !n.mask, port));
                }
            }
            // Only retry previously authenticated outbound addresses. dial() still
            // checks current LAN routes, and each new session verifies the key.
            if redial.is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(6)) {
                for addr in mesh.saved_addresses() {
                    if !mesh.connected(*addr.ip()) {
                        dial(mesh, addr);
                    }
                }
                redial = Some(Instant::now());
            }
            // People added by address are redialled whenever they drop.
            for addr in mesh.manual_list() {
                if !mesh.connected(*addr.ip()) {
                    dial(mesh, addr);
                }
            }
            last = Some(Instant::now());
        }
        let mut idle = true;
        if let Ok((stream, SocketAddr::V4(addr))) = tcp.accept() {
            idle = false;
            let ip = *addr.ip();
            let lan = networks_now.iter().any(|n| n.accepts(ip));
            if let Some((psk, generation)) = keys
                && (lan || ip.is_loopback())
            {
                let mesh = mesh.clone();
                thread::spawn(move || {
                    if let Ok(link) = Link::open(stream, false, &mesh.key, &psk) {
                        mesh.attach(link, ip, generation);
                    }
                });
            }
        }
        let mut buf = [0; 64];
        if let Ok((len, SocketAddr::V4(addr))) = udp.recv_from(&mut buf) {
            idle = false;
            let ip = *addr.ip();
            if beacon.as_deref() == Some(&buf[..len])
                && addr.port() == port
                && ((bind.is_loopback() && ip.is_loopback() && bind < ip)
                    || networks_now.iter().any(|n| n.accepts(ip) && n.ip < ip))
                && !networks_now.iter().any(|n| n.ip == ip)
                && !mesh.connected(ip)
            {
                dial(mesh, addr);
            }
        }
        if idle {
            thread::sleep(Duration::from_millis(60));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loopback_beacons_resume_after_leaving_and_restarting() {
        use crate::room::Room;
        let room = Room::create("Test").unwrap();
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let low = Ipv4Addr::LOCALHOST;
        let high = Ipv4Addr::new(127, 0, 0, 2);
        for first in [true, false] {
            let make = |idx: usize| {
                let (tx, rx) = async_channel::bounded(64);
                (
                    Mesh::new(
                        dirs[idx].path(),
                        tx,
                        Some(room.clone()),
                        format!("PC {idx}"),
                    )
                    .unwrap(),
                    rx,
                )
            };
            let (a, ra) = make(0);
            let (b, rb) = make(1);
            let server = TcpListener::bind((high, 0)).unwrap();
            let port = server.local_addr().unwrap().port();
            let beacon = UdpSocket::bind((high, port)).unwrap();
            launch(a.clone(), port, low);
            let ready = || {
                let start = Instant::now();
                loop {
                    if let Ok((_, crate::mesh::Event::Addresses(_))) = ra.try_recv() {
                        break;
                    }
                    assert!(start.elapsed() < Duration::from_secs(4));
                    thread::sleep(Duration::from_millis(15));
                }
            };
            ready();
            if first {
                a.set_room(None);
                thread::sleep(Duration::from_millis(400));
                a.set_room(Some(room.clone()));
                ready();
            }
            let worker = b.clone();
            server.set_nonblocking(true).unwrap();
            let receiver = thread::spawn(move || {
                let start = Instant::now();
                loop {
                    if let Ok((stream, _)) = server.accept() {
                        let (psk, generation) = worker.keys().unwrap();
                        let link = Link::open(stream, false, &worker.key, &psk).unwrap();
                        worker.attach(link, low, generation);
                        return;
                    }
                    assert!(start.elapsed() < Duration::from_secs(5));
                    thread::sleep(Duration::from_millis(15));
                }
            });
            beacon
                .send_to(&[BEACON, &room.tag()].concat(), (low, port))
                .unwrap();
            let start = Instant::now();
            let mut confirmed = false;
            while a.online() != 1 || b.online() != 1 {
                assert!(start.elapsed() < Duration::from_secs(6));
                if let (Some(x), Some(y)) = (a.pairing(), b.pairing())
                    && !confirmed
                {
                    assert!(first, "updating should not require a second approval");
                    assert_eq!(x.label(), y.label());
                    a.answer(x.check, true).unwrap();
                    b.answer(y.check, true).unwrap();
                    confirmed = true;
                }
                thread::sleep(Duration::from_millis(10))
            }
            assert_eq!(confirmed, first);
            a.set_room(None);
            ra.close();
            rb.close();
            receiver.join().unwrap();
        }
    }
    #[test]
    fn on_link_only() {
        let n = Network {
            ip: Ipv4Addr::new(192, 168, 0, 2),
            mask: Ipv4Addr::new(255, 255, 255, 0),
        };
        for a in [
            "192.168.0.0",
            "192.168.0.2",
            "192.168.0.255",
            "192.168.1.1",
            "1.2.3.4",
            "127.0.0.1",
        ] {
            assert!(!n.accepts(a.parse().unwrap()));
        }
        assert!(n.accepts("192.168.0.8".parse().unwrap()));
    }
    #[test]
    fn wrong_invite_code_is_refused() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let (ka, kb) = (identity(a.path()).unwrap(), identity(b.path()).unwrap());
        let s = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let c = TcpStream::connect(s.local_addr().unwrap()).unwrap();
        let server = s.accept().unwrap().0;
        let t = thread::spawn(move || Link::open(server, false, &kb, &[2; 32]).is_err());
        // XXpsk3 mixes the key into the initiator's last message, so only the
        // responder can tell. The initiator's link then never delivers anything.
        if let Ok(link) = Link::open(c, true, &ka, &[1; 32]) {
            let (_out, rx) = link.start().unwrap();
            assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
        }
        assert!(t.join().unwrap());
    }

    /// Encrypted video throughput over loopback. Run with
    /// `cargo test --release transport_benchmark -- --ignored --nocapture`.
    #[test]
    #[ignore = "Benchmark"]
    fn transport_benchmark() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let (ka, kb) = (identity(a.path()).unwrap(), identity(b.path()).unwrap());
        let s = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let c = TcpStream::connect(s.local_addr().unwrap()).unwrap();
        let server = s.accept().unwrap().0;
        let t = thread::spawn(move || Link::open(server, false, &kb, &[7; 32]).unwrap());
        let sender = Link::open(c, true, &ka, &[7; 32]).unwrap();
        let receiver = t.join().unwrap();
        let (out, _) = sender.start().unwrap();
        let (_keep, rx) = receiver.start().unwrap();
        let total = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = total.clone();
        thread::spawn(move || {
            for p in rx {
                counted.fetch_add(p.len(), Ordering::Relaxed);
            }
        });
        let slot = Arc::new(VideoSlot::default());
        let frame = Arc::new(vec![0x5a; 1 << 20]);
        let start = Instant::now();
        for _ in 0..400 {
            while slot.busy.load(Ordering::Acquire) {
                thread::yield_now();
            }
            slot.busy.store(true, Ordering::Release);
            out.video
                .send(VideoJob {
                    data: frame.clone(),
                    slot: slot.clone(),
                })
                .unwrap();
        }
        while total.load(Ordering::Relaxed) < 400 << 20 {
            thread::yield_now();
        }
        let secs = start.elapsed().as_secs_f64();
        println!(
            "encrypted loopback: {:.0} Mbps",
            (400u64 << 20) as f64 * 8. / secs / 1e6
        );
    }
}
