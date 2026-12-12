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

/// A picture, premultiplied RGBA as floats 0..1.
struct Tex {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Tex {
    fn load(path: &Path) -> Option<Tex> {
        let img = image::open(path).ok()?.to_rgba8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let px = img
            .pixels()
            .map(|p| {
                let a = p[3] as f32 / 255.0;
                [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]
            })
            .collect();
        Some(Tex { w, h, px })
    }

    /// Bilinear sample at (u, v) in 0..1.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |x: usize, y: usize| self.px[y * self.w + x];
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        let mut out = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bot = c[i] + (d[i] - c[i]) * fx;
            out[i] = top + (bot - top) * fy;
        }
        out
    }
}

enum Layer {
    Particles { emitter: Emitter, sim: EmitterSim, tex: Option<Rc<Tex>> },
    Wave { id: i32, sim: WaveSim, sky: Option<(Sky, [f32; 4])> },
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
    /// Play along to a made-up tune (so music settings can be seen), and its clock.
    pub music: bool,
    clock: f32,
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
                    Layer::Wave { id, sim, sky }
                }
                (StageFx::Wave { id, fx, sky }, _) => match WaveSim::new(&fx) {
                    Some(sim) => Layer::Wave { id, sim, sky },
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
        self.clock += dt;
        for l in &mut self.layers {
            match l {
                Layer::Particles { emitter, sim, .. } => sim.step(emitter, dt),
                Layer::Wave { sim, .. } => sim.step(dt),
            }
        }
    }

    pub fn render(&mut self) -> Frame {
        let mut bufs = [None, None, None];
        let mut hides_wave = false;
        waverender::set_music(self.music.then_some(self.clock));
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
                    let buf = bufs[k].get_or_insert_with(|| vec![[0.0f32; 4]; (W * H) as usize]);
                    for s in sim.sprites(emitter, 1.0) {
                        draw_sprite(buf, tex, s.x, s.y, s.size, s.rot, emitter.color, s.alpha);
                    }
                }
                // the wave layer, behind the page picture, where the stock wave is
                Layer::Wave { sim, sky, .. } => {
                    hides_wave = true;
                    let buf = bufs[0].get_or_insert_with(|| vec![[0.0f32; 4]; (W * H) as usize]);
                    if let Some((y, area)) = sky {
                        draw_sky(buf, y, *area);
                    }
                    let area = sim.fx().area;
                    let (w, h, px) = sim.draw();
                    draw_picture(buf, &px, w as usize, h as usize, area);
                }
            }
        }
        let [a, b, c] = bufs.map(|b| b.map(to_image).unwrap_or_default());
        Frame { behind_picture: a, behind_icons: b, front: c, hides_wave }
    }
}

/// A WaveRender's sky: its gradient over its area (solid).
fn draw_sky(buf: &mut [[f32; 4]], y: &Sky, area: [f32; 4]) {
    let (x0, y0) = (area[0].max(0.0) as u32, area[1].max(0.0) as u32);
    let x1 = ((area[0] + area[2]) as u32).min(W);
    let y1 = ((area[1] + area[3]) as u32).min(H);
    for py in y0..y1 {
        let f = ((py as f32 + 0.5 - area[1]) / area[3].max(1.0)).clamp(0.0, 1.0);
        let c = waverender::sky_at(y, f);
        for px in x0..x1 {
            let d = &mut buf[(py * W + px) as usize];
            *d = [c[0], c[1], c[2], 1.0];
        }
    }
}

/// A straight-RGBA picture stretched (bilinear) over `area`, blended over what's there.
fn draw_picture(buf: &mut [[f32; 4]], px: &[u8], w: usize, h: usize, area: [f32; 4]) {
    if w == 0 || h == 0 {
        return;
    }
    let tex = Tex {
        w,
        h,
        px: px
            .chunks(4)
            .map(|p| {
                let a = p[3] as f32 / 255.0;
                [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]
            })
            .collect(),
    };
    let (x0, y0) = (area[0].max(0.0) as u32, area[1].max(0.0) as u32);
    let x1 = ((area[0] + area[2]).ceil() as u32).min(W);
    let y1 = ((area[1] + area[3]).ceil() as u32).min(H);
    for py in y0..y1 {
        let v = (py as f32 + 0.5 - area[1]) / area[3];
        for qx in x0..x1 {
            let u = (qx as f32 + 0.5 - area[0]) / area[2];
            let s = tex.sample(u, v);
            let d = &mut buf[(py * W + qx) as usize];
            let keep = 1.0 - s[3];
            for i in 0..4 {
                d[i] = s[i] + d[i] * keep;
            }
        }
    }
}

fn draw_sprite(buf: &mut [[f32; 4]], tex: &Tex, cx: f32, cy: f32, size: f32, rot: f32, tint: [f32; 3], alpha: f32) {
    if size < 0.5 || alpha <= 0.0 {
        return;
    }
    let (sin, cos) = rot.sin_cos();
    let half = size * 0.5 * (sin.abs() + cos.abs());
    let x0 = (cx - half).floor().max(0.0) as i32;
    let x1 = (cx + half).ceil().min(W as f32 - 1.0) as i32;
    let y0 = (cy - half).floor().max(0.0) as i32;
    let y1 = (cy + half).ceil().min(H as f32 - 1.0) as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            // into the picture's own (unturned) square
            let u = (dx * cos + dy * sin) / size + 0.5;
            let v = (-dx * sin + dy * cos) / size + 0.5;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let p = tex.sample(u, v);
            let src = [p[0] * tint[0] * alpha, p[1] * tint[1] * alpha, p[2] * tint[2] * alpha, p[3] * alpha];
            let d = &mut buf[(y as u32 * W + x as u32) as usize];
            let keep = 1.0 - src[3];
            for i in 0..4 {
                d[i] = src[i] + d[i] * keep;
            }
        }
    }
}

fn to_image(buf: Vec<[f32; 4]>) -> Image {
    let mut px = SharedPixelBuffer::<Rgba8Pixel>::new(W, H);
    for (o, p) in px.make_mut_slice().iter_mut().zip(&buf) {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        *o = Rgba8Pixel { r: q(p[0]), g: q(p[1]), b: q(p[2]), a: q(p[3]) };
    }
    Image::from_rgba8_premultiplied(px)
}
