//! Presentation-only loop repair. Original profile bytes and LAN protocol stay unchanged.
use image::{AnimationDecoder, Rgba, RgbaImage};
use std::io::Cursor;

const MOST: usize = 300;
struct Sample {
    pub pixels: RgbaImage,
    pub ms: u32,
}

pub(crate) fn timeline<T: Clone>(
    bytes: &[u8],
    mut render: impl FnMut(RgbaImage) -> T,
) -> Option<Vec<(u32, T)>> {
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
    let mut frames = Vec::new();
    for frame in decoder.into_frames().take(MOST + 1) {
        let frame = frame.ok()?;
        let (w, h) = frame.buffer().dimensions();
        if w > 960 || h > 960 || frames.len() == MOST {
            return None;
        }
        let (num, den) = frame.delay().numer_denom_ms();
        frames.push(Sample {
            pixels: frame.into_buffer(),
            ms: (num / den).clamp(20, 10000),
        });
    }
    if frames.is_empty() {
        return None;
    }
    let path = smooth(&mut frames);
    let mut end = 0;
    let mut track: Vec<_> = frames
        .into_iter()
        .map(|f| {
            end += f.ms;
            (end, render(f.pixels))
        })
        .collect();
    // Reuse texture handles. Both turning points are displayed exactly once.
    if path == Path::Return {
        for i in (1..track.len() - 1).rev() {
            end += track[i].0 - track[i - 1].0;
            track.push((end, track[i].1.clone()));
        }
    }
    Some(track)
}

// Mean premultiplied color change. Invisible RGB in transparent GIF pixels
// must not turn a clean loop into a cut.
fn difference(a: &RgbaImage, b: &RgbaImage) -> f32 {
    let sum: u64 = a
        .pixels()
        .zip(b.pixels())
        .map(|(a, b)| {
            let alpha = u32::from(a[3].min(b[3]));
            let rgb = (0..3).map(|k| u32::from(a[k].abs_diff(b[k]))).sum::<u32>();
            u64::from(rgb * alpha / 255 + 3 * u32::from(a[3].abs_diff(b[3])))
        })
        .sum();
    sum as f32 / (a.width() * a.height() * 3) as f32
}

#[derive(Clone, Copy, Default, Debug)]
struct Motion {
    dx: f32,
    dy: f32,
}
impl Motion {
    fn mix(self, other: Self, t: f32) -> Self {
        Self {
            dx: self.dx + (other.dx - self.dx) * t,
            dy: self.dy + (other.dy - self.dy) * t,
        }
    }
}

fn luma(img: &RgbaImage) -> Vec<i16> {
    img.pixels()
        .map(|p| {
            let y = (i32::from(p[0]) * 54 + i32::from(p[1]) * 183 + i32::from(p[2]) * 19) / 256;
            ((y + 48) * i32::from(p[3]) / 255) as i16
        })
        .collect()
}

// Sparse block matching in both directions. Reject ambiguous matches, large
// residuals and occlusions rather than stretching unrelated faces or text.
const STEP: i32 = 8;
const RANGE: i32 = 12;
struct Plane {
    w: i32,
    h: i32,
    a: Vec<i16>,
    b: Vec<i16>,
}
impl Plane {
    fn score(&self, x: i32, y: i32, dx: i32, dy: i32, reverse: bool) -> u32 {
        let (a, b) = if reverse {
            (&self.b, &self.a)
        } else {
            (&self.a, &self.b)
        };
        let mut error = 0;
        for j in (-6..=6).step_by(2) {
            let ay = (y + j).clamp(0, self.h - 1) * self.w;
            let by = (y + j + dy).clamp(0, self.h - 1) * self.w;
            for i in (-6..=6).step_by(2) {
                let l = a[(ay + (x + i).clamp(0, self.w - 1)) as usize];
                let r = b[(by + (x + i + dx).clamp(0, self.w - 1)) as usize];
                error += u32::from(l.abs_diff(r).min(96));
            }
        }
        error
    }
    fn best(&self, x: i32, y: i32, reverse: bool) -> (i32, i32, u32) {
        let mut best = (0, 0, self.score(x, y, 0, 0, reverse));
        if best.2 < 49 {
            return best;
        }
        for step in [2, 1] {
            let (cx, cy, _) = best;
            let radius = if step == 2 { RANGE } else { 1 };
            for j in (cy - radius..=cy + radius).step_by(step) {
                for i in (cx - radius..=cx + radius).step_by(step) {
                    let score =
                        self.score(x, y, i, j, reverse) + (i.unsigned_abs() + j.unsigned_abs()) * 3;
                    if score < best.2 {
                        best = (i, j, score);
                    }
                }
            }
        }
        best
    }
    fn estimate(&self, x: i32, y: i32) -> Motion {
        let (dx, dy, err) = self.best(x, y, false);
        if (dx == 0 && dy == 0) || err > 49 * 14 || err * 2 >= self.score(x, y, 0, 0, false) {
            return Motion::default();
        }
        let (rx, ry, _) = self.best(x + dx, y + dy, true);
        if (dx + rx).abs() > 1 || (dy + ry).abs() > 1 {
            return Motion::default();
        }
        Motion {
            dx: dx as f32,
            dy: dy as f32,
        }
    }
}

