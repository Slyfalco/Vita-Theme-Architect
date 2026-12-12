//! Draws the plugin's effects for the app's previews (the Home Screen Studio canvas and the
//! creator's simulator). The particles move by vta-core's copy of the plugin's maths; this
//! only paints them, at the Vita's 960x544, into three see-through layers:
//! behind the page picture, behind the icons, and in front of the icons.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use vta_core::effects::{Attach, Emitter, EmitterSim};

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

struct Layer {
    emitter: Emitter,
    sim: EmitterSim,
    tex: Option<Rc<Tex>>,
}

/// The three see-through layers of one frame.
#[derive(Default, Clone)]
pub struct Frame {
    pub behind_picture: Image,
    pub behind_icons: Image,
    pub front: Image,
}

/// One page's running effects.
#[derive(Default)]
pub struct FxStage {
    layers: Vec<Layer>,
    textures: HashMap<PathBuf, Option<Rc<Tex>>>,
}

impl FxStage {
    /// Shows these effects (each with its picture's file). An effect already running keeps
    /// its particles and just takes the new settings, so edits show live; `restart` starts
    /// the page afresh, as when it comes into view on the Vita.
    pub fn set(&mut self, effects: Vec<(Emitter, PathBuf)>, restart: bool) {
        let mut old: Vec<Layer> = std::mem::take(&mut self.layers);
        for (e, path) in effects {
            let tex = self
                .textures
                .entry(path.clone())
                .or_insert_with(|| Tex::load(&path).map(Rc::new))
                .clone();
            let sim = match old.iter().position(|l| l.emitter.id == e.id) {
                Some(i) if !restart => old.swap_remove(i).sim,
                _ => EmitterSim::new(&e),
            };
            self.layers.push(Layer { emitter: e, sim, tex });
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
        for l in &mut self.layers {
            l.sim.step(&l.emitter, dt);
        }
    }

    pub fn render(&self) -> Frame {
        let mut bufs = [None, None, None];
        for l in &self.layers {
            let Some(tex) = &l.tex else { continue };
            let k = match (l.emitter.attach, l.emitter.front) {
                (Attach::BehindImage, _) => 0,
                (_, false) => 1,
                (_, true) => 2,
            };
            let buf = bufs[k].get_or_insert_with(|| vec![[0.0f32; 4]; (W * H) as usize]);
            for s in l.sim.sprites(&l.emitter, 1.0) {
                draw_sprite(buf, tex, s.x, s.y, s.size, s.rot, l.emitter.color, s.alpha);
            }
        }
        let [a, b, c] = bufs.map(|b| b.map(to_image).unwrap_or_default());
        Frame { behind_picture: a, behind_icons: b, front: c }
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
