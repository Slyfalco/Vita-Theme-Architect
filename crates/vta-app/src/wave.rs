//! The Vita's home screen background wave (theme.xml `m_waveType`, or a `CustomWave`), drawn for
//! the previews by vta-core's port of the Vita's own wave renderer (`vita_wave`): the stock waves'
//! real values, the moving FFT water, the lit wave and its sky.

use std::cell::RefCell;
use std::collections::HashMap;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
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
    /// How each preview's Vita is tilted (the mouse over it), x and y in -1..1.
    static TILT: RefCell<HashMap<Sim, (f32, f32)>> = RefCell::new(HashMap::new());
}

/// How far the mouse at a preview's edge tilts the Vita, of its full range.
const HAND: f32 = 0.35;

/// The mouse over a preview (x, y in 0..1 across it) tilts its Vita; `None` when it leaves.
pub fn set_tilt(sim: Sim, at: Option<(f32, f32)>) {
    TILT.with(|t| {
        let mut t = t.borrow_mut();
        match at {
            // the preview's edges are a hand's tilt, not the Vita's full range (flat on a table
            // or held upright)
            Some((x, y)) => t.insert(sim, ((x * 2.0 - 1.0) * HAND, (1.0 - y * 2.0) * HAND)),
            None => t.remove(&sim),
        };
    });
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
        st.wave.set_values(values);
        st.wave.set_tilt(TILT.with(|t| t.borrow().get(&sim).copied()));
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
