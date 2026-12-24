// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Places the music around the listener like a small speaker, and ("game mode") reshapes it so
//! it masks as little of the game's positional audio as possible.
//!
//! - Direction: the music comes from a narrow slice (10 degrees by default), the song's left
//!   channel at one edge and its right at the other, each played through measured head-related impulse responses
//!   (MIT KEMAR, see assets/README.txt): what each ear hears from there, with the far ear's
//!   delay and shadow and the ear-shape cues that tell front from back. So it stays compact and
//!   leaves the rest of the space around you to the game; there's no room echo.
//! - Front/back tone, the same in both ears so left/right isn't touched: a little brighter in
//!   front (+3 dB treble), a little muffled behind (-7 dB), which makes the two easy to tell apart.
//! - Right behind you, where front and back are easiest to mix up and where you most need to hear
//!   the game, the music is nudged up to 10 degrees to the side. Hearing is least precise there,
//!   so the dot in the window doesn't move.
//! - Distance: never inside your head (that would spread it across both ears); from just outside
//!   it to the edge of the circle the music fades by 24 dB and gets softer at the top.
//! - Footstep cut: a dip around 1.5-5 kHz, where the tick and scuff of footsteps that tell you
//!   where they are live.
//!
//! Cost per sample: four 128-tap filters (two points, two ears) and a few multiply-adds, around
//! 1-2% of one core at 48 kHz. The 19 KB response table lives in the program file.

#[derive(Clone, Copy, PartialEq)]
pub struct Params {
    /// Game mode; when off, only `volume` is applied.
    pub enabled: bool,
    /// Degrees clockwise from straight ahead: 0 front, 90 right, 180 behind, -90 left.
    pub azimuth: i32,
    /// 0 = centre .. 1 = far; anything under `MIN_DISTANCE` plays at it.
    pub distance: f32,
    /// 0..1 master volume.
    pub volume: f32,
    /// How deep the footstep cut is, in dB (0 = off).
    pub cut_db: f32,
    /// Width of the slice the music comes from, in degrees, `0..=CONE_MAX_DEG`.
    pub cone: f32,
}

/// The slice the music comes from: narrow by default, so it stays a point and leaves the space
/// around you to the game. Only set from the settings file (`cone=`), not the window.
pub const CONE_DEFAULT_DEG: u32 = 10;
pub const CONE_MAX_DEG: u32 = 60;
/// The closest the music gets: just outside your head.
pub const MIN_DISTANCE: f32 = 0.3;
/// The music is kept out of this many degrees either side of straight behind.
const BEHIND_ZONE_DEG: f32 = 10.0;
pub const CUT_MAX_DB: f32 = 12.0;

const CARVE_HZ: f32 = 2800.0;
const CARVE_Q: f32 = 0.7; // wide: covers roughly 1.5-5 kHz
/// Where the front/back treble change starts, and how far it goes straight ahead and behind.
const SHELF_HZ: f32 = 3500.0;
const FRONT_DB: f32 = 3.0;
const BEHIND_DB: f32 = -7.0;
/// How much quieter the music gets from just outside your head to the edge of the circle.
const FALLOFF_DB: f32 = 24.0;
/// Samples over which a new direction's responses fade in, so dragging doesn't click.
const FADE: usize = 512;

pub struct Spatial {
    rate: f32,
    params: Option<Params>,
    gain: f32,
    target_gain: f32,
    eq: Option<[Biquad; 2]>,
    /// The song's left and right channels, at either edge of the slice.
    points: [Hrtf; 2],
    /// The front/back treble change, per ear.
    shelf: Option<[Biquad; 2]>,
    level: f32,
    lp_coeff: f32,
    lp: [f32; 2],
}

