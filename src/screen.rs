//! DXGI to D3D11 scaling and NVENC on compatible PCs. A single low-latency
//! H.264 stream is shared across viewers. Changed JPEG tiles are the fallback.
use crate::{
    lan::{Outbox, VideoSlot},
    media::{Decoder, Encoder as GpuEncoder},
    rubylight::{self, Duplication, Injector, StopKey},
};
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::JpegDecoder;

pub const TILE: usize = 256;
const MAX_FRAME: usize = 48 << 20;
const Q_MIN: f32 = 30.;
const Q_MAX: f32 = 85.;
/// Still tiles are refreshed at this quality with full-resolution colour.
const Q_SHARP: u8 = 90;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Preset {
    P720,
    #[default]
    P1080,
    P1440,
    P2160,
}
impl Preset {
    pub const ALL: [Preset; 4] = [Self::P720, Self::P1080, Self::P1440, Self::P2160];
    /// The label for other people. Older versions don't know every size.
    pub fn known(self) -> Self {
        match self {
            Self::P1440 => Self::P1080,
            p => p,
        }
    }
    pub fn size(self) -> (usize, usize) {
        match self {
            Preset::P720 => (1280, 720),
            Preset::P1080 => (1920, 1080),
            Preset::P1440 => (2560, 1440),
            Preset::P2160 => (3840, 2160),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Preset::P720 => "720p",
            Preset::P1080 => "1080p",
            Preset::P1440 => "1440p",
            Preset::P2160 => "4K",
        }
    }
}

/// What the person who shares has chosen. It can change at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    pub preset: Preset,
    pub fps: u32,
    /// The most megabits per second for each viewer. 0 leaves it to Sandio.
    pub limit: u32,
}
impl Quality {
    pub const LIMITS: [u32; 5] = [0, 5, 10, 20, 40];
    /// Megabits per second that a moving picture of this size can use well.
    pub fn mbps(self) -> u32 {
        let full = match self.preset {
            Preset::P720 => 14,
            Preset::P1080 => 35,
            Preset::P1440 => 50,
            Preset::P2160 => 80,
        };
        let best = if self.fps > 30 { full } else { full * 3 / 5 };
        if self.limit == 0 {
            best
        } else {
            best.min(self.limit)
        }
    }
    /// Separate pictures need far more than video for the same motion.
    fn bits(self, hardware: bool) -> u32 {
        self.mbps() * 1_000_000 * if hardware || self.limit > 0 { 1 } else { 5 }
    }
}
impl From<Preset> for Quality {
    fn from(preset: Preset) -> Self {
        Self {
            preset,
            fps: 60,
            limit: 0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub enum Input {
    Move(u16, u16),
    Button(u8, bool),
    Wheel(bool),
    Key(u16, bool, bool),
    Text(char),
}

#[derive(Clone, Default)]
pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}
impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![0; w * h * 4],
        }
    }
}

/// The largest size within the preset that keeps the display's aspect ratio.
/// Never upscales.
pub fn fit(w: usize, h: usize, preset: Preset) -> (usize, usize) {
    fit_level(w, h, preset, 0)
}
pub fn fit_level(w: usize, h: usize, preset: Preset, level: usize) -> (usize, usize) {
    let mh = match preset {
        Preset::P720 => [720, 576, 480],
        Preset::P1080 => [1080, 900, 720],
        Preset::P1440 => [1440, 1080, 720],
        Preset::P2160 => [2160, 1440, 1080],
    }[level];
    let mw = mh * 16 / 9;
    let s = (mw as f64 / w as f64).min(mh as f64 / h as f64);
    if s >= 1. {
        return (w, h);
    }
    (
        ((w as f64 * s).round() as usize).max(2) & !1,
        ((h as f64 * s).round() as usize).max(2) & !1,
    )
}

/// Box filter: each output pixel averages the source pixels it covers.
pub fn resize(src: &[u8], sw: usize, sh: usize, dst: &mut Canvas) {
    let (dw, dh) = (dst.w, dst.h);
    if (sw, sh) == (dw, dh) {
        dst.px.copy_from_slice(&src[..dw * dh * 4]);
        return;
    }
    let xs: Vec<(usize, usize)> = (0..dw)
        .map(|x| {
            let a = x * sw / dw;
            (a, ((x + 1) * sw / dw).max(a + 1) - a)
        })
        .collect();
    dst.px
        .par_chunks_mut(dw * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let y0 = y * sh / dh;
            let y1 = ((y + 1) * sh / dh).max(y0 + 1);
            for (out, &(x0, n)) in row.as_chunks_mut::<4>().0.iter_mut().zip(&xs) {
                let mut acc = [0u32; 4];
                for sy in y0..y1 {
                    let base = (sy * sw + x0) * 4;
                    for p in src[base..base + n * 4].as_chunks::<4>().0 {
                        for c in 0..4 {
                            acc[c] += u32::from(p[c]);
                        }
                    }
                }
                let count = (n * (y1 - y0)) as u32;
                for c in 0..4 {
                    out[c] = ((acc[c] + count / 2) / count) as u8;
                }
            }
        });
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub cols: usize,
    pub rows: usize,
}
impl Grid {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            cols: w.div_ceil(TILE),
            rows: h.div_ceil(TILE),
        }
    }
    pub fn len(&self) -> usize {
        self.cols * self.rows
    }
    pub fn rect(&self, i: usize) -> (usize, usize, usize, usize) {
        let (x, y) = (i % self.cols * TILE, i / self.cols * TILE);
        (x, y, TILE.min(self.w - x), TILE.min(self.h - y))
    }
}

pub fn changed(prev: &Canvas, cur: &Canvas, g: &Grid) -> Vec<bool> {
    (0..g.len())
        .into_par_iter()
        .map(|i| {
            let (x, y, tw, th) = g.rect(i);
            (y..y + th).any(|r| {
                let a = (r * g.w + x) * 4;
                prev.px[a..a + tw * 4] != cur.px[a..a + tw * 4]
            })
        })
        .collect()
}

pub fn encode_tile(c: &Canvas, g: &Grid, i: usize, q: u8, sharp: bool) -> Vec<u8> {
    let (x, y, tw, th) = g.rect(i);
    let mut buf = Vec::with_capacity(tw * th * 4);
    for r in y..y + th {
        let a = (r * c.w + x) * 4;
        buf.extend_from_slice(&c.px[a..a + tw * 4]);
    }
    let mut out = Vec::with_capacity(tw * th / 3);
    let mut enc = Encoder::new(&mut out, q);
    enc.set_sampling_factor(if sharp {
        SamplingFactor::F_1_1
    } else {
        SamplingFactor::F_2_2
    });
    if enc
        .encode(&buf, tw as u16, th as u16, ColorType::Bgra)
        .is_err()
    {
        out.clear();
    }
    out
}

