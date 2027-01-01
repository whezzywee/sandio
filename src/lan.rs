//! Live packet queues. Discovery, encryption and routing belong to Sandio-Peer.
use crate::{mesh::Mesh, peer::Endpoint};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, bounded, select};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub const PORT: u16 = 42638;
pub const BLOCK: usize = 48 * 1024;
pub type Key = [u8; 32];

pub fn start(mesh: Arc<Mesh>, port: u16) {
    crate::peer::start(mesh, port);
}

// Don't replay 0.10 dial hints on an unrelated network. The engine checks
// the route and the actual socket again when it connects.
fn on_link(ip: Ipv4Addr, mask: Ipv4Addr, other: Ipv4Addr) -> bool {
    (other.is_private() || other.is_link_local())
        && ip != other
        && ip & mask == other & mask
        && other != ip | !mask
        && other != ip & mask
}
pub(crate) fn saved_addresses(mesh: &Mesh) -> Vec<SocketAddrV4> {
    let saved: Vec<_> = mesh
        .devices()
        .into_iter()
        .filter(|d| !d.blocked)
        .filter_map(|d| d.address)
        .collect();
    if saved.is_empty() {
        return saved;
    }
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
    saved
        .into_iter()
        .filter(|addr| {
            interfaces.iter().any(|iface| {
                let if_addrs::IfAddr::V4(v) = &iface.addr else {
                    return false;
                };
                !iface.is_p2p
                    && iface.oper_status == if_addrs::IfOperStatus::Up
                    && on_link(v.ip, v.netmask, *addr.ip())
            })
        })
        .collect()
}

/// Pipe writes can finish long before playback. Bound outstanding frames,
/// including the one being decoded, on each ordered connection.
#[derive(Default)]
struct Delivery {
    outstanding: std::collections::VecDeque<(Instant, usize)>,
    latency: Option<(Duration, Instant)>,
    /// The quickest answers of the last seconds, in two halves: what this link needs without a queue.
    quickest: [Option<Duration>; 2],
    since: Option<Instant>,
    delivered: u64,
    offered: u64,
}
impl Delivery {
    fn available(&self) -> bool {
        // Allow a full round trip at the fastest capture cadence plus a few frames of jitter.
        let limit = self.base().map_or(5, |rtt| {
            ((rtt.as_secs_f64() * 60.).ceil() as usize + 4).clamp(5, 30)
        });
        self.outstanding.len() < limit
    }
    fn base(&self) -> Option<Duration> {
        self.quickest.iter().flatten().min().copied()
    }
    fn answered(&mut self, start: Instant, bytes: usize, now: Instant) {
        let delay = now.duration_since(start);
        self.delivered += bytes as u64;
        if self
            .since
            .is_none_or(|at| now.duration_since(at) > Duration::from_secs(10))
        {
            self.quickest = [None, self.quickest[0]];
            self.since = Some(now);
        }
        self.quickest[0] = Some(self.quickest[0].map_or(delay, |d| d.min(delay)));
        let smoothed = self
            .latency
            .filter(|(_, at)| now.duration_since(*at) < Duration::from_secs(1))
            .map_or(delay, |(prev, _)| (prev * 3 + delay) / 4);
        self.latency = Some((smoothed, now));
    }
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
                .is_none_or(|d| d.lock().unwrap().available())
    }
    pub fn queue(self: &Arc<Self>, out: &Outbox, data: Arc<Vec<u8>>) -> bool {
        if self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        let bytes = data.len();
        let mut delivery = self.delivery.as_ref().map(|d| d.lock().unwrap());
        if delivery.as_ref().is_some_and(|d| !d.available())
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
            d.outstanding.push_back((Instant::now(), bytes));
            d.offered += bytes as u64;
        }
        true
    }
    pub fn received(&self) {
        if let Some(d) = &self.delivery {
            let mut d = d.lock().unwrap();
            if let Some((start, bytes)) = d.outstanding.pop_front() {
                d.answered(start, bytes, Instant::now());
            }
        }
    }
    pub fn latency(&self) -> Option<Duration> {
        let d = self.delivery.as_ref()?.lock().unwrap();
        d.latency
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(1))
            .map(|(t, _)| t)
            .max(d.outstanding.front().map(|(at, _)| at.elapsed()))
    }
    /// Time that frames wait on top of this link's normal round trip.
    pub fn queueing(&self) -> Duration {
        let base = self
            .delivery
            .as_ref()
            .and_then(|d| d.lock().unwrap().base())
            .unwrap_or_default();
        self.latency().unwrap_or_default().saturating_sub(base)
    }
    /// Bytes the viewer has confirmed.
    pub fn delivered(&self) -> u64 {
        self.delivery
            .as_ref()
            .map_or(0, |d| d.lock().unwrap().delivered)
    }
    /// Bytes that went out to the viewer.
    pub fn offered(&self) -> u64 {
        self.delivery
            .as_ref()
            .map_or(0, |d| d.lock().unwrap().offered)
    }
    fn finish(&self, bytes: usize, took: Duration) {
        // Small frames finish inside the send buffer and say nothing about the link.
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
    voice: Option<Arc<Endpoint>>,
}
impl Outbox {
    #[cfg(test)]
    pub fn new(hi: Sender<Vec<u8>>, video: Sender<VideoJob>) -> Self {
        Self {
            hi,
            video,
            voice: None,
        }
    }
    pub fn send(&self, packet: Vec<u8>) -> Result<()> {
        self.hi
            .send_timeout(packet, Duration::from_secs(6))
            .map_err(|_| anyhow::anyhow!("Connection closed"))
    }
    /// For audio and cursor updates: drop instead of waiting on a busy link.
    pub fn try_send(&self, packet: Vec<u8>) {
        if packet.first() == Some(&1)
            && let Some(endpoint) = &self.voice
        {
            endpoint.voice(&packet);
        } else {
            let _ = self.hi.try_send(packet);
        }
    }
}

