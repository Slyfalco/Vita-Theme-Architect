//! The Vita's home screen background wave (theme.xml `m_waveType`, or a `CustomWave`), drawn for
//! the previews by vta-core's port of the Vita's own wave renderer (`vita_wave`): the stock waves'
//! real values, the moving FFT water, the lit wave and its sky.

use std::cell::RefCell;
use std::collections::HashMap;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use vta_core::custom_waves::MusicBind;
use vta_core::vita_wave::{VitaWave, WaveValues};

/// Render size: half the Vita's screen, so the water's fine moving detail survives the scale-up.
pub const W: u32 = 480;
pub const H: u32 = 272;

/// Which preview a wave belongs to: each keeps its own moving water and clock.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Sim {
    Creator,
    Studio,
    Snapshot,
}

struct State {
    wave: VitaWave,
    last: Option<f32>,
}

thread_local! {
    static SIMS: RefCell<HashMap<Sim, State>> = RefCell::new(HashMap::new());
    /// How each preview's Vita is held (the mouse over it): the sensor's (pitch, roll).
    static TILT: RefCell<HashMap<Sim, (f32, f32)>> = RefCell::new(HashMap::new());
    static MOTION: RefCell<HashMap<Sim, Motion>> = RefCell::new(HashMap::new());
    /// Each preview's custom wave fields that follow the music (its `Music` elements).
    static MUSIC: RefCell<HashMap<Sim, Vec<MusicBind>>> = RefCell::new(HashMap::new());
}

/// The fields of the wave `sim` shows that follow the music (none for a stock wave).
pub fn set_music(sim: Sim, binds: Vec<MusicBind>) {
    MUSIC.with(|m| m.borrow_mut().insert(sim, binds));
}

/// The values moved by the music (each field + add x its band), as the plugin does each frame.
fn with_music(sim: Sim, mut v: WaveValues) -> WaveValues {
    MUSIC.with(|m| {
        let m = m.borrow();
        let Some(binds) = m.get(&sim).filter(|b| !b.is_empty()) else { return };
        let bands = crate::music::bands();
        for b in binds {
            let k = bands.band(b.band);
            for (i, a) in b.add.iter().enumerate() {
                if let Some(x) = v.0.get_mut(b.offset / 4 + i) {
                    *x += a * k;
                }
            }
        }
    });
    v
}

/// The Vita held at rest (the stock waves' pitch_rest, 40 degrees up from upright).
const REST: f32 = -0.698_131_7;
/// The preview's sides: rolled 45 degrees.
const ROLL_EDGE: f32 = std::f32::consts::FRAC_PI_4;

/// The mouse over a preview (x, y in 0..1 across it) is the Vita's motion sensor, over its whole
/// range: the top edge is lying flat, the middle the rest angle, the bottom upright, the sides
/// rolled 45 degrees. `None` when it leaves (the Vita back at rest).
pub fn set_tilt(sim: Sim, at: Option<(f32, f32)>) {
    TILT.with(|t| {
        let mut t = t.borrow_mut();
        match at {
            Some((x, y)) => {
                let up = 1.0 - y.clamp(0.0, 1.0) * 2.0;
                let pitch = if up >= 0.0 { REST - up * REST } else { REST - up * (-std::f32::consts::FRAC_PI_2 - REST) };
                t.insert(sim, (pitch, (x.clamp(0.0, 1.0) * 2.0 - 1.0) * ROLL_EDGE))
            }
            None => t.remove(&sim),
        };
    });
}

fn sensor(sim: Sim) -> (f32, f32) {
    TILT.with(|t| t.borrow().get(&sim).copied()).unwrap_or((REST, 0.0))
}

/// The plugin's Motion Depth (theme `MotionDepth`) for a preview: the icons follow the Vita's
/// turn like its gyroscope, a held tilt drifting back level.
#[derive(Default)]
struct Motion {
    last: Option<(std::time::Instant, (f32, f32))>,
    tilt: (f32, f32),
    shown: (f32, f32),
    still: f32,
}

const GYRO_DEADBAND: f32 = 0.02;
const MOTION_TAU: f32 = 1.5;
const STILL_SECONDS: f32 = 0.4;
const STILL_TAU: f32 = 0.35;
const MAX_TILT: f32 = 0.45;
const MOTION_SMOOTH: f32 = 10.0;

