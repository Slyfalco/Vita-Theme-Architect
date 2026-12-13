//! Draws the plugin's effects for the app's previews (the Home Screen Studio canvas and the
//! creator's simulator). The particles move by vta-core's copy of the plugin's maths; this
//! only paints them, at the Vita's 960x544, into three see-through layers:
//! behind the page picture, behind the icons, and in front of the icons.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use vta_core::effects::{Attach, Emitter, EmitterSim};
use vta_core::waverender::{self, Sky, WaveFx, WaveSim};

/// An effect as the previews show it.
pub enum StageFx {
    /// Particles, with their picture's file.
    Particles(Emitter, PathBuf),
    /// The plugin's own drawn wave (it takes the stock wave's place), with its sky and the sky's area.
    Wave { id: i32, fx: WaveFx, sky: Option<(Sky, [f32; 4])> },
}

impl StageFx {
    fn id(&self) -> i32 {
        match self {
            StageFx::Particles(e, _) => e.id,
            StageFx::Wave { id, .. } => *id,
        }
    }
}

const W: u32 = 960;
const H: u32 = 544;

type Px = Rgba8Pixel;

/// x / 255, rounded, for x up to 255 * 255 * 2.
#[inline]
fn div255(x: u32) -> u32 {
    (x + 128 + ((x + 128) >> 8)) >> 8
}

/// Puts premultiplied `s` (0..255 each) over `d`.
#[inline]
fn over(d: &mut Px, s: [u32; 4]) {
    if s[3] == 0 && s[0] | s[1] | s[2] == 0 {
        return;
    }
    let keep = 255 - s[3].min(255);
    d.r = (s[0] + div255(d.r as u32 * keep)).min(255) as u8;
    d.g = (s[1] + div255(d.g as u32 * keep)).min(255) as u8;
    d.b = (s[2] + div255(d.b as u32 * keep)).min(255) as u8;
    d.a = (s[3] + div255(d.a as u32 * keep)).min(255) as u8;
}

/// A picture, premultiplied RGBA.
struct Tex {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

impl Tex {
    fn load(path: &Path) -> Option<Tex> {
        let img = image::open(path).ok()?.to_rgba8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        Some(Tex::from_straight(img.as_raw(), w, h))
    }

    fn from_straight(raw: &[u8], w: usize, h: usize) -> Tex {
        let px = raw
            .chunks_exact(4)
            .map(|p| {
                let a = p[3] as u32;
                [div255(p[0] as u32 * a) as u8, div255(p[1] as u32 * a) as u8, div255(p[2] as u32 * a) as u8, p[3]]
            })
            .collect();
        Tex { w, h, px }
    }

    /// Bilinear sample at (u, v) in 0..1, premultiplied 0..255.
    #[inline]
    fn sample(&self, u: f32, v: f32) -> [u32; 4] {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let fx = ((x - x0 as f32) * 256.0) as u32;
        let fy = ((y - y0 as f32) * 256.0) as u32;
        let (a, b) = (self.px[y0 * self.w + x0], self.px[y0 * self.w + x1]);
        let (c, d) = (self.px[y1 * self.w + x0], self.px[y1 * self.w + x1]);
        let mut out = [0; 4];
        for i in 0..4 {
            let top = a[i] as u32 * (256 - fx) + b[i] as u32 * fx;
            let bot = c[i] as u32 * (256 - fx) + d[i] as u32 * fx;
            out[i] = (top * (256 - fy) + bot * fy + (1 << 15)) >> 16;
        }
        out
    }
}

enum Layer {
    Particles { emitter: Emitter, sim: EmitterSim, tex: Option<Rc<Tex>> },
    /// A drawn wave, and its sky and wave composited for the plugin frame it was last drawn at
    /// (the plugin draws 30 frames a second; the preview shows each until the next). `sky_from`:
    /// the sky it blends from (as last shown) and when that began, after a page switch handed
    /// another page's drawn wave over to it.
    Wave { id: i32, sim: WaveSim, sky: Option<(Sky, [f32; 4])>, sky_from: Option<(Sky, f32)>, cache: Option<(i32, Vec<Px>)> },
}

impl Layer {
    fn id(&self) -> i32 {
        match self {
            Layer::Particles { emitter, .. } => emitter.id,
            Layer::Wave { id, .. } => *id,
        }
    }

