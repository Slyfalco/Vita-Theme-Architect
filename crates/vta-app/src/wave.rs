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

/// One frame of wave `from` morphing into `to` by `fade` (0..1), at `secs` on `sim`'s clock.
pub fn frame(sim: Sim, from: &WaveValues, to: &WaveValues, fade: f32, secs: f32) -> Image {
    let values = if from == to || fade >= 1.0 { *to } else { morph(from, to, fade) };
    frame_values(sim, values, secs)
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
