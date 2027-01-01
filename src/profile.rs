//! Profiles travel as small, metadata-free thumbnails, never local paths.
use anyhow::Result;
use base64::prelude::*;
use image::{ImageReader, Limits, codecs::jpeg::JpegEncoder, imageops::FilterType};
use serde::{Deserialize, Serialize};
use std::{io::Cursor, path::Path};

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Profile {
    pub face: u8,
    pub theme: u8,
    pub avatar: String,
    pub banner: String,
    pub html: String,
    pub css: String,
    /// When its person changed it, in milliseconds. The newest one wins on all their devices.
    pub changed: u64,
}
pub fn size(banner: bool) -> (u32, u32) {
    if banner { (384, 128) } else { (128, 128) }
}
pub fn thumbnail(path: &Path, banner: bool) -> Result<String> {
    if let Some(film) = film(path, motion_size(banner), banner, banner)? {
        return Ok(BASE64_STANDARD.encode(film));
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(160 << 20);
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    reader.limits(limits);
    let (w, h) = size(banner);
    let image = reader
        .decode()?
        .resize_to_fill(w, h, FilterType::Triangle)
        .into_rgb8();
    let budget = if banner { 29000 } else { 13000 };
    for q in [84, 68, 48, 32] {
        let mut data = Vec::new();
        JpegEncoder::new_with_quality(&mut data, q).encode_image(&image)?;
        if data.len() <= budget {
            return Ok(BASE64_STANDARD.encode(data));
        }
    }
    anyhow::bail!("Photo too detailed")
}
/// A moving picture or clip as a small GIF. None for anything that stands still.
/// `smooth` keeps its own pace instead of ten pictures a second.
fn film(path: &Path, size: (u16, u16), smooth: bool, every: bool) -> Result<Option<Vec<u8>>> {
    use image::AnimationDecoder;
    use std::os::windows::ffi::OsStrExt;
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    anyhow::ensure!(path.is_file() && path.metadata()?.len() <= 150 << 20);
    if matches!(
        ext.as_str(),
        "mp4" | "mov" | "m4v" | "avi" | "webm" | "mkv" | "wmv"
    ) {
        let mut clip = Clip::new(size);
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let result = unsafe {
            crate::media::clip_read(path.as_ptr(), (&mut clip as *mut Clip).cast(), video_frame)
        };
        anyhow::ensure!(result == 0, "Windows could not decode this clip");
        return clip.finish();
    }
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    if matches!(
        reader.format(),
        Some(image::ImageFormat::Gif | image::ImageFormat::Png | image::ImageFormat::WebP)
    ) {
        use image::ImageFormat;
        let (w, h) = ImageReader::open(path)?
            .with_guessed_format()?
            .into_dimensions()?;
        let budget = || -> Result<usize> {
            anyhow::ensure!(w > 0 && h > 0 && w <= 4096 && h <= 4096 && w * h <= 9_000_000);
            Ok((300_000_000 / (w * h)).min(500) as usize)
        };
        let stream = || -> Result<_> { Ok(std::io::BufReader::new(std::fs::File::open(path)?)) };
        match reader.format() {
            Some(ImageFormat::Gif) => {
                let limit = budget()?;
                if smooth {
                    // Read only GIF timings first. Avoid decoding a full-size
                    // second copy or keeping hundreds of resized frames.
                    let mut opts = gif::DecodeOptions::new();
                    opts.skip_frame_decoding(true);
                    let mut info = opts.read_info(stream()?)?;
                    let mut delays = Vec::new();
                    let mut duration = 0;
                    while delays.len() < limit && duration < 10_000 {
                        let Some(frame) = info.read_next_frame()? else {
                            break;
                        };
                        let ms = (u32::from(frame.delay) * 10).max(20).min(10_000 - duration);
                        delays.push(ms);
                        duration += ms;
                    }
                    let mut frames = image::codecs::gif::GifDecoder::new(stream()?)?.into_frames();
                    let mut clip = Clip::new(size);
                    let mut next = 0;
                    for (index, at) in banner_schedule(&delays) {
                        let frame = frames
                            .nth(index - next)
                            .ok_or_else(|| anyhow::anyhow!("Missing GIF frame"))??;
                        clip.push(at, image::DynamicImage::ImageRgba8(frame.into_buffer()));
                        next = index + 1;
                    }
                    clip.end = duration;
                    return clip.finish();
                }
                return animation(
                    image::codecs::gif::GifDecoder::new(stream()?)?.into_frames(),
                    limit,
                    size,
                    smooth,
                );
            }
            Some(ImageFormat::Png) if every => {
                let decoder = image::codecs::png::PngDecoder::new(stream()?)?;
                if decoder.is_apng()? {
                    let limit = budget()?;
                    return animation(decoder.apng()?.into_frames(), limit, size, smooth);
                }
            }
            Some(ImageFormat::WebP) if every => {
                let decoder = image::codecs::webp::WebPDecoder::new(stream()?)?;
                if decoder.has_animation() {
                    return animation(decoder.into_frames(), budget()?, size, smooth);
                }
            }
            _ => {}
        }
    }
    Ok(None)
}
/// A room's picture or banner. Stills can be larger than in a profile, which travels often.
pub fn room_picture(path: &Path, banner: bool) -> Result<String> {
    const LIMIT: usize = 512 << 10;
    // The engine takes up to 3 MB, and a long clip has to get smaller, not stop moving.
    let sizes: [(u16, u16); 3] = if banner {
        [(480, 200), (360, 150), (240, 100)]
    } else {
        [(128, 128), (96, 96), (64, 64)]
    };
    for size in sizes {
        match film(path, size, true, true)? {
            Some(data) if data.len() <= 3 << 20 => return Ok(BASE64_STANDARD.encode(data)),
            Some(_) => {}
            None => break,
        }
    }
    let still = crate::attachment::load_still(path);
    let still = image::DynamicImage::from(still?);
    let (w, h) = if banner { (960, 400) } else { (256, 256) };
    let image = still.resize_to_fill(w, h, FilterType::Triangle);
    let mut data = Vec::new();
    // See-through pictures keep their shape.
    if !banner && image.to_rgba8().pixels().any(|p| p[3] < 250) {
        image.write_to(&mut Cursor::new(&mut data), image::ImageFormat::Png)?;
    }
    for q in [90, 80, 65, 45] {
        if !data.is_empty() && data.len() <= LIMIT {
            break;
        }
        data.clear();
        JpegEncoder::new_with_quality(&mut data, q).encode_image(&image.to_rgb8())?;
    }
    anyhow::ensure!(data.len() <= LIMIT, "Photo too detailed");
    Ok(BASE64_STANDARD.encode(data))
}
/// A picture or GIF as an emoji: small and square, with its see-through parts.
pub fn emoji(path: &Path) -> Result<Vec<u8>> {
    for n in [160, 128, 96, 72, 48] {
        match film(path, (n, n), true, true)? {
            Some(data) if data.len() <= 512 << 10 => return Ok(data),
            Some(_) => {}
            None => break,
        }
    }
    let image = crate::attachment::load_still(path)?;
    // Alone in a message it is shown large, so it keeps enough detail for that.
    const N: u32 = 256;
    let image = image::DynamicImage::from(image).resize(N, N, FilterType::Lanczos3);
    let mut square = image::RgbaImage::new(N, N);
    let (x, y) = ((N - image.width()) / 2, (N - image.height()) / 2);
    image::imageops::overlay(&mut square, &image.to_rgba8(), x.into(), y.into());
    let mut data = Cursor::new(Vec::new());
    square.write_to(&mut data, image::ImageFormat::Png)?;
    Ok(data.into_inner())
}
/// The little picture of a role. It travels inside a record, so it has to be tiny.
pub fn role_icon(path: &Path) -> Result<Vec<u8>> {
    for n in [64, 48, 32] {
        match film(path, (n, n), false, true)? {
            Some(data) if data.len() <= 23_000 => return Ok(data),
            Some(_) => {}
            None => break,
        }
    }
    let image = image::DynamicImage::from(crate::attachment::load_still(path)?);
    for n in [64, 48, 32] {
        let image = image.resize(n, n, FilterType::Lanczos3);
        let mut square = image::RgbaImage::new(n, n);
        let (x, y) = ((n - image.width()) / 2, (n - image.height()) / 2);
        image::imageops::overlay(&mut square, &image.to_rgba8(), x.into(), y.into());
        let mut data = Cursor::new(Vec::new());
        square.write_to(&mut data, image::ImageFormat::Png)?;
        if data.get_ref().len() <= 23_000 {
            return Ok(data.into_inner());
        }
    }
    anyhow::bail!("Picture too detailed")
}
#[test]
fn room_pictures_are_sharp_and_small() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    image::RgbaImage::from_fn(700, 500, |x, y| {
        image::Rgba([x as u8, y as u8, 90, if x < 150 { 0 } else { 255 }])
    })
    .save(&path)
    .unwrap();
    let small = image::load_from_memory(&emoji(&path).unwrap()).unwrap();
    assert_eq!((small.width(), small.height()), (256, 256));
    assert_eq!(small.to_rgba8().get_pixel(128, 5)[3], 0);
    assert_eq!(small.to_rgba8().get_pixel(213, 128)[3], 255);
    let tiny = role_icon(&path).unwrap();
    assert!(tiny.len() <= 23_000);
    assert_eq!(image::load_from_memory(&tiny).unwrap().width(), 64);
    for (banner, size, kind) in [
        (false, (256, 256), image::ImageFormat::Png),
        (true, (960, 400), image::ImageFormat::Jpeg),
    ] {
        let data = BASE64_STANDARD
            .decode(room_picture(&path, banner).unwrap())
            .unwrap();
        assert!(data.len() <= 512 << 10);
        assert_eq!(image::guess_format(&data).unwrap(), kind);
        assert_eq!(
            image::load_from_memory(&data)
                .map(|i| (i.width(), i.height()))
                .unwrap(),
            size
        );
    }
}
// Choose up to 100 frames under the existing LAN profile budget. Keep
// constant-rate GIFs evenly paced, and leave long holds in variable-rate
// clips intact by merging the shortest consecutive intervals first.
fn banner_schedule(delays: &[u32]) -> Vec<(usize, u32)> {
    let n = delays.len();
    if n > 100 && delays.iter().all(|d| *d == delays[0]) {
        let total = n as u32 * delays[0];
        return (0..100usize)
            .map(|i| ((i * n + 50) / 100, (i as u32 * total + 50) / 100))
            .collect();
    }
    let mut at = 0;
    let mut schedule: Vec<_> = delays
        .iter()
        .enumerate()
        .map(|(i, &ms)| {
            let start = at;
            at += ms;
            (i, start)
        })
        .collect();
    while schedule.len() > 100 {
        let remove = (1..schedule.len())
            .min_by_key(|&i| {
                let end = schedule.get(i + 1).map_or(at, |f| f.1);
                end - schedule[i - 1].1
            })
            .unwrap();
        schedule.remove(remove);
    }
    schedule
}
fn animation(
    frames: image::Frames<'_>,
    limit: usize,
    size: (u16, u16),
    smooth: bool,
) -> Result<Option<Vec<u8>>> {
    let mut clip = Clip::new(size);
    let mut time = 0u32;
    // Preserve the original cadence for short banners. If a longer clip
    // exceeds the wire limit, keep the first frame of each 100 ms interval.
    let mut full_rate = smooth;
    for f in frames.take(limit) {
        let f = f?;
        let (a, b) = f.delay().numer_denom_ms();
        if full_rate && clip.frames.len() == 100 {
            let mut next = 0;
            clip.frames.retain(|(at, _)| {
                let keep = *at / 100 >= next;
                next = *at / 100 + 1;
                keep
            });
            full_rate = false;
        }
        if full_rate || time / 100 >= clip.next {
            clip.push(time, image::DynamicImage::ImageRgba8(f.into_buffer()));
        }
        time = time.saturating_add((a / b).max(20));
        if time >= 10_000 {
            break;
        }
    }
    clip.end = time.min(10_000);
    clip.finish()
}

