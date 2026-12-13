//! The Vita's own home screen wave, redrawn on the PC: the stock waves and the theme's
//! `CustomWave`s (stock values with some changed) look in the app's previews as they do on the
//! Vita. Our own drawn waves (`WaveRender`) use the plugin's code instead (`waverender`).
//!
//! This part is the moving water: a small FFT ocean (Phillips spectrum) whose height map the wave
//! surface is pushed by.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

/// The height map is 32 x 32.
pub const N: usize = 32;
const CELLS: usize = N * N;
/// How tall the height map's waves are drawn (fixed on the Vita).
const HEIGHT_SCALE: f32 = 625.0;

/// The ocean's settings (the wave values' `FFTWave` part).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OceanParams {
    pub gravity: f32,
    /// Natural log of the spectrum's strength.
    pub log_a: f32,
    pub wind_speed: f32,
    /// Radians.
    pub wind_dir: f32,
    pub patch_size: f32,
    pub time_step: f32,
}

impl Default for OceanParams {
    fn default() -> Self {
        OceanParams {
            gravity: 9.81,
            log_a: 1.55e-8f32.ln(),
            wind_speed: 15.0,
            wind_dir: PI / 2.0,
            patch_size: 100.0,
            time_step: 0.025,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct C {
    re: f32,
    im: f32,
}

impl C {
    fn mul(self, o: C) -> C {
        C { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
}

/// The same simple random numbers as the Vita's (a linear congruential generator).
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        (self.0 >> 16) & 0x7FFF
    }
    /// -1 .. 1
    fn unit(&mut self) -> f32 {
        (self.next() % 2056) as f32 * 2.0 / 2056.0 - 1.0
    }
}

pub struct Ocean {
    params: OceanParams,
    noise: Vec<C>,
    h0: Vec<C>,
    phase: Vec<C>,
    rot: Vec<C>,
    /// 0 .. 1 heights (0.5 = flat), row by row.
    height: Vec<f32>,
}

impl Ocean {
    pub fn new(params: OceanParams, seed: u32) -> Ocean {
        let mut rng = Lcg(seed);
        let noise = (0..CELLS).map(|_| C { re: rng.unit(), im: rng.unit() }).collect();
        let mut o = Ocean {
            params,
            noise,
            h0: vec![C::default(); CELLS],
            phase: vec![C { re: 1.0, im: 0.0 }; CELLS],
            rot: vec![C::default(); CELLS],
            height: vec![0.5; CELLS],
        };
        o.spectrum();
        o.speeds();
        o.update_heights();
        o
    }

    pub fn params(&self) -> OceanParams {
        self.params
    }

    /// New settings: the spectrum is rebuilt (the phases carry on, as on the Vita).
    pub fn set_params(&mut self, params: OceanParams) {
        if params != self.params {
            let speed = params.time_step != self.params.time_step;
            self.params = params;
            self.spectrum();
            if speed {
                self.speeds();
            }
        }
    }

    /// The starting wave heights per frequency.
    fn spectrum(&mut self) {
        let p = self.params;
        let (sin_d, cos_d) = p.wind_dir.sin_cos();
        let l = p.wind_speed * p.wind_speed / p.gravity;
        let l2 = l * l;
        for y in 0..N {
            for x in 0..N {
                let kx = PI / p.patch_size * x as f32;
                let ky = 2.0 * PI / p.patch_size * y as f32;
                let kk = kx * kx + ky * ky;
                let amp = if kk == 0.0 {
                    0.0
                } else {
                    let len = kk.sqrt();
                    let dot = kx / len * cos_d + ky / len * sin_d;
                    (p.log_a - 1.0 / (kk * l2)).exp() / (kk * kk) * dot * dot
                };
                let s = amp.max(0.0).sqrt() * FRAC_1_SQRT_2;
                let n = self.noise[y * N + x];
                self.h0[y * N + x] = C { re: n.re * s, im: n.im * s };
            }
        }
    }

    /// How fast each frequency turns per frame (the Vita swaps the axes' scales here).
    ///
    /// The Vita builds this table once, when its wave renderer is made, from Paf's built-in
    /// FFT values; the theme's values are copied in later and only rebuild the spectrum. So
    /// on its own every wave turns at the built-in speed, whatever its gravity, patch size and
    /// time_step say. The plugin fills the table again for a custom wave's own time_step, still
    /// with the built-in gravity and patch size; stock waves carry the built-in time_step
    /// (`WaveValues::stock`), so this one rule covers both.
    fn speeds(&mut self) {
        let d = OceanParams::default();
        for r in 0..N {
            for c in 0..N {
                let kx = PI / d.patch_size * r as f32;
                let ky = 2.0 * PI / d.patch_size * c as f32;
                let kk = kx * kx + ky * ky;
                let len = if kk > f32::MIN_POSITIVE { kk.sqrt() } else { 0.0 };
                let w = (d.gravity * len).sqrt() * self.params.time_step * 0.15;
                let (s, co) = w.sin_cos();
                self.rot[r * N + c] = C { re: co, im: s };
            }
        }
    }

    /// One Vita frame (1/60 s) on.
    pub fn step(&mut self) {
        let mut h = vec![C::default(); CELLS];
        for r in 0..N {
            for c in 0..N {
                let i = r * N + c;
                let m = self.h0[(N - 1 - r) * N + c];
                let d = C { re: self.h0[i].re - m.re, im: self.h0[i].im + m.im };
                h[i] = self.phase[i].mul(d);
                self.phase[i] = self.phase[i].mul(self.rot[i]);
            }
        }
        self.transform(h);
    }

    /// The heights as the next step makes them, without moving on (so the first frame matches).
    fn update_heights(&mut self) {
        let h: Vec<C> = (0..CELLS)
            .map(|i| {
                let (r, c) = (i / N, i % N);
                let m = self.h0[(N - 1 - r) * N + c];
                self.phase[i].mul(C { re: self.h0[i].re - m.re, im: self.h0[i].im + m.im })
            })
            .collect();
        self.transform(h);
    }

    /// Inverse FFT (scaled by 1/32 at the end, as on the Vita), then the heights as the Vita stores them.
    fn transform(&mut self, mut h: Vec<C>) {
        for r in 0..N {
            fft_inverse(&mut h[r * N..(r + 1) * N]);
        }
        let mut col = [C::default(); N];
        for c in 0..N {
            for r in 0..N {
                col[r] = h[r * N + c];
            }
            fft_inverse(&mut col);
            for r in 0..N {
                h[r * N + c] = col[r];
            }
        }
        for (out, v) in self.height.iter_mut().zip(&h) {
            *out = (1.0 + v.re / N as f32 * HEIGHT_SCALE) * 0.5;
        }
    }

    /// The height map (0.5 = flat), wrapping, sampled bilinearly at u, v (0..1 = one tile).
    pub fn sample(&self, u: f32, v: f32) -> f32 {
        let x = u * N as f32 - 0.5;
        let y = v * N as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |xi: f32, yi: f32| {
            let xi = (xi as i64).rem_euclid(N as i64) as usize;
            let yi = (yi as i64).rem_euclid(N as i64) as usize;
            self.height[yi * N + xi]
        };
        let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx;
        let bottom = at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    pub fn heights(&self) -> &[f32] {
        &self.height
    }
}

/// In-place radix-2 inverse DFT of 32 values (e^{+i}), not scaled.
fn fft_inverse(a: &mut [C]) {
    let n = a.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * PI / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (ang * k as f32).sin_cos();
                let w = C { re: c, im: s };
                let u = a[start + k];
                let t = w.mul(a[start + k + len / 2]);
                a[start + k] = C { re: u.re + t.re, im: u.im + t.im };
                a[start + k + len / 2] = C { re: u.re - t.re, im: u.im - t.im };
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_fft_matches_the_sum() {
        let mut a: Vec<C> = (0..N).map(|i| C { re: (i as f32 * 0.37).sin(), im: (i as f32 * 0.11).cos() }).collect();
        let src = a.clone();
        fft_inverse(&mut a);
        for x in 0..N {
            let mut s = C::default();
            for (k, v) in src.iter().enumerate() {
                let ang = 2.0 * PI * (k * x) as f32 / N as f32;
                s.re += v.re * ang.cos() - v.im * ang.sin();
                s.im += v.re * ang.sin() + v.im * ang.cos();
            }
            assert!((s.re - a[x].re).abs() < 1e-3 && (s.im - a[x].im).abs() < 1e-3);
        }
    }

    #[test]
    fn the_water_moves_and_stays_in_range() {
        let mut o = Ocean::new(OceanParams::default(), 1);
        let before = o.heights().to_vec();
        for _ in 0..30 {
            o.step();
        }
        assert_ne!(before, o.heights());
        assert!(o.heights().iter().all(|h| h.is_finite()));
    }
}

// ------------------------------------------------------------------------------------------
// The wave and its sky, drawn the way the Vita draws them.

use crate::vita_wave_stock::STOCK;

/// Where the wave values keep `FFTWave.time_step`.
pub const TIME_STEP: usize = 0x1D8;
/// The time_step the Vita's waves move at unless the plugin gives a wave its own.
pub const BUILTIN_TIME_STEP: f32 = 0.025;

/// One wave's values: the 0x2A0-byte wave value block as 168 words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveValues(pub [f32; 168]);

impl WaveValues {
    /// Stock wave `slot` (0..31), with the time_step it really moves at.
    ///
    /// The Vita never uses a wave's stored time_step (see `Ocean::speeds`): stock waves all
    /// move at the built-in one, so that is the value given here.
    pub fn stock(slot: usize) -> WaveValues {
        let mut v = WaveValues(STOCK[slot.min(31)]);
        v.0[TIME_STEP / 4] = BUILTIN_TIME_STEP;
        v
    }

    /// The time_step stored in stock wave `slot` (which the Vita doesn't move by).
    pub fn stock_stored_time_step(slot: usize) -> f32 {
        STOCK[slot.min(31)][TIME_STEP / 4]
    }
    pub fn f(&self, off: usize) -> f32 {
        self.0[off / 4]
    }
    fn v3(&self, off: usize) -> V3 {
        [self.f(off), self.f(off + 4), self.f(off + 8)]
    }
    fn v4(&self, off: usize) -> [f32; 4] {
        [self.f(off), self.f(off + 4), self.f(off + 8), self.f(off + 12)]
    }
    fn ocean(&self) -> OceanParams {
        OceanParams {
            gravity: self.f(0x1C0),
            log_a: self.f(0x1C8),
            patch_size: self.f(0x1CC),
            wind_speed: self.f(0x1D0),
            wind_dir: self.f(0x1D4),
            time_step: self.f(0x1D8),
        }
    }
}

type V3 = [f32; 3];
/// Row-vector matrix (v' = v * M), translation in row 3.
type M4 = [[f32; 4]; 4];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 { scale(a, 1.0 / l) } else { a }
}
fn mix3(a: V3, b: V3, t: f32) -> V3 {
    add(a, scale(sub(b, a), t))
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mul(a: &M4, b: &M4) -> M4 {
    let mut m = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            m[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}
fn xform(p: [f32; 4], m: &M4) -> [f32; 4] {
    let mut o = [0.0; 4];
    for (j, oj) in o.iter_mut().enumerate() {
        *oj = (0..4).map(|i| p[i] * m[i][j]).sum();
    }
    o
}
fn translate(t: V3) -> M4 {
    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [t[0], t[1], t[2], 1.0]]
}
/// A rotation matrix's quaternion (the inverse of `quat_matrix`).
fn matrix_quat(m: &M4) -> [f32; 4] {
    let tr = m[0][0] + m[1][1] + m[2][2];
    if tr > 0.0 {
        let w = (1.0 + tr).sqrt() * 0.5;
        let k = 0.25 / w;
        [(m[1][2] - m[2][1]) * k, (m[2][0] - m[0][2]) * k, (m[0][1] - m[1][0]) * k, w]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let x = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 0.5;
        let k = 0.25 / x;
        [x, (m[0][1] + m[1][0]) * k, (m[2][0] + m[0][2]) * k, (m[1][2] - m[2][1]) * k]
    } else if m[1][1] > m[2][2] {
        let y = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 0.5;
        let k = 0.25 / y;
        [(m[0][1] + m[1][0]) * k, y, (m[1][2] + m[2][1]) * k, (m[2][0] - m[0][2]) * k]
    } else {
        let z = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 0.5;
        let k = 0.25 / z;
        [(m[2][0] + m[0][2]) * k, (m[1][2] + m[2][1]) * k, z, (m[0][1] - m[1][0]) * k]
    }
}

fn quat_norm(q: [f32; 4]) -> [f32; 4] {
    let l = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if l > 0.0 { q.map(|c| c / l) } else { [0.0, 0.0, 0.0, 1.0] }
}

fn slerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let mut d: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    let b = if d < 0.0 {
        d = -d;
        b.map(|c| -c)
    } else {
        b
    };
    if d > 1.0 - 1e-4 {
        return quat_norm(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t));
    }
    let th = d.acos();
    let (s0, s1) = (((1.0 - t) * th).sin() / th.sin(), (t * th).sin() / th.sin());
    quat_norm(std::array::from_fn(|i| a[i] * s0 + b[i] * s1))
}

fn quat_matrix(q: [f32; 4]) -> M4 {
    let [x, y, z, w] = q;
    let n = x * x + y * y + z * z + w * w;
    if n == 0.0 {
        return translate([0.0; 3]);
    }
    let s = 2.0 / n;
    [
        [1.0 - s * (y * y + z * z), s * (x * y + w * z), s * (x * z - w * y), 0.0],
        [s * (x * y - w * z), 1.0 - s * (x * x + z * z), s * (y * z + w * x), 0.0],
        [s * (x * z + w * y), s * (y * z - w * x), 1.0 - s * (x * x + y * y), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// The home screen camera: world units are wave units * WSH.
const WSH: f32 = 500.0;
const FOV_X: f32 = 0.802_851_4;
const NEAR: f32 = 100.0;
const FAR: f32 = 10000.0;
const ASPECT: f32 = 960.0 / 544.0;
/// The position pass's perspective widening.
const PERSP: f32 = 0.19;
/// The wave's textures are 64 x 64.
const G: usize = 64;

fn eye_z() -> f32 {
    480.0 / (FOV_X / 2.0).tan()
}

/// The projection (the view comes from the camera, `VitaWave::pose`).
fn proj() -> M4 {
    let r = NEAR * (FOV_X / 2.0).tan();
    let t = r / ASPECT;
    let proj = [
        [NEAR / r, 0.0, 0.0, 0.0],
        [0.0, NEAR / t, 0.0, 0.0],
        [0.0, 0.0, -(FAR + NEAR) / (FAR - NEAR), -1.0],
        [0.0, 0.0, -2.0 * FAR * NEAR / (FAR - NEAR), 0.0],
    ];
    proj
}

/// A 64 x 64 texture sampled bilinearly, clamped at the edges.
fn tex<const C: usize>(t: &[[f32; C]], s: f32, u: f32) -> [f32; C] {
    let x = (s * G as f32 - 0.5).clamp(0.0, (G - 1) as f32);
    let y = (u * G as f32 - 0.5).clamp(0.0, (G - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(G - 1), (y0 + 1).min(G - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let mut o = [0.0; C];
    for (c, oc) in o.iter_mut().enumerate() {
        let a = t[y0 * G + x0][c] * (1.0 - fx) + t[y0 * G + x1][c] * fx;
        let b = t[y1 * G + x0][c] * (1.0 - fx) + t[y1 * G + x1][c] * fx;
        *oc = a * (1.0 - fy) + b * fy;
    }
    o
}

/// A stock wave (or a CustomWave: stock values with some changed), moving and drawn.
pub struct VitaWave {
    pub values: WaveValues,
    ocean: Ocean,
    clock: f32,
    tilt: Tilt,
}

/// How the Vita is held, from its motion sensor (here: the mouse over the preview), and the
/// camera that follows it (WaveRenderer: pitch/roll limits, zoom, camera_chase).
#[derive(Clone, Copy, Default)]
struct Tilt {
    /// The sensor's angles (pitch, roll) in radians, None = held at the wave's rest angle.
    input: Option<(f32, f32)>,
    /// The smoothed sensor angles (None until the first frame: they start at rest).
    angles: Option<(f32, f32)>,
    /// The chasing camera: position (world units) and rotation.
    cam: Option<(V3, [f32; 4])>,
}

/// What the tilt gives the passes: the camera, and how far it's tilted up / down (tUp, tDown).
struct Pose {
    eye: V3,
    view: M4,
}

impl VitaWave {
    pub fn new(values: WaveValues) -> VitaWave {
        VitaWave { ocean: Ocean::new(values.ocean(), 1), values, clock: 0.0, tilt: Tilt::default() }
    }

    pub fn set_values(&mut self, values: WaveValues) {
        self.values = values;
        self.ocean.set_params(values.ocean());
    }

    /// Moves the water on by `dt` seconds (the Vita steps it once per 1/60 s frame).
    pub fn advance(&mut self, dt: f32) {
        self.clock += dt;
        let mut steps = 0;
        while self.clock >= 1.0 / 60.0 && steps < 8 {
            self.clock -= 1.0 / 60.0;
            self.ocean.step();
            self.tilt_step();
            steps += 1;
        }
        if steps == 8 {
            self.clock = 0.0;
        }
    }

    /// How the Vita is held: the sensor's (pitch, roll) in radians (pitch 0 = lying flat, -pi/2 =
    /// upright; the wave's own limits clamp it as on the Vita); None = at the wave's rest angle.
    pub fn set_tilt(&mut self, input: Option<(f32, f32)>) {
        self.tilt.input = input;
    }

    /// The pitch limits (lo, hi, rest), as the Vita clamps them.
    fn pitch_limits(&self) -> (f32, f32, f32) {
        let w = &self.values;
        let lo = w.f(0x280);
        let hi = w.f(0x288).max(lo);
        (lo, hi, w.f(0x284).clamp(lo, hi))
    }

    /// One frame of the sensor smoothing (0.08 / 0.10 a frame) and the chasing camera.
    fn tilt_step(&mut self) {
        let (lo, hi, rest) = self.pitch_limits();
        let _ = (lo, hi);
        let w = &self.values;
        let (pt, rt) = self.tilt.input.unwrap_or((rest, 0.0));
        let (p, r) = self.tilt.angles.unwrap_or((rest, 0.0));
        self.tilt.angles = Some((p + (pt - p) * 0.08, r + (rt - r) * 0.10));
        let (pos, rot) = self.camera_target();
        let k = w.f(0x29C).clamp(0.0, 1.0);
        self.tilt.cam = Some(match self.tilt.cam {
            None => (pos, rot),
            Some((cp, cq)) => (add(cp, scale(sub(pos, cp), k)), slerp(cq, rot, k)),
        });
    }

    /// (dP, roll', tUp) from the smoothed angles, with the Vita's clamps.
    fn tilt_factors(&self) -> (f32, f32, f32) {
        let (lo, hi, rest) = self.pitch_limits();
        let w = &self.values;
        let (rmax, zone) = (w.f(0x290), w.f(0x294).max(1e-6));
        let (pitch, roll) = self.tilt.angles.unwrap_or((rest, 0.0));
        let p = pitch.clamp(lo, hi);
        let a = roll.abs();
        let r = if a < rmax - zone {
            roll
        } else if a > rmax + zone {
            roll.signum() * rmax
        } else {
            let t = (a - (rmax - zone)) / (2.0 * zone);
            roll.signum() * ((rmax - zone) + 2.0 * zone * (t - t * t / 2.0))
        };
        let up = if rest + 1f32.to_radians() < hi { (p.clamp(rest, hi) - rest) / (hi - rest) } else { 0.0 };
        (p - rest, r, up)
    }

    /// Where the tilt puts the camera (before the chase): position and rotation, world units.
    fn camera_target(&self) -> (V3, [f32; 4]) {
        let w = &self.values;
        let (dp, r, up) = self.tilt_factors();
        let v = [-r.sin(), -dp.sin() * r.cos(), dp.cos() * r.cos()];
        let upv = norm([0.0, v[2], -v[1]]);
        // the camera's axes (it looks along -v)
        let zc = norm(v);
        let xc = norm(cross(upv, zc));
        let yc = cross(zc, xc);
        // (L is the look-at view; the camera turns by its inverse, the axes as rows)
        let rot = [[xc[0], xc[1], xc[2], 0.0], [yc[0], yc[1], yc[2], 0.0], [zc[0], zc[1], zc[2], 0.0], [0.0, 0.0, 0.0, 1.0]];
        let t0 = scale(w.v3(0x1E0), WSH);
        let tgt = [t0[0] * up, 0.0, t0[2] * up];
        let k = eye_z() * up * w.f(0x298);
        // B, moved in by the zoom, turned about the target
        let local = sub([0.0, 0.0, eye_z() + k], tgt);
        let turned = xform([local[0], local[1], local[2], 1.0], &rot);
        (add([turned[0], turned[1], turned[2]], tgt), quat_norm(matrix_quat(&rot)))
    }

    /// The camera now, and the values the tilt changes (cross section and fog morph by tUp).
    fn pose(&self) -> (Pose, WaveValues) {
        let (_, _, up) = self.tilt_factors();
        let (pos, q) = self.tilt.cam.unwrap_or_else(|| self.camera_target());
        let rot = quat_matrix(q);
        // view = inverse of the camera's world matrix (rotation, then position)
        let mut view = [[0.0; 4]; 4];
        for i in 0..3 {
            for j in 0..3 {
                view[i][j] = rot[j][i];
            }
        }
        for j in 0..3 {
            view[3][j] = -(0..3).map(|i| pos[i] * rot[j][i]).sum::<f32>();
        }
        view[3][3] = 1.0;
        let mut v = self.values;
        if up > 0.0 {
            for i in 0..4 {
                let (a, b) = (0x230 / 4 + i, 0x240 / 4 + i);
                v.0[a] += (v.0[b] - v.0[a]) * up;
            }
            for i in 0..16 {
                let (a, b) = (0xC0 / 4 + i, 0x100 / 4 + i);
                v.0[a] += (v.0[b] - v.0[a]) * up;
            }
        }
        (Pose { eye: scale(pos, 1.0 / WSH), view }, v)
    }

    /// The wave's model matrix (rotation, then translation).
    fn model(&self) -> M4 {
        let w = &self.values;
        let mut m = quat_matrix(w.v4(0x1F0));
        m[3] = [w.f(0x1E0), w.f(0x1E4), w.f(0x1E8), 1.0];
        m
    }

    /// The position pass: the wave surface sampled on a 64 x 64 grid.
    fn positions(&self, w: &WaveValues, model: &M4) -> Vec<[f32; 4]> {
        let gs = w.f(0x254);
        let s = scale(w.v3(0x200), gs);
        let dscale = w.f(0x250) * gs;
        let uv_scale = w.f(0x258);
        let (sin_r, cos_r) = (w.f(0x25C).to_radians()).sin_cos();
        let [p0, p1, m0, m1] = w.v4(0x230);
        let cs = |v: f32| {
            let a = 2.0 * p0 - 2.0 * p1 + m0 + m1;
            let b = -3.0 * p0 + 3.0 * p1 - 2.0 * m0 - m1;
            ((a * v + b) * v + m0) * v + p0
        };
        let vm = mul(model, &translate([0.0, 0.0, -eye_z() / WSH]));
        let zref = xform([0.0, -s[1], 2.0 * p0 * s[2], 1.0], &vm)[2];
        let mut out = vec![[0.0; 4]; G * G];
        for y in 0..G {
            for x in 0..G {
                let (u, v) = ((x as f32 + 0.5) / G as f32, (y as f32 + 0.5) / G as f32);
                let base = [s[0] * (2.0 * u - 1.0), s[1] * (2.0 * v - 1.0), s[2] * 2.0 * cs(v)];
                let d = xform([base[0], base[1], base[2], 1.0], &vm)[2];
                let persp = 1.0 + PERSP * (zref - d);
                let a = 0.5 + (u - 0.5) * persp - 0.5;
                let b = v - 0.5;
                let hu = (cos_r * a - sin_r * b) * uv_scale + 0.5;
                let hv = (sin_r * a + cos_r * b) * uv_scale + 0.5;
                let hd = dscale * (2.0 * self.ocean.sample(hu, hv) - 1.0);
                let v2 = v + 0.01;
                let dy = s[1] * (2.0 * v2 - 1.0) - base[1];
                let dz = s[2] * 2.0 * cs(v2) - base[2];
                let l = (dy * dy + dz * dz).sqrt().max(1e-12);
                out[y * G + x] = [base[0] * persp, base[1] + hd * (-dz / l), base[2] + hd * (dy / l), hd];
            }
        }
        out
    }

    /// The normals pass: from each texel's neighbours.
    fn normals(pos: &[[f32; 4]]) -> Vec<[f32; 3]> {
        let d = 1.0 / G as f32;
        let p = |s: f32, t: f32| {
            let v = tex(pos, s, t);
            [v[0], v[1], v[2]]
        };
        let mut out = vec![[0.0; 3]; G * G];
        for y in 0..G {
            for x in 0..G {
                let (u, v) = ((x as f32 + 0.5) * d, (y as f32 + 0.5) * d);
                let a = sub(p(u + d, v), p(u - d, v));
                let b = sub(p(u, v + d), p(u, v - d));
                // stored as 8 bits on the Vita
                let n = norm(cross(a, b));
                out[y * G + x] = n.map(|c| ((c * 0.5 + 0.5) * 255.0).round() / 255.0 * 2.003_906_3 - 1.0);
            }
        }
        out
    }

    /// The lighting pass: the wave's colour per texel.
    fn lighting(&self, w: &WaveValues, eye: V3, model: &M4, pos: &[[f32; 4]], nor: &[[f32; 3]]) -> Vec<[f32; 3]> {
        let mat = w.v3(0x30);
        let diffuse_coeff = w.f(0x40);
        let (th, ph) = (w.f(0x70), w.f(0x74));
        let dist = w.f(0xB0);
        let light = [dist * th.sin() * ph.sin(), dist * th.cos(), dist * th.sin() * ph.cos()];
        let ambient = w.v3(0x90);
        let diffuse = w.v3(0xA0);
        // Fog: the first block (the Vita at rest)
        let fog_a = w.v3(0xC0);
        let dens = w.v4(0xD0);
        let lc = w.v4(0xE0);
        let fog_b = mix3(fog_a, [lc[0], lc[1], lc[2]], lc[3]);
        let (d_scale, d_offset) = (w.f(0xF0), w.f(0xF4));
        let center = w.v4(0x210);
        let edge = w.v4(0x220);
        let (cpow, epow) = (w.f(0x260), w.f(0x264));
        let ef = [w.f(0x270), w.f(0x274)];
        let row = |r: usize| [model[r][0], model[r][1], model[r][2]];
        let hp = 0.5 / G as f32;
        let mut out = vec![[0.0; 3]; G * G];
        for y in 0..G {
            for x in 0..G {
                // the textures are read at the texel's own place (the mesh reads this one there
                // too); only the edge fade counts v from the other end
                let (tu, tv) = ((x as f32 + 0.5) / G as f32 - hp, (y as f32 + 0.5) / G as f32 - hp);
                let uv = [(x as f32 + 0.5) / G as f32, 1.0 - (y as f32 + 0.5) / G as f32];
                let p = tex(pos, tu, tv);
                let n = tex(nor, tu, tv);
                let n = norm(n);
                let nw = norm(add(add(scale(row(0), n[0]), scale(row(1), n[1])), scale(row(2), n[2])));
                let wp = add(add(add(scale(row(0), p[0]), scale(row(1), p[1])), scale(row(2), p[2])), row(3));
                let v = sub(eye, wp);
                let d = dot(v, v).sqrt();
                let vn = scale(v, 1.0 / d);
                let l = norm(sub(light, wp));
                let ndv = dot(nw, vn).clamp(0.0, 1.0);
                let wrap = (dot(nw, l) * 0.5 + 0.5).powi(2);
                let lit = add(ambient, scale(diffuse, diffuse_coeff * wrap));
                let mut color = [mat[0] * lit[0], mat[1] * lit[1], mat[2] * lit[2]];
                color = add(color, scale([edge[0], edge[1], edge[2]], (1.0 - ndv).powf(epow)));
                color = add(color, scale([center[0], center[1], center[2]], ndv.powf(cpow)));
                let fogcol = mix3(fog_a, fog_b, dot(l, vn).max(0.0).powi(8));
                let mut c1 = [0.0; 3];
                for c in 0..3 {
                    let f = ((d - d_offset) / (d_scale * dens[c] * dens[3])).clamp(0.0, 1.0);
                    c1[c] = color[c] + (fogcol[c] - color[c]) * smooth(f);
                }
                let fade = |e: f32, k: f32| smooth((e - k) / (1.0 - k));
                let fx = fade((2.0 * uv[0] - 1.0).abs(), ef[0]);
                let fy = fade((2.0 * uv[1] - 1.0).abs(), ef[1]);
                let k = (1.0 - fx) * (1.0 - fy);
                let rgb = mix3(fog_a, c1, k);
                out[y * G + x] = rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() / 255.0);
            }
        }
        out
    }

    /// Draws the wave and its sky into a `width` x `height` RGBA image.
    pub fn render(&self, width: usize, height: usize) -> Vec<[u8; 4]> {
        let (pose, tilted) = self.pose();
        let w = &tilted;
        let model = self.model();
        let pos = self.positions(w, &model);
        let nor = Self::normals(&pos);
        let lit = self.lighting(w, pose.eye, &model, &pos, &nor);
        let vp = mul(&pose.view, &proj());
        let fog = w.v3(0xC0);
        let mut img = vec![[fog[0], fog[1], fog[2]]; width * height];
        let mut depth = vec![f32::INFINITY; width * height];
        let to_screen = |c: [f32; 4]| {
            [(c[0] / c[3] + 1.0) * 0.5 * width as f32, (1.0 - c[1] / c[3]) * 0.5 * height as f32, c[2] / c[3], 1.0 / c[3]]
        };
        // the wave: 64 x 64 mesh, depth tested, colour from the lighting texture
        let hp = 0.5 / G as f32;
        let mut verts = Vec::with_capacity(G * G);
        for j in 0..G {
            for i in 0..G {
                let tc = [i as f32 / (G - 1) as f32 - hp, 1.0 - j as f32 / (G - 1) as f32 - hp];
                let p = tex(&pos, tc[0], tc[1]);
                let wp = xform([p[0], p[1], p[2], 1.0], &model);
                let clip = xform([wp[0] * WSH, wp[1] * WSH, wp[2] * WSH, 1.0], &vp);
                verts.push((to_screen(clip), tc));
            }
        }
        for j in 0..G - 1 {
            for i in 0..G - 1 {
                let q = [j * G + i, j * G + i + 1, (j + 1) * G + i, (j + 1) * G + i + 1];
                for tri in [[q[0], q[1], q[2]], [q[1], q[3], q[2]]] {
                    let v = tri.map(|k| verts[k]);
                    raster(width, height, [v[0].0, v[1].0, v[2].0], |idx, b, z| {
                        if z > depth[idx] {
                            return;
                        }
                        depth[idx] = z;
                        let s = b[0] * v[0].1[0] + b[1] * v[1].1[0] + b[2] * v[2].1[0];
                        let t = b[0] * v[0].1[1] + b[1] * v[1].1[1] + b[2] * v[2].1[1];
                        img[idx] = tex(&lit, s, t);
                    });
                }
            }
        }
        self.sky(w, pose.eye, &mut img, width, height, &model, &nor, &vp, fog, to_screen);
        img.iter().map(|c| [c[0], c[1], c[2]].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).map(|c| [c[0], c[1], c[2], 255]).collect()
    }

    /// The sky dome: colour per vertex, blended over everything.
    #[allow(clippy::too_many_arguments)]
    fn sky(
        &self,
        w: &WaveValues,
        eye: V3,
        img: &mut [V3],
        width: usize,
        height: usize,
        model: &M4,
        nor: &[[f32; 3]],
        vp: &M4,
        fog: V3,
        to_screen: impl Fn([f32; 4]) -> [f32; 4],
    ) {
                let (th, ph) = (w.f(0x140), w.f(0x144));
        let sun_pos = scale([th.sin() * ph.sin(), th.cos(), th.sin() * ph.cos()], w.f(0x180));
        let sun_color = w.v3(0x150);
        let zenith = w.v3(0x160);
        let horizon = w.v3(0x170);
        let (sun_power, sun_control, fog_alpha) = (w.f(0x184), w.f(0x188), w.f(0x18C));
        let (radius, xscale) = (w.f(0x190), w.f(0x194));
        let (side, h_angle, h_blend, h_curve) = (w.f(0x198), w.f(0x19C), w.f(0x1A0), w.f(0x1A4));
        let (b0, b1) = (w.f(0x1A8), w.f(0x1A8) + w.f(0x1AC));
        let d0 = w.f(0x1B0) * w.f(0x250) * w.f(0x254);
        let (d1, d2) = (w.f(0x1B4) * 10.0, w.f(0x1B8) * 10.0);
        let hf = mix3(horizon, fog, fog_alpha);
        let row = |r: usize| [model[r][0], model[r][1], model[r][2]];
        const SX: usize = 32;
        const SY: usize = 64;
        let mut verts = Vec::with_capacity(SX * SY);
        for j in 0..SY {
            for i in 0..SX {
                let p = i as f32 / (SX - 1) as f32;
                let q = j as f32 / (SY - 1) as f32;
                let phi = (PI - side) + p * (2.0 * side - PI);
                let theta = h_angle + q * (PI / 2.0 - h_angle) - h_curve * (1.0 - q) * (p * (1.0 - p)).max(0.0).sqrt();
                let local = [phi.cos(), phi.sin() * theta.sin(), -phi.sin() * theta.cos()];
                let n = tex(nor, p, (2.0 * q).min(1.0));
                let nw = add(add(scale(row(0), n[0]), scale(row(1), n[1])), scale(row(2), n[2]));
                let d = scale(nw, 1.0 - q);
                let wp = add(add(eye, [local[0] * radius * xscale, local[1] * radius, local[2] * radius]), scale(d, d0));
                let clip = xform([wp[0] * WSH, wp[1] * WSH, wp[2] * WSH, 1.0], vp);
                let s = smooth(if h_blend > 0.0 { q / h_blend } else { 1.0 });
                let k = (d[2].abs() * d2).clamp(0.0, 1.0);
                let alpha = s * (1.0 - k * (1.0 - s * s));
                let vv = norm(sub(eye, wp));
                let ll = norm(sub(sun_pos, wp));
                let sun = sun_control * dot(vv, ll).max(0.0).powf(sun_power);
                let base = add(hf, scale(sun_color, sun));
                let m = smooth(if b1 > b0 { (q + d1 * d[2] - b0) / (b1 - b0) } else { 1.0 });
                let rgb = mix3(base, zenith, m);
                verts.push((to_screen(clip), [rgb[0], rgb[1], rgb[2], alpha], clip[3] > 0.0));
            }
        }
        for j in 0..SY - 1 {
            for i in 0..SX - 1 {
                let q = [j * SX + i, j * SX + i + 1, (j + 1) * SX + i, (j + 1) * SX + i + 1];
                for tri in [[q[0], q[1], q[2]], [q[1], q[3], q[2]]] {
                    let v = tri.map(|k| verts[k]);
                    if !(v[0].2 && v[1].2 && v[2].2) {
                        continue;
                    }
                    raster(width, height, [v[0].0, v[1].0, v[2].0], |idx, b, _| {
                        let c: [f32; 4] = std::array::from_fn(|k| b[0] * v[0].1[k] + b[1] * v[1].1[k] + b[2] * v[2].1[k]);
                        let a = c[3].clamp(0.0, 1.0);
                        let px = &mut img[idx];
                        for k in 0..3 {
                            px[k] = px[k] * (1.0 - a) + c[k] * a;
                        }
                    });
                }
            }
        }
    }
}

/// Fills a screen triangle; `f(pixel, perspective-correct weights, depth)`.
fn raster(width: usize, height: usize, v: [[f32; 4]; 3], mut f: impl FnMut(usize, [f32; 3], f32)) {
    let area = (v[1][0] - v[0][0]) * (v[2][1] - v[0][1]) - (v[2][0] - v[0][0]) * (v[1][1] - v[0][1]);
    if area.abs() < 1e-9 || v.iter().any(|p| !p.iter().all(|c| c.is_finite())) {
        return;
    }
    let minx = v.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min).floor().max(0.0) as usize;
    let maxx = v.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max).ceil().min(width as f32) as usize;
    let miny = v.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min).floor().max(0.0) as usize;
    let maxy = v.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max).ceil().min(height as f32) as usize;
    for y in miny..maxy {
        for x in minx..maxx {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((v[1][0] - px) * (v[2][1] - py) - (v[2][0] - px) * (v[1][1] - py)) / area;
            let w1 = ((v[2][0] - px) * (v[0][1] - py) - (v[0][0] - px) * (v[2][1] - py)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * v[0][2] + w1 * v[1][2] + w2 * v[2][2];
            let (p0, p1, p2) = (w0 * v[0][3], w1 * v[1][3], w2 * v[2][3]);
            let s = p0 + p1 + p2;
            f(y * width + x, [p0 / s, p1 / s, p2 / s], z);
        }
    }
}

#[cfg(test)]
mod render_tests {
    use super::*;

    /// `VTA_WAVE_DUMP=<dir> cargo test -p vta-core --lib dump_stock_waves -- --ignored`
    #[test]
    #[ignore]
    fn dump_stock_waves() {
        let dir = std::env::var("VTA_WAVE_DUMP").expect("VTA_WAVE_DUMP");
        for slot in 0..32 {
            let mut w = VitaWave::new(WaveValues::stock(slot));
            w.advance(2.0);
            let (iw, ih) = (480usize, 272usize);
            let px = w.render(iw, ih);
            let img = image::RgbaImage::from_raw(iw as u32, ih as u32, px.concat()).unwrap();
            img.save(format!("{dir}/wave{slot:02}.png")).unwrap();
        }
    }

    #[test]
    fn every_stock_wave_draws() {
        for slot in 0..32 {
            let w = VitaWave::new(WaveValues::stock(slot));
            let px = w.render(96, 54);
            assert_eq!(px.len(), 96 * 54);
        }
    }
}

#[cfg(test)]
mod speed_tests {
    use super::*;
    #[test]
    #[ignore]
    fn frame_time() {
        let mut w = VitaWave::new(WaveValues::stock(0));
        let t = std::time::Instant::now();
        for _ in 0..60 {
            w.advance(1.0 / 60.0);
            let _ = w.render(240, 136);
        }
        println!("ms per frame: {:.2}", t.elapsed().as_secs_f64() * 1000.0 / 60.0);
    }
}

