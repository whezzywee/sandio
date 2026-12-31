//! 20 ms mono PCM frames. Every person in the call gets a short jitter queue
//! and the speaker mixes whatever is ready. Stale audio is dropped on congestion.
use anyhow::{Context, Result, bail};
use cpal::{
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig, traits::*,
};
use crossbeam_channel::Sender;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

const RATE: u32 = 16000;
const SAMPLES: usize = 320;
pub type Frame = [i16; SAMPLES];
/// Keep 48 kHz samples until the local filter is done. The wire stays at 16 kHz.
pub type Microphone = [i16; SAMPLES * 3];
#[derive(Default)]
pub struct NoiseFilter(Option<Box<nnnoiseless::DenoiseState<'static>>>);
impl NoiseFilter {
    pub fn process(&mut self, raw: &Microphone, enabled: bool) -> Frame {
        let mut output = [0; SAMPLES];
        if !enabled {
            self.0 = None;
        }
        for (part, dest) in raw
            .as_chunks::<480>()
            .0
            .iter()
            .zip(output.as_chunks_mut::<160>().0)
        {
            let samples: [f32; 480] = std::array::from_fn(|i| f32::from(part[i]));
            let mut filtered = [0.; 480];
            let src = if enabled {
                self.0
                    .get_or_insert_with(nnnoiseless::DenoiseState::new)
                    .process_frame(&mut filtered, &samples);
                &filtered
            } else {
                &samples
            };
            for (v, s) in dest.iter_mut().zip(src.as_chunks::<3>().0) {
                *v = ((s[0] + s[1] + s[2]) / 3.) as i16;
            }
        }
        output
    }
}

#[test]
fn local_noise_and_listener_levels() {
    let mut f = NoiseFilter::default();
    let mut seed = 13u32;
    let mut energy = 0f64;
    for _ in 0..50 {
        let input = std::array::from_fn(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 20) as i16 - 2048
        });
        energy += f
            .process(&input, true)
            .iter()
            .map(|s| f64::from(*s).powi(2))
            .sum::<f64>();
    }
    let rms = (energy / (50 * SAMPLES) as f64).sqrt();
    println!("Filtered static RMS {rms:.1}");
    assert!(rms < 500.);
    assert_eq!(f.process(&[123; 960], false), [123; 320]);
    assert!(f.0.is_none());
    let mut spatial = crate::spatial::Spatial::default();
    spatial.volumes.insert(1, 0);
    spatial.volumes.insert(2, 150);
    let m = Mixer::default();
    m.place(spatial.layout(&[1, 2]));
    for id in [1, 2] {
        for _ in 0..2 {
            m.push(id, [1000; SAMPLES]);
        }
    }
    assert_eq!(m.mix().unwrap()[0], [1500, 1500]);
    spatial.enabled = true;
    assert_eq!(spatial.layout(&[1, 2])[&1].gain, 0.);
}
pub fn encode(frame: &Frame) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(1 + SAMPLES * 2);
    bytes.push(1);
    for sample in frame {
        bytes.extend(sample.to_le_bytes())
    }
    bytes
}
pub fn decode(bytes: &[u8]) -> Option<Frame> {
    if bytes.len() != 1 + 2 * SAMPLES || bytes[0] != 1 {
        return None;
    }
    let mut frame = [0; SAMPLES];
    for (v, x) in frame.iter_mut().zip(bytes[1..].as_chunks::<2>().0) {
        *v = i16::from_le_bytes(*x);
    }
    Some(frame)
}
/// True when the frame is loud enough to light up the speaking ring.
pub fn loud(frame: &Frame) -> bool {
    let energy: f64 = frame.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (energy / SAMPLES as f64).sqrt() > 700.
}

use crate::spatial::Location;
use std::collections::BTreeMap;
type Stereo = [[i16; 2]; SAMPLES];

