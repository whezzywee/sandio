//! Demand-driven, seekable attachments on the existing paired connection.
//! A peer can only ask for ranges of handles advertised on that very link.
use crate::{files, mesh::Mesh, peer, trust::Tag};
use anyhow::{Context, Result, ensure};
use base64::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    ffi::c_void,
    fs::File,
    io::{self, BufReader, Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
pub const PART: usize = 32 * 1024;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Info {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub poster: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Image,
    Gif,
    Video,
}
pub fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "webp" => Some(Kind::Image),
        "gif" => Some(Kind::Gif),
        "mp4" | "m4v" | "mov" => Some(Kind::Video),
        _ => None,
    }
}
impl Info {
    pub fn valid(&self) -> bool {
        files::safe_name(&self.name)
            && kind(Path::new(&self.name)).is_some()
            && self.size > 0
            && self.size <= i64::MAX as u64
            && self.poster.len() <= 20000
            && (self.poster.is_empty() || self.thumbnail().is_some())
    }
    pub fn thumbnail(&self) -> Option<Vec<u8>> {
        self.poster_size().map(|(raw, ..)| raw)
    }
    /// The small preview and its size.
    pub fn poster_size(&self) -> Option<(Vec<u8>, u32, u32)> {
        let raw = BASE64_STANDARD.decode(&self.poster).ok()?;
        let (w, h) = image::ImageReader::with_format(Cursor::new(&raw), image::ImageFormat::Jpeg)
            .into_dimensions()
            .ok()?;
        (w > 0 && h > 0 && w <= 320 && h <= 180).then_some((raw, w, h))
    }
    pub fn kind(&self) -> Kind {
        kind(Path::new(&self.name)).unwrap_or(Kind::Image)
    }
}
pub struct Local {
    pub info: Info,
    pub path: PathBuf,
    file: Mutex<File>,
    modified: std::time::SystemTime,
}
fn read_still(r: impl io::BufRead + Seek) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::new(r).with_guessed_format()?;
    ensure!(matches!(
        reader.format(),
        Some(
            image::ImageFormat::Jpeg
                | image::ImageFormat::Png
                | image::ImageFormat::Gif
                | image::ImageFormat::WebP
        )
    ));
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12288);
    limits.max_image_height = Some(12288);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits.clone());
    use image::ImageDecoder;
    let mut decoder = reader.into_decoder()?;
    ensure!(decoder.total_bytes() <= 128 << 20);
    decoder.set_limits(limits)?;
    // Phones store photos sideways and say so in the file.
    let turn = decoder.orientation()?;
    let mut img = image::DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(turn);
    Ok(img)
}
fn jpeg(img: image::DynamicImage, vault: bool) -> Result<Vec<u8>> {
    let (limit, sizes) = if vault {
        (
            64 << 10,
            [
                (480, 480, 82),
                (480, 480, 66),
                (384, 384, 58),
                (240, 240, 52),
            ],
        )
    } else {
        (
            15000,
            [
                (320, 180, 78),
                (280, 158, 70),
                (200, 112, 60),
                (120, 68, 56),
            ],
        )
    };
    let mut bytes = vec![];
    for (w, h, q) in sizes {
        bytes.clear();
        let thumb = img.thumbnail(w, h).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, q).encode_image(&thumb)?;
        if bytes.len() <= limit {
            return Ok(bytes);
        }
    }
    anyhow::bail!("Preview too large")
}
extern "C" fn poster(user: *mut c_void, p: *const u8, w: u32, h: u32, _: i64) -> i32 {
    // clip_read passes exactly w*h tightly packed BGRA pixels, synchronously.
    let out = unsafe { &mut *user.cast::<Option<image::RgbaImage>>() };
    let mut bytes = unsafe { std::slice::from_raw_parts(p, (w * h * 4) as usize) }.to_vec();
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    *out = image::RgbaImage::from_raw(w, h, bytes);
    0
}
fn preview(path: &Path, file: &File, vault: bool) -> Option<String> {
    let image = if kind(path)? == Kind::Video {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut frame: Option<image::RgbaImage> = None;
        unsafe {
            crate::media::clip_read(wide.as_ptr(), std::ptr::from_mut(&mut frame).cast(), poster);
        }
        frame?.into()
    } else {
        if file.metadata().ok()?.len() > 64 << 20 {
            return None;
        }
        read_still(BufReader::new(file)).ok()?
    };
    Some(BASE64_STANDARD.encode(jpeg(image, vault).ok()?))
}
pub fn vault_preview(path: &Path) -> Option<String> {
    kind(path)?;
    preview(path, &File::open(path).ok()?, true)
}