pub fn bytes(value: &str, banner: bool) -> Option<Vec<u8>> {
    if value.is_empty() || value.len() > if banner { 5_500_000 } else { 2_000_000 } {
        return None;
    }
    let raw = BASE64_STANDARD.decode(value).ok()?;
    if raw.starts_with(b"GIF") {
        let mut opts = gif::DecodeOptions::new();
        opts.check_frame_consistency(true);
        opts.skip_frame_decoding(true);
        let mut r = opts.read_info(&raw[..]).ok()?;
        if (r.width(), r.height()) != motion_size(banner) {
            return None;
        }
        let mut n = 0;
        let mut duration = 0;
        while let Some(frame) = r.read_next_frame().ok()? {
            n += 1;
            duration += u32::from(frame.delay);
            if n > 100
                || frame.delay < 2
                || duration > 1000
                || (frame.width, frame.height) != motion_size(banner)
            {
                return None;
            }
        }
        return (n > 0).then_some(raw);
    }
    if raw.len() > 30_000 {
        return None;
    }
    let reader = ImageReader::with_format(Cursor::new(&raw), image::ImageFormat::Jpeg);
    if reader.into_dimensions().ok()? != size(banner) {
        return None;
    }
    Some(raw)
}
impl Profile {
    pub fn valid(&self) -> bool {
        self.html.len() + self.css.len() <= 8192
            && serde_json::to_vec(self).is_ok_and(|s| s.len() <= PROFILE_LIMIT)
            && self.face < 6
            && self.theme < 4
            && (self.avatar.is_empty() || bytes(&self.avatar, false).is_some())
            && (self.banner.is_empty() || bytes(&self.banner, true).is_some())
    }
}
#[test]
fn profile_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("sample.png");
    image::RgbImage::from_fn(517, 259, |x, y| {
        image::Rgb([x as u8, y as u8, (x * y) as u8])
    })
    .save(&p)
    .unwrap();
    let mut profile = Profile {
        avatar: thumbnail(&p, false).unwrap(),
        banner: thumbnail(&p, true).unwrap(),
        ..Default::default()
    };
    assert!(profile.valid());
    assert!(serde_json::to_vec(&profile).unwrap().len() < 60000);
    profile.avatar = profile.banner.clone();
    assert!(!profile.valid());
    profile.avatar = "X".repeat(80000);
    assert!(!profile.valid());
}

