//! Desktop sound is separate from the voice mixer. Capture excludes the
//! Sandio process tree, including the voices and streams being played here.
use crate::voice::Endpoint;
use crate::{rubylight, screen::Host};
use anyhow::{Result, bail};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, traits::*};
use crossbeam_channel::{Sender, bounded};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};

const RATE: u32 = 48000;
const CHUNK: usize = 480; // 10 ms stereo PCM
pub const PACKET: u8 = 6;
type Block = [[i16; 2]; CHUNK];

fn capture_client(pid: Option<u32>) -> Result<AudioClient> {
    let mut client = AudioClient::new_application_loopback_client(
        pid.unwrap_or_else(std::process::id),
        pid.is_some(),
    )?;
    let fmt = WaveFormat::new(16, 16, SampleType::Int, RATE as usize, 2, None);
    client.initialize_client(
        &fmt,
        Direction::Capture,
        StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        },
        None,
    )?;
    Ok(client)
}
pub fn run(host: &Host, mut failed: impl FnMut()) {
    let mut initialized = false;
    while !host.stop.load(Ordering::Acquire) {
        if !host.audio_needed() {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        if !initialized {
            initialized = wasapi::initialize_mta().is_ok()
        }
        let target = host.target();
        if (!initialized || capture(host, target).is_err())
            && host.target() == target
            && host.audio.swap(false, Ordering::AcqRel)
        {
            failed()
        }
    }
    if initialized {
        // SAFETY: this worker initialized COM above and has dropped all COM clients.
        unsafe { windows::Win32::System::Com::CoUninitialize() }
    }
}
fn capture(host: &Host, target: crate::sources::Target) -> Result<()> {
    if !target.available() || !rubylight::desktop_active() {
        thread::sleep(Duration::from_millis(80));
        return Ok(());
    }
    let client = capture_client(target.process())?;
    let event = client.set_get_eventhandle()?;
    let input = client.get_audiocaptureclient()?;
    let mut data = vec![0u8; 4 * RATE as usize / 5];
    let mut chunk = Vec::with_capacity(1 + 4 * CHUNK);
    chunk.push(PACKET);
    client.start_stream()?;
    while host.target() == target && host.audio_needed() && rubylight::desktop_active() {
        if event.wait_for_event(80).is_err() {
            continue;
        }
        while input.get_next_packet_size()?.unwrap_or_default() != 0 {
            let (n, _) = input.read_from_device(&mut data)?;
            if n == 0 {
                break;
            }
            for frame in data[..4 * n as usize].as_chunks::<4>().0 {
                chunk.extend_from_slice(frame);
                if chunk.len() == 1 + 4 * CHUNK {
                    if host.audio_needed() && rubylight::desktop_active() {
                        host.send_target_audio(target, &chunk);
                    }
                    chunk.truncate(1);
                }
            }
        }
    }
    client.stop_stream()?;
    Ok(())
}

fn decode(data: &[u8]) -> Option<Block> {
    if data.len() != 1 + CHUNK * 4 || data[0] != PACKET {
        return None;
    }
    let mut out = [[0; 2]; CHUNK];
    for (sample, [a, b, c, d]) in out
        .iter_mut()
        .zip(data[1..].as_chunks::<4>().0.iter().copied())
    {
        *sample = [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])];
    }
    Some(out)
}