struct Flow {
    grid: Vec<Motion>,
    cols: usize,
}
impl Flow {
    fn between(a: &RgbaImage, b: &RgbaImage) -> Self {
        let plane = Plane {
            w: a.width() as i32,
            h: a.height() as i32,
            a: luma(a),
            b: luma(b),
        };
        let cols = ((plane.w + STEP - 1) / STEP + 1) as usize;
        let rows = ((plane.h + STEP - 1) / STEP + 1) as usize;
        let grid = (0..rows * cols)
            .map(|i| plane.estimate((i % cols) as i32 * STEP, (i / cols) as i32 * STEP))
            .collect();
        Self { grid, cols }
    }
    fn at(&self, x: f32, y: f32) -> Motion {
        let u = (x / STEP as f32).clamp(0., (self.cols - 1) as f32 - 0.001);
        let v = (y / STEP as f32).clamp(0., (self.grid.len() / self.cols - 1) as f32 - 0.001);
        let i = v as usize * self.cols + u as usize;
        let line = |k: usize| self.grid[k].mix(self.grid[k + 1], u.fract());
        line(i).mix(line(i + self.cols), v.fract())
    }
}

// Blend linear-light, premultiplied samples, including sub-pixel motion.
// A lookup table keeps the transfer function out of the inner sampling loop.
type Color = [f32; 4];
fn linear(img: &RgbaImage) -> Vec<Color> {
    let lut: [f32; 256] = std::array::from_fn(|i| {
        let x = i as f32 / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    img.pixels()
        .map(|p| {
            let a = f32::from(p[3]) / 255.;
            [
                lut[p[0] as usize] * a,
                lut[p[1] as usize] * a,
                lut[p[2] as usize] * a,
                a,
            ]
        })
        .collect()
}
fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn sample(buf: &[Color], w: usize, x: f32, y: f32) -> Color {
    let x = x.clamp(0., (w - 1) as f32);
    let y = y.clamp(0., (buf.len() / w - 1) as f32);
    let row = |j: usize| {
        let i = j * w + x as usize;
        mix(buf[i], buf[j * w + (x as usize + 1).min(w - 1)], x.fract())
    };
    mix(
        row(y as usize),
        row((y as usize + 1).min(buf.len() / w - 1)),
        y.fract(),
    )
}
fn encode(c: Color) -> Rgba<u8> {
    if c[3] < 0.001 {
        return Rgba([0; 4]);
    }
    let channel = |v: f32| {
        let x = (v / c[3]).clamp(0., 1.);
        let srgb = if x <= 0.0031308 {
            12.92 * x
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        };
        (srgb * 255.).round() as u8
    };
    Rgba([
        channel(c[0]),
        channel(c[1]),
        channel(c[2]),
        (c[3] * 255.).round() as u8,
    ])
}

struct Transition {
    size: (u32, u32),
    flow: Flow,
    a: Vec<Color>,
    b: Vec<Color>,
}
impl Transition {
    fn new(last: &RgbaImage, first: &RgbaImage) -> Self {
        Self {
            size: last.dimensions(),
            flow: Flow::between(last, first),
            a: linear(last),
            b: linear(first),
        }
    }
    fn at(&self, t: f32) -> RgbaImage {
        let (w, h) = self.size;
        let flow = &self.flow;
        let fade = t * t * (3. - 2. * t);
        RgbaImage::from_fn(w, h, |x, y| {
            let (x, y) = (x as f32, y as f32);
            let v = flow.at(x, y);
            // Invert the forward field once to center the match at time t.
            let v = flow.at(x - v.dx * t, y - v.dy * t);
            let from = sample(&self.a, w as usize, x - v.dx * t, y - v.dy * t);
            let to = sample(
                &self.b,
                w as usize,
                x + v.dx * (1. - t),
                y + v.dy * (1. - t),
            );
            encode(mix(from, to, fade))
        })
    }
}
// Long or uneven GIF delays need a time-based overlap. Advance both
// playheads in real milliseconds and preserve holds outside the transition.
fn timed_overlap(frames: &mut Vec<Sample>) {
    let total: u32 = frames.iter().map(|f| f.ms).sum();
    let mut span = (total / 3).min(540);
    let mut elapsed = 0;
    for f in frames.iter() {
        // An interior hold longer than our entire transition must not
        // be consumed by it. Only use the moving lead-in and tail.
        if f.ms > 540 && elapsed > 0 && elapsed + f.ms < total {
            span = span.min(elapsed).min(total - elapsed - f.ms);
        }
        elapsed += f.ms;
    }
    if span < 60 {
        short_join(frames);
        return;
    }
    let ticks = (span / 40).clamp(3, 12);
    let sample_at = |at: u32| {
        let mut end = 0;
        frames
            .iter()
            .position(|f| {
                end += f.ms;
                end > at
            })
            .unwrap_or(frames.len() - 1)
    };
    let mut join = Vec::new();
    let mut cached = None;
    for i in 0..ticks {
        let at = span * i / ticks;
        let pair = (sample_at(total - span + at), sample_at(at));
        if cached.as_ref().is_none_or(|(key, _)| *key != pair) {
            cached = Some((
                pair,
                Transition::new(&frames[pair.0].pixels, &frames[pair.1].pixels),
            ));
        }
        let t = i as f32 / (ticks - 1) as f32;
        let pixels = cached.as_ref().unwrap().1.at(t);
        join.push(Sample {
            pixels,
            ms: span * (i + 1) / ticks - at,
        });
    }
    let mut at = 0;
    for mut frame in frames.drain(..) {
        let start = at;
        at += frame.ms;
        frame.ms = at.min(total - span).saturating_sub(start.max(span));
        if frame.ms >= 20 {
            join.push(frame)
        } else if frame.ms > 0 {
            join.last_mut().unwrap().ms += frame.ms
        }
    }
    *frames = join;
}

// The phase wraps on an ordinary pair of adjacent source frames. During
// the overlap BOTH ends keep moving, with no inserted stills or speed ramp.
fn overlap(frames: &mut Vec<Sample>) {
    let n = frames.len();
    let max = (n / 3).clamp(3, 12);
    let score = |k: usize| {
        // Prefer a longer blend when alignment costs are similar, but avoid
        // aligning unrelated poses or mixing a fast segment with a long hold.
        let dist = |i: usize| {
            let a = &frames[n - k + i];
            let b = &frames[i];
            difference(&a.pixels, &b.pixels) + a.ms.abs_diff(b.ms) as f32 * 0.025
        };
        (dist(k / 4) + 2. * dist(k / 2) + dist(3 * k / 4)) / ((k - 1) as f32).sqrt()
    };
    let k = (max.div_ceil(2).max(3)..=max)
        .map(|k| (k, score(k)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0;
    let tail = frames.split_off(n - k);
    for (i, (head, end)) in frames.iter_mut().zip(tail).enumerate() {
        if i == 0 {
            *head = end;
            continue;
        }
        if i == k - 1 {
            break;
        }
        let t = i as f32 / (k - 1) as f32;
        head.ms = (end.ms as f32 * (1. - t) + head.ms as f32 * t).round() as u32;
        head.pixels = Transition::new(&end.pixels, &head.pixels).at(t);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    Forward,
    Return,
}

fn smooth(frames: &mut Vec<Sample>) -> Path {
    let n = frames.len();
    if n < 2 {
        return Path::Forward;
    }
    let start = &frames[0].pixels;
    let end = &frames[n - 1].pixels;
    let jump = difference(start, end);
    let mut steps: Vec<_> = frames
        .windows(2)
        .map(|p| difference(&p[0].pixels, &p[1].pixels))
        .collect();
    let edge = steps[0].max(steps[n - 2]);
    steps.sort_unstable_by(f32::total_cmp);
    let pace = steps[(n - 2) * 3 / 4];
    if jump < 0.1 {
        // Many exporters include the first frame twice. Don't double-hold it.
        if n > 3 && pace > 0.25 && frames[n - 1].ms <= frames[0].ms.saturating_mul(2) {
            frames.pop();
        }
        return Path::Forward;
    }
    if n == 2 {
        // A two-frame sticker has two cuts per period. Reuse the same
        // interpolated textures in both directions without a double hold.
        let mut second = frames.pop().unwrap();
        let first = &mut frames[0];
        let extra = first.ms.min(second.ms).saturating_sub(20).clamp(20, 180);
        let steps = (extra / 32).max(1);
        first.ms = first.ms.saturating_sub(extra).max(20);
        second.ms = second.ms.saturating_sub(extra).max(20);
        let transition = Transition::new(&first.pixels, &second.pixels);
        for i in 0..steps {
            frames.push(Sample {
                pixels: transition.at((i + 1) as f32 / (steps + 1) as f32),
                ms: (i + 1) * extra / steps - i * extra / steps,
            });
        }
        frames.push(second);
        return Path::Return;
    }
    if n >= 4 && jump <= 1.18 * pace {
        return Path::Forward;
    }
    if n >= 7 {
        // A local gesture that comes to rest at both ends can retrace its
        // own motion without dissolving through two different hand positions.
        if jump > 1.65 * pace && edge < 0.70 * pace && pace > 0.25 {
            let changed = start
                .pixels()
                .zip(end.pixels())
                .filter(|(a, b)| a.0.iter().zip(b.0).any(|(x, y)| x.abs_diff(y) > 32))
                .count();
            if changed * 3 < (start.width() * start.height()) as usize {
                return Path::Return;
            }
        }
        let fastest = frames.iter().map(|f| f.ms).min().unwrap();
        let slowest = frames.iter().map(|f| f.ms).max().unwrap();
        if slowest > 160 || slowest > fastest * 2 {
            timed_overlap(frames);
        } else {
            overlap(frames);
        }
    } else {
        short_join(frames);
    }
    Path::Forward
}

fn short_join(frames: &mut Vec<Sample>) {
    let n = frames.len();
    let (start, end) = (&frames[0].pixels, &frames[n - 1].pixels);
    let jump = difference(start, end);
    let duration: u32 = frames.iter().map(|s| s.ms).sum();
    let last = frames[n - 1].ms;
    // Borrow a small part of the clip's time for the bridge. Never drop an
    // original frame, and keep GIF holds and the complete cycle duration.
    let budget = (duration / 7).clamp(40, 180).max(last.min(180));
    let target = if jump > 22. { 180 } else { 144 };
    let available: u32 = frames.iter().map(|f| f.ms.saturating_sub(20)).sum();
    // A sub-100 ms sticker has no spare display time. Give its seam one
    // extra refresh rather than collapsing either source frame.
    let extra = budget.min(target).min(available).max(24);
    let count = (extra / 32).clamp(1, 5);
    let transition = Transition::new(end, start);
    let join: Vec<_> = (1..=count)
        .map(|i| transition.at(i as f32 / (count + 1) as f32))
        .collect();
    let tail = extra.min(last.saturating_sub(35));
    frames[n - 1].ms -= tail;
    let mut left = extra.min(available) - tail;
    let mut pool = available - tail;
    for f in frames.iter_mut() {
        if left == 0 {
            break;
        }
        let can = f.ms.saturating_sub(20);
        let take = (can * left + pool / 2) / pool;
        f.ms -= take;
        left -= take;
        pool -= can;
    }
    for (i, pixels) in join.into_iter().enumerate() {
        let i = i as u32;
        frames.push(Sample {
            pixels,
            ms: (i + 1) * extra / count - i * extra / count,
        });
    }
}

#[test]
#[ignore = "Set SANDIO_TEST_BANNERS to a folder of animated banner fixtures"]
fn banner_folder() {
    use crate::profile;
    let mut paths = std::fs::read_dir(std::env::var_os("SANDIO_TEST_BANNERS").unwrap())
        .unwrap()
        .map(|p| p.unwrap().path())
        .filter(|p| p.is_file())
        .collect::<Vec<_>>();
    paths.extend(std::env::var_os("SANDIO_TEST_CLIP").map(std::path::PathBuf::from));
    assert!(!paths.is_empty());
    for path in paths {
        let data = profile::thumbnail(&path, true).unwrap();
        let bytes = profile::bytes(&data, true).unwrap();
        let original = image::codecs::gif::GifDecoder::new(Cursor::new(&bytes))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        let n = original.len();
        assert!(n >= 2);
        let start = std::time::Instant::now();
        let track = timeline(&bytes, std::sync::Arc::new).unwrap();
        let prep = start.elapsed();
        let steps: Vec<_> = (0..track.len())
            .map(|i| difference(&track[i].1, &track[(i + 1) % track.len()].1))
            .collect();
        let prev = difference(original[n - 1].buffer(), original[0].buffer());
        let cut = steps.last().unwrap();
        let peak = steps.iter().copied().fold(0., f32::max);
        println!(
            "{:?} {n} -> {} frames in {} ms. Original cut {prev:.2}, wrap {cut:.2}, peak {peak:.2}. Prepared in {prep:?}",
            path.file_name().unwrap(),
            track.len(),
            track.last().unwrap().0
        );
        assert!(track.windows(2).all(|f| f[1].0 >= f[0].0 + 20));
        assert!(peak > 0.);
        if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("gif"))
        {
            for cadence in [&[20][..], &[100], &[250], &[20, 30, 50, 170, 60, 240]] {
                let mut elapsed = 0;
                let mut frames = Vec::new();
                for (i, frame) in original.iter().enumerate() {
                    let delay = cadence[i % cadence.len()];
                    if elapsed + delay > 10000 {
                        break;
                    }
                    frames.push(Sample {
                        pixels: frame.buffer().clone(),
                        ms: delay,
                    });
                    elapsed += delay;
                }
                if frames.len() < 2 {
                    continue;
                }
                let mode = smooth(&mut frames);
                assert!(frames.iter().all(|s| s.ms >= 20));
                let wrap = if mode == Path::Return {
                    difference(&frames[1].pixels, &frames[0].pixels)
                } else {
                    difference(&frames.last().unwrap().pixels, &frames[0].pixels)
                };
                println!("  {cadence:?} ms {mode:?} wrap {wrap:.2}");
                assert!(wrap.is_finite());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(channels: [u8; 4], ms: u32) -> Sample {
        Sample {
            pixels: RgbaImage::from_pixel(32, 16, Rgba(channels)),
            ms,
        }
    }

    #[test]
    fn moving_detail_aligns_at_midpoint() {
        let pan = |offset: u32| {
            RgbaImage::from_fn(288, 96, |x, y| {
                let x = (x + 288 - offset) % 288;
                let v = (x * 97 + y * 47 + x * y * 37 + x * x * 15) as u8;
                Rgba([v, v, v, 255])
            })
        };
        let (last, expected, first) = (pan(0), pan(4), pan(8));
        let mid = &Transition::new(&last, &first).at(0.5);
        let crop = |f: &RgbaImage| image::imageops::crop_imm(f, 32, 16, 224, 64).to_image();
        let error = difference(&crop(mid), &crop(&expected));
        assert!(error < 2., "midpoint error {error}");
    }

    #[test]
    fn short_and_transparent_cuts() {
        let mut frames = vec![flat([255, 0, 0, 255], 20), flat([0, 255, 0, 0], 20)];
        assert_eq!(smooth(&mut frames), Path::Return);
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[1].pixels[(0, 0)], Rgba([255, 0, 0, 128]));
        assert!(frames.iter().all(|f| f.ms >= 20));
        let mut hold = vec![flat([255; 4], 530), flat([0, 0, 0, 255], 1250)];
        assert_eq!(smooth(&mut hold), Path::Return);
        assert_eq!(
            hold.iter()
                .chain(&hold[1..hold.len() - 1])
                .map(|f| f.ms)
                .sum::<u32>(),
            1780
        );
        assert_eq!(hold.len(), 7);
        assert!(
            hold.windows(2)
                .all(|f| f[0].pixels[(0, 0)][0] > f[1].pixels[(0, 0)][0])
        );
    }

    #[test]
    fn clean_loops_keep_cadence() {
        let mut frames: Vec<_> = [20, 25, 30, 25].map(|v| flat([v, v, v, 255], 70)).into();
        smooth(&mut frames);
        assert_eq!(frames.len(), 4);
        assert!(frames.iter().all(|f| f.ms == 70));
        let mut still = vec![flat([0, 0, 0, 0], 300), flat([255, 0, 0, 0], 120)];
        smooth(&mut still);
        assert_eq!(still.len(), 2);
    }

    #[test]
    fn overlap_wraps_mid_motion_without_extra_holds() {
        let mut frames: Vec<_> = (0..24)
            .map(|i| flat([i * 8, i * 8, i * 8, 255], 50))
            .collect();
        assert_eq!(smooth(&mut frames), Path::Forward);
        let n = frames.len();
        assert!((16..=21).contains(&n));
        assert!(frames.iter().all(|f| f.ms == 50));
        // The wrap advances by one actual source step, in the same direction.
        assert_eq!(
            frames[0].pixels[(0, 0)][0],
            frames[n - 1].pixels[(0, 0)][0] + 8
        );
    }

    #[test]
    fn duplicate_terminal_frame_is_not_held_twice() {
        let mut frames: Vec<_> = [10, 30, 50, 30, 10]
            .map(|v| flat([v, v, v, 255], 40))
            .into();
        smooth(&mut frames);
        assert_eq!(frames.len(), 4);
        assert_eq!(frames.last().unwrap().pixels[(0, 0)][0], 30);
    }

    #[test]
    fn slow_and_variable_rate_seams() {
        for ms in [
            [600; 12],
            [20, 30, 80, 120, 40, 50, 1500, 250, 40, 100, 200, 680],
        ] {
            let total: u32 = ms.iter().sum();
            let mut frames: Vec<_> = ms
                .into_iter()
                .enumerate()
                .map(|(i, d)| flat([i as u8 * 10, 0, 0, 255], d))
                .collect();
            assert_eq!(smooth(&mut frames), Path::Forward);
            let overlap = if ms[6] == 1500 { 340 } else { 540 };
            assert_eq!(frames.iter().map(|f| f.ms).sum::<u32>(), total - overlap);
            assert!(frames.iter().all(|f| f.ms >= 20));
            assert!(frames.iter().any(|f| f.ms == ms[6]));
            assert!(difference(&frames[0].pixels, &frames.last().unwrap().pixels) < 5.);
        }
    }

    #[test]
    fn saved_banner_preserves_original_media() {
        use crate::profile;
        let raw = profile::bytes(&profile::sample_animation(true), true).unwrap();
        let saved = raw.clone();
        let frames = timeline(&raw, std::sync::Arc::new).unwrap();
        assert!((13..=38).contains(&frames.len()));
        assert_eq!(saved, raw);
        assert!(timeline(&raw[..10], std::sync::Arc::new).is_none());
    }
}