#[derive(Default)]
struct Queue {
    frames: VecDeque<Frame>,
    primed: bool,
    history: [f32; 16],
    head: usize,
    previous: Option<Location>,
}
impl Queue {
    // At 16 kHz, ten samples are 0.625 ms. Delay and attenuate the ear
    // opposite the speaker. Interpolate position over one block to avoid clicks.
    fn render(&mut self, f: Frame, pos: Location, acc: &mut [[f32; 2]; SAMPLES]) {
        let prev = self.previous.unwrap_or(pos);
        for (i, (&sample, out)) in f.iter().zip(acc.iter_mut()).enumerate() {
            self.history[self.head] = sample as f32;
            let t = (i + 1) as f32 / SAMPLES as f32;
            let pan = prev.pan + (pos.pan - prev.pan) * t;
            let gain = prev.gain + (pos.gain - prev.gain) * t;
            let delay = pan.abs() * 10.;
            let k = delay as usize;
            let d = delay - k as f32;
            let a = self.history[(self.head + 16 - k) % 16];
            let b = self.history[(self.head + 15 - k) % 16];
            let far = (a + (b - a) * d) * gain * (1. - 0.78 * pan.abs());
            let near = sample as f32 * gain;
            let side = usize::from(pan > 0.);
            out[side] += near;
            out[1 - side] += far;
            self.head = (self.head + 1) % 16;
        }
        self.previous = Some(pos)
    }
}
#[derive(Default)]
pub struct Mixer {
    queues: Mutex<HashMap<u64, Queue>>,
    locations: Mutex<BTreeMap<u64, Location>>,
}
impl Mixer {
    pub fn place(&self, locations: BTreeMap<u64, Location>) {
        *self.locations.lock().unwrap() = locations
    }
    pub fn push(&self, id: u64, frame: Frame) {
        let mut queues = self.queues.lock().unwrap();
        let q = queues.entry(id).or_default();
        q.frames.push_back(frame);
        while q.frames.len() > 6 {
            q.frames.pop_front();
        }
    }
    pub fn remove(&self, id: u64) {
        self.queues.lock().unwrap().remove(&id);
    }
    pub fn clear(&self) {
        self.queues.lock().unwrap().clear();
    }
    fn mix(&self) -> Option<Stereo> {
        let mut queues = self.queues.lock().unwrap();
        let locations = self.locations.lock().unwrap();
        let mut acc = [[0f32; 2]; SAMPLES];
        let mut any = false;
        for (id, q) in queues.iter_mut() {
            q.primed |= q.frames.len() >= 2;
            if !q.primed {
                continue;
            }
            if let Some(f) = q.frames.pop_front() {
                any = true;
                q.render(f, locations.get(id).copied().unwrap_or_default(), &mut acc);
            } else {
                q.primed = false;
                q.history.fill(0.);
            }
        }
        any.then(|| acc.map(|x| x.map(|s| s as i16)))
    }
}

#[test]
fn stereo_delay_and_manual_placement() {
    for (pan, near) in [(-1., 0), (1., 1)] {
        let m = Mixer::default();
        m.place(BTreeMap::from([(5, Location { pan, gain: 1. })]));
        let mut f = [0; SAMPLES];
        f[0] = 20000;
        m.push(5, f);
        m.push(5, [10000; SAMPLES]);
        let block = m.mix().unwrap();
        assert_eq!(block[0][near], 20000);
        assert_eq!(block[0][1 - near], 0);
        assert!(block[10][1 - near] > 4000);
        m.place(BTreeMap::new());
        assert_eq!(m.mix().unwrap()[SAMPLES - 1], [10000, 10000]);
    }
}

#[test]
fn signed_pcm_roundtrip_and_mix() {
    let data: Frame = std::array::from_fn(|i| (i as i16).wrapping_mul(239));
    let packet = encode(&data);
    assert_eq!(decode(&packet), Some(data));
    assert_eq!(decode(&packet[1..]), None);
    let m = Mixer::default();
    m.push(1, [20000; SAMPLES]);
    assert!(m.mix().is_none());
    m.push(1, [20000; SAMPLES]);
    m.push(2, [20000; SAMPLES]);
    m.push(2, [20000; SAMPLES]);
    assert_eq!(m.mix().unwrap()[0], [32767, 32767]);
    assert!(loud(&[3000; SAMPLES]) && !loud(&[10; SAMPLES]));
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Endpoint {
    pub name: String,
    pub index: usize,
}
impl Endpoint {
    pub fn label(&self) -> String {
        if self.index == 0 {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.index + 1)
        }
    }
}
#[derive(Default, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Devices {
    pub input: Option<Endpoint>,
    pub output: Option<Endpoint>,
}