    /// On the wave layer (stays put like the wave), not on the page.
    fn on_wave_layer(&self) -> bool {
        match self {
            Layer::Particles { emitter, .. } => emitter.attach != Attach::Page,
            Layer::Wave { .. } => true,
        }
    }
}

/// The three see-through layers of one frame.
#[derive(Default, Clone)]
pub struct Frame {
    pub behind_picture: Image,
    pub behind_icons: Image,
    pub front: Image,
}

/// The effects of the page shown, and while the Vita switches pages, those of the page it
/// leaves, as the plugin runs them: the new page's effects fade in over the switch on top; the
/// old page's wave-layer effects stay under them, going as they come in (1 - f^2), and its page
/// effects fade out. A drawn wave on both pages (the same picture size and area) isn't faded:
/// the old one becomes the new one by the plugin's morph, its sky blending into the new sky.
#[derive(Default)]
pub struct FxStage {
    layers: Vec<Layer>,
    leaving: Vec<Layer>,
    /// how far the page shown has faded in (1: in)
    fade: f32,
    /// effects shown at full strength through the switch (a drawn wave handed over)
    full: Vec<i32>,
    clock: f32,
    textures: HashMap<PathBuf, Option<Rc<Tex>>>,
    /// The music this frame (the sim's BGM, measured as the plugin does), while it plays.
    bands: Option<crate::music::Bands>,
}

fn same_area(a: &[f32; 4], b: &[f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 0.5)
}

/// A sky part way to another (eased both ends, as the plugin's sky_params).
fn sky_mix(a: &Sky, b: &Sky, u: f32) -> Sky {
    let u = u.clamp(0.0, 1.0);
    let u = u * u * (3.0 - 2.0 * u);
    let m3 = |x: [f32; 3], y: [f32; 3]| std::array::from_fn(|n| x[n] + (y[n] - x[n]) * u);
    Sky { top: m3(a.top, b.top), horizon: m3(a.horizon, b.horizon), bottom: m3(a.bottom, b.bottom), at: a.at + (b.at - a.at) * u, ..*b }
}

impl FxStage {
    /// Shows these effects (each with its picture's file). An effect already running keeps
    /// its particles and just takes the new settings, so edits show live; `switch`: the Vita
    /// moved to this page, so it comes in as on the console (see the struct).
    pub fn set(&mut self, effects: Vec<StageFx>, switch: bool) {
        let mut old: Vec<Layer> = std::mem::take(&mut self.layers);
        let mut handed: Option<(WaveSim, Option<Sky>)> = None;
        if switch {
            self.full.clear();
            // the old page's drawn wave morphs into the new page's (the plugin's handover)
            if let Some(StageFx::Wave { fx, .. }) = effects.iter().find(|f| matches!(f, StageFx::Wave { .. })) {
                if let Some(i) = old.iter().position(|l| matches!(l, Layer::Wave { sim, .. } if same_area(&sim.fx().area, &fx.area))) {
                    if let Layer::Wave { mut sim, sky, sky_from, .. } = old.remove(i) {
                        let shown = sky.map(|(y, _)| match sky_from {
                            Some((from, t0)) => sky_mix(&from, &y, (self.clock - t0) / crate::wave::SWITCH_SECS),
                            None => y,
                        });
                        if sim.morph(fx, crate::wave::SWITCH_SECS) {
                            handed = Some((sim, shown));
                        }
                    }
                }
            }
            // (a switch during a switch: the page that was leaving is gone)
            self.leaving = old;
            old = Vec::new();
            self.fade = 0.0;
        }
        for fx in effects {
            let keep = old.iter().position(|l| l.id() == fx.id());
            let kept = keep.map(|i| old.swap_remove(i));
            let layer = match (fx, kept) {
                (StageFx::Particles(e, path), kept) => {
                    let tex = self
                        .textures
                        .entry(path.clone())
                        .or_insert_with(|| Tex::load(&path).map(Rc::new))
                        .clone();
                    let sim = match kept {
                        Some(Layer::Particles { sim, .. }) => sim,
                        _ => EmitterSim::new(&e),
                    };
                    Layer::Particles { emitter: e, sim, tex }
                }
                (StageFx::Wave { id, fx, sky }, Some(Layer::Wave { mut sim, sky_from, .. })) => {
                    sim.set(&fx);
                    Layer::Wave { id, sim, sky, sky_from, cache: None }
                }
                (StageFx::Wave { id, fx, sky }, _) => match handed.take() {
                    Some((sim, shown)) => {
                        self.full.push(id);
                        let sky_from = shown.map(|y| (y, self.clock));
                        Layer::Wave { id, sim, sky, sky_from, cache: None }
                    }
                    None => match WaveSim::new(&fx) {
                        Some(sim) => Layer::Wave { id, sim, sky, sky_from: None, cache: None },
                        None => continue,
                    },
                },
            };
            self.layers.push(layer);
        }
    }