pub struct Link {
    pub peer: Key,
    pub check: [u8; 6],
    pub hash: Vec<u8>,
    pub member: bool,
    pub initiator: bool,
    pub route: String,
    pub endpoint: Option<Arc<Endpoint>>,
    pub incoming: Option<Receiver<Vec<u8>>>,
    #[cfg(test)]
    pub memory: Option<Sender<Vec<u8>>>,
    #[cfg(test)]
    pub approval: Option<(Sender<()>, Receiver<()>)>,
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some(endpoint) = &self.endpoint {
            endpoint.close();
        }
    }
}

impl Link {
    pub fn consumed(&self, data: &[u8]) -> Result<()> {
        if let Some(endpoint) = &self.endpoint
            && data.first() != Some(&1)
        {
            endpoint.consumed(data.len())?;
        }
        Ok(())
    }
    pub fn retired(&self) -> Receiver<()> {
        #[cfg(test)]
        if let Some((_, ended)) = &self.approval {
            return ended.clone();
        }
        crossbeam_channel::never()
    }
    pub fn admit(&self) -> Result<()> {
        #[cfg(test)]
        if let Some((approval, _)) = &self.approval {
            approval.try_send(())?;
            return Ok(());
        }
        self.endpoint.as_ref().context("No engine link")?.admit()
    }
    pub fn start(&mut self) -> Result<(Outbox, Receiver<Vec<u8>>)> {
        let rx = self.incoming.take().context("Link already started")?;
        let (hi, hi_rx) = bounded(256);
        let (video, video_rx) = bounded(1);
        let endpoint = self.endpoint.clone();
        #[cfg(test)]
        let memory = self.memory.take();
        thread::Builder::new().spawn(move || {
            let result = write_loop(&hi_rx, &video_rx, |data| {
                #[cfg(test)]
                if let Some(memory) = &memory {
                    memory
                        .send_timeout(data.to_vec(), Duration::from_secs(6))
                        .map_err(|_| anyhow::anyhow!("Link closed"))?;
                    return Ok(());
                }
                endpoint.as_ref().context("No engine link")?.send(data)
            });
            if result.is_err()
                && let Some(endpoint) = endpoint
            {
                endpoint.close();
            }
        })?;
        Ok((
            Outbox {
                hi,
                video,
                voice: self.endpoint.clone(),
            },
            rx,
        ))
    }