impl Spatial {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f32,
            params: None,
            gain: 0.0,
            target_gain: 0.0,
            eq: None,
            points: [Hrtf::new(), Hrtf::new()],
            shelf: None,
            level: 1.0,
            lp_coeff: 1.0,
            lp: [0.0; 2],
        }
    }

    pub fn process(&mut self, frames: &mut [[f32; 2]], params: Params) {
        if self.params != Some(params) {
            self.configure(params);
            self.params = Some(params);
        }
        for f in frames.iter_mut() {
            // Glide volume changes over ~20 ms so dragging the slider doesn't crackle.
            self.gain += (self.target_gain - self.gain) * 0.001;
            if !params.enabled {
                *f = [f[0] * self.gain, f[1] * self.gain];
                continue;
            }

            let (mut l, mut r) = (f[0], f[1]);
            if let Some(eq) = &mut self.eq {
                l = eq[0].run(l);
                r = eq[1].run(r);
            }
            let a = self.points[0].run(l);
            let b = self.points[1].run(r);
            // Two points, each heard by both ears; halved so a centred song keeps its level.
            let mut out = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
            if let Some(shelf) = &mut self.shelf {
                out = [shelf[0].run(out[0]), shelf[1].run(out[1])];
            }
            for (o, lp) in out.iter_mut().zip(&mut self.lp) {
                *lp += self.lp_coeff * (*o - *lp);
                *o = *lp * self.level * self.gain;
            }
            *f = out;
        }
    }

    fn configure(&mut self, p: Params) {
        let old = self.params;
        let volume = p.volume.clamp(0.0, 1.0);
        // Squared so the slider feels even to the ear.
        self.target_gain = volume * volume;
        if !p.enabled {
            return;
        }

        if old.is_none_or(|o| o.cut_db != p.cut_db) {
            let cut = p.cut_db.clamp(0.0, CUT_MAX_DB);
            self.eq = (cut > 0.0).then(|| [Biquad::peaking(self.rate, CARVE_HZ, CARVE_Q, -cut); 2]);
        }
        if old.is_none_or(|o| o.azimuth != p.azimuth || o.cone != p.cone) {
            let az = clear_of_behind(p.azimuth as f32);
            let half = p.cone.clamp(0.0, CONE_MAX_DEG as f32) / 2.0;
            self.points[0].point_at(az - half);
            self.points[1].point_at(az + half);
            // cos(azimuth) is 1 straight ahead, 0 at the sides and -1 behind.
            let facing = az.to_radians().cos();
            let db = if facing >= 0.0 { FRONT_DB * facing } else { -BEHIND_DB * facing };
            let new = Biquad::high_shelf(self.rate, SHELF_HZ, db);
            // Keep the filters' state so moving the dot doesn't click.
            self.shelf = Some(match self.shelf {
                Some([a, b]) => [a.with_coefficients(&new), b.with_coefficients(&new)],
                None => [new; 2],
            });
        }

        let d = p.distance.clamp(MIN_DISTANCE, 1.0);
        let away = (d - MIN_DISTANCE) / (1.0 - MIN_DISTANCE);
        self.level = db(-FALLOFF_DB * away);
        let cutoff = 16_000.0 - 8_000.0 * away;
        self.lp_coeff = 1.0 - (-std::f32::consts::TAU * cutoff / self.rate).exp();
    }
}

/// Nudges a direction (degrees) out of the zone right behind you, to the nearer side.
fn clear_of_behind(azimuth: f32) -> f32 {
    let a = 180.0 - (180.0 - azimuth).rem_euclid(360.0); // -180..=180: straight behind goes right
    let edge = 180.0 - BEHIND_ZONE_DEG;
    if a.abs() > edge { edge.copysign(a) } else { a }
}

fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

// --- Direction: head-related impulse responses ----------------------------------------------

const TAPS: usize = 128;
/// Measured every 5 degrees from the front (0) round the right to behind (180).
const STEPS: usize = 37;
static HRIR: &[u8] = include_bytes!("../assets/kemar48.bin");
const HRIR_SCALE: f32 = 41409.6;

fn hrir(step: usize, ear: usize, tap: usize) -> f32 {
    let i = ((step * 2 + ear) * TAPS + tap) * 2;
    i16::from_le_bytes([HRIR[i], HRIR[i + 1]]) as f32 / HRIR_SCALE
}

/// Both ears' responses for a direction (degrees clockwise from the front), interpolated
/// between the measured steps, stored reversed so filtering is a plain dot product. KEMAR was
/// measured on the right; the left side is its mirror image.
fn responses(azimuth: f32) -> Box<[[f32; TAPS]; 2]> {
    let a = azimuth.rem_euclid(360.0);
    let (a, mirror) = if a > 180.0 { (360.0 - a, true) } else { (a, false) };
    let pos = a / 5.0;
    let i = (pos.floor() as usize).min(STEPS - 1);
    let j = (i + 1).min(STEPS - 1);
    let t = pos - i as f32;
    let mut out = Box::new([[0.0; TAPS]; 2]);
    for (ear, taps) in out.iter_mut().enumerate() {
        let src = if mirror { 1 - ear } else { ear };
        for (k, v) in taps.iter_mut().enumerate() {
            let tap = TAPS - 1 - k;
            *v = hrir(i, src, tap) * (1.0 - t) + hrir(j, src, tap) * t;
        }
    }
    out
}