pub const PROFILE_LIMIT: usize = 7_600_000;
fn motion_size(b: bool) -> (u16, u16) {
    if b { (288, 96) } else { (96, 96) }
}
struct Clip {
    frames: Vec<(u32, image::RgbaImage)>,
    size: (u16, u16),
    next: u32,
    end: u32,
}
impl Clip {
    fn new(size: (u16, u16)) -> Self {
        Self {
            frames: vec![],
            size,
            next: 0,
            end: 0,
        }
    }
    fn push(&mut self, ms: u32, raw: image::DynamicImage) {
        let (w, h) = self.size;
        self.frames.push((
            ms,
            raw.resize_to_fill(w.into(), h.into(), FilterType::Triangle)
                .into_rgba8(),
        ));
        self.next = ms / 100 + 1;
        self.end = (ms + 100).min(10_000);
    }
    fn finish(mut self) -> Result<Option<Vec<u8>>> {
        anyhow::ensure!(!self.frames.is_empty(), "Empty clip");
        if self.frames.len() == 1 {
            return Ok(None);
        }
        let (w, h) = self.size;
        let mut bytes = Vec::new();
        {
            let mut e = gif::Encoder::new(&mut bytes, w, h, &[])?;
            e.set_repeat(gif::Repeat::Infinite)?;
            let mut time = 0;
            for i in 0..self.frames.len() {
                let end = self.frames.get(i + 1).map_or(self.end, |x| x.0) / 10;
                if time >= 999 {
                    break;
                }
                let mut frame = gif::Frame::from_rgba_speed(w, h, &mut self.frames[i].1, 25);
                frame.delay = (end.saturating_sub(time)).max(2).min(1000 - time) as u16;
                frame.dispose = gif::DisposalMethod::Background;
                time += u32::from(frame.delay);
                e.write_frame(&frame)?;
            }
        }
        Ok(Some(bytes))
    }
}
extern "C" fn video_frame(
    user: *mut std::ffi::c_void,
    p: *const u8,
    w: u32,
    h: u32,
    ms: i64,
) -> i32 {
    // The synchronous reader hands us one bounded, tightly packed BGRA frame.
    let clip = unsafe { &mut *user.cast::<Clip>() };
    let mut rgba = unsafe { std::slice::from_raw_parts(p, (w * h * 4) as usize) }.to_vec();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
        px[3] = 255
    }
    let Some(img) = image::RgbaImage::from_raw(w, h, rgba) else {
        return 0;
    };
    clip.push(ms as u32, image::DynamicImage::ImageRgba8(img));
    i32::from(clip.frames.len() < 100)
}