pub fn vault_thumb(path: &Path) -> Option<Arc<gpui::RenderImage>> {
    let mut data = Vec::new();
    File::open(path)
        .ok()?
        .take(65537)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > 65536 {
        return None;
    }
    let (w, h) = image::ImageReader::with_format(Cursor::new(&data), image::ImageFormat::Jpeg)
        .into_dimensions()
        .ok()?;
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    let mut image = read_still(Cursor::new(data)).ok()?;
    if w > 480 || h > 480 {
        image = image.thumbnail(480, 480);
    }
    Some(texture(image.into_rgba8(), true))
}
impl Local {
    pub fn open(path: PathBuf) -> Result<Arc<Self>> {
        let name = path
            .file_name()
            .context("No filename")?
            .to_string_lossy()
            .into_owned();
        let file = File::open(&path)?;
        let meta = file.metadata()?;
        let mut info = Info {
            id: getrandom::u64().map_err(|_| anyhow::anyhow!("Random ID"))?,
            name,
            size: meta.len(),
            poster: String::new(),
        };
        ensure!(meta.is_file() && info.valid());
        let modified = meta.modified()?;
        info.poster = preview(&path, &file, false).unwrap_or_default();
        Ok(Arc::new(Self {
            info,
            path,
            file: Mutex::new(file),
            modified,
        }))
    }
    /// The same file as before, for a message sent earlier. Fails if it changed.
    pub fn reopen(info: &Info, path: &Path, stamp: u64) -> Result<Arc<Self>> {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        let local = Self {
            info: info.clone(),
            path: path.to_owned(),
            file: Mutex::new(file),
            modified: meta.modified()?,
        };
        ensure!(meta.is_file() && meta.len() == info.size && local.stamp() == stamp);
        Ok(Arc::new(local))
    }
    pub fn stamp(&self) -> u64 {
        self.modified
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_micros() as u64)
    }
    pub fn read(&self, offset: u64) -> Result<Vec<u8>> {
        ensure!(offset < self.info.size);
        let mut f = self.file.lock().unwrap();
        let meta = f.metadata()?;
        ensure!(meta.len() == self.info.size && meta.modified()? == self.modified);
        let mut buf = vec![0; PART.min((self.info.size - offset) as usize)];
        f.seek(SeekFrom::Start(offset))?;
        f.read_exact(&mut buf)?;
        Ok(buf)
    }
}
#[derive(Clone)]
pub struct Post {
    pub info: Info,
    pub local: Option<Arc<Local>>,
}
#[derive(Default)]
pub struct Player {
    // The native video reader returns only a status code on a failed read.
    pub offline: AtomicBool,
    pub stop: AtomicBool,
    pub paused: AtomicBool,
    pub sound: crate::stream_audio::Playback,
    pub muted: AtomicBool,
}
impl Player {
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
        self.sound.mute(true);
    }
    fn active(&self) -> bool {
        !self.stop.load(Ordering::Acquire)
    }
    fn wait(&self, until: &mut Instant) -> bool {
        while self.active() {
            if self.paused.load(Ordering::Relaxed) {
                let now = Instant::now();
                std::thread::sleep(Duration::from_millis(25));
                *until += now.elapsed();
                continue;
            }
            let delay = until.saturating_duration_since(Instant::now());
            if delay.is_zero() {
                return true;
            }
            std::thread::sleep(delay.min(Duration::from_millis(15)));
        }
        false
    }
}
const VAULT_PART: usize = 256 << 10;
pub const VAULT_LIMIT: u64 = 128 << 30;