    #[cfg(test)]
    pub fn pair(a: Key, b: Key) -> (Self, Self) {
        let mut hash = vec![0; 64];
        getrandom::fill(&mut hash).unwrap();
        let (left, right_rx) = bounded(64);
        let (right, left_rx) = bounded(64);
        let make = |peer, initiator, incoming, memory| Self {
            peer,
            initiator,
            member: true,
            route: "lan".into(),
            check: hash[..6].try_into().unwrap(),
            hash: hash.clone(),
            endpoint: None,
            incoming: Some(incoming),
            memory: Some(memory),
            approval: None,
        };
        (
            make(b, true, left_rx, left),
            make(a, false, right_rx, right),
        )
    }
}

fn write_loop(
    hi: &Receiver<Vec<u8>>,
    video: &Receiver<VideoJob>,
    send: impl Fn(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut job: Option<(VideoJob, usize, Instant)> = None;
    let result = (|| loop {
        while let Ok(p) = hi.try_recv() {
            send(&p)?;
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
            send(&packet)?;
            *offset = end;
            if end == len {
                j.slot.finish(len, started.elapsed());
                job = None;
            }
            continue;
        }
        select! {
            recv(hi) -> p => send(&p?)?,
            recv(video) -> j => job = Some((j?, 0, Instant::now())),
        }
    })();
    if let Some((j, ..)) = job {
        j.slot.busy.store(false, Ordering::Release);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_link_only() {
        let ip = "192.168.0.2".parse().unwrap();
        let mask = "255.255.255.0".parse().unwrap();
        for a in [
            "192.168.0.0",
            "192.168.0.2",
            "192.168.0.255",
            "192.168.1.1",
            "1.2.3.4",
            "127.0.0.1",
        ] {
            assert!(!on_link(ip, mask, a.parse().unwrap()));
        }
        assert!(on_link(ip, mask, "192.168.0.8".parse().unwrap()));
    }
    #[test]
    fn round_trip_sets_bounded_frame_window() {
        let mut d = Delivery::default();
        for (ms, n) in [(1, 5), (90, 10), (900, 30)] {
            d.quickest = [Some(Duration::from_millis(ms)), None];
            d.outstanding.clear();
            for _ in 0..n {
                assert!(d.available());
                d.outstanding.push_back((Instant::now(), 1));
            }
            assert!(!d.available());
        }
    }
    #[test]
    fn a_long_round_trip_is_not_a_queue() {
        let slot = VideoSlot::new(true);
        let start = Instant::now();
        {
            let mut d = slot.delivery.as_ref().unwrap().lock().unwrap();
            for i in 0..1500u64 {
                let sent = start + Duration::from_millis(i * 16);
                d.answered(sent, 1000, sent + Duration::from_millis(120 + i % 3));
            }
            assert_eq!(d.base(), Some(Duration::from_millis(120)));
            d.latency.as_mut().unwrap().1 = Instant::now();
        }
        assert!(slot.queueing() < Duration::from_millis(5));
        assert_eq!(slot.delivered(), 1_500_000);
    }

    #[test]
    #[ignore = "Benchmark"]
    fn transport_benchmark() {
        let (mut sender, mut receiver) = Link::pair([1; 32], [2; 32]);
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
            "in-memory link: {:.0} Mbps",
            (400u64 << 20) as f64 * 8. / secs / 1e6
        );
    }
}