/// A mono signal heard from one direction, cross-fading to a new direction when it changes.
struct Hrtf {
    current: Box<[[f32; TAPS]; 2]>,
    next: Option<Box<[[f32; TAPS]; 2]>>,
    fade: usize,
    /// The last TAPS inputs, written twice so they can always be read as one slice.
    history: [f32; 2 * TAPS],
    pos: usize,
}

impl Hrtf {
    fn new() -> Self {
        Self { current: responses(0.0), next: None, fade: 0, history: [0.0; 2 * TAPS], pos: 0 }
    }

    fn point_at(&mut self, azimuth: f32) {
        self.next = Some(responses(azimuth));
        self.fade = 0;
    }

    fn run(&mut self, x: f32) -> [f32; 2] {
        self.history[self.pos] = x;
        self.history[self.pos + TAPS] = x;
        self.pos = (self.pos + 1) % TAPS;
        let window = &self.history[self.pos..self.pos + TAPS];
        let out = apply(&self.current, window);
        let Some(next) = &self.next else { return out };
        let t = self.fade as f32 / FADE as f32;
        let new = apply(next, window);
        self.fade += 1;
        if self.fade >= FADE {
            self.current = self.next.take().unwrap();
        }
        [out[0] + (new[0] - out[0]) * t, out[1] + (new[1] - out[1]) * t]
    }
}

fn apply(h: &[[f32; TAPS]; 2], window: &[f32]) -> [f32; 2] {
    [dot(&h[0], window), dot(&h[1], window)]
}

/// Eight running sums instead of one, so the compiler can use the CPU's vector instructions
/// (a single float sum has to be added strictly in order).
fn dot(taps: &[f32; TAPS], window: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (t, w) in taps.as_chunks::<8>().0.iter().zip(window.as_chunks::<8>().0) {
        for i in 0..8 {
            acc[i] += t[i] * w[i];
        }
    }
    acc.iter().sum()
}