fn vault_bytes(data: &str, limit: usize) -> io::Result<Vec<u8>> {
    if !data.is_empty()
        && data.len() <= limit.div_ceil(3) * 4
        && let Ok(bytes) = BASE64_STANDARD.decode(data)
        && !bytes.is_empty()
        && bytes.len() <= limit
    {
        return Ok(bytes);
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid file data",
    ))
}

enum Origin {
    Chat {
        peers: Vec<u64>,
        post: Post,
    },
    Vault {
        tag: Tag,
        id: String,
        path: Option<PathBuf>,
        kept: Option<File>,
    },
}
pub struct Source {
    mesh: Arc<Mesh>,
    origin: Origin,
    size: u64,
    kind: Kind,
    session: Arc<Player>,
    generation: u64,
    offset: u64,
    base: u64,
    buf: Vec<u8>,
    loop_bytes: Option<Vec<u8>>,
}
impl Source {
    pub fn new(mesh: Arc<Mesh>, peers: Vec<u64>, post: Post, session: Arc<Player>) -> Self {
        Self::start(
            mesh,
            session,
            post.info.size,
            post.info.kind(),
            Origin::Chat { peers, post },
        )
    }
    pub fn vault(
        mesh: Arc<Mesh>,
        tag: Tag,
        item: &peer::Item,
        session: Arc<Player>,
    ) -> Option<Self> {
        if !(1..=VAULT_LIMIT).contains(&item.size) {
            return None;
        }
        Some(Self::start(
            mesh,
            session,
            item.size,
            item.media()?,
            Origin::Vault {
                tag,
                id: item.id.clone(),
                path: item.path.clone(),
                kept: None,
            },
        ))
    }
    fn start(mesh: Arc<Mesh>, session: Arc<Player>, size: u64, kind: Kind, origin: Origin) -> Self {
        let generation = mesh.generation();
        Self {
            mesh,
            origin,
            size,
            kind,
            session,
            generation,
            offset: 0,
            base: 0,
            buf: Vec::new(),
            loop_bytes: None,
        }
    }
    /// The whole picture, scaled down to what a screen can show.
    pub fn still(self, w: u32, h: u32) -> Result<image::RgbaImage> {
        ensure!(self.kind == Kind::Image && self.size <= 64 << 20);
        let mut img = read_still(BufReader::new(self))?;
        if img.width() > w || img.height() > h {
            img = img.thumbnail(w, h);
        }
        Ok(img.into_rgba8())
    }
    pub fn save(mut self) -> Result<PathBuf> {
        let Origin::Chat { post, .. } = &self.origin else {
            anyhow::bail!("Use the vault to save this file")
        };
        let mut file = files::Incoming::new(
            &self.mesh.dir.join("Inbox"),
            post.info.name.clone(),
            self.size,
        )?;
        let mut buf = [0; PART];
        while self.session.active() {
            let n = self.read(&mut buf)?;
            if n == 0 {
                return file.finish();
            }
            file.append(&buf[..n])?;
        }
        anyhow::bail!("Cancelled")
    }
    fn part(&mut self) -> io::Result<(u64, Vec<u8>)> {
        match &mut self.origin {
            Origin::Chat { peers, post } => {
                let base = self.offset / PART as u64 * PART as u64;
                let size = PART.min((self.size - base) as usize);
                let data = if let Some(file) = &post.local {
                    file.read(base).ok().filter(|b| b.len() == size)
                } else {
                    let found = peers.iter().enumerate().find_map(|(i, &id)| {
                        let data = self.mesh.media_chunk(id, post.info.id, base)?;
                        (data.len() == size).then_some((i, data))
                    });
                    found.map(|(i, data)| {
                        peers.swap(0, i);
                        data
                    })
                }
                .ok_or_else(|| io::Error::other("Original unavailable"))?;
                Ok((base, data))
            }
            Origin::Vault {
                tag,
                id,
                path,
                kept,
            } => {
                // Answers can end at a piece boundary, even in the middle of a read.
                let offset = self.offset;
                let length = VAULT_PART.min((self.size - offset) as usize);
                if let Some(path) = path.take() {
                    *kept = File::open(path).ok().filter(|f| {
                        f.metadata()
                            .is_ok_and(|m| m.is_file() && m.len() == self.size)
                    });
                }
                if let Some(file) = kept {
                    let mut bytes = vec![0; length];
                    file.seek(SeekFrom::Start(offset))?;
                    file.read_exact(&mut bytes)?;
                    return Ok((offset, bytes));
                }
                let args = serde_json::json!({"id":id,"offset":offset,"length":length});
                let reply = self
                    .mesh
                    .vault(*tag, "read", args)
                    .inspect_err(|e| {
                        if e.to_string().contains("offline")
                            || e.to_string().contains("Nobody who has")
                        {
                            self.session.offline.store(true, Ordering::Release);
                        }
                    })
                    .map_err(io::Error::other)?;
                Ok((
                    offset,
                    vault_bytes(reply["data"].as_str().unwrap_or_default(), length)?,
                ))
            }
        }
    }
    fn check(&self) -> io::Result<()> {
        // Chat pictures come over the live links of one room. Vault files don't.
        let moved =
            matches!(self.origin, Origin::Chat { .. }) && self.mesh.generation() != self.generation;
        if !self.session.active() || moved {
            return Err(io::Error::other("Media closed"));
        }
        Ok(())
    }
}
impl Read for Source {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        if self.offset >= self.size || out.is_empty() {
            return Ok(0);
        }
        if let Some(bytes) = &self.loop_bytes
            && let Some(src) = bytes.get(self.offset as usize..)
            && !src.is_empty()
        {
            let n = out.len().min(src.len());
            out[..n].copy_from_slice(&src[..n]);
            self.offset += n as u64;
            return Ok(n);
        }
        if self.offset < self.base || self.offset >= self.base + self.buf.len() as u64 {
            let (base, data) = self.part()?;
            self.check()?;
            if let Some(bytes) = &mut self.loop_bytes
                && base == bytes.len() as u64
            {
                bytes.extend_from_slice(&data);
            }
            self.buf = data;
            self.base = base;
        }
        let src = &self.buf[(self.offset - self.base) as usize..];
        let n = out.len().min(src.len());
        out[..n].copy_from_slice(&src[..n]);
        self.offset += n as u64;
        Ok(n)
    }
}
impl Seek for Source {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.check()?;
        self.offset = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.offset.checked_add_signed(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.offset)
    }
}