fn enumerate(input: bool) -> Result<impl Iterator<Item = (Endpoint, Device)>> {
    let host = cpal::default_host();
    let devices = if input {
        host.input_devices()?
    } else {
        host.output_devices()?
    };
    let mut seen = HashMap::<String, usize>::new();
    Ok(devices.filter_map(move |d| {
        let name = d.name().ok()?;
        let n = seen.entry(name.clone()).or_default();
        let id = Endpoint { name, index: *n };
        *n += 1;
        Some((id, d))
    }))
}
pub fn endpoints(input: bool) -> Vec<Endpoint> {
    enumerate(input)
        .map(|list| list.map(|(e, _)| e).collect())
        .unwrap_or_default()
}
pub fn device(input: bool, selected: Option<&Endpoint>) -> Result<Device> {
    if let Some(selected) = selected {
        return enumerate(input)?
            .find(|(item, _)| item == selected)
            .map(|(_, d)| d)
            .context("Selected device disconnected");
    }
    let host = cpal::default_host();
    if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
    .context("No default device")
}

pub struct Call {
    _streams: [Stream; 2],
}

impl Call {
    pub fn start(
        devices: &Devices,
        send: Sender<Microphone>,
        mixer: Arc<Mixer>,
        error: Sender<()>,
    ) -> Result<Self> {
        let mic = device(true, devices.input.as_ref())?;
        let speaker = device(false, devices.output.as_ref())?;
        let ic = mic.default_input_config()?;
        let oc = speaker.default_output_config()?;
        macro_rules! build {
            ($fmt:expr, $func:ident, $($arg:expr),*) => {
                match $fmt {
                    SampleFormat::F32=>$func::<f32>($($arg),*),
                    SampleFormat::I16=>$func::<i16>($($arg),*),
                    SampleFormat::I32=>$func::<i32>($($arg),*),
                    SampleFormat::U16=>$func::<u16>($($arg),*),
                    _=>bail!("Unsupported sound format"),
                }
            };
        }
        let output = build!(
            oc.sample_format(),
            output,
            &speaker,
            oc.config(),
            mixer,
            error.clone()
        )?;
        let input = build!(ic.sample_format(), input, &mic, ic.config(), send, error)?;
        output.play()?;
        input.play()?;
        Ok(Self {
            _streams: [input, output],
        })
    }
}

fn input<T: SizedSample>(
    device: &Device,
    config: StreamConfig,
    send: Sender<Microphone>,
    err: Sender<()>,
) -> Result<Stream>
where
    f32: FromSample<T>,
{
    let (rate, channels) = (config.sample_rate.0, config.channels as usize);
    let (mut phase, mut frame, mut i) = (0, [0; SAMPLES * 3], 0);
    let (mut sum, mut n) = (0.0, 0);
    Ok(device.build_input_stream(
        &config,
        move |data: &[T], _| {
            for sample in data.chunks_exact(channels) {
                sum += sample.iter().map(|s| f32::from_sample(*s)).sum::<f32>();
                n += channels;
                phase += RATE * 3;
                if phase >= rate {
                    let value = (sum / n as f32 * 32767.0) as i16;
                    n = 0;
                    sum = 0.;
                    while phase >= rate {
                        phase -= rate;
                        frame[i] = value;
                        i += 1;
                        if i == frame.len() {
                            let _ = send.try_send(frame);
                            i = 0;
                        }
                    }
                }
            }
        },
        move |_| {
            let _ = err.try_send(());
        },
        None,
    )?)
}
fn output<T: SizedSample + FromSample<i16>>(
    device: &Device,
    config: StreamConfig,
    mixer: Arc<Mixer>,
    err: Sender<()>,
) -> Result<Stream> {
    let (rate, channels) = (config.sample_rate.0, config.channels as usize);
    let (mut phase, mut frame, mut i) = (0, [[0; 2]; SAMPLES], SAMPLES);
    Ok(device.build_output_stream(
        &config,
        move |data: &mut [T], _| {
            for sample in data.chunks_exact_mut(channels) {
                if i >= SAMPLES {
                    match mixer.mix() {
                        Some(next) => {
                            frame = next;
                            i -= SAMPLES;
                        }
                        None => {
                            i = SAMPLES;
                            sample.fill(T::EQUILIBRIUM);
                            continue;
                        }
                    }
                }
                let [l, r] = frame[i];
                if channels == 1 {
                    sample[0] = T::from_sample(((i32::from(l) + i32::from(r)) / 2) as i16)
                } else {
                    sample[0] = T::from_sample(l);
                    sample[1] = T::from_sample(r);
                    sample[2..].fill(T::EQUILIBRIUM);
                }
                phase += RATE;
                i += (phase / rate) as usize;
                phase %= rate;
            }
        },
        move |_| {
            let _ = err.try_send(());
        },
        None,
    )?)
}