/// Wire format: version, width, height, tile size, count, then per tile its
/// index, length and JPEG bytes. All integers are little endian.
pub fn pack(g: &Grid, tiles: &[(usize, &[u8])]) -> Vec<u8> {
    let size: usize = tiles.iter().map(|t| t.1.len() + 6).sum();
    let mut out = Vec::with_capacity(9 + size);
    out.push(1);
    for v in [g.w, g.h, TILE, tiles.len()] {
        out.extend((v as u16).to_le_bytes());
    }
    for (i, data) in tiles {
        out.extend((*i as u16).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
    }
    out
}

type TileData<'a> = Vec<(usize, &'a [u8])>;
fn unpack(frame: &[u8]) -> Result<(Grid, TileData<'_>)> {
    let u16_at = |i: usize| -> Result<usize> {
        Ok(u16::from_le_bytes(frame.get(i..i + 2).context("short frame")?.try_into()?) as usize)
    };
    ensure!(frame.first() == Some(&1), "Unknown video format");
    let (w, h, tile, n) = (u16_at(1)?, u16_at(3)?, u16_at(5)?, u16_at(7)?);
    ensure!(tile == TILE && w > 0 && h > 0 && w <= 3840 && h <= 2160);
    let g = Grid::new(w, h);
    let mut tiles = Vec::with_capacity(n);
    let mut at = 9;
    for _ in 0..n {
        let i = u16_at(at)?;
        let len = u32::from_le_bytes(frame.get(at + 2..at + 6).context("short")?.try_into()?);
        at += 6;
        let data = frame.get(at..at + len as usize).context("short tile")?;
        at += len as usize;
        ensure!(i < g.len());
        tiles.push((i, data));
    }
    Ok((g, tiles))
}

fn decode_tile(data: &[u8], tw: usize, th: usize) -> Result<Vec<u8>> {
    let opts = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::BGRA)
        .set_max_width(TILE)
        .set_max_height(TILE);
    let mut d = JpegDecoder::new_with_options(ZCursor::new(data), opts);
    let px = d.decode().map_err(|e| anyhow::anyhow!("{e:?}"))?;
    ensure!(d.dimensions() == Some((tw, th)) && px.len() == tw * th * 4);
    Ok(px)
}

/// Applies one or more frames, decoding only the newest copy of each tile.
pub fn apply(canvas: &mut Canvas, frames: &[Vec<u8>]) -> Result<()> {
    let mut latest: HashMap<usize, &[u8]> = HashMap::new();
    let mut grid = Grid::new(canvas.w.max(1), canvas.h.max(1));
    for f in frames {
        let (g, tiles) = unpack(f)?;
        if (g.w, g.h) != (canvas.w, canvas.h) || canvas.px.len() != g.w * g.h * 4 {
            *canvas = Canvas::new(g.w, g.h);
            latest.clear();
        }
        grid = g;
        latest.extend(tiles);
    }
    let decoded: Vec<(usize, Result<Vec<u8>>)> = latest
        .into_par_iter()
        .map(|(i, data)| {
            let (_, _, tw, th) = grid.rect(i);
            (i, decode_tile(data, tw, th))
        })
        .collect();
    for (i, px) in decoded {
        let px = px?;
        let (x, y, tw, th) = grid.rect(i);
        for r in 0..th {
            let a = ((y + r) * canvas.w + x) * 4;
            canvas.px[a..a + tw * 4].copy_from_slice(&px[r * tw * 4..(r + 1) * tw * 4]);
        }
    }
    Ok(())
}

/// Moves JPEG quality toward the per-frame byte budget.
pub struct Rate {
    pub q: f32,
}
impl Rate {
    pub fn update(&mut self, bytes: usize, tiles: usize, total: usize, budget: f64) {
        if tiles == 0 {
            return;
        }
        let ratio = bytes as f64 / budget.max(1.);
        if ratio > 1.1 {
            self.q -= (ratio.log2() * 14.).clamp(1., 15.) as f32;
        } else if ratio < 0.55 && tiles * 4 >= total {
            self.q += 1.5;
        } else if ratio < 0.85 {
            self.q += 0.5;
        }
        self.q = self.q.clamp(Q_MIN, Q_MAX);
    }
}

#[derive(Clone)]
pub struct Viewer {
    pub h264: bool,
    pub synced: Arc<AtomicBool>,
    pub audio: bool,
    pub id: u64,
    pub out: Outbox,
    pub slot: Arc<VideoSlot>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Stats {
    pub hardware: bool,
    pub width: usize,
    pub height: usize,
    pub fps: f32,
    pub mbps: f32,
    pub quality: u8,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, Debug)]
pub struct Report {
    pub fps: f32,
    pub mbps: f32,
    pub dropped: u64,
}
/// One bounded WGC read on a worker, independent of encoder and viewer demand.
pub fn thumbnail(target: crate::sources::Target) -> Option<(Arc<RenderImage>, bool)> {
    if target.minimized() || !rubylight::desktop_active() {
        return None;
    }
    let mut capture = Duplication::peek(target).ok()?;
    let frame = capture.preview().ok()??;
    Some((
        Arc::new(RenderImage::new([image::Frame::new(frame)])),
        capture.outlined(),
    ))
}

pub struct Host {
    reports: Mutex<HashMap<u64, (Report, Instant)>>,
    quality: Mutex<Quality>,
    source: Mutex<crate::sources::Target>,
    pub stop: Arc<AtomicBool>,
    pub paused: AtomicBool,
    pub audio: AtomicBool,
    viewers: Mutex<Vec<Viewer>>,
    control: Mutex<Option<(u64, u64, Injector)>>,
    serial: AtomicU64,
    pub stats: Mutex<Stats>,
}
impl Host {
    #[cfg(test)]
    pub fn first_viewer(&self) -> Viewer {
        self.viewers.lock().unwrap()[0].clone()
    }
    pub fn new(quality: Quality) -> Arc<Self> {
        Arc::new(Self {
            quality: Mutex::new(quality),
            source: Mutex::default(),
            reports: Mutex::default(),
            stop: Arc::new(AtomicBool::new(false)),
            paused: AtomicBool::new(false),
            audio: AtomicBool::new(false),
            viewers: Mutex::new(vec![]),
            control: Mutex::new(None),
            serial: AtomicU64::new(0),
            stats: Mutex::new(Stats::default()),
        })
    }
    pub fn quality(&self) -> Quality {
        *self.quality.lock().unwrap()
    }
    pub fn set_quality(&self, quality: Quality) {
        *self.quality.lock().unwrap() = quality
    }
    pub fn target(&self) -> crate::sources::Target {
        *self.source.lock().unwrap()
    }
    pub fn select(&self, target: crate::sources::Target) {
        let mut c = self.control.lock().unwrap();
        *c = None;
        *self.source.lock().unwrap() = target;
    }
    pub fn report(&self, id: u64, report: Report) {
        self.reports
            .lock()
            .unwrap()
            .insert(id, (report, Instant::now()));
    }
    #[cfg(test)]
    pub fn metrics(&self, id: u64) -> (Option<Report>, Option<Duration>, u64) {
        let data = self
            .reports
            .lock()
            .unwrap()
            .get(&id)
            .filter(|(_, t)| t.elapsed() < Duration::from_secs(3))
            .map(|(s, _)| *s);
        let list = self.viewers.lock().unwrap();
        let Some(v) = list.iter().find(|v| v.id == id) else {
            return (None, None, 0);
        };
        (
            data,
            v.slot.latency(),
            v.slot.skipped.load(Ordering::Relaxed),
        )
    }
    pub fn add_viewer(&self, v: Viewer) {
        self.reports.lock().unwrap().remove(&v.id);
        v.slot.skipped.store(0, Ordering::Relaxed);
        let mut list = self.viewers.lock().unwrap();
        list.retain(|x| x.id != v.id);
        list.push(v);
    }
    /// Returns true when the departing viewer had control.
    pub fn remove_viewer(&self, id: u64) -> bool {
        self.viewers.lock().unwrap().retain(|x| x.id != id);
        let mut c = self.control.lock().unwrap();
        if c.as_ref().is_some_and(|c| c.0 == id) {
            *c = None;
            return true;
        }
        false
    }
    pub fn audio_needed(&self) -> bool {
        self.audio.load(Ordering::Acquire)
            && !self.stop.load(Ordering::Acquire)
            && !self.paused.load(Ordering::Acquire)
            && self.viewers.lock().unwrap().iter().any(|v| v.audio)
    }
    pub fn send_target_audio(&self, target: crate::sources::Target, frame: &[u8]) {
        let current = self.source.lock().unwrap();
        if *current == target && target.available() {
            self.send_audio(frame);
        }
    }
    fn send_audio(&self, frame: &[u8]) {
        if !self.audio_needed() {
            return;
        }
        for v in self.viewers.lock().unwrap().iter().filter(|v| v.audio) {
            if v.out.hi.len() < 12 {
                v.out.try_send(frame.to_vec())
            }
        }
    }
    pub fn fallback(&self, id: u64) {
        if let Some(v) = self.viewers.lock().unwrap().iter_mut().find(|v| v.id == id) {
            v.h264 = false
        }
    }
    pub fn viewers(&self) -> Vec<u64> {
        self.viewers.lock().unwrap().iter().map(|v| v.id).collect()
    }
    pub fn delivery_delay(&self) -> Option<Duration> {
        self.viewers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|v| v.slot.latency())
            .max()
    }
    /// Grants keyboard and mouse to one viewer (or nobody). Returns the
    /// serial the viewer must quote with each input.
    pub fn grant(&self, id: Option<u64>) -> Option<(u64, u64)> {
        let mut c = self.control.lock().unwrap();
        *c = None;
        if self.paused.load(Ordering::Acquire) || self.stop.load(Ordering::Acquire) {
            return None;
        }
        if self.target() != crate::sources::Target::Primary {
            return None;
        }
        let id = id.filter(|id| self.viewers().contains(id))?;
        let serial = self.serial.fetch_add(1, Ordering::Relaxed) + 1;
        *c = Some((id, serial, Injector::new()));
        Some((id, serial))
    }
    pub fn set_paused(&self, paused: bool) -> bool {
        let changed = self.paused.swap(paused, Ordering::AcqRel) != paused;
        if changed && paused {
            self.grant(None);
            *self.stats.lock().unwrap() = Stats::default();
        }
        changed
    }
    pub fn controller(&self) -> Option<u64> {
        self.control.lock().unwrap().as_ref().map(|c| c.0)
    }
    pub fn inject(&self, id: u64, serial: u64, input: Input) {
        if self.stop.load(Ordering::Acquire)
            || self.paused.load(Ordering::Acquire)
            || !rubylight::desktop_active()
        {
            return;
        }
        if let Some((who, s, injector)) = self.control.lock().unwrap().as_mut()
            && *who == id
            && *s == serial
        {
            injector.input(input);
        }
    }
}