/// This frame's Motion Depth angles (about x: pitch, about y: roll), in radians.
pub fn motion(sim: Sim) -> (f32, f32) {
    let now = std::time::Instant::now();
    let angles = sensor(sim);
    MOTION.with(|m| {
        let mut m = m.borrow_mut();
        let st = m.entry(sim).or_default();
        let Some((t0, a0)) = st.last.replace((now, angles)) else { return st.shown };
        let dt = now.duration_since(t0).as_secs_f32().min(0.1);
        if dt <= 0.0 {
            return st.shown;
        }
        // (the mouse jumps a whole step between its events: spread over this frame)
        let dz = |g: f32| if g.abs() < GYRO_DEADBAND { 0.0 } else { g };
        let (gx, gy) = (dz((angles.0 - a0.0) / dt), dz((angles.1 - a0.1) / dt));
        st.still = if gx == 0.0 && gy == 0.0 { st.still + dt } else { 0.0 };
        let leak = (dt / if st.still > STILL_SECONDS { STILL_TAU } else { MOTION_TAU }).clamp(0.0, 1.0);
        st.tilt.0 = (st.tilt.0 + gx * dt - st.tilt.0 * leak).clamp(-MAX_TILT, MAX_TILT);
        st.tilt.1 = (st.tilt.1 + gy * dt - st.tilt.1 * leak).clamp(-MAX_TILT, MAX_TILT);
        let follow = (dt * MOTION_SMOOTH).clamp(0.0, 1.0);
        st.shown.0 += (st.tilt.0 - st.shown.0) * follow;
        st.shown.1 += (st.tilt.1 - st.shown.1) * follow;
        st.shown
    })
}

/// Stock wave `n` (anything out of range is the default wave).
pub fn stock(n: i32) -> WaveValues {
    WaveValues::stock(if (0..32).contains(&n) { n as usize } else { 0 })
}

/// The values part way from one wave to another (the Vita morphs every value).
pub fn morph(a: &WaveValues, b: &WaveValues, t: f32) -> WaveValues {
    let t = t.clamp(0.0, 1.0);
    WaveValues(std::array::from_fn(|i| a.0[i] + (b.0[i] - a.0[i]) * t))
}

/// How long the Vita takes to morph the wave to the next page's (the switch's interval; the
/// plugin fades its effects over the same time).
pub const SWITCH_SECS: f32 = 1.1;
/// The Vita's all-black stock wave (effects_black), which a page with a drawn wave or a backdrop
/// switches to before the plugin turns the stock wave off.
pub const BLACK_WAVE: i32 = 11;
/// After that morph, the stock wave goes off this much later (the plugin's WAVE_OFF_MARGIN_US).
const OFF_MARGIN: f32 = 0.15;
/// A drawn wave fades in over this once the stock wave is off (the plugin's WR_FADE).
const GATE_SECS: f32 = 0.3;

/// The stock wave layer across page switches, as the Vita and the plugin run it: the wave morphs
/// to the next page's values; a page whose wave the plugin replaces (a WaveRender, a backdrop,
/// hideWave) morphs to the black wave, and once that is done the stock wave is turned off and
/// the drawn wave fades in (the gate). Back on a stock page the stock wave is on again at once,
/// morphing from black, and the drawn wave is gone at once.
pub struct Switch {
    from: WaveValues,
    to: WaveValues,
    t: f32,
    off: bool,
    off_in: Option<f32>,
    gate: f32,
}

impl Switch {
    pub fn new(values: WaveValues, hides: bool) -> Switch {
        let mut s = Switch { from: values, to: values, t: SWITCH_SECS, off: false, off_in: None, gate: 0.0 };
        s.snap(values, hides);
        s
    }

    /// Straight to this page's state, no transition (behind the lock screen, the first frame).
    pub fn snap(&mut self, values: WaveValues, hides: bool) {
        let v = if hides { stock(BLACK_WAVE) } else { values };
        *self = Switch { from: v, to: v, t: SWITCH_SECS, off: hides, off_in: None, gate: if hides { 1.0 } else { 0.0 } };
    }