pub fn read_page(path: &Path) -> Result<(String, String)> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(8500)
        .read_to_string(&mut text)?;
    anyhow::ensure!(text.len() < 8500);
    let source = text.trim_start_matches('\u{feff}').trim();
    let source = source
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "  ");
    let lower = source.to_ascii_lowercase();
    let mut html = source.clone();
    let mut css = String::new();
    if let Some(start) = lower.find("<style>") {
        let end = lower[start + 7..]
            .find("</style>")
            .ok_or_else(|| anyhow::anyhow!("Missing </style>"))?
            + start
            + 7;
        css = source[start + 7..end].trim().to_owned();
        html.replace_range(start..end + 8, "");
    }
    let lower = html.to_ascii_lowercase();
    if let Some(at) = lower.find("<body>") {
        let end = lower[at + 6..]
            .find("</body>")
            .ok_or_else(|| anyhow::anyhow!("Missing </body>"))?
            + at
            + 6;
        html = html[at + 6..end].to_owned();
    }
    anyhow::ensure!(html.trim().len() + css.len() <= 8192);
    Ok((html.trim().to_string(), css))
}

#[cfg(test)]
pub fn sample_animation(banner: bool) -> String {
    let mut clip = Clip::new(motion_size(banner));
    for i in 0..20 {
        let img = image::RgbaImage::from_fn(320, 128, |x, y| {
            image::Rgba([
                (x + i * 19) as u8,
                (y * 3) as u8,
                ((x * y) % 251) as u8,
                255,
            ])
        });
        clip.push(i * 100, image::DynamicImage::ImageRgba8(img))
    }
    BASE64_STANDARD.encode(clip.finish().unwrap().unwrap())
}
#[test]
fn a_long_room_banner_keeps_moving() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("long.gif");
    let mut out = gif::Encoder::new(std::fs::File::create(&path).unwrap(), 600, 250, &[]).unwrap();
    for i in 0..90u32 {
        let mut px: Vec<u8> = (0..600 * 250u32)
            .flat_map(|p| {
                let n = (p * 7919 + i * 104729) % 65521;
                [(n % 251) as u8, (n % 241) as u8, (n % 239) as u8, 255]
            })
            .collect();
        let mut frame = gif::Frame::from_rgba_speed(600, 250, &mut px, 30);
        frame.delay = 5;
        out.write_frame(&frame).unwrap();
    }
    drop(out);
    let data = BASE64_STANDARD
        .decode(room_picture(&path, true).unwrap())
        .unwrap();
    assert!(data.starts_with(b"GIF") && data.len() > 512 << 10 && data.len() <= 3 << 20);
    use image::AnimationDecoder;
    let frames = image::codecs::gif::GifDecoder::new(Cursor::new(data)).unwrap();
    assert!(frames.into_frames().count() >= 90);
}
#[test]
fn animated_profile_roundtrip() {
    use image::AnimationDecoder;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("frame.gif");
    let b = sample_animation(true);
    let raw = bytes(&b, true).unwrap();
    assert!(bytes(&b, false).is_none());
    std::fs::write(&path, raw).unwrap();
    let face = thumbnail(&path, false).unwrap();
    let frames = image::codecs::gif::GifDecoder::new(Cursor::new(bytes(&face, false).unwrap()))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), 20);
    assert_ne!(frames[0].buffer(), frames[10].buffer());
    let p = Profile {
        avatar: face,
        banner: b,
        ..Default::default()
    };
    assert!(p.valid() && serde_json::to_vec(&p).unwrap().len() > 65535);
}
#[test]
#[ignore = "Needs SANDIO_TEST_CLIP pointing to a moving 10s or longer H.264 test pattern."]
fn windows_clip_import() {
    use image::AnimationDecoder;
    let Some(path) = std::env::var_os("SANDIO_TEST_CLIP") else {
        return;
    };
    for banner in [true, false] {
        let raw = bytes(&thumbnail(Path::new(&path), banner).unwrap(), banner).unwrap();
        let frames = image::codecs::gif::GifDecoder::new(Cursor::new(&raw))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        println!(
            "banner={banner} {} frames, {} bytes",
            frames.len(),
            raw.len()
        );
        assert_eq!(frames.len(), 100);
        assert_ne!(frames[0].buffer(), frames[31].buffer());
    }
}