    /// Straight to the page shown, no transition (the preview was away or locked).
    pub fn settle(&mut self) {
        self.fade = 1.0;
        self.leaving.clear();
        self.full.clear();
    }

    /// Forgets loaded pictures (one was replaced on disk).
    pub fn forget_pictures(&mut self) {
        self.textures.clear();
    }

    /// Nothing to show (the page has no effects and none are leaving).
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty() && self.leaving.is_empty()
    }

    /// The page shown replaces the stock wave (a drawn wave, or hideWave): the plugin switches
    /// the Vita to the black wave and then turns it off.
    pub fn hides_wave(&self) -> bool {
        self.layers.iter().any(|l| match l {
            Layer::Particles { emitter, .. } => emitter.hide_wave,
            Layer::Wave { .. } => true,
        })
    }

    pub fn step(&mut self, dt: f32) {
        let b = crate::music::bands();
        self.bands = b.playing.then_some(b);
        let m = |band: usize| self.bands.map(|b| b.band(band)).unwrap_or(0.0);
        let fading_in = self.fade < 1.0;
        self.clock += dt;
        self.fade = (self.fade + dt / crate::wave::SWITCH_SECS).min(1.0);
        let full = &self.full;
        for (l, new) in self.layers.iter_mut().map(|l| (l, true)).chain(self.leaving.iter_mut().map(|l| (l, false))) {
            match l {
                Layer::Particles { emitter, sim, .. } => {
                    // (start="afterFade": held still while its page fades in)
                    if new && fading_in && emitter.start_after_fade && !full.contains(&emitter.id) {
                        continue;
                    }
                    let boost = emitter.music_rate.map(|(b, k)| 1.0 + k * m(b)).unwrap_or(1.0);
                    sim.step_with(emitter, dt, boost)
                }
                Layer::Wave { sim, sky_from, cache, .. } => {
                    sim.step(dt);
                    if let Some((_, t0)) = sky_from {
                        // (new sky colours every frame while it blends)
                        *cache = None;
                        if self.clock - *t0 >= crate::wave::SWITCH_SECS {
                            *sky_from = None;
                        }
                    }
                }
            }
        }
        if self.fade >= 1.0 {
            self.leaving.clear();
        }
    }