struct Track {
    dirty: Vec<bool>,
    sent_q: Vec<u8>,
}

const START: u32 = 12_000_000;
const LEAST: u32 = 1_500_000;

/// Picks how many bits to send. A long way to a viewer is normal: only frames that pile up
/// on top of it, or go missing, mean too much. Then it follows what really arrived, and
/// carefully looks for more.
struct Pace {
    bits: u32,
    level: usize,
    /// The rate at which the link filled up the last time.
    full: Option<u32>,
    wait: u8,
    calm: u32,
    /// How often in a row it was too slow while hardly anything was sent.
    stuck: u8,
    votes: i8,
}
impl Pace {
    fn new(bits: u32) -> Self {
        Self {
            bits,
            level: 0,
            full: None,
            wait: 0,
            calm: 0,
            stuck: 0,
            votes: 0,
        }
    }
    fn changed(&mut self) {
        self.level = 0;
        self.votes = 0;
        self.bits = self.bits.max(START);
    }
    /// `got` and `sent` are bits per second that a viewer confirmed and was sent.
    fn update(
        &mut self,
        top: u32,
        queue: Duration,
        blocked: u32,
        (got, sent): (f64, f64),
        interval: Duration,
    ) {
        let late = (interval * 2).max(Duration::from_millis(45));
        if queue > late || blocked >= 4 {
            self.calm = 0;
            // The last step needs a moment before it shows.
            if self.wait > 0 && queue < late * 5 {
                self.wait -= 1;
                return;
            }
            let bits = f64::from(self.bits);
            // Hardly anything moves, so a hiccup of the network isn't caused by this stream.
            // Only when it lasts, the link can't even carry that little.
            let little = sent * 3. < bits;
            if little {
                self.stuck += 1;
                if self.stuck < 4 {
                    return;
                }
            }
            self.stuck = 0;
            self.bits = (got * 0.88).clamp(bits * 0.5, bits * 0.88) as u32;
            self.full = Some(self.bits);
            self.wait = 2;
        } else {
            self.wait = 0;
            self.stuck = 0;
            self.calm += 1;
            if self.calm > 50 {
                self.full = None;
            }
            // A still screen says nothing about what the link can carry.
            if blocked == 0 && queue < late / 2 && got * 3. > f64::from(self.bits) {
                let step = match self.full {
                    None => self.bits / 4,
                    Some(full) if self.bits < full / 10 * 9 => self.bits / 7,
                    Some(_) => self.bits / 50,
                };
                self.bits += step.max(50_000);
            } else if self.calm > 8 && self.full.is_none() && self.bits < START {
                // Nothing proves the link is slow any more: as good as a new share.
                self.bits += self.bits / 4;
            }
        }
        self.bits = self.bits.clamp(LEAST.min(top), top);
    }
    /// A smaller sharp picture beats a large smeared one.
    fn resize(&mut self, quality: Quality, hardware: bool) {
        let need = |level: usize| {
            let (_, h) = fit_level(7680, 4320, quality.preset, level);
            let pixels = (h * h * 16 / 9) as f64 * f64::from(quality.fps);
            pixels * if hardware { 0.04 } else { 0.2 }
        };
        let bits = f64::from(self.bits);
        if self.level < 2 && bits < need(self.level) {
            self.votes = self.votes.max(0) + 1;
        } else if self.level > 0 && bits > need(self.level - 1) * 1.4 {
            self.votes = self.votes.min(0) - 1;
        } else {
            self.votes = 0;
        }
        if self.votes >= 3 {
            self.level += 1;
            self.votes = 0;
        } else if self.votes <= -5 {
            self.level -= 1;
            self.votes = 0;
        }
    }
}

/// Pointer delivery is independent of the video encoder and display cadence.
/// Busy links skip old locations and retry only the latest location.
pub fn cursor_worker(host: &Host) {
    let mut sent = HashMap::new();
    while !host.stop.load(Ordering::Acquire) {
        let desktop = host.target() == crate::sources::Target::Primary;
        let viewers = host.viewers.lock().unwrap();
        if viewers.is_empty() || host.paused.load(Ordering::Acquire) || !rubylight::desktop_active()
        {
            drop(viewers);
            sent.clear();
            thread::sleep(Duration::from_millis(40));
            continue;
        }
        let (w, h) = rubylight::primary_size();
        let point = desktop
            .then(rubylight::cursor)
            .flatten()
            .and_then(|(x, y)| {
                if !(0..w).contains(&x) || !(0..h).contains(&y) {
                    return None;
                }
                let scale =
                    |pos: i32, dim: i32| (pos as u64 * 65535 / (dim - 1).max(1) as u64) as u16;
                Some((scale(x, w), scale(y, h)))
            });
        let now = Instant::now();
        sent.retain(|id, _| viewers.iter().any(|v| v.id == *id));
        for v in viewers.iter() {
            if v.out.hi.len() > 3
                || sent.get(&v.id).is_some_and(|&(p, at)| {
                    p == point && now.duration_since(at) < Duration::from_secs(1)
                })
            {
                continue;
            }
            let (x, y) = point.unwrap_or_default();
            let mut p = vec![4, u8::from(point.is_some())];
            p.extend(x.to_le_bytes());
            p.extend(y.to_le_bytes());
            if v.out.hi.try_send(p).is_ok() {
                sent.insert(v.id, (point, now));
            }
        }
        drop(viewers);
        thread::sleep(Duration::from_millis(8));
    }
}