#[test]
fn import_profile_document_and_fragment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.html");
    std::fs::write(&path,"\u{feff}<html><head><style>h2{color:#fff}</style></head><body>\r\n<h2>🎧</h2>\r\n<p>Local</p></body></html>").unwrap();
    let (html, css) = read_page(&path).unwrap();
    assert_eq!(html, "<h2>🎧</h2>\n<p>Local</p>");
    assert_eq!(css, "h2{color:#fff}");
    std::fs::write(&path, "<p>No CSS</p>").unwrap();
    assert_eq!(read_page(&path).unwrap().0, "<p>No CSS</p>");
    std::fs::write(&path, "x".repeat(8200)).unwrap();
    assert!(read_page(&path).is_err());
}

#[test]
fn banner_cadence_and_wire_budget() {
    use image::AnimationDecoder;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("fast.gif");
    for (n, expected) in [(27, 27), (100, 100), (125, 100)] {
        let mut data = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut data, 3, 1, &[]).unwrap();
            for i in 0..n {
                let mut frame = gif::Frame::from_rgb(3, 1, &[i; 9]);
                frame.delay = 4;
                encoder.write_frame(&frame).unwrap();
            }
        }
        std::fs::write(&path, data).unwrap();
        let raw = bytes(&thumbnail(&path, true).unwrap(), true).unwrap();
        let frames = image::codecs::gif::GifDecoder::new(Cursor::new(raw))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        assert_eq!(frames.len(), expected);
        if n == 125 {
            assert!(frames.iter().all(|f| f.delay().numer_denom_ms().0 == 50));
        }
        assert_eq!(
            frames
                .iter()
                .map(|f| f.delay().numer_denom_ms().0)
                .sum::<u32>(),
            u32::from(n) * 40
        );
    }
}

#[test]
fn steady_and_variable_gif_schedules() {
    for n in 2..=500 {
        for delay in [20, 30, 40, 50, 80, 100, 200, 500, 1000] {
            if n * delay > 10_000 {
                continue;
            }
            let plan = banner_schedule(&vec![delay; n as usize]);
            assert_eq!(plan.len(), (n as usize).min(100));
            assert_eq!(plan[0], (0, 0));
            assert!(
                plan.windows(2)
                    .all(|p| p[1].0 > p[0].0 && p[1].1 >= p[0].1 + 20)
            );
            assert!(plan.last().unwrap().1 <= n * delay - 20);
        }
    }
    let mut mixed = [20; 170];
    mixed[40] = 1250;
    mixed[100] = 540;
    let plan = banner_schedule(&mixed);
    assert_eq!(plan.len(), 100);
    assert!(plan.contains(&(40, 800)) && plan.contains(&(41, 2050)));
    assert!(plan.contains(&(100, 3230)) && plan.contains(&(101, 3770)));
}