    fn k(&self) -> f32 {
        let u = (self.t / SWITCH_SECS).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    }

    /// The page shown wants these values (or hides the stock wave); `dt` seconds on.
    pub fn step(&mut self, values: WaveValues, hides: bool, dt: f32) {
        let want = if hides { stock(BLACK_WAVE) } else { values };
        if want != self.to {
            // (from wherever the morph has got to)
            self.from = self.values();
            self.to = want;
            self.t = 0.0;
            if hides && !self.off && self.off_in.is_none() {
                self.off_in = Some(SWITCH_SECS + OFF_MARGIN);
            }
        }
        if !hides {
            self.off_in = None;
            self.off = false;
        } else if !self.off && self.off_in.is_none() {
            self.off_in = Some((SWITCH_SECS - self.t).max(0.0) + OFF_MARGIN);
        }
        self.t += dt;
        if let Some(d) = self.off_in.as_mut() {
            *d -= dt;
            if *d <= 0.0 {
                self.off_in = None;
                self.off = true;
            }
        }
        self.gate = if self.off { (self.gate + dt / GATE_SECS).min(1.0) } else { 0.0 };
    }

    /// The stock wave shows (it isn't turned off).
    pub fn shown(&self) -> bool {
        !self.off
    }

    /// How much of the drawn wave shows (0 while the stock wave is on).
    pub fn gate(&self) -> f32 {
        self.gate
    }

    /// The stock wave's values now.
    pub fn values(&self) -> WaveValues {
        if self.t >= SWITCH_SECS {
            return self.to;
        }
        morph(&self.from, &self.to, self.k())
    }
}

/// One frame of a wave with these values (a stock wave or a CustomWave).
pub fn frame_values(sim: Sim, values: WaveValues, secs: f32) -> Image {
    SIMS.with(|s| {
        let mut sims = s.borrow_mut();
        let st = sims.entry(sim).or_insert_with(|| State { wave: VitaWave::new(values), last: None });
        st.wave.set_values(with_music(sim, values));
        // (the wave itself never follows the tilt: SceShell gives Paf's motion sensor no data, so
        // the Vita draws it at rest; only the plugin's Motion Depth reads the gyroscope)
        let dt = st.last.map(|l| (secs - l).clamp(0.0, 0.25)).unwrap_or(0.0);
        st.last = Some(secs);
        st.wave.advance(dt);
        let px = st.wave.render(W as usize, H as usize);
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(W, H);
        for (d, s) in buf.make_mut_slice().iter_mut().zip(&px) {
            *d = Rgba8Pixel { r: s[0], g: s[1], b: s[2], a: s[3] };
        }
        Image::from_rgba8(buf)
    })
}

#[cfg(test)]
mod switch_tests {
    use super::*;

    #[test]
    fn slot_11_is_the_black_wave() {
        assert_eq!(vta_core::vita_wave_stock::NAMES[BLACK_WAVE as usize], "effects_black");
    }

    #[test]
    fn a_drawn_wave_waits_for_the_black_wave_then_fades_in() {
        let (a, b) = (stock(3), stock(5));
        let mut s = Switch::new(a, false);
        // stock to stock: a morph, the stock wave stays on
        s.step(b, false, 0.55);
        assert!(s.shown() && s.values() != a && s.values() != b);
        s.step(b, false, 1.0);
        assert_eq!(s.values(), b);
        // to a page with a WaveRender: black first, then off, then the gate opens over 0.3 s
        s.step(b, true, 1.0);
        assert!(s.shown() && s.gate() == 0.0);
        s.step(b, true, 0.2);
        assert!(s.shown(), "still on until the morph and the margin are over");
        s.step(b, true, 0.1);
        assert!(!s.shown());
        assert!(s.gate() > 0.0 && s.gate() < 1.0);
        s.step(b, true, 0.3);
        assert_eq!(s.gate(), 1.0);
        // back to a stock page: on at once from black, the drawn wave gone at once
        s.step(a, false, 0.0);
        assert!(s.shown() && s.gate() == 0.0);
        assert_eq!(s.values(), stock(BLACK_WAVE));
    }
}