/// RBJ cookbook biquad, transposed direct form II.
#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn peaking(rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = std::f32::consts::TAU * freq / rate;
        let alpha = w0.sin() / (2.0 * q);
        let cos = w0.cos();
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// RBJ high shelf with a slope of 1: everything above `freq` raised or lowered by `gain_db`.
    fn high_shelf(rate: f32, freq: f32, gain_db: f32) -> Self {
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = std::f32::consts::TAU * freq / rate;
        let cos = w0.cos();
        let alpha = w0.sin() / 2.0 * std::f32::consts::SQRT_2;
        let sq = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) - (a - 1.0) * cos + sq;
        Self {
            b0: a * ((a + 1.0) + (a - 1.0) * cos + sq) / a0,
            b1: -2.0 * a * ((a - 1.0) + (a + 1.0) * cos) / a0,
            b2: a * ((a + 1.0) + (a - 1.0) * cos - sq) / a0,
            a1: 2.0 * ((a - 1.0) - (a + 1.0) * cos) / a0,
            a2: ((a + 1.0) - (a - 1.0) * cos - sq) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// This filter's state with another's coefficients.
    fn with_coefficients(self, c: &Biquad) -> Self {
        Self { z1: self.z1, z2: self.z2, ..*c }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(azimuth: i32) -> Params {
        Params { enabled: true, azimuth, distance: 0.6, volume: 1.0, cut_db: 7.0, cone: 10.0 }
    }

    /// Energy and first loud sample at each ear for a click from `azimuth`, one point only.
    fn click(azimuth: i32) -> ([f32; 2], [usize; 2]) {
        let mut h = Hrtf::new();
        h.current = responses(azimuth as f32);
        let mut energy = [0.0; 2];
        let mut first = [usize::MAX; 2];
        for n in 0..TAPS {
            let y = h.run(if n == 0 { 1.0 } else { 0.0 });
            for ear in 0..2 {
                energy[ear] += y[ear] * y[ear];
                if y[ear].abs() > 0.05 && first[ear] == usize::MAX {
                    first[ear] = n;
                }
            }
        }
        (energy, first)
    }

    #[test]
    fn right_side_is_louder_and_earlier_in_the_right_ear() {
        let (e, first) = click(90);
        assert!(e[1] > 4.0 * e[0], "{e:?}");
        assert!(first[1] + 20 < first[0], "{first:?}"); // ~0.4 ms or more at 48 kHz
    }

    #[test]
    fn left_mirrors_right() {
        let (r, _) = click(60);
        let (l, _) = click(-60);
        assert!((r[0] - l[1]).abs() < 1e-6 && (r[1] - l[0]).abs() < 1e-6);
    }

    #[test]
    fn front_and_back_differ() {
        let front = responses(0.0);
        let back = responses(180.0);
        let diff: f32 = front[0].iter().zip(&back[0]).map(|(a, b)| (a - b).powi(2)).sum();
        assert!(diff > 0.01, "{diff}");
    }

    #[test]
    fn straight_behind_is_nudged_to_the_side() {
        assert_eq!(clear_of_behind(180.0), 170.0);
        assert_eq!(clear_of_behind(-175.0), -170.0);
        assert_eq!(clear_of_behind(185.0), -170.0);
        assert_eq!(clear_of_behind(160.0), 160.0);
        assert_eq!(clear_of_behind(-30.0), -30.0);
    }

    #[test]
    fn shelf_changes_only_the_treble() {
        let level_db = |hz: f32, gain_db: f32| {
            let mut f = Biquad::high_shelf(48_000.0, SHELF_HZ, gain_db);
            let mut peak = 0.0f32;
            for n in 0..48_000 {
                let y = f.run((std::f32::consts::TAU * hz * n as f32 / 48_000.0).sin());
                if n > 24_000 {
                    peak = peak.max(y.abs());
                }
            }
            20.0 * peak.log10()
        };
        assert!((level_db(14_000.0, BEHIND_DB) - BEHIND_DB).abs() < 1.0);
        assert!((level_db(14_000.0, FRONT_DB) - FRONT_DB).abs() < 0.6);
        assert!(level_db(200.0, BEHIND_DB).abs() < 0.3);
    }

    #[test]
    fn stays_bounded_and_quiet_after_the_music_stops() {
        let mut s = Spatial::new(48_000);
        s.gain = 1.0;
        let mut x = 12345u32;
        let mut loud = vec![[0.0f32; 2]; 48_000];
        for f in loud.iter_mut() {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            let v = (x >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            *f = [v, -v];
        }
        s.process(&mut loud, params(45));
        assert!(loud.iter().flatten().all(|v| v.is_finite() && v.abs() < 4.0));
        let mut quiet = vec![[0.0f32; 2]; 4800];
        s.process(&mut quiet, params(45));
        let end = quiet[quiet.len() - 480..].iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(end < 1e-4, "still {end}");
    }

    /// Prints the output level for noise at various settings, for tuning by ear:
    /// `cargo test --release print_levels -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn print_levels() {
        let mut x = 99u32;
        let noise: Vec<[f32; 2]> = (0..96_000)
            .map(|_| {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = ((x >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * 0.3;
                [v, v * 0.6]
            })
            .collect();
        let rms = |f: &[[f32; 2]]| (f.iter().flatten().map(|v| v * v).sum::<f32>() / (f.len() * 2) as f32).sqrt();
        let db = |r: f32| 20.0 * r.log10();
        println!("input {:.1} dB", db(rms(&noise)));
        for (label, enabled, az, d) in [("game off", false, 45, 0.5), ("front, near", true, 0, 0.3),
            ("side, near", true, 90, 0.3), ("behind-ish, near", true, 150, 0.3), ("45, half", true, 45, 0.65),
            ("45, edge", true, 45, 1.0)] {
            let mut s = Spatial::new(48_000);
            s.gain = 1.0;
            let p = Params { enabled, azimuth: az, distance: d, volume: 1.0, cut_db: 7.0, cone: 10.0 };
            let mut buf = noise.clone();
            s.process(&mut buf, p);
            println!("{label:>16}: {:.1} dB", db(rms(&buf[48_000..])));
        }
    }
}