    /// The frame; `gate`: how much of a drawn wave shows (none while the stock wave is on).
    pub fn render(&mut self, gate: f32) -> Frame {
        let mut bufs: [Option<SharedPixelBuffer<Px>>; 3] = [None, None, None];
        let bands = self.bands;
        let m = |band: usize| bands.map(|b| b.band(band)).unwrap_or(0.0);
        let (fade, clock) = (self.fade, self.clock);
        let full = &self.full;
        // the page leaving under the page coming in
        let leaving = self.leaving.iter_mut().map(|l| {
            let a = if l.on_wave_layer() { 1.0 - fade * fade } else { 1.0 - fade };
            (l, a)
        });
        let shown = self.layers.iter_mut().map(|l| {
            let a = if full.contains(&l.id()) { 1.0 } else { fade };
            (l, a)
        });
        for (l, alpha) in leaving.chain(shown) {
            if alpha <= 0.0 {
                continue;
            }
            match l {
                Layer::Particles { emitter, sim, tex } => {
                    let Some(tex) = tex else { continue };
                    let k = match (emitter.attach, emitter.front) {
                        (Attach::BehindImage, _) => 0,
                        (_, false) => 1,
                        (_, true) => 2,
                    };
                    let buf = bufs[k].get_or_insert_with(|| SharedPixelBuffer::new(W, H)).make_mut_slice();
                    // pulse="band size alpha": size x (1 + size x value), alpha x (1 - alpha + alpha x value)
                    let (ps, pa) = match emitter.pulse {
                        Some((b, size, alpha)) => (1.0 + size * m(b), (1.0 - alpha + alpha * m(b)).max(0.0)),
                        None => (1.0, 1.0),
                    };
                    for s in sim.sprites(emitter, alpha) {
                        draw_sprite(buf, tex, s.x, s.y, s.size * ps, s.rot, emitter.color, s.alpha * pa);
                    }
                }
                // the wave layer, behind the page picture, where the stock wave is (never
                // together with the stock wave: shown as the gate lets it)
                Layer::Wave { sim, sky, sky_from, cache, .. } => {
                    let a = alpha * gate;
                    if a <= 0.0 {
                        continue;
                    }
                    let frame = sim.frame();
                    if cache.as_ref().map(|c| c.0) != Some(frame) {
                        match bands {
                            Some(b) => waverender::set_music_bands(b.level, b.bass, b.mid, b.treble, b.beat, &b.bars),
                            None => waverender::set_music(None),
                        }
                        let mut px = vec![Px::default(); (W * H) as usize];
                        if let Some((y, area)) = sky {
                            let y = match sky_from {
                                Some((from, t0)) => sky_mix(from, y, (clock - *t0) / crate::wave::SWITCH_SECS),
                                None => *y,
                            };
                            draw_sky(&mut px, &y, *area);
                        }
                        let area = sim.fx().area;
                        let (w, h, raw) = sim.draw();
                        draw_picture(&mut px, &raw, w as usize, h as usize, area);
                        *cache = Some((frame, px));
                    }
                    let src = &cache.as_ref().unwrap().1;
                    let k = (a.clamp(0.0, 1.0) * 256.0) as u32;
                    let b = bufs[0].get_or_insert_with(|| SharedPixelBuffer::new(W, H));
                    for (d, s) in b.make_mut_slice().iter_mut().zip(src) {
                        let p = [s.r as u32, s.g as u32, s.b as u32, s.a as u32];
                        over(d, if k >= 256 { p } else { p.map(|v| (v * k) >> 8) });
                    }
                }
            }
        }
        let [a, b, c] = bufs.map(|b| b.map(Image::from_rgba8_premultiplied).unwrap_or_default());
        Frame { behind_picture: a, behind_icons: b, front: c }
    }
}

/// A WaveRender's sky: its gradient over its area (solid).
fn draw_sky(buf: &mut [Px], y: &Sky, area: [f32; 4]) {
    let (x0, y0) = (area[0].max(0.0) as usize, area[1].max(0.0) as u32);
    let x1 = ((area[0] + area[2]).max(0.0) as usize).min(W as usize);
    let y1 = ((area[1] + area[3]).max(0.0) as u32).min(H);
    if x0 >= x1 {
        return;
    }
    for py in y0..y1 {
        let f = ((py as f32 + 0.5 - area[1]) / area[3].max(1.0)).clamp(0.0, 1.0);
        let c = waverender::sky_at(y, f);
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let px = Px { r: q(c[0]), g: q(c[1]), b: q(c[2]), a: 255 };
        let row = py as usize * W as usize;
        buf[row + x0..row + x1].fill(px);
    }
}