/// Runs until the share stops. Capture idles while nobody is watching.
pub fn capture(host: &Host, changed_state: impl Fn(bool)) -> Result<()> {
    let paused = |on| {
        if host.set_paused(on) {
            changed_state(on)
        }
    };
    let mut target = host.target();
    let _runtime = crate::sources::Runtime::start();
    let key = StopKey::register()
        .map_err(|_| anyhow::anyhow!("F8 is busy. Free that shortcut and try again."))?;
    let mut quality = host.quality();
    let mut interval = Duration::from_secs_f64(1. / f64::from(quality.fps));
    let mut gpu: Option<GpuEncoder> = None;
    let mut disabled = false;
    let mut hardware = false;
    let mut flush_at = None;
    let mut desktop: Option<Duplication> = None;
    let mut raw = Vec::new();
    let (mut prev, mut cur) = (Canvas::default(), Canvas::default());
    let mut have = false;

    let mut tracks: HashMap<u64, Track> = HashMap::new();
    let mut stable: Vec<u32> = vec![];
    let mut rate = Rate { q: 70. };
    let mut blocked = 0u32;
    let mut busy: Option<Instant> = None;
    let mut last_adjust = Instant::now();
    let mut last_key = None;
    let mut dynamic = true;
    let mut pace = Pace::new(START);
    let mut confirmed = HashMap::new();
    let mut next = Instant::now();

    let mut opened = Instant::now();
    let mut retry = Instant::now();
    let (mut window, mut sent_bytes, mut sent_frames) = (Instant::now(), 0usize, 0u32);
    while !host.stop.load(Ordering::Acquire) && !key.pressed() {
        let selected = host.target();
        if selected != target {
            target = selected;
            desktop = None;
            gpu = None;
            disabled = false;
            retry = Instant::now();
            paused(true);
        }
        let wanted = host.quality();
        if wanted != quality {
            if wanted.preset != quality.preset || wanted.fps != quality.fps {
                // A new encoder starts with a whole picture.
                gpu = None;
                flush_at = None;
                have = false;
            }
            quality = wanted;
            interval = Duration::from_secs_f64(1. / f64::from(quality.fps));
            pace.changed();
        }
        if !target.available() {
            anyhow::bail!("The shared window or display was closed.")
        }
        if target.minimized() {
            paused(true);
            desktop = None;
            thread::sleep(Duration::from_millis(120));
            continue;
        }
        let viewers = host.viewers.lock().unwrap().clone();
        let enable = !disabled && !viewers.is_empty() && viewers.iter().all(|v| v.h264);
        if enable != hardware || desktop.is_none() {
            gpu = None;
            flush_at = None;
            desktop = None;
            hardware = enable;
        }
        if viewers.is_empty() {
            desktop = None;
            paused(false);

            have = false;
            tracks.clear();
            *host.stats.lock().unwrap() = Stats::default();
            thread::sleep(Duration::from_millis(40));
            continue;
        }
        if Instant::now() < retry {
            thread::sleep(Duration::from_millis(35));
            continue;
        }
        if !rubylight::desktop_active() {
            paused(true);
            desktop = None;
            retry = Instant::now() + Duration::from_millis(300);
            continue;
        }
        if desktop.is_none() {
            // Every viewer needs a complete new picture after a desktop switch.
            tracks.clear();
            have = false;

            match Duplication::open(target) {
                Ok(d) => desktop = Some(d),
                Err(_)
                    if target != crate::sources::Target::Primary && rubylight::desktop_active() =>
                {
                    anyhow::bail!(
                        "Windows could not capture this source. Try another window or screen."
                    )
                }
                Err(_) => {
                    paused(true);
                    retry = Instant::now() + Duration::from_millis(700);
                    continue;
                }
            }
            opened = Instant::now();
            last_adjust = opened;
            last_key = None;
            blocked = 0;
            busy = None;
            next = opened;
            (window, sent_bytes, sent_frames) = (opened, 0, 0);
        }
        tracks.retain(|id, _| viewers.iter().any(|v| v.id == *id));

        let now = Instant::now();
        if now < next {
            thread::sleep((next - now).min(Duration::from_millis(4)));
            continue;
        }
        // Skip expired deadlines instead of sending a burst after a long frame.
        next = (next + interval).max(now + interval / 2);
        let ready = viewers.iter().filter(|v| v.slot.available()).count();
        if ready == viewers.len() {
            busy = None;
        } else if busy.get_or_insert(now).elapsed() >= interval {
            // Busy for a whole frame. A shorter moment only means that the last one went out late.
            busy = Some(now);
            for v in &viewers {
                if !v.slot.available() {
                    v.slot.skipped.fetch_add(1, Ordering::Relaxed);
                }
            }
            blocked += 1;
        }
        if now.duration_since(last_adjust) >= Duration::from_millis(600) {
            let secs = now.duration_since(last_adjust).as_secs_f64();
            let queue = viewers
                .iter()
                .map(|v| v.slot.queueing())
                .max()
                .unwrap_or_default();
            let mut got = f64::INFINITY;
            let mut sent = 0f64;
            confirmed.retain(|id, _| viewers.iter().any(|v| v.id == *id));
            for v in &viewers {
                let total = (v.slot.delivered(), v.slot.offered());
                if let Some(before) = confirmed.insert(v.id, total) {
                    got = got.min((total.0.saturating_sub(before.0)) as f64 * 8. / secs);
                    sent = sent.max((total.1.saturating_sub(before.1)) as f64 * 8. / secs);
                }
            }
            pace.update(
                quality.bits(hardware),
                queue,
                blocked,
                (got, sent),
                interval,
            );
            pace.resize(quality, hardware);
            if let Some(enc) = &mut gpu
                && dynamic
                && pace.bits != enc.bitrate
            {
                dynamic = enc.set_rate(pace.bits);
            }
            last_adjust = now;
            blocked = 0;
        }
        // Leave the latest desktop update in DXGI until someone can take it.
        // In particular, never advance a lone viewer's reference chain on a miss.
        if ready == 0 {
            next = now + Duration::from_millis(2);
            continue;
        }
        let wait_ms = (interval.as_millis() as u32).clamp(9, 24);
        if hardware {
            let d = desktop.as_mut().unwrap();
            let tex = match d.surface(wait_ms) {
                Ok(t) => t,
                Err(_) => {
                    paused(true);
                    desktop = None;
                    retry = Instant::now() + Duration::from_millis(250);
                    continue;
                }
            };
            let resize = tex.is_some() && gpu.as_ref().is_some_and(|enc| enc.level != pace.level);
            // Whole pictures are large. One slow viewer must not fill everyone's link with them.
            let apart = Duration::from_millis(if viewers.len() > 1 { 1000 } else { 250 });
            let key = gpu.is_none()
                || resize
                || (last_key.is_none_or(|at: Instant| at.elapsed() >= apart)
                    && viewers
                        .iter()
                        .any(|v| !v.synced.load(Ordering::Acquire) && v.slot.available()));
            // Some decoders keep the most recent frame until the next packet.
            // Flush it once when the desktop goes still, including a late join.
            let flush = flush_at.is_some_and(|deadline| now >= deadline);
            if tex.is_some() || ((key || flush) && gpu.is_some()) {
                flush_at = if tex.is_some() || key {
                    Some(now + Duration::from_millis(90))
                } else {
                    None
                };
                let result = (|| -> Result<_> {
                    if resize || gpu.is_none() {
                        gpu = None;
                        pace.bits = pace.bits.min(quality.bits(true));
                        gpu = Some(GpuEncoder::new(
                            tex.as_ref().unwrap(),
                            quality,
                            pace.bits,
                            pace.level,
                        )?);
                    }
                    let enc = gpu.as_mut().unwrap();

                    enc.frame(tex.as_ref(), key)
                })();
                drop(tex);
                if d.release_frame().is_err() {
                    desktop = None;
                    paused(true);
                    continue;
                }
                match result {
                    Ok(frame) => {
                        if target != host.target() || !rubylight::desktop_active() {
                            desktop = None;
                            paused(true);
                            continue;
                        }
                        paused(false);
                        if key {
                            last_key = Some(now);
                        }
                        let data = Arc::new(frame);
                        for v in &viewers {
                            if !key && !v.synced.load(Ordering::Acquire) {
                                if v.slot.available() {
                                    v.slot.skipped.fetch_add(1, Ordering::Relaxed);
                                }
                                continue;
                            }
                            if !v.slot.queue(&v.out, data.clone()) {
                                v.synced.store(false, Ordering::Release);
                            } else {
                                v.synced.store(true, Ordering::Release);
                                sent_frames += 1;
                                sent_bytes += data.len();
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("Falling back to JPEG: {e}");
                        disabled = true;
                        continue;
                    }
                }
            } else if gpu.is_none() && opened.elapsed() > Duration::from_secs(5) {
                paused(true);
                desktop = None;
            }
            if window.elapsed() >= Duration::from_secs(1)
                && let Some(enc) = &gpu
            {
                let secs = window.elapsed().as_secs_f32() * viewers.len() as f32;
                *host.stats.lock().unwrap() = Stats {
                    hardware: true,
                    width: enc.size.0,
                    height: enc.size.1,
                    fps: sent_frames as f32 / secs,
                    mbps: sent_bytes as f32 * 8. / 1e6 / secs,
                    quality: 0,
                };
                (window, sent_bytes, sent_frames) = (Instant::now(), 0, 0);
            }
            continue;
        }
        // Allow DXGI a short interval after releasing the previous surface.
        // A zero-timeout poll can miss every other presentation on Windows.
        let grabbed = match desktop.as_mut().unwrap().next_into(&mut raw, wait_ms) {
            Ok(v) => v,
            Err(_) => {
                paused(true);
                desktop = None;
                retry = Instant::now() + Duration::from_millis(250);
                continue;
            }
        };
        if target != host.target() || !rubylight::desktop_active() {
            continue;
        }
        if let Some((sw, sh)) = grabbed {
            paused(false);
            let src = (sw as usize, sh as usize);
            let (w, h) = fit_level(src.0, src.1, quality.preset, pace.level);
            if (cur.w, cur.h) != (w, h) {
                cur = Canvas::new(w, h);
                have = false;
            }
            resize(&raw, src.0, src.1, &mut cur);
            let g = Grid::new(w, h);
            let diff = if have && (prev.w, prev.h) == (w, h) {
                changed(&prev, &cur, &g)
            } else {
                stable = vec![0; g.len()];
                for t in tracks.values_mut() {
                    *t = Track {
                        dirty: vec![true; g.len()],
                        sent_q: vec![0; g.len()],
                    };
                }
                vec![true; g.len()]
            };
            for (s, d) in stable.iter_mut().zip(&diff) {
                *s = if *d { 0 } else { s.saturating_add(1) };
            }
            for t in tracks.values_mut() {
                for (a, b) in t.dirty.iter_mut().zip(&diff) {
                    *a |= *b;
                }
            }
            std::mem::swap(&mut prev, &mut cur);
            have = true;
        } else if have {
            // DXGI stops publishing on a still desktop. Count those periods too.
            for s in &mut stable {
                *s = s.saturating_add(1);
            }
        } else {
            if opened.elapsed() > Duration::from_secs(5) {
                paused(true);
                desktop = None;
                retry = Instant::now() + Duration::from_millis(500);
            }
            continue;
        }
        let g = Grid::new(prev.w, prev.h);
        for v in &viewers {
            tracks.entry(v.id).or_insert_with(|| Track {
                dirty: vec![true; g.len()],
                sent_q: vec![0; g.len()],
            });
        }
        // Each ready viewer gets every tile that changed since its last frame,
        // plus a few still tiles refreshed at high quality.
        let q = rate.q.round() as u8;
        let settle = quality.fps / 3;
        let mut plans: Vec<(&Viewer, Vec<(usize, bool)>)> = vec![];
        for v in viewers.iter().filter(|v| v.slot.available()) {
            let t = &tracks[&v.id];
            let mut list: Vec<(usize, bool)> = (0..g.len())
                .filter(|&i| t.dirty[i])
                .map(|i| (i, false))
                .collect();
            if list.len() * 4 < g.len() {
                let budget = g.len() / 6 + 1;
                list.extend(
                    (0..g.len())
                        .filter(|&i| !t.dirty[i] && stable[i] >= settle && t.sent_q[i] < Q_SHARP)
                        .take(budget)
                        .map(|i| (i, true)),
                );
            }
            if !list.is_empty() {
                plans.push((v, list));
            }
        }
        if plans.is_empty() {
            if window.elapsed() >= Duration::from_secs(1) {
                let secs = window.elapsed().as_secs_f32() * viewers.len() as f32;
                *host.stats.lock().unwrap() = Stats {
                    hardware: false,
                    width: g.w,
                    height: g.h,
                    fps: sent_frames as f32 / secs,
                    mbps: sent_bytes as f32 * 8. / 1e6 / secs,
                    quality: rate.q.round() as u8,
                };
                (window, sent_bytes, sent_frames) = (Instant::now(), 0, 0);
            }
            continue;
        }
        let mut wanted: Vec<(usize, bool)> = plans.iter().flat_map(|p| p.1.clone()).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let encoded: HashMap<(usize, bool), Vec<u8>> = wanted
            .par_iter()
            .map(|&(i, sharp)| {
                let quality = if sharp { Q_SHARP } else { q };
                ((i, sharp), encode_tile(&prev, &g, i, quality, sharp))
            })
            .collect();
        let mut motion = (0usize, 0usize);
        for (v, list) in &plans {
            let tiles: Vec<(usize, &[u8])> = list
                .iter()
                .map(|k| (k.0, encoded[k].as_slice()))
                .filter(|t| !t.1.is_empty())
                .collect();
            let frame = Arc::new(pack(&g, &tiles));
            let fresh: usize = list.iter().filter(|k| !k.1).map(|k| encoded[k].len()).sum();
            let count = list.iter().filter(|k| !k.1).count();
            if fresh > motion.0 {
                motion = (fresh, count);
            }
            let len = frame.len();
            if !v.slot.queue(&v.out, frame) {
                continue;
            }
            sent_bytes += len;
            sent_frames += 1;
            let t = tracks.get_mut(&v.id).unwrap();
            for &(i, sharp) in list {
                t.dirty[i] = false;
                t.sent_q[i] = if sharp { Q_SHARP } else { q };
            }
        }
        let budget = f64::from(pace.bits) / 8. / f64::from(quality.fps);
        rate.update(motion.0, motion.1, g.len(), budget);
        if window.elapsed() >= Duration::from_secs(1) {
            let secs = window.elapsed().as_secs_f32();
            let per_viewer = sent_frames as f32 / viewers.len() as f32;
            *host.stats.lock().unwrap() = Stats {
                hardware: false,
                width: g.w,
                height: g.h,
                fps: per_viewer / secs,
                mbps: sent_bytes as f32 * 8. / 1e6 / secs / viewers.len() as f32,
                quality: rate.q.round() as u8,
            };
            (window, sent_bytes, sent_frames) = (Instant::now(), 0, 0);
        }
    }
    Ok(())
}

/// The newest decoded picture, handed to the UI without queueing.
#[derive(Default)]
pub struct Picture {
    pub dropped: AtomicU64,
    pub bytes: AtomicU64,
    pub updates: AtomicU64,
    pub gpu_decode: AtomicBool,
    pub audio: crate::stream_audio::Playback,
    pub frame: Mutex<Option<Arc<RenderImage>>>,
    pub pending: AtomicBool,
    pub stats: Mutex<Stats>,
    pub cursor: Mutex<Option<(f32, f32)>>,
    pub cursor_pending: AtomicBool,
}

/// Reassembles chunked frames on the viewer side.
#[derive(Default)]
pub struct Assembler {
    partial: Vec<u8>,
}
impl Assembler {
    pub fn is_empty(&self) -> bool {
        self.partial.is_empty()
    }
    pub fn push(&mut self, packet: &[u8]) -> Result<Option<Vec<u8>>> {
        ensure!(packet.len() >= 2 && packet[1] <= 1);
        ensure!(
            self.partial.len() + packet.len() - 2 <= MAX_FRAME,
            "Frame too large"
        );
        self.partial.extend_from_slice(&packet[2..]);
        Ok((packet[1] == 1).then(|| std::mem::take(&mut self.partial)))
    }
}

pub struct ReceivedFrame {
    pub data: Vec<u8>,
    pub receipt: Option<crossbeam_channel::Sender<Vec<u8>>>,
}
impl Drop for ReceivedFrame {
    fn drop(&mut self) {
        // Return credit even on decoder fallback, switch or shutdown.
        if let Some(tx) = &self.receipt {
            let _ = tx.send(vec![9]);
        }
    }
}

/// Decodes frames until the sender hangs up. Calls `ready` when a new
/// picture is waiting and the UI hasn't been told yet.
pub fn view(
    rx: crossbeam_channel::Receiver<ReceivedFrame>,
    picture: Arc<Picture>,
    ready: impl Fn() -> bool,
    fallback: impl Fn(),
) {
    let mut canvas = Canvas::default();
    let mut decoder = None;
    let mut failed = false;
    let (mut window, mut bytes, mut frames) = (Instant::now(), 0usize, 0u32);
    loop {
        let first = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(f) => Some(f),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => None,
            Err(_) => return,
        };
        if let Some(first) = first {
            // Process every H.264 reference, but only convert the newest picture.
            // For JPEG, apply() decodes just the newest version of each tile.
            // Hold the receipts through conversion so a slow viewer bounds the sender.
            let mut packets = vec![first];
            packets.extend(rx.try_iter().take(2));
            let mut updated = false;
            let mut tiles = Vec::new();
            for packet in &mut packets {
                let f = std::mem::take(&mut packet.data);
                bytes += f.len();
                picture.bytes.fetch_add(f.len() as u64, Ordering::Relaxed);
                if f.first() == Some(&2) {
                    if failed {
                        continue;
                    }
                    match Decoder::read(&mut decoder, &f) {
                        Ok(true) => {
                            if updated {
                                picture.dropped.fetch_add(1, Ordering::Relaxed);
                            }
                            updated = true;
                            tiles.clear();
                        }
                        Ok(false) => continue,
                        Err(err) => {
                            eprintln!("Video fallback: {err}");
                            failed = true;
                            fallback();
                            continue;
                        }
                    }
                } else {
                    decoder = None;
                    if updated {
                        picture.dropped.fetch_add(1, Ordering::Relaxed);
                    }
                    tiles.push(f);
                    updated = true;
                }
            }
            if !updated {
                continue;
            }
            if !tiles.is_empty() {
                if apply(&mut canvas, &tiles).is_err() {
                    continue;
                }
            } else if let Some(d) = &decoder
                && d.copy_to(&mut canvas).is_err()
            {
                failed = true;
                fallback();
                continue;
            }
            picture.gpu_decode.store(
                decoder.as_ref().is_some_and(|d| d.accelerated),
                Ordering::Release,
            );
            frames += 1;
            let pixels = if decoder.is_some() {
                std::mem::take(&mut canvas.px)
            } else {
                canvas.px.clone()
            };
            let Some(img) = image::RgbaImage::from_raw(canvas.w as u32, canvas.h as u32, pixels)
            else {
                return;
            };
            if picture
                .frame
                .lock()
                .unwrap()
                .replace(Arc::new(RenderImage::new([image::Frame::new(img)])))
                .is_some()
            {
                picture.dropped.fetch_add(1, Ordering::Relaxed);
            } else {
                picture.updates.fetch_add(1, Ordering::Relaxed);
            }
            if !picture.pending.swap(true, Ordering::AcqRel) && !ready() {
                return;
            }
        }
        if window.elapsed() >= Duration::from_secs(1) {
            let secs = window.elapsed().as_secs_f32();
            *picture.stats.lock().unwrap() = Stats {
                hardware: decoder.is_some(),
                width: canvas.w,
                height: canvas.h,
                fps: frames as f32 / secs,
                mbps: bytes as f32 * 8. / 1e6 / secs,
                quality: 0,
            };
            (window, bytes, frames) = (Instant::now(), 0, 0);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Capture/encode only. Drop frames in memory before encryption or playback.
    #[test]
    #[ignore = "Reads the primary desktop. Run alone with continuous animation on that display."]
    fn encoder_load() {
        use windows::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentProcess, GetProcessTimes},
        };
        fn cpu() -> f64 {
            let mut created = FILETIME::default();
            let (mut end, mut k, mut u) = (created, created, created);
            unsafe {
                GetProcessTimes(GetCurrentProcess(), &mut created, &mut end, &mut k, &mut u)
                    .unwrap()
            };
            let ticks = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) + v.dwLowDateTime as u64;
            (ticks(k) + ticks(u)) as f64 / 1e7
        }
        for hardware in [false, true] {
            let host = Host::new(Preset::P1080.into());
            let (hi, _) = crossbeam_channel::bounded(1);
            let (video, rx) = crossbeam_channel::bounded(1);
            host.add_viewer(Viewer {
                audio: false,
                h264: hardware,
                synced: Arc::default(),
                id: 1,
                out: Outbox::new(hi, video),
                slot: Arc::default(),
            });
            let source = host.clone();
            let task = thread::spawn(move || capture(&source, |_| {}));
            let next = || {
                let job = rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("No frame. Play moving content for the benchmark.");
                job.slot.busy.store(false, Ordering::Release);
                job.data[0] == 2
            };
            let warm = Instant::now();
            while warm.elapsed() < Duration::from_secs(2) {
                next();
            }
            let start = Instant::now();
            let c = cpu();
            let mut count = 0;
            let mut gpu = false;
            while start.elapsed() < Duration::from_secs(5) {
                gpu = next();
                count += 1;
            }
            let seconds = start.elapsed().as_secs_f64();
            let cores = (cpu() - c) / seconds;
            host.stop.store(true, Ordering::Release);
            task.join().unwrap().unwrap();
            println!(
                "GPU {gpu}: {count} frames, {:.2} fps, {cores:.3} logical cores, {:.2}% of all logical CPUs",
                count as f64 / seconds,
                100. * cores / thread::available_parallelism().unwrap().get() as f64
            );
        }
    }

    #[test]
    fn share_audio_follows_permission_and_watch_state() {
        let host = Host::new(Preset::P720.into());
        let watch = |id, audio| {
            let (hi, rx) = crossbeam_channel::bounded(4);
            let (video, _) = crossbeam_channel::bounded(1);
            host.add_viewer(Viewer {
                h264: false,
                synced: Arc::default(),
                id,
                audio,
                out: Outbox::new(hi, video),
                slot: Arc::default(),
            });
            rx
        };
        let old = watch(1, false);
        let viewer = watch(2, true);
        host.send_audio(b"off");
        host.audio.store(true, Ordering::Release);
        host.send_audio(b"playing");
        host.paused.store(true, Ordering::Release);
        host.send_audio(b"paused");
        host.paused.store(false, Ordering::Release);
        host.send_audio(b"resumed");
        host.remove_viewer(2);
        host.send_audio(b"gone");
        assert_eq!(viewer.try_recv().unwrap(), b"playing");
        assert_eq!(viewer.try_recv().unwrap(), b"resumed");
        assert!(viewer.is_empty() && old.is_empty());
        assert!(!host.audio_needed());
    }

    pub(crate) fn scene(w: usize, h: usize, t: f32) -> Canvas {
        // Detailed, game-like content: overlapping waves plus fine grain.
        let mut c = Canvas::new(w, h);
        let mut seed = 0x9e3779b9u32;
        for y in 0..h {
            for x in 0..w {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let (fx, fy) = (x as f32 * 1920. / w as f32, y as f32 * 1080. / h as f32);
                let a = (fx * 0.011 + t + (fy * 0.017).sin() * 2.).sin();
                let b = (fy * 0.013 - t * 0.7 + (fx * 0.006).cos() * 3.).sin();
                let grain = (seed & 31) as f32 - 16.;
                let i = (y * w + x) * 4;
                c.px[i] = (128. + 90. * a + grain) as u8;
                c.px[i + 1] = (128. + 80. * b + grain * 0.8) as u8;
                c.px[i + 2] = (128. + 70. * (a * b) + 40. * (fx * 0.05).sin() + grain) as u8;
                c.px[i + 3] = 255;
            }
        }
        c
    }

    #[test]
    fn feedback_stalls_only_the_slow_viewer() {
        let (hi, _) = crossbeam_channel::bounded(1);
        let (video, rx) = crossbeam_channel::bounded(1);
        let out = Outbox::new(hi, video);
        let slow = Arc::new(VideoSlot::new(true));
        let fast = Arc::new(VideoSlot::new(true));
        let frame = Arc::new(vec![1]);
        for i in 0..12 {
            assert_eq!(slow.queue(&out, frame.clone()), i < 5);
            if i < 5 {
                rx.recv().unwrap().slot.busy.store(false, Ordering::Release);
            }
            assert!(fast.queue(&out, frame.clone()));
            rx.recv().unwrap().slot.busy.store(false, Ordering::Release);
            fast.received();
        }
        assert!(!slow.available());
        slow.received();
        assert!(slow.available());
    }
    #[test]
    fn tiles_roundtrip_and_resize() {
        let src = scene(1000, 600, 0.);
        let (w, h) = fit(1000, 600, Preset::P720);
        assert_eq!((w, h), (1000, 600));
        let (w, h) = fit(2560, 1440, Preset::P1080);
        assert_eq!((w, h), (1920, 1080));
        let mut small = Canvas::new(500, 300);
        resize(&src.px, 1000, 600, &mut small);
        let g = Grid::new(500, 300);
        assert_eq!(g.len(), 2 * 2);
        let enc: Vec<Vec<u8>> = (0..g.len())
            .map(|i| encode_tile(&small, &g, i, 90, true))
            .collect();
        let tiles: Vec<(usize, &[u8])> = enc
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.as_slice()))
            .collect();
        let mut out = Canvas::default();
        apply(&mut out, &[pack(&g, &tiles)]).unwrap();
        assert_eq!((out.w, out.h), (500, 300));
        let err: u64 = out
            .px
            .iter()
            .zip(&small.px)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>()
            / out.px.len() as u64;
        assert!(err < 12, "mean error {err}");
        let mut moved = small.clone();
        moved.px[(299 * 500 + 499) * 4] ^= 0xff;
        let diff = changed(&small, &moved, &g);
        assert_eq!(diff, [false, false, false, true]);
        assert!(apply(&mut out, &[b"junk".to_vec()]).is_err());
    }

    /// A link with a round trip, a top speed and a queue, in steps of 600 ms.
    fn drive(pace: &mut Pace, q: Quality, carry: f64, waiting: &mut f64, steps: usize) -> Vec<f64> {
        let interval = Duration::from_secs_f64(1. / f64::from(q.fps));
        (0..steps)
            .map(|_| {
                let sent = f64::from(pace.bits) * 0.6;
                let moved = (sent + *waiting).min(carry * 0.6);
                *waiting = (sent + *waiting - moved).min(carry * 0.5);
                let queue = Duration::from_secs_f64(*waiting / carry);
                pace.update(
                    q.bits(true),
                    queue,
                    0,
                    (moved / 0.6, f64::from(pace.bits)),
                    interval,
                );
                pace.resize(q, true);
                f64::from(pace.bits)
            })
            .collect()
    }
    #[test]
    fn pace_finds_and_keeps_what_a_link_carries() {
        let q = Quality::from(Preset::P1440);
        let mut pace = Pace::new(START);
        let mut waiting = 0.;
        // Plenty of room: full quality within a few seconds.
        let rates = drive(&mut pace, q, 90e6, &mut waiting, 10);
        assert_eq!(rates[9], 50e6);
        // Another download takes most of the line.
        let rates = drive(&mut pace, q, 20e6, &mut waiting, 100);
        let steady = &rates[10..];
        assert!(
            steady.iter().all(|r| (13e6..22e6).contains(r)),
            "{steady:?}"
        );
        let mean = steady.iter().sum::<f64>() / steady.len() as f64;
        assert!(mean > 16e6, "{mean}");
        // It ends, and the quality comes back.
        let rates = drive(&mut pace, q, 90e6, &mut waiting, 80);
        assert_eq!(rates[79], 50e6);
        assert_eq!(pace.level, 0);
        // A poor link gets a smaller picture, not a smeared one.
        drive(&mut pace, q, 4e6, &mut waiting, 30);
        assert_eq!(pace.level, 2);
        // A still screen neither raises nor lowers anything.
        let before = pace.bits;
        pace.update(
            q.bits(true),
            Duration::ZERO,
            0,
            (10_000., 10_000.),
            Duration::from_millis(17),
        );
        assert_eq!(pace.bits, before);
        // Nor does a hiccup of the network while it is still. While it moves, it does.
        for (sent, holds) in [(10_000., true), (f64::from(before), false)] {
            for _ in 0..3 {
                pace.update(
                    q.bits(true),
                    Duration::from_millis(400),
                    1,
                    (10_000., sent),
                    Duration::from_millis(17),
                );
            }
            assert_eq!(pace.bits == before, holds);
        }
    }
    #[test]
    fn a_calm_screen_keeps_its_quality() {
        let q = Quality::from(Preset::P1080);
        let interval = Duration::from_secs_f64(1. / 60.);
        // A little always moves, and now and then the network stops for a moment.
        let light = |pace: &mut Pace, steps: usize, every: usize| {
            for i in 0..steps {
                let bad = i % every == 0;
                let queue = Duration::from_millis(if bad { 180 } else { 2 });
                pace.update(
                    q.bits(true),
                    queue,
                    if bad { 11 } else { 0 },
                    (300_000., 300_000.),
                    interval,
                );
                pace.resize(q, true);
            }
        };
        let mut pace = Pace::new(START);
        light(&mut pace, 200, 4);
        assert_eq!((pace.bits, pace.level), (START, 0));
        // A link that can't even carry that is slow, until it has been calm for a while.
        light(&mut pace, 40, 1);
        assert_eq!((pace.bits, pace.level), (LEAST, 2));
        light(&mut pace, 90, 100);
        assert!(pace.bits >= START && pace.level == 0);
    }
    #[test]
    fn a_limit_holds_and_every_size_has_one() {
        for preset in Preset::ALL {
            for fps in [30, 60] {
                for limit in Quality::LIMITS {
                    let q = Quality { preset, fps, limit };
                    assert!(q.mbps() > 0 && (limit == 0 || q.mbps() <= limit));
                }
            }
        }
        let q = Quality {
            limit: 5,
            ..Preset::P1080.into()
        };
        let mut pace = Pace::new(START);
        drive(&mut pace, q, 90e6, &mut 0., 3);
        assert_eq!(pace.bits, 5_000_000);
    }
    #[test]
    fn rate_control_converges() {
        let mut r = Rate { q: 70. };
        for _ in 0..30 {
            r.update(4_000_000, 100, 100, 1_000_000.);
        }
        assert_eq!(r.q, Q_MIN);
        for _ in 0..200 {
            r.update(100_000, 100, 100, 1_000_000.);
        }
        assert_eq!(r.q, Q_MAX);
    }

    /// Exercise the motion budget at full resolution independent of the
    /// attached monitor. Both ends run on this PC. No desktop is captured.
    #[test]
    #[ignore = "Paced two-second motion streams on an in-memory link"]
    fn full_motion_loopback() {
        use crate::lan::{Link, VideoJob};
        for p in Preset::ALL {
            let (mut sender, mut receiver) = Link::pair([1; 32], [2; 32]);
            let (out, _) = sender.start().unwrap();
            let (_keep, rx) = receiver.start().unwrap();
            let (w, h) = p.size();
            let g = Grid::new(w, h);
            let scenes = [scene(w, h, 0.), scene(w, h, 1.)];
            let q = Quality::from(p);
            let count = q.fps * 2;
            let worker = thread::spawn(move || {
                let mut assembler = Assembler::default();
                let mut img = Canvas::default();
                let mut decoded = 0;
                while decoded < count {
                    let data = rx.recv_timeout(Duration::from_secs(4)).unwrap();
                    if let Some(frame) = assembler.push(&data).unwrap() {
                        apply(&mut img, &[frame]).unwrap();
                        decoded += 1;
                    }
                }
                assert_eq!((img.w, img.h), (w, h));
            });
            let slot = Arc::new(VideoSlot::default());
            let mut rate = Rate { q: 70. };
            let budget = f64::from(q.bits(false)) / 8. / f64::from(q.fps);
            let mut bytes = 0;
            let start = Instant::now();
            for n in 0..count {
                let at = Duration::from_secs_f64(f64::from(n) / f64::from(q.fps));
                thread::sleep(at.saturating_sub(start.elapsed()));
                let c = &scenes[n as usize % 2];
                let enc: Vec<_> = (0..g.len())
                    .into_par_iter()
                    .map(|i| encode_tile(c, &g, i, rate.q.round() as u8, false))
                    .collect();
                let tiles: Vec<_> = enc
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (i, t.as_slice()))
                    .collect();
                let data = Arc::new(pack(&g, &tiles));
                rate.update(data.len(), g.len(), g.len(), budget);
                bytes += data.len();
                out.video
                    .send(VideoJob {
                        data,
                        slot: slot.clone(),
                    })
                    .unwrap();
            }
            worker.join().unwrap();
            thread::sleep(Duration::from_secs(2).saturating_sub(start.elapsed()));
            let seconds = start.elapsed().as_secs_f64();
            println!(
                "{} in-memory full motion {count} frames: {:.1} fps, {:.1} Mbps, JPEG q{:.0}",
                p.name(),
                f64::from(count) / seconds,
                bytes as f64 * 8. / 1e6 / seconds,
                rate.q
            );
        }
    }

    /// Measures what each preset costs on this PC. Run with
    /// `cargo test --release stream_benchmark -- --ignored --nocapture`.
    #[test]
    #[ignore = "Benchmark. Reads the primary display into memory; nothing is saved or sent."]
    fn stream_benchmark() {
        let desktop = (|| {
            let mut d = Duplication::new().ok()?;
            let mut raw = vec![];
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(3) {
                if let Ok(Some((w, h))) = d.next_into(&mut raw, 100) {
                    let mut c = Canvas::new(w as usize, h as usize);
                    c.px.copy_from_slice(&raw);
                    return Some(c);
                }
            }
            None
        })();
        let n = rayon::current_num_threads();
        println!("threads {n}, tile {TILE}");
        for preset in Preset::ALL {
            let (pw, ph) = preset.size();
            let mut sources = vec![("detailed", scene(pw, ph, 0.))];
            if let Some(d) = &desktop {
                sources.push(("desktop", d.clone()));
            }
            for (name, src) in sources {
                let (w, h) = fit(src.w, src.h, preset);
                let mut c = Canvas::new(w, h);
                let t = Instant::now();
                resize(&src.px, src.w, src.h, &mut c);
                let resize_ms = t.elapsed().as_secs_f64() * 1e3;
                let g = Grid::new(w, h);
                let t = Instant::now();
                let _ = changed(&c, &c, &g);
                let diff_ms = t.elapsed().as_secs_f64() * 1e3;
                for q in [50u8, 65, 75, 85] {
                    let t = Instant::now();
                    let enc: Vec<Vec<u8>> = (0..g.len())
                        .into_par_iter()
                        .map(|i| encode_tile(&c, &g, i, q, false))
                        .collect();
                    let enc_ms = t.elapsed().as_secs_f64() * 1e3;
                    let tiles: Vec<(usize, &[u8])> = enc
                        .iter()
                        .enumerate()
                        .map(|(i, t)| (i, t.as_slice()))
                        .collect();
                    let frame = pack(&g, &tiles);
                    let mut out = Canvas::default();
                    let t = Instant::now();
                    apply(&mut out, std::slice::from_ref(&frame)).unwrap();
                    let dec_ms = t.elapsed().as_secs_f64() * 1e3;
                    let mbps = frame.len() as f64 * 8. * 60. / 1e6;
                    println!(
                        "{:>5} {name:>8} {w}x{h} q{q}: {:>6.0} KB/frame  {:>5.0} Mbps full-motion  enc {enc_ms:>5.1} ms  dec {dec_ms:>5.1} ms  resize {resize_ms:.1} ms  diff {diff_ms:.1} ms",
                        preset.name(),
                        frame.len() as f64 / 1024.,
                        mbps,
                    );
                }
            }
        }
    }
}