type Frames = async_channel::Sender<Arc<gpui::RenderImage>>;
unsafe extern "C" {
    fn stream_video(
        size: u64,
        src: *mut c_void,
        fetch: extern "C" fn(*mut c_void, u64, *mut u8, u32) -> i32,
        user: *mut c_void,
        emit: extern "C" fn(*mut c_void, *const u8, u32, u32, i64) -> i32,
    ) -> i32;
}
extern "C" fn fetch(src: *mut c_void, at: u64, p: *mut u8, n: u32) -> i32 {
    // The stream serializes calls and detaches before the source leaves scope.
    let reader = unsafe { &mut *src.cast::<Source>() };
    let dest = unsafe { std::slice::from_raw_parts_mut(p, n as usize) };
    i32::from(
        reader
            .seek(SeekFrom::Start(at))
            .and_then(|_| reader.read_exact(dest))
            .is_ok(),
    )
}
struct Output {
    tx: Frames,
    player: Arc<Player>,
    start: Option<(Instant, i64)>,
    phase: u32,
    audio: Vec<u8>,
    frames: u64,
}
fn show(tx: &Frames, mut img: image::RgbaImage, swap: bool) -> bool {
    if img.width() > 1280 || img.height() > 720 {
        img = image::DynamicImage::from(img)
            .resize(1280, 720, image::imageops::FilterType::Nearest)
            .into_rgba8();
    }
    tx.send_blocking(texture(img, swap)).is_ok()
}
/// A picture kept from earlier.
pub fn load_still(path: &Path) -> Result<image::RgbaImage> {
    Ok(read_still(BufReader::new(File::open(path)?))?.into_rgba8())
}
pub fn save_still(img: &image::RgbaImage, path: &Path) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut bytes = vec![];
    let rgb = image::DynamicImage::from(img.clone()).into_rgb8();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 86).encode_image(&rgb)?;
    std::fs::write(path, bytes)?;
    Ok(())
}
pub fn texture(mut img: image::RgbaImage, swap: bool) -> Arc<gpui::RenderImage> {
    for p in img.as_mut().as_chunks_mut::<4>().0 {
        if swap {
            p.swap(0, 2);
        } else {
            p[3] = 255;
        }
    }
    Arc::new(gpui::RenderImage::new([image::Frame::new(img)]))
}
extern "C" fn emit(user: *mut c_void, p: *const u8, w: u32, h: u32, ts: i64) -> i32 {
    // The source reader calls this on the playback worker while its buffer is locked.
    let out = unsafe { &mut *user.cast::<Output>() };
    if !out.player.active() || out.tx.is_closed() {
        return 0;
    }
    if h == 0 {
        if out.player.muted.load(Ordering::Relaxed) {
            return 1;
        }
        let channels = (ts & 255) as usize;
        let rate = (ts >> 8) as u32;
        let raw = unsafe { std::slice::from_raw_parts(p, w as usize) };
        for sample in raw.chunks_exact(channels * 2) {
            out.phase += 48000;
            while out.phase >= rate {
                out.phase -= rate;
                out.audio.extend_from_slice(sample);
                if channels == 1 {
                    out.audio.extend_from_slice(sample);
                }
                if out.audio.len() == 1921 {
                    out.player.sound.push(&out.audio, || {});
                    out.audio.truncate(1);
                }
            }
        }
        return 1;
    }
    let (start, first) = *out.start.get_or_insert((Instant::now(), ts));
    let delta = ts.saturating_sub(first).max(0) as u64;
    let Some(mut due) = start.checked_add(Duration::from_millis(delta)) else {
        return 0;
    };
    if due.saturating_duration_since(Instant::now()) > Duration::from_secs(5) {
        return 0;
    }
    let before = due;
    if !out.player.wait(&mut due) {
        return 0;
    }
    out.start = Some((
        start + (due - before) + due.elapsed().saturating_sub(Duration::from_millis(100)),
        first,
    ));
    let bytes = unsafe { std::slice::from_raw_parts(p, (w * h * 4) as usize) }.to_vec();
    let Some(image) = image::RgbaImage::from_raw(w, h, bytes) else {
        return 0;
    };
    out.frames += 1;
    i32::from(show(&out.tx, image, false))
}
impl Source {
    pub fn play(mut self, tx: Frames) -> Result<()> {
        use image::AnimationDecoder;
        match self.kind {
            Kind::Video => {
                let mut header = [0; 12];
                self.read_exact(&mut header)?;
                ensure!(&header[4..8] == b"ftyp", "Use an MP4 video");
                let mut output = Output {
                    tx,
                    player: self.session.clone(),
                    start: None,
                    phase: 0,
                    audio: vec![crate::stream_audio::PACKET],
                    frames: 0,
                };
                let size = self.size;
                let code = unsafe {
                    stream_video(
                        size,
                        (&mut self as *mut Source).cast(),
                        fetch,
                        (&mut output as *mut Output).cast(),
                        emit,
                    )
                };
                ensure!(
                    code >= 0 && output.frames > 0,
                    "Video playback failed ({code:x})"
                );
            }
            Kind::Image => {
                let _ = tx.send_blocking(texture(self.still(2560, 1600)?, true));
            }
            Kind::Gif => {
                use image::ImageDecoder;
                let player = self.session.clone();
                // Keeps the file in memory while it arrives, so that it goes on without asking for it again.
                if self.size <= 48 << 20 {
                    self.loop_bytes = Some(Vec::new());
                }
                loop {
                    let mut decoder =
                        image::codecs::gif::GifDecoder::new(BufReader::new(&mut self))?;
                    let (w, h) = decoder.dimensions();
                    ensure!(w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 9_000_000);
                    let mut limits = image::Limits::default();
                    limits.max_alloc = Some(80 << 20);
                    decoder.set_limits(limits)?;
                    let mut count = 0;
                    let mut until = Instant::now();
                    for frame in decoder.into_frames() {
                        let frame = frame?;
                        if !player.active() {
                            break;
                        }
                        let (num, den) = frame.delay().numer_denom_ms();
                        if !show(&tx, frame.into_buffer(), true) {
                            break;
                        }
                        count += 1;
                        until = until.max(Instant::now())
                            + Duration::from_millis((num / den).clamp(20, 5000) as u64);
                        if !player.wait(&mut until) {
                            break;
                        }
                    }
                    ensure!(count > 0);
                    if count == 1 || !player.active() || tx.is_closed() || self.loop_bytes.is_none()
                    {
                        break;
                    }
                    self.rewind()?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod vault_tests {
    use super::*;
    use std::fs;

    #[test]
    fn short_answers_and_invalid_data() {
        let tail = BASE64_STANDARD.encode([2, 3]);
        assert_eq!(vault_bytes(&tail, VAULT_PART).unwrap(), [2, 3]);
        for bad in ["", "?", "AQID", "AQIDBA=="] {
            assert!(vault_bytes(bad, 2).is_err());
        }
        assert!(vault_bytes(&BASE64_STANDARD.encode(vec![0; VAULT_PART + 1]), VAULT_PART).is_err());
    }

    #[test]
    fn kept_file_seeks_across_blocks_and_stops() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        let mut data = vec![1; VAULT_PART + 3];
        data[VAULT_PART..].copy_from_slice(&[2, 3, 4]);
        fs::write(&path, &data).unwrap();
        let (events, _rx) = async_channel::bounded(4);
        let mesh = Mesh::new(dir.path(), events, None, "Reader".into()).unwrap();
        let item: peer::Item = serde_json::from_value(serde_json::json!({
            "id":"ab".repeat(16),"vault":"docs","kind":"file","name":"clip.mp4","ts":1,
            "author":"aa".repeat(32),"by":"Jo","size":data.len(),"path":path
        }))
        .unwrap();
        let player = Arc::new(Player::default());
        let mut src = Source::vault(mesh, [0; 8], &item, player.clone()).unwrap();
        let mut bytes = [0; 4];
        src.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, [1; 4]);
        src.seek(SeekFrom::End(-4)).unwrap();
        src.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, [1, 2, 3, 4]);
        assert_eq!(src.read(&mut bytes).unwrap(), 0);
        assert!(src.seek(SeekFrom::End(-(data.len() as i64) - 1)).is_err());
        src.seek(SeekFrom::Current(-1)).unwrap();
        player.cancel();
        assert!(src.read(&mut bytes).is_err());
        assert!(src.rewind().is_err());
    }

    #[test]
    fn bounded_jpeg_previews() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.png");
        image::RgbImage::new(960, 600).save(&path).unwrap();
        let bytes = BASE64_STANDARD
            .decode(vault_preview(&path).unwrap())
            .unwrap();
        assert!(bytes.len() <= 65536);
        assert_eq!(
            image::guess_format(&bytes).unwrap(),
            image::ImageFormat::Jpeg
        );
        let preview = dir.path().join("preview.jpg");
        fs::write(&preview, bytes).unwrap();
        assert_eq!(image::image_dimensions(&preview).unwrap(), (480, 300));
        assert!(vault_thumb(&preview).is_some());
        image::RgbImage::new(1025, 2).save(&preview).unwrap();
        assert!(vault_thumb(&preview).is_none());
        fs::write(&preview, vec![0; 65537]).unwrap();
        assert!(vault_thumb(&preview).is_none());
        assert!(vault_thumb(&path).is_none());
    }
}