/// A straight-RGBA picture stretched (bilinear) over `area`, blended over what's there.
fn draw_picture(buf: &mut [Px], raw: &[u8], w: usize, h: usize, area: [f32; 4]) {
    if w == 0 || h == 0 || area[2] <= 0.0 || area[3] <= 0.0 {
        return;
    }
    let tex = Tex::from_straight(raw, w, h);
    let (x0, y0) = (area[0].max(0.0) as u32, area[1].max(0.0) as u32);
    let x1 = ((area[0] + area[2]).ceil().max(0.0) as u32).min(W);
    let y1 = ((area[1] + area[3]).ceil().max(0.0) as u32).min(H);
    for py in y0..y1 {
        let v = (py as f32 + 0.5 - area[1]) / area[3];
        let row = (py * W) as usize;
        for qx in x0..x1 {
            let u = (qx as f32 + 0.5 - area[0]) / area[2];
            over(&mut buf[row + qx as usize], tex.sample(u, v));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_sprite(buf: &mut [Px], tex: &Tex, cx: f32, cy: f32, size: f32, rot: f32, tint: [f32; 3], alpha: f32) {
    if size < 0.5 || alpha <= 0.0 {
        return;
    }
    let t = |v: f32| (v.clamp(0.0, 1.0) * alpha.clamp(0.0, 1.0) * 256.0) as u32;
    let (tr, tg, tb, ta) = (t(tint[0]), t(tint[1]), t(tint[2]), t(1.0));
    let (sin, cos) = rot.sin_cos();
    let half = size * 0.5 * (sin.abs() + cos.abs());
    let x0 = (cx - half).floor().max(0.0) as i32;
    let x1 = (cx + half).ceil().min(W as f32 - 1.0) as i32;
    let y0 = (cy - half).floor().max(0.0) as i32;
    let y1 = (cy + half).ceil().min(H as f32 - 1.0) as i32;
    let inv = 1.0 / size;
    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - cy;
        let row = (y as u32 * W) as usize;
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - cx;
            // into the picture's own (unturned) square
            let u = (dx * cos + dy * sin) * inv + 0.5;
            let v = (-dx * sin + dy * cos) * inv + 0.5;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let p = tex.sample(u, v);
            over(&mut buf[row + x as usize], [p[0] * tr >> 8, p[1] * tg >> 8, p[2] * tb >> 8, p[3] * ta >> 8]);
        }
    }
}

#[cfg(test)]
mod switch_tests {
    use super::*;
    use vta_core::theme::XmlNode;

    fn wave(i: usize, id: i32) -> StageFx {
        let XmlNode::Element { children, .. } = waverender::PRESETS[i].effect() else { unreachable!() };
        let wr = &children[0];
        StageFx::Wave { id, fx: waverender::read(wr).unwrap(), sky: waverender::read_sky(wr) }
    }

    #[test]
    fn a_drawn_wave_on_both_pages_morphs_instead_of_fading() {
        let mut st = FxStage::default();
        st.set(vec![wave(0, 1)], false);
        st.settle();
        // presets 0 and 1 share their area: handed over, shown at full, nothing leaving
        st.set(vec![wave(1, 2)], true);
        assert!(st.leaving.is_empty());
        assert_eq!(st.full, vec![2]);
        st.step(0.5);
        let _ = st.render(1.0);
    }

    #[test]
    fn otherwise_the_new_page_fades_in_over_the_old() {
        let mut st = FxStage::default();
        st.set(vec![wave(0, 1)], false);
        st.settle();
        st.set(vec![], true);
        assert_eq!(st.leaving.len(), 1);
        assert!(!st.hides_wave());
        st.step(crate::wave::SWITCH_SECS + 0.01);
        assert!(st.is_empty());
    }
}
