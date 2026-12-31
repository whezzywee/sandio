//! Demand-driven, seekable attachments on the existing paired connection.
//! A peer can only ask for ranges of handles advertised on that very link.
use crate::{files, mesh::Mesh};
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
    let reader = image::ImageReader::new(r).with_guessed_format()?;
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
fn jpeg(img: image::DynamicImage) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    for (w, h, q) in [
        (320, 180, 78),
        (280, 158, 70),
        (200, 112, 60),
        (120, 68, 56),
    ] {
        bytes.clear();
        let thumb = img.thumbnail(w, h).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, q).encode_image(&thumb)?;
        if bytes.len() <= 15000 {
            break;
        }
    }
    ensure!(bytes.len() <= 15000);
    Ok(bytes)
}
extern "C" fn poster(user: *mut c_void, p: *const u8, w: u32, h: u32, _: i64) -> i32 {
    // clip_read passes exactly w*h tightly packed BGRA pixels, synchronously.
    let out = unsafe { &mut *user.cast::<Vec<u8>>() };
    let mut bytes = unsafe { std::slice::from_raw_parts(p, (w * h * 4) as usize) }.to_vec();
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    if let Some(img) = image::RgbaImage::from_raw(w, h, bytes)
        && let Ok(data) = jpeg(img.into())
    {
        *out = data;
    }
    0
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
        let mut data = Vec::new();
        if info.kind() == Kind::Video {
            use std::os::windows::ffi::OsStrExt;
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            unsafe {
                crate::media::clip_read(wide.as_ptr(), (&mut data as *mut Vec<u8>).cast(), poster);
            }
        } else if info.size <= 64 << 20
            && let Ok(bytes) = read_still(BufReader::new(&file)).and_then(jpeg)
        {
            data = bytes;
        }
        info.poster = BASE64_STANDARD.encode(data);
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
pub struct Source {
    mesh: Arc<Mesh>,
    /// The sender's connections. The file is on the PC or phone it was sent from.
    peers: Vec<u64>,
    post: Post,
    session: Arc<Player>,
    generation: u64,
    offset: u64,
    base: u64,
    buf: Vec<u8>,
    loop_bytes: Option<Vec<u8>>,
}
impl Source {
    pub fn new(mesh: Arc<Mesh>, peers: Vec<u64>, post: Post, session: Arc<Player>) -> Self {
        let generation = mesh.generation();
        Self {
            mesh,
            peers,
            post,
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
        ensure!(self.post.info.kind() == Kind::Image && self.post.info.size <= 64 << 20);
        let mut img = read_still(BufReader::new(self))?;
        if img.width() > w || img.height() > h {
            img = img.thumbnail(w, h);
        }
        Ok(img.into_rgba8())
    }
    pub fn save(mut self) -> Result<PathBuf> {
        let mut file = files::Incoming::new(
            &self.mesh.dir.join("Inbox"),
            self.post.info.name.clone(),
            self.post.info.size,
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
}
impl Read for Source {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if !self.session.active() || self.mesh.generation() != self.generation {
            return Err(io::Error::other("Media closed"));
        }
        if self.offset >= self.post.info.size || out.is_empty() {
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
            let base = self.offset / PART as u64 * PART as u64;
            let size = PART.min((self.post.info.size - base) as usize);
            let data = if let Some(file) = &self.post.local {
                file.read(base).ok().filter(|b| b.len() == size)
            } else {
                let found = self.peers.iter().enumerate().find_map(|(i, &id)| {
                    let data = self.mesh.media_chunk(id, self.post.info.id, base)?;
                    (data.len() == size).then_some((i, data))
                });
                found.map(|(i, data)| {
                    self.peers.swap(0, i);
                    data
                })
            }
            .ok_or_else(|| io::Error::other("Original unavailable"))?;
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
        self.offset = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.offset.checked_add_signed(n),
            SeekFrom::End(n) => self.post.info.size.checked_add_signed(n),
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
        match self.post.info.kind() {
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
                let size = self.post.info.size;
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
                // Build a small in-memory loop progressively. Never re-request it every cycle.
                if self.post.info.size <= 8 << 20 {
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
