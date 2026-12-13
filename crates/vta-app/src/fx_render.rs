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
    /// (the plugin draws 30 frames a second; the preview shows each until the next).
    Wave { id: i32, sim: WaveSim, sky: Option<(Sky, [f32; 4])>, cache: Option<(i32, Vec<Px>)> },
}

impl Layer {
    fn id(&self) -> i32 {
        match self {
            Layer::Particles { emitter, .. } => emitter.id,
            Layer::Wave { id, .. } => *id,
        }
    }
}

/// The three see-through layers of one frame.
#[derive(Default, Clone)]
pub struct Frame {
    pub behind_picture: Image,
    pub behind_icons: Image,
    pub front: Image,
    /// The page's stock wave is off (a drawn wave or a backdrop takes its place).
    pub hides_wave: bool,
}

/// One page's running effects.
#[derive(Default)]
pub struct FxStage {
    layers: Vec<Layer>,
    textures: HashMap<PathBuf, Option<Rc<Tex>>>,
    /// The music this frame (the sim's BGM, measured as the plugin does), while it plays.
    bands: Option<crate::music::Bands>,
}

impl FxStage {
    /// Shows these effects (each with its picture's file). An effect already running keeps
    /// its particles and just takes the new settings, so edits show live; `restart` starts
    /// the page afresh, as when it comes into view on the Vita.
    pub fn set(&mut self, effects: Vec<StageFx>, restart: bool) {
        let mut old: Vec<Layer> = std::mem::take(&mut self.layers);
        for fx in effects {
            let keep = if restart { None } else { old.iter().position(|l| l.id() == fx.id()) };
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
                (StageFx::Wave { id, fx, sky }, Some(Layer::Wave { mut sim, .. })) => {
                    sim.set(&fx);
                    Layer::Wave { id, sim, sky, cache: None }
                }
                (StageFx::Wave { id, fx, sky }, _) => match WaveSim::new(&fx) {
                    Some(sim) => Layer::Wave { id, sim, sky, cache: None },
                    None => continue,
                },
            };
            self.layers.push(layer);
        }
    }

    /// Forgets loaded pictures (one was replaced on disk).
    pub fn forget_pictures(&mut self) {
        self.textures.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub fn step(&mut self, dt: f32) {
        let b = crate::music::bands();
        self.bands = b.playing.then_some(b);
        let m = |band: usize| self.bands.map(|b| b.band(band)).unwrap_or(0.0);
        for l in &mut self.layers {
            match l {
                Layer::Particles { emitter, sim, .. } => {
                    let boost = emitter.music_rate.map(|(b, k)| 1.0 + k * m(b)).unwrap_or(1.0);
                    sim.step_with(emitter, dt, boost)
                }
                Layer::Wave { sim, .. } => sim.step(dt),
            }
        }
    }

    pub fn render(&mut self) -> Frame {
        let mut bufs: [Option<SharedPixelBuffer<Px>>; 3] = [None, None, None];
        let mut hides_wave = false;
        let bands = self.bands;
        let m = |band: usize| bands.map(|b| b.band(band)).unwrap_or(0.0);
        for l in &mut self.layers {
            match l {
                Layer::Particles { emitter, sim, tex } => {
                    hides_wave |= emitter.hide_wave;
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
                    for s in sim.sprites(emitter, 1.0) {
                        draw_sprite(buf, tex, s.x, s.y, s.size * ps, s.rot, emitter.color, s.alpha * pa);
                    }
                }
                // the wave layer, behind the page picture, where the stock wave is
                Layer::Wave { sim, sky, cache, .. } => {
                    hides_wave = true;
                    let frame = sim.frame();
                    if cache.as_ref().map(|c| c.0) != Some(frame) {
                        match bands {
                            Some(b) => waverender::set_music_bands(b.level, b.bass, b.mid, b.treble, b.beat, &b.bars),
                            None => waverender::set_music(None),
                        }
                        let mut px = vec![Px::default(); (W * H) as usize];
                        if let Some((y, area)) = sky {
                            draw_sky(&mut px, y, *area);
                        }
                        let area = sim.fx().area;
                        let (w, h, raw) = sim.draw();
                        draw_picture(&mut px, &raw, w as usize, h as usize, area);
                        *cache = Some((frame, px));
                    }
                    let src = &cache.as_ref().unwrap().1;
                    match &mut bufs[0] {
                        None => {
                            let mut b = SharedPixelBuffer::new(W, H);
                            b.make_mut_slice().copy_from_slice(src);
                            bufs[0] = Some(b);
                        }
                        Some(b) => {
                            for (d, s) in b.make_mut_slice().iter_mut().zip(src) {
                                over(d, [s.r as u32, s.g as u32, s.b as u32, s.a as u32]);
                            }
                        }
                    }
                }
            }
        }
        let [a, b, c] = bufs.map(|b| b.map(Image::from_rgba8_premultiplied).unwrap_or_default());
        Frame { behind_picture: a, behind_icons: b, front: c, hides_wave }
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
