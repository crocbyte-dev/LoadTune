// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Audio output, and the player every audio source feeds.
//!
//! A source (the Wi-Fi stream today; Bluetooth later) only needs to make a [`Player`] for its
//! format and hand it 16-bit PCM as it arrives. The player applies the sound settings,
//! resamples to the output device and fills the shared buffer that [`play_forever`] drains.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
#[cfg(debug_assertions)]
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::{spatial, AZIMUTH, CONE, CUT, DISTANCE, GAME_MODE, OUTPUT, VOLUME};

// Music doesn't need low latency, so buffer enough to ride out Wi-Fi jitter and power-save bursts.
const TARGET_MS: usize = 300;
// Only reached after a stall, when the phone sends its backlog at once: skip back to TARGET_MS.
// Ordinary clock drift is handled by steering the playback speed instead.
const MAX_MS: usize = 800;
/// The most the playback speed is nudged to hold the buffer at TARGET_MS: 0.3% is inaudible.
const MAX_SPEED_NUDGE: f64 = 0.003;

/// Interleaved stereo samples at the output device's rate, waiting to be played.
pub struct Shared {
    pub buf: VecDeque<f32>,
    pub buffering: bool,
}

impl Shared {
    pub fn new() -> Self {
        Self { buf: VecDeque::new(), buffering: true }
    }

    /// Drops what's queued, e.g. when a source disconnects, and waits to refill.
    pub fn reset(&mut self) {
        self.buf.clear();
        self.buffering = true;
    }
}

/// Keeps a stream open on the default output device, reopening it when the device fails or
/// Windows switches the default (e.g. Bluetooth headphones connecting).
pub fn play_forever(shared: &Arc<Mutex<Shared>>, out_rate: &AtomicU32) -> ! {
    let host = cpal::default_host();
    loop {
        let Some(device) = host.default_output_device() else {
            thread::sleep(Duration::from_secs(2));
            continue;
        };
        let dev_name = device.name().unwrap_or_default();
        let failed = Arc::new(AtomicBool::new(false));
        match open_stream(&device, shared, out_rate, &failed) {
            Ok(stream) => {
                *OUTPUT.lock().unwrap() = format!("Output: {dev_name}");
                loop {
                    thread::sleep(Duration::from_secs(2));
                    if failed.load(Relaxed) {
                        break;
                    }
                    let current = host.default_output_device().and_then(|d| d.name().ok());
                    if current.as_deref() != Some(dev_name.as_str()) {
                        break;
                    }
                }
                drop(stream);
            }
            Err(e) => {
                eprintln!("Can't open {dev_name}: {e}");
                thread::sleep(Duration::from_secs(2));
            }
        }
    }
}

fn open_stream(
    device: &cpal::Device,
    shared: &Arc<Mutex<Shared>>,
    out_rate: &AtomicU32,
    failed: &Arc<AtomicBool>,
) -> Result<cpal::Stream, Box<dyn std::error::Error>> {
    let supported = device.default_output_config()?;
    let rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let config = supported.config();
    {
        let mut s = shared.lock().unwrap();
        s.buf.clear();
        s.buffering = true;
    }
    out_rate.store(rate, Relaxed);
    let target = ms_to_samples(rate, TARGET_MS);

    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(device, &config, channels, target, shared, failed)?,
        SampleFormat::I16 => build::<i16>(device, &config, channels, target, shared, failed)?,
        SampleFormat::U16 => build::<u16>(device, &config, channels, target, shared, failed)?,
        other => return Err(format!("unsupported sample format {other:?}").into()),
    };
    stream.play()?;
    Ok(stream)
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    target: usize,
    shared: &Arc<Mutex<Shared>>,
    failed: &Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let shared = shared.clone();
    let failed = failed.clone();
    device.build_output_stream(
        config,
        move |out: &mut [T], _| write_output(out, channels, &shared, target),
        move |e| {
            eprintln!("Output error: {e}");
            failed.store(true, Relaxed);
        },
        None,
    )
}

fn write_output<T: SizedSample + FromSample<f32>>(
    out: &mut [T],
    channels: usize,
    shared: &Mutex<Shared>,
    target: usize,
) {
    let mut s = shared.lock().unwrap();
    if s.buffering && s.buf.len() >= target {
        s.buffering = false;
    }
    for frame in out.chunks_mut(channels) {
        let (l, r) = if s.buffering {
            (0.0, 0.0)
        } else {
            match (s.buf.pop_front(), s.buf.pop_front()) {
                (Some(l), Some(r)) => (l, r),
                // Ran dry: play silence until the buffer refills, rather than stuttering.
                _ => {
                    s.buffering = true;
                    (0.0, 0.0)
                }
            }
        };
        for (i, sample) in frame.iter_mut().enumerate() {
            let v = match (channels, i) {
                (1, _) => (l + r) * 0.5,
                (_, 0) => l,
                (_, 1) => r,
                _ => 0.0,
            };
            *sample = T::from_sample(v);
        }
    }
}