#[derive(Default)]
struct Buffer {
    q: VecDeque<Block>,
    ready: bool,
    offset: usize,
    phase: u32,
}
impl Buffer {
    fn push(&mut self, block: Block) {
        if self.q.len() >= 10 {
            self.q.pop_front();
            self.offset = 0
        }
        self.q.push_back(block);
    }
    fn next(&mut self, rate: u32) -> [i16; 2] {
        self.ready |= self.q.len() >= 3;
        if !self.ready {
            return [0, 0];
        }
        let Some(front) = self.q.front() else {
            self.ready = false;
            return [0, 0];
        };
        let out = front[self.offset];
        self.phase += RATE;
        self.offset += (self.phase / rate) as usize;
        self.phase %= rate;
        if self.offset >= CHUNK {
            self.q.pop_front();
            self.offset -= CHUNK
        }
        out
    }
}
#[derive(Default)]
pub struct Playback {
    endpoint: Mutex<Option<Endpoint>>,
    muted: AtomicBool,
    sender: Mutex<Option<Sender<Block>>>,
}
impl Playback {
    pub fn route(&self, choice: Option<Endpoint>) {
        let mut sender = self.sender.lock().unwrap();
        let mut current = self.endpoint.lock().unwrap();
        if *current != choice {
            *current = choice;
            sender.take();
        }
    }
    pub fn mute(&self, on: bool) {
        self.muted.store(on, Ordering::Release);
        if on {
            self.stop()
        }
    }
    pub fn stop(&self) {
        self.sender.lock().unwrap().take();
    }
    pub fn push(&self, packet: &[u8], error: impl FnOnce() + Send + 'static) {
        if self.muted.load(Ordering::Acquire) {
            return;
        }
        let Some(block) = decode(packet) else { return };
        let mut state = self.sender.lock().unwrap();
        if self.muted.load(Ordering::Acquire) {
            return;
        }
        let tx = state.get_or_insert_with(|| {
            let selected = self.endpoint.lock().unwrap().clone();
            let (tx, rx) = bounded(6);
            thread::spawn(move || {
                let buffer = Arc::new(Mutex::new(Buffer::default()));
                let failed = Arc::new(AtomicBool::new(false));
                let Ok(_output) = output(buffer.clone(), failed.clone(), selected.as_ref()) else {
                    error();
                    return;
                };
                while let Ok(data) = rx.recv() {
                    if failed.load(Ordering::Acquire) {
                        error();
                        return;
                    }
                    buffer.lock().unwrap().push(data)
                }
            });
            tx
        });
        let _ = tx.try_send(block);
    }
}
fn output(
    buf: Arc<Mutex<Buffer>>,
    failed: Arc<AtomicBool>,
    selected: Option<&Endpoint>,
) -> Result<Stream> {
    let device = crate::voice::device(false, selected)?;
    let config = device.default_output_config()?;
    fn stream<T: SizedSample + FromSample<i16>>(
        d: &cpal::Device,
        c: cpal::StreamConfig,
        b: Arc<Mutex<Buffer>>,
        failed: Arc<AtomicBool>,
    ) -> Result<Stream> {
        let rate = c.sample_rate.0;
        let channels = c.channels as usize;
        Ok(d.build_output_stream(
            &c,
            move |data: &mut [T], _| {
                let mut b = b.lock().unwrap();
                for frame in data.chunks_exact_mut(channels) {
                    let [l, r] = b.next(rate);
                    if channels == 1 {
                        frame[0] = T::from_sample(((l as i32 + r as i32) / 2) as i16)
                    } else {
                        frame[0] = T::from_sample(l);
                        frame[1] = T::from_sample(r);
                        frame[2..].fill(T::EQUILIBRIUM)
                    }
                }
            },
            move |_| failed.store(true, Ordering::Release),
            None,
        )?)
    }
    let output = match config.sample_format() {
        SampleFormat::F32 => stream::<f32>(&device, config.config(), buf, failed)?,
        SampleFormat::I16 => stream::<i16>(&device, config.config(), buf, failed)?,
        SampleFormat::I32 => stream::<i32>(&device, config.config(), buf, failed)?,
        SampleFormat::U16 => stream::<u16>(&device, config.config(), buf, failed)?,
        _ => bail!("Unsupported speaker format"),
    };
    output.play()?;
    Ok(output)
}

#[test]
fn stereo_stream_resamples_and_bounds_latency() {
    let mut packet = vec![PACKET];
    for i in 0..CHUNK as i16 {
        packet.extend(i.to_le_bytes());
        packet.extend((-i).to_le_bytes());
    }
    let block = decode(&packet).unwrap();
    assert!(decode(&packet[1..]).is_none());
    let mut b = Buffer::default();
    for _ in 0..15 {
        b.push(block)
    }
    assert_eq!(b.q.len(), 10);
    assert_eq!(b.next(44100), [0, 0]);
    assert_eq!(b.next(44100), [1, -1]);
    for _ in 2..441 {
        b.next(44100);
    }
    assert_eq!(b.q.len(), 9);
}
#[test]
#[ignore = "Requires Windows audio service. Opens and closes devices without saving or sending sound."]
fn windows_audio_devices() {
    wasapi::initialize_mta().ok().unwrap();
    for pid in [None, Some(std::process::id())] {
        let client = capture_client(pid).unwrap();
        let _event = client.set_get_eventhandle().unwrap();
        let _input = client.get_audiocaptureclient().unwrap();
        client.start_stream().unwrap();
        let _output = output(Arc::default(), Arc::default(), None).unwrap();
        client.stop_stream().unwrap();
    }
    for input in [true, false] {
        let choices = crate::voice::endpoints(input);
        println!("input={input}: {} endpoints", choices.len());
        for endpoint in choices {
            let device = crate::voice::device(input, Some(&endpoint)).unwrap();
            assert_eq!(device.name().unwrap(), endpoint.name);
            if input {
                device.default_input_config().unwrap();
            } else {
                device.default_output_config().unwrap();
            }
        }
    }
}

/// A short two-note local invitation, independent of microphone permissions.
pub fn chime(selected: Option<Endpoint>) {
    thread::spawn(move || {
        let buf = Arc::new(Mutex::new(Buffer::default()));
        let Ok(_device) = output(buf.clone(), Arc::default(), selected.as_ref()) else {
            return;
        };
        for i in 0..36 {
            let samples = std::array::from_fn(|j| {
                let t = (i % 18 * CHUNK + j) as f32 / RATE as f32;
                let f = if i < 18 { 523.25 } else { 659.25 };
                let amp = (1. - t / 0.18) * (t * 140.).min(1.) * 4500.;
                let sample = (amp * (t * f * std::f32::consts::TAU).sin()) as i16;
                [sample, sample]
            });
            buf.lock().unwrap().push(samples);
            thread::sleep(Duration::from_millis(10));
        }
        thread::sleep(Duration::from_millis(90));
    });
}