/// Turns the phone's samples into processed, resampled audio in the output buffer.
pub struct Player {
    channels: usize,
    in_rate: u32,
    rate: u32,
    resampler: Resampler,
    spatial: spatial::Spatial,
    /// Smoothed buffer fill in samples, for steering the playback speed.
    fill: f64,
    frames: Vec<[f32; 2]>,
    out: Vec<f32>,
    #[cfg(debug_assertions)]
    last_report: Instant,
}

impl Player {
    pub fn new(in_rate: u32, channels: usize, rate: u32) -> Self {
        Self {
            channels,
            in_rate,
            rate,
            resampler: Resampler::new(in_rate, rate),
            spatial: spatial::Spatial::new(in_rate),
            fill: ms_to_samples(rate, TARGET_MS) as f64,
            frames: Vec::new(),
            out: Vec::new(),
            #[cfg(debug_assertions)]
            last_report: Instant::now(),
        }
    }

    pub fn play(&mut self, pcm: &[u8], shared: &Mutex<Shared>, out_rate: &AtomicU32) {
        self.frames.clear();
        for f in pcm.chunks_exact(2 * self.channels) {
            let l = i16::from_le_bytes([f[0], f[1]]) as f32 / 32768.0;
            let r = if self.channels == 2 { i16::from_le_bytes([f[2], f[3]]) as f32 / 32768.0 } else { l };
            self.frames.push([l, r]);
        }
        self.spatial.process(&mut self.frames, spatial::Params {
            enabled: GAME_MODE.load(Relaxed),
            azimuth: AZIMUTH.load(Relaxed),
            distance: DISTANCE.load(Relaxed) as f32 / 100.0,
            volume: VOLUME.load(Relaxed) as f32 / 100.0,
            cut_db: CUT.load(Relaxed) as f32,
            cone: CONE.load(Relaxed) as f32,
        });

        let current = out_rate.load(Relaxed);
        if current != self.rate {
            *self = Self::new(self.in_rate, self.channels, current);
            return;
        }
        self.out.clear();
        self.resampler.process(&self.frames, &mut self.out);

        let max = ms_to_samples(self.rate, MAX_MS);
        let target = ms_to_samples(self.rate, TARGET_MS);
        let (len, buffering) = {
            let mut s = shared.lock().unwrap();
            s.buf.extend(self.out.iter().copied());
            if s.buf.len() > max {
                // Both lengths are whole stereo frames, so this keeps left/right aligned.
                let excess = s.buf.len() - target;
                s.buf.drain(..excess);
            }
            (s.buf.len(), s.buffering)
        };
        self.steer(len, target, buffering);
    }

    /// The phone's and the sound card's clocks never match exactly, so the buffer slowly fills
    /// or drains. Instead of skipping when it drifts too far, play very slightly faster or slower
    /// to hold it near the target. Measured after each burst, so it's smoothed over ~1 s.
    fn steer(&mut self, len: usize, target: usize, buffering: bool) {
        if buffering {
            self.fill = target as f64;
            self.resampler.set_speed(1.0);
            return;
        }
        self.fill += (len as f64 - self.fill) * 0.05;
        let error = (self.fill - target as f64) / target as f64;
        let speed = 1.0 + (error * 0.01).clamp(-MAX_SPEED_NUDGE, MAX_SPEED_NUDGE);
        self.resampler.set_speed(speed);

        #[cfg(debug_assertions)]
        if self.last_report.elapsed() >= Duration::from_secs(5) {
            self.last_report = Instant::now();
            eprintln!(
                "buffer {:.0} ms, speed {:+.3}%",
                self.fill / 2.0 * 1000.0 / self.rate as f64,
                (speed - 1.0) * 100.0
            );
        }
    }
}

/// Linear-interpolation resampler for stereo frames. Plenty for music when the rates are
/// close (48 kHz to 44.1 kHz), and it's a pass-through when they match and the speed is 1.
struct Resampler {
    base: f64,
    step: f64,
    pos: f64,
    prev: [f32; 2],
}

impl Resampler {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        let base = in_rate as f64 / out_rate as f64;
        Self { base, step: base, pos: 0.0, prev: [0.0; 2] }
    }

    /// Above 1 plays slightly faster (consuming more input per output sample).
    fn set_speed(&mut self, speed: f64) {
        self.step = self.base * speed;
    }

    fn process(&mut self, input: &[[f32; 2]], out: &mut Vec<f32>) {
        for &cur in input {
            while self.pos < 1.0 {
                let t = self.pos as f32;
                out.push(self.prev[0] + (cur[0] - self.prev[0]) * t);
                out.push(self.prev[1] + (cur[1] - self.prev[1]) * t);
                self.pos += self.step;
            }
            self.pos -= 1.0;
            self.prev = cur;
        }
    }
}

fn ms_to_samples(rate: u32, ms: usize) -> usize {
    rate as usize * ms / 1000 * 2
}
