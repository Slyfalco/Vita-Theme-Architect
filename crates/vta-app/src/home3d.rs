//! The simulators' home screen icons, drawn the way the Vita draws them: every bubble (its
//! face and its label) is a flat widget placed, scaled and turned in 3D and seen through
//! Paf's UI camera. Where they are comes from the plugin's own maths (vta_core::home_anim:
//! scroll effects, Icon Placement, Motion Depth); the stock idle sway, the zoom in and out
//! and the press are the console's own, measured from recordings.
//!
//! Paf's camera for the UI (Paf's camera set-up, flag 2): horizontal field of view
//! 0x3F4D87AC rad (46 degrees) over the 960 px screen, so the eye is 480 / tan(23 deg) px in
//! front of the z = 0 plane where 1 unit is 1 pixel. A widget's turn is Paf's
//! quaternion::FromEulerAnglesYXZ (q = qY qX qZ: z first, then x, then y).

use std::cell::RefCell;
use std::collections::HashMap;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use slint::{Image, Model, Rgba8Pixel, SharedPixelBuffer};
use vta_core::home_anim::{Home, HomeAnims, PAGE_H};

use crate::{BubbleHit, HomeFrame, SimBubble};

const SCREEN_W: f32 = 960.0;
const SCREEN_H: f32 = 544.0;
/// The icon container's centre below the screen's (the grid measured on the console).
const PAGE_CY: f32 = -24.0;
/// The bubble's picture, Vita pixels across.
const FACE: f32 = 128.0;
/// Texture pixels per Vita pixel.
const TEX_K: f32 = 2.0;
/// The label: its centre below the bubble's, the box's width and the font size (Vita px).
const LABEL_DY: f32 = 69.6;
const LABEL_W: f32 = 230.4;
const LABEL_H: f32 = 32.0;
const LABEL_EM: f32 = 18.5;

fn eye() -> f32 {
    480.0 / (f32::from_bits(0x3F4D_87AC) * 0.5).tan()
}

// ------------------------------------------------------------------ 3D

/// An affine transform: rows of [x y z | t].
type Aff = [[f32; 4]; 3];

fn mul(a: &Aff, b: &Aff) -> Aff {
    let mut r = [[0.0; 4]; 3];
    for i in 0..3 {
        for j in 0..4 {
            r[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + if j == 3 { a[i][3] } else { 0.0 };
        }
    }
    r
}

fn translate(x: f32, y: f32, z: f32) -> Aff {
    [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]]
}

fn scale(sx: f32, sy: f32) -> Aff {
    [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]
}

/// Paf's Euler turn: Ry * Rx * Rz.
fn rotate(rx: f32, ry: f32, rz: f32) -> Aff {
    let (sx, cx) = rx.sin_cos();
    let (sy, cy) = ry.sin_cos();
    let (sz, cz) = rz.sin_cos();
    let x: Aff = [[1.0, 0.0, 0.0, 0.0], [0.0, cx, -sx, 0.0], [0.0, sx, cx, 0.0]];
    let y: Aff = [[cy, 0.0, sy, 0.0], [0.0, 1.0, 0.0, 0.0], [-sy, 0.0, cy, 0.0]];
    let z: Aff = [[cz, -sz, 0.0, 0.0], [sz, cz, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    mul(&y, &mul(&x, &z))
}

/// A widget: placed at (x, y), turned, scaled about its centre.
fn widget(x: f32, y: f32, sx: f32, sy: f32, rx: f32, ry: f32, rz: f32) -> Aff {
    mul(&translate(x, y, 0.0), &mul(&rotate(rx, ry, rz), &scale(sx, sy)))
}

fn apply(m: &Aff, p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

fn inverse3(m: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let co = [e * i - f * h, f * g - d * i, d * h - e * g];
    let det = a * co[0] + b * co[1] + c * co[2];
    if det.abs() < 1e-12 {
        return None;
    }
    let k = 1.0 / det;
    Some([
        [co[0] * k, (c * h - b * i) * k, (b * f - c * e) * k],
        [co[1] * k, (a * i - c * g) * k, (c * d - a * f) * k],
        [co[2] * k, (b * g - a * h) * k, (a * e - b * d) * k],
    ])
}

// ------------------------------------------------------------------ textures

/// Premultiplied RGBA.
struct Tex {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

impl Tex {
    fn new(w: usize, h: usize) -> Tex {
        Tex { w, h, px: vec![[0; 4]; w * h] }
    }

    /// Bilinear, at texel coordinates; transparent outside.
    fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let get = |x: isize, y: isize| -> [f32; 4] {
            if x < 0 || y < 0 || x >= self.w as isize || y >= self.h as isize {
                return [0.0; 4];
            }
            let p = self.px[y as usize * self.w + x as usize];
            [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]
        };
        let (a, b, c, d) = (get(x0, y0), get(x0 + 1, y0), get(x0, y0 + 1), get(x0 + 1, y0 + 1));
        let mut o = [0.0; 4];
        for k in 0..4 {
            let top = a[k] + (b[k] - a[k]) * fx;
            let bot = c[k] + (d[k] - c[k]) * fx;
            o[k] = top + (bot - top) * fy;
        }
        o
    }
}

/// An image scaled to fit a `size` square, centred, premultiplied, with `pad` clear texels round it.
fn tex_from_image(img: &Image, size: usize, pad: usize) -> Tex {
    let mut t = Tex::new(size + 2 * pad, size + 2 * pad);
    let Some(buf) = img.to_rgba8() else { return t };
    let Some(src) = image::RgbaImage::from_raw(buf.width(), buf.height(), buf.as_bytes().to_vec()) else { return t };
    if src.width() == 0 || src.height() == 0 {
        return t;
    }
    let k = size as f32 / src.width().max(src.height()) as f32;
    let (w, h) = (((src.width() as f32 * k).round() as u32).max(1), ((src.height() as f32 * k).round() as u32).max(1));
    let small = image::imageops::resize(&src, w, h, image::imageops::FilterType::Triangle);
    let (ox, oy) = (pad + (size - w as usize) / 2, pad + (size - h as usize) / 2);
    for (x, y, p) in small.enumerate_pixels() {
        let a = p[3] as u32;
        t.px[(oy + y as usize) * t.w + ox + x as usize] =
            [(p[0] as u32 * a / 255) as u8, (p[1] as u32 * a / 255) as u8, (p[2] as u32 * a / 255) as u8, a as u8];
    }
    t
}

/// Straight colour over premultiplied texel.
fn over(dst: &mut [u8; 4], rgb: [f32; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    for k in 0..3 {
        dst[k] = (rgb[k] * 255.0 * a + dst[k] as f32 * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (a * 255.0 + dst[3] as f32 * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
}

fn premul_over(dst: &mut [u8; 4], src: [f32; 4]) {
    let a = src[3] / 255.0;
    for k in 0..4 {
        dst[k] = (src[k] + dst[k] as f32 * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
    }
}

/// A gradient's colour at `t` (stops: position, straight RGBA 0..1).
fn stops(t: f32, s: &[(f32, [f32; 4])]) -> [f32; 4] {
    if t <= s[0].0 {
        return s[0].1;
    }
    for w in s.windows(2) {
        if t <= w[1].0 {
            let k = (t - w[0].0) / (w[1].0 - w[0].0).max(1e-6);
            let mut o = [0.0; 4];
            for i in 0..4 {
                o[i] = w[0].1[i] + (w[1].1[i] - w[0].1[i]) * k;
            }
            return o;
        }
    }
    s[s.len() - 1].1
}

fn hex(v: u32) -> [f32; 4] {
    [((v >> 24) & 255) as f32 / 255.0, ((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0]
}

/// Coverage of a circle's edge at distance `r` (radius `edge`), one texel soft.
fn disc(r: f32, edge: f32) -> f32 {
    (edge - r + 0.5).clamp(0.0, 1.0)
}

/// The folder bubble (as the simulator always drew it): clear glass, a bright rim, its apps
/// as small bubbles in the open folder's rows, the outer ones cut by the rim, a highlight.
fn folder_tex(minis: &[Image], size: usize, pad: usize) -> Tex {
    let mut t = Tex::new(size + 2 * pad, size + 2 * pad);
    let s = size as f32;
    let c = s / 2.0;
    let r100 = s * std::f32::consts::FRAC_1_SQRT_2;
    let glass = [(0.0, hex(0xffffff20)), (0.45, hex(0xffffff26)), (0.60, hex(0xe6f3ff55)), (0.685, hex(0xffffffb0)), (0.707, hex(0xffffff70))];
    let clip = |x: f32, y: f32| disc(((x - c).powi(2) + (y - c).powi(2)).sqrt(), c);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let k = clip(fx, fy);
            if k <= 0.0 {
                continue;
            }
            let g = stops(((fx - c).powi(2) + (fy - c).powi(2)).sqrt() / r100, &glass);
            over(&mut t.px[(y + pad) * t.w + x + pad], [g[0], g[1], g[2]], g[3] * k);
        }
    }
    let mini = (s * 0.245).round();
    let step = (s * 0.30).round();
    for (j, m) in minis.iter().enumerate().take(10) {
        let col = if j < 3 { j as f32 - 1.0 } else if j < 7 { j as f32 - 3.0 - 1.5 } else { j as f32 - 7.0 - 1.0 };
        let row = if j < 3 { -0.27 } else if j < 7 { 0.02 } else { 0.31 };
        let mt = tex_from_image(m, mini as usize, 0);
        let (x0, y0) = (c + col * step - mini / 2.0, s * (0.5 + row) - mini / 2.0);
        for my in 0..mt.h {
            for mx in 0..mt.w {
                let (x, y) = (x0 + mx as f32, y0 + my as f32);
                if x < 0.0 || y < 0.0 || x >= s || y >= s {
                    continue;
                }
                let k = clip(x + 0.5, y + 0.5);
                let p = mt.px[my * mt.w + mx];
                let src = [p[0] as f32 * k, p[1] as f32 * k, p[2] as f32 * k, p[3] as f32 * k];
                premul_over(&mut t.px[(y as usize + pad) * t.w + x as usize + pad], src);
            }
        }
    }
    // the highlight across the top of the glass (a pill, fading down)
    let (hx, hy, hw, hh) = (s * 0.2, s * 0.05, s * 0.6, s * 0.3);
    let rr = hh / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            if fx < hx || fx > hx + hw || fy < hy || fy > hy + hh {
                continue;
            }
            let qx = (fx - (hx + rr)).max(0.0).min(hw - 2.0 * rr);
            let dx = fx - (hx + rr) - qx;
            let dy = fy - (hy + rr);
            let k = disc((dx * dx + dy * dy).sqrt(), rr) * clip(fx, fy);
            let a = 0x48 as f32 / 255.0 * (1.0 - (fy - hy) / hh);
            over(&mut t.px[(y + pad) * t.w + x + pad], [1.0, 1.0, 1.0], a * k);
        }
    }
    t
}

/// A game placeholder: a plain white glass disc.
fn game_tex(size: usize, pad: usize) -> Tex {
    let mut t = Tex::new(size + 2 * pad, size + 2 * pad);
    let s = size as f32;
    let d = s * 0.9;
    let r100 = d * std::f32::consts::FRAC_1_SQRT_2;
    let g = [(0.0, hex(0xffffffff)), (0.55, hex(0xf2f2f2ff)), (1.0, hex(0xc9c9c9ff))];
    for y in 0..size {
        for x in 0..size {
            let r = ((x as f32 + 0.5 - s / 2.0).powi(2) + (y as f32 + 0.5 - s / 2.0).powi(2)).sqrt();
            let k = disc(r, d / 2.0);
            if k > 0.0 {
                let c = stops(r / r100, &g);
                over(&mut t.px[(y + pad) * t.w + x + pad], [c[0], c[1], c[2]], c[3] * k);
            }
        }
    }
    t
}

fn font() -> FontRef<'static> {
    FontRef::try_from_slice(include_bytes!("../ui/fonts/Inter-Regular.ttf")).expect("the bundled font")
}

/// A label as the simulator draws it: the text centred in its box (cut short with an ellipsis
/// when too long), in the page's font colour over the console's soft shadow.
fn label_tex(text: &str, color: [f32; 3]) -> Tex {
    let f = font();
    let em = LABEL_EM * TEX_K;
    let sf = f.as_scaled(PxScale::from(em * f.height_unscaled() / f.units_per_em().unwrap_or(2048.0)));
    let (w, h) = ((LABEL_W * TEX_K) as usize, (LABEL_H * TEX_K) as usize);
    let width = |s: &str| s.chars().map(|ch| sf.h_advance(f.glyph_id(ch))).sum::<f32>();
    let mut s: String = text.to_string();
    if width(&s) > w as f32 {
        let mut chars: Vec<char> = text.chars().collect();
        while !chars.is_empty() && width(&(chars.iter().collect::<String>() + "\u{2026}")) > w as f32 {
            chars.pop();
        }
        s = chars.into_iter().collect::<String>() + "\u{2026}";
    }
    let mut mask = vec![0f32; w * h];
    let line = sf.ascent() - sf.descent();
    let base = (h as f32 - line) / 2.0 + sf.ascent();
    let mut x = (w as f32 - width(&s)) / 2.0;
    for ch in s.chars() {
        let id = f.glyph_id(ch);
        let g = id.with_scale_and_position(sf.scale(), ab_glyph::point(x, base));
        x += sf.h_advance(id);
        if let Some(o) = f.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, c| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                    let m = &mut mask[py as usize * w + px as usize];
                    *m = (*m + c).min(1.0);
                }
            });
        }
    }
    let at = |x: f32, y: f32| -> f32 {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let g = |x: isize, y: isize| if x < 0 || y < 0 || x >= w as isize || y >= h as isize { 0.0 } else { mask[y as usize * w + x as usize] };
        let (x0, y0) = (x0 as isize, y0 as isize);
        let top = g(x0, y0) + (g(x0 + 1, y0) - g(x0, y0)) * fx;
        let bot = g(x0, y0 + 1) + (g(x0 + 1, y0 + 1) - g(x0, y0 + 1)) * fx;
        top + (bot - top) * fy
    };
    const RING: [[f32; 2]; 12] =
        [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0], [0.7, 0.7], [-0.7, 0.7], [0.7, -0.7], [-0.7, -0.7], [2.0, 0.4], [-2.0, 0.4], [0.4, 2.0], [0.4, -2.0]];
    let mut t = Tex::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0f32;
            for o in RING {
                let c = at(x as f32 - o[0] * 1.1 * TEX_K, y as f32 - o[1] * 1.1 * TEX_K) * (0x24 as f32 / 255.0);
                a = a + c * (1.0 - a);
            }
            let p = &mut t.px[y * w + x];
            over(p, [0.0, 0.0, 0.0], a);
            over(p, color, mask[y * w + x]);
        }
    }
    t
}

// ------------------------------------------------------------------ drawing

/// One drawn quad, kept for tapping: the screen-to-quad mapping and its rectangle.
struct Drawn {
    bubble: usize,
    inv: [[f32; 3]; 3],
    centre: [f32; 2],
}

struct Target<'a> {
    px: &'a mut [u8],
    w: usize,
    h: usize,
    /// output pixels per Vita pixel
    kx: f32,
    ky: f32,
    d: f32,
}

/// Draws `tex` over the local rectangle (left, top, width, height; y up) of the widget `m`.
/// Returns the screen-to-texture mapping (texture units 0..1).
fn draw(t: &mut Target, tex: &Tex, m: &Aff, rect: [f32; 4], alpha: f32, tint: [f32; 3]) -> Option<[[f32; 3]; 3]> {
    if alpha <= 0.002 {
        return None;
    }
    let [l, top, rw, rh] = rect;
    let o = apply(m, [l, top, 0.0]);
    let lin = |v: [f32; 3]| [m[0][0] * v[0] + m[0][1] * v[1], m[1][0] * v[0] + m[1][1] * v[1], m[2][0] * v[0] + m[2][1] * v[1]];
    let u = lin([rw, 0.0, 0.0]);
    let v = lin([0.0, -rh, 0.0]);
    let (cx, cy, d) = (t.w as f32 / 2.0, t.h as f32 / 2.0, t.d);
    let (kx, ky) = (t.kx, t.ky);
    let hm = [
        [-cx * u[2] + kx * d * u[0], -cx * v[2] + kx * d * v[0], cx * (d - o[2]) + kx * d * o[0]],
        [-cy * u[2] - ky * d * u[1], -cy * v[2] - ky * d * v[1], cy * (d - o[2]) - ky * d * o[1]],
        [-u[2], -v[2], d - o[2]],
    ];
    // corners in front of the eye (Paf's near plane is 100 px away)
    let mut xs = [0f32; 4];
    let mut ys = [0f32; 4];
    for (i, (a, b)) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].iter().enumerate() {
        let w = hm[2][0] * a + hm[2][1] * b + hm[2][2];
        if w < 100.0 {
            return None;
        }
        xs[i] = (hm[0][0] * a + hm[0][1] * b + hm[0][2]) / w;
        ys[i] = (hm[1][0] * a + hm[1][1] * b + hm[1][2]) / w;
    }
    let inv = inverse3(hm)?;
    let x0 = xs.iter().copied().fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let x1 = (xs.iter().copied().fold(f32::MIN, f32::max).ceil() as isize).clamp(0, t.w as isize) as usize;
    let y0 = ys.iter().copied().fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let y1 = (ys.iter().copied().fold(f32::MIN, f32::max).ceil() as isize).clamp(0, t.h as isize) as usize;
    let (tw, th) = (tex.w as f32, tex.h as f32);
    let plain = tint == [1.0, 1.0, 1.0];
    for y in y0..y1 {
        let fy = y as f32 + 0.5;
        for x in x0..x1 {
            let fx = x as f32 + 0.5;
            let q = inv[2][0] * fx + inv[2][1] * fy + inv[2][2];
            if q.abs() < 1e-9 {
                continue;
            }
            let a = (inv[0][0] * fx + inv[0][1] * fy + inv[0][2]) / q;
            let b = (inv[1][0] * fx + inv[1][1] * fy + inv[1][2]) / q;
            if !(0.0..=1.0).contains(&a) || !(0.0..=1.0).contains(&b) {
                continue;
            }
            let mut s = tex.sample(a * tw - 0.5, b * th - 0.5);
            if s[3] <= 0.0 {
                continue;
            }
            if !plain {
                for k in 0..3 {
                    s[k] *= tint[k];
                }
            }
            for k in 0..4 {
                s[k] *= alpha;
            }
            let i = (y * t.w + x) * 4;
            let ia = 1.0 - s[3] / 255.0;
            for k in 0..4 {
                t.px[i + k] = (s[k] + t.px[i + k] as f32 * ia).round().min(255.0) as u8;
            }
        }
    }
    Some(inv)
}

// ------------------------------------------------------------------ the simulators' state

#[derive(Default)]
struct Faces {
    /// per bubble: what it was made from, and the texture
    faces: Vec<Option<(Image, i32, Vec<Image>, Tex)>>,
    labels: HashMap<(String, [u8; 3]), Tex>,
}

struct Stage {
    home: Home,
    last_t: f32,
    drawn: Vec<Drawn>,
    out: (usize, usize),
    kx: f32,
    ky: f32,
}

thread_local! {
    static ANIMS: RefCell<HomeAnims> = RefCell::new(HomeAnims::default());
    static FACES: RefCell<Faces> = RefCell::new(Faces::default());
    static STAGES: RefCell<HashMap<i32, Stage>> = RefCell::new(HashMap::new());
}

/// The theme's animation settings (shown where the plugin's look is on).
pub fn set_anims(h: HomeAnims) {
    ANIMS.with(|a| *a.borrow_mut() = h);
}

const TEX_PAD: usize = 2;

fn face<'a>(faces: &'a mut Faces, i: usize, b: &SimBubble) -> &'a Tex {
    let minis: Vec<Image> = b.minis.iter().collect();
    if faces.faces.len() <= i {
        faces.faces.resize_with(i + 1, || None);
    }
    let fresh = match &faces.faces[i] {
        Some((img, kind, m, _)) => *img != b.icon || *kind != b.kind || *m != minis,
        None => true,
    };
    if fresh {
        let size = (FACE * TEX_K) as usize;
        let tex = match b.kind {
            1 => folder_tex(&minis, size, TEX_PAD),
            4 => game_tex(size, TEX_PAD),
            _ => tex_from_image(&b.icon, size, TEX_PAD),
        };
        faces.faces[i] = Some((b.icon.clone(), b.kind, minis, tex));
    }
    &faces.faces[i].as_ref().expect("made").3
}

fn rgb8(c: slint::Color) -> [u8; 3] {
    [c.red(), c.green(), c.blue()]
}

/// One frame of a simulator's home icons, drawn into an image the stage's size.
pub fn render(f: &HomeFrame, bubbles: &slint::ModelRc<SimBubble>, fonts: &slint::ModelRc<slint::Color>) -> Image {
    let (w, h) = (f.px_w.clamp(16, 2400) as usize, f.px_h.clamp(9, 1400) as usize);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let d = eye();
    let pages = f.page_count.max(1) as usize;
    let bubbles: Vec<SimBubble> = bubbles.iter().collect();
    // the home grid's icons, in the order Paf draws them (page by page)
    let home: Vec<usize> = (0..bubbles.len()).filter(|&i| bubbles[i].page >= 0 && (bubbles[i].page as usize) < pages).collect();
    let icons: Vec<(usize, usize)> = home.iter().map(|&i| (bubbles[i].page as usize, bubbles[i].slot.clamp(0, 9) as usize)).collect();
    let mut anims = if f.plugin { ANIMS.with(|a| a.borrow().clone()) } else { HomeAnims::default() };
    anims.depth_style = f.depth_style.clamp(0, 3) as u8;
    anims.depth_strength = f.depth_strength.clamp(0, 3) as u8;

    STAGES.with(|st| {
        let mut st = st.borrow_mut();
        let stage = st.entry(f.sim).or_insert_with(|| Stage { home: Home::new(), last_t: f.t, drawn: Vec::new(), out: (w, h), kx: 1.0, ky: 1.0 });
        let dt = ((f.t - stage.last_t) / 1000.0).clamp(0.0, 0.1);
        stage.last_t = f.t;
        let (page_out, icon_out) = stage.home.frame(&anims, f.plane * PAGE_H, pages, &icons, (f.motion_x, f.motion_y), dt);
        stage.drawn.clear();
        stage.out = (w, h);
        stage.kx = w as f32 / SCREEN_W;
        stage.ky = h as f32 / SCREEN_H;
        if !f.show {
            return;
        }

        // the stock idle sway: the whole home plane tilting slowly in 3D (a 12.55 s cycle)
        let sway = f.t / 12550.0 * std::f32::consts::TAU;
        let tilt_x = 0.129 * (sway + std::f32::consts::PI).cos();
        let tilt_y = 0.148 * (sway + 78f32.to_radians()).cos();
        let shift_x = 0.0034 * (sway + 6f32.to_radians()).cos();
        let shift_y = 0.0027 * (sway + 75f32.to_radians()).cos();
        let (pvx, pvy) = ((0.479 - 0.5) * SCREEN_W, SCREEN_H / 2.0 - 0.593 * SCREEN_H);
        let k = d / SCREEN_W;
        let ry = (-k * tilt_x).clamp(-1.0, 1.0).asin();
        let rx = (k * tilt_y).clamp(-1.0, 1.0).asin();
        let plane = mul(
            &translate(pvx + shift_x * SCREEN_W + f.home_x * SCREEN_W, pvy - shift_y * SCREEN_W, 0.0),
            &mul(&rotate(rx, ry, 0.0), &translate(-pvx, -pvy, 0.0)),
        );

        let mut target = Target { px: buf.make_mut_bytes(), w, h, kx: w as f32 / SCREEN_W, ky: h as f32 / SCREEN_H, d };
        FACES.with(|faces| {
            let mut faces = faces.borrow_mut();
            for (n, &i) in home.iter().enumerate() {
                let b = &bubbles[i];
                let page = &page_out[b.page as usize];
                // zooming in (after unlocking / closing an app) and away (opening one)
                let ip = ((f.t - f.intro_at - b.delay) / 380.0).clamp(0.0, 1.0);
                let ie = 1.0 - (1.0 - ip).powi(3);
                let zo = if f.away_at < 0.0 { 0.0 } else { ((f.t - f.away_at) / 220.0).clamp(0.0, 1.0) };
                let spread = (1.0 - ie) * 0.6 + zo * 0.5;
                let hidden = (i as i32 == f.la_index && !f.home_shown) || i as i32 == f.folder_index;
                let base_alpha = if hidden { 0.0 } else { (ip * 2.5).min(1.0) * (1.0 - zo) };
                let io = &icon_out[n];
                let alpha = base_alpha * io.alpha * page.card.alpha;
                if alpha <= 0.002 {
                    continue;
                }
                let press = if i as i32 == f.pressed { 0.9 } else { 1.0 } * f.mu_scale;
                let card = page.card;
                let m = mul(
                    &translate(0.0, 0.0, d * (1.0 - 1.0 / (1.0 + spread))),
                    &mul(
                        &plane,
                        &mul(
                            &translate(0.0, PAGE_CY + page.d, 0.0),
                            &mul(
                                &widget(card.x, card.y, card.sx, card.sy, card.rx, card.ry, card.rz),
                                &widget(io.x, io.y, io.sx * press, io.sy * press, io.rx, io.ry, io.rz),
                            ),
                        ),
                    ),
                );
                let tint = [f.mu_icon.red() as f32 / 255.0, f.mu_icon.green() as f32 / 255.0, f.mu_icon.blue() as f32 / 255.0];
                let half = FACE / 2.0 + TEX_PAD as f32 / TEX_K;
                let tex = face(&mut faces, i, b);
                if let Some(inv) = draw(&mut target, tex, &m, [-half, half, 2.0 * half, 2.0 * half], alpha, tint) {
                    let c = apply(&m, [0.0, 0.0, 0.0]);
                    let s = d / (d - c[2]);
                    stage.drawn.push(Drawn {
                        bubble: i,
                        inv,
                        centre: [(w as f32 / 2.0 + target.kx * c[0] * s) / w as f32, (h as f32 / 2.0 - target.ky * c[1] * s) / h as f32],
                    });
                }
                let col = fonts.row_data(b.page.max(0) as usize).unwrap_or(slint::Color::from_rgb_u8(255, 255, 255));
                let key = (b.label.to_string(), rgb8(col));
                let lt = faces.labels.entry(key).or_insert_with(|| {
                    label_tex(&b.label, [col.red() as f32 / 255.0, col.green() as f32 / 255.0, col.blue() as f32 / 255.0])
                });
                draw(&mut target, lt, &m, [-LABEL_W / 2.0, -LABEL_DY + LABEL_H / 2.0, LABEL_W, LABEL_H], alpha, [1.0; 3]);
            }
            if faces.labels.len() > 400 {
                faces.labels.clear();
            }
        });
    });
    Image::from_rgba8_premultiplied(buf)
}

/// Gives a window's simulators their home icons.
pub fn install(c: &crate::Creator) {
    c.on_sim_home_icons(|f, bubbles, fonts| render(&f, &bubbles, &fonts));
    c.on_sim_bubble_hit(hit);
}

/// The bubble drawn at (x, y) (fractions of the stage), with its centre; topmost first.
pub fn hit(sim: i32, x: f32, y: f32) -> BubbleHit {
    STAGES.with(|st| {
        let st = st.borrow();
        let Some(stage) = st.get(&sim) else { return BubbleHit { index: -1, x: 0.0, y: 0.0 } };
        let (w, h) = (stage.out.0 as f32, stage.out.1 as f32);
        let (px, py) = (x * w, y * h);
        for dr in stage.drawn.iter().rev() {
            let q = dr.inv[2][0] * px + dr.inv[2][1] * py + dr.inv[2][2];
            if q.abs() < 1e-9 {
                continue;
            }
            let a = (dr.inv[0][0] * px + dr.inv[0][1] * py + dr.inv[0][2]) / q - 0.5;
            let b = (dr.inv[1][0] * px + dr.inv[1][1] * py + dr.inv[1][2]) / q - 0.5;
            // inside the round bubble (the texture's 0..1 spans the face and its padding)
            if a * a + b * b < 0.25 * 0.97 {
                return BubbleHit { index: dr.bubble as i32, x: dr.centre[0], y: dr.centre[1] };
            }
        }
        BubbleHit { index: -1, x: 0.0, y: 0.0 }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vta_core::home_anim::HOME_SLOTS;

    #[test]
    fn the_ui_camera_puts_the_eye_at_1131_px() {
        assert!((eye() - 1130.8).abs() < 0.5, "{}", eye());
    }

    #[test]
    fn paf_turns_z_then_x_then_y() {
        // (0,1,0) turned 90 deg about z goes to (-1,0,0); then 90 deg about y to (0,0,1)
        let m = rotate(0.0, std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
        let p = apply(&m, [0.0, 1.0, 0.0]);
        assert!((p[0]).abs() < 1e-5 && (p[1]).abs() < 1e-5 && (p[2] - 1.0).abs() < 1e-5, "{p:?}");
    }

    /// Frames to look at: VTA_H3D_OUT=<dir> cargo test -p vta-app home3d_frames -- --ignored
    #[test]
    #[ignore]
    fn home3d_frames() {
        use slint::{ModelRc, VecModel};
        use vta_core::home_anim::Anim;
        let Ok(out) = std::env::var("VTA_H3D_OUT") else { return };
        let icon = |name: &str| {
            let p = format!("{}/../../Assets/SimIcons/{name}", env!("CARGO_MANIFEST_DIR"));
            let img = image::open(p).unwrap().to_rgba8();
            let flat = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height()));
            crate::sim_art::sphere(&flat)
        };
        let names = ["icon_video.png", "icon_music.png", "icon_photos.png", "icon_email.png", "icon_calendar.png", "icon_near.png", "icon_settings.png", "icon_web.png", "icon_trophy.png", "icon_friend.png"];
        let mut bubbles = Vec::new();
        for page in 0..2 {
            for (slot, n) in names.iter().enumerate() {
                bubbles.push(SimBubble {
                    page,
                    slot: slot as i32,
                    icon: icon(n),
                    label: n.trim_start_matches("icon_").trim_end_matches(".png").into(),
                    kind: 0,
                    minis: ModelRc::new(VecModel::from(Vec::<Image>::new())),
                    mini_labels: ModelRc::new(VecModel::from(Vec::<slint::SharedString>::new())),
                    delay: 0.0,
                });
            }
        }
        let bubbles = ModelRc::new(VecModel::from(bubbles));
        let fonts = ModelRc::new(VecModel::from(vec![slint::Color::from_rgb_u8(255, 255, 255); 2]));
        let fx = |e: &str| Anim { id: 1, fx: vec![vta_core::plugin_settings::SCROLL_EFFECTS.iter().position(|x| *x == e).unwrap()], ..Anim::default() };
        let cases: Vec<(&str, HomeAnims, f32, (f32, f32), i32)> = vec![
            ("rest", HomeAnims::default(), 0.0, (0.0, 0.0), 0),
            ("cube_in", HomeAnims { anims: vec![fx("cube_in")], default: 1, ..HomeAnims::default() }, 0.35, (0.0, 0.0), 0),
            ("card", HomeAnims { anims: vec![fx("card")], default: 1, ..HomeAnims::default() }, 0.3, (0.0, 0.0), 0),
            ("stairs", HomeAnims { anims: vec![fx("stairs")], default: 1, ..HomeAnims::default() }, 0.4, (0.0, 0.0), 0),
            ("vortex", HomeAnims { anims: vec![fx("vortex")], default: 1, ..HomeAnims::default() }, 0.3, (0.0, 0.0), 0),
            ("sphere", HomeAnims { layout: 2, layout_strength: 2, ..HomeAnims::default() }, 0.0, (0.0, 0.0), 0),
            ("book", HomeAnims { layout: 1, layout_strength: 2, ..HomeAnims::default() }, 0.0, (0.0, 0.0), 0),
            ("depth_turn", HomeAnims::default(), 0.0, (0.3, 0.35), 3),
        ];
        for (k, (name, anims, plane, motion, depth)) in cases.into_iter().enumerate() {
            set_anims(anims);
            let mut img = Image::default();
            // a run of frames up to the one shown (the swipe starts at rest, layouts ease in)
            for i in 0..=40 {
                let p = if i < 40 { plane * i as f32 / 40.0 } else { plane };
                let f = HomeFrame {
                    sim: 100 + k as i32,
                    t: 3000.0 + i as f32 * 16.7,
                    px_w: 960,
                    px_h: 544,
                    page_count: 2,
                    plane: p,
                    home_x: 0.0,
                    intro_at: -100000.0,
                    away_at: -1.0,
                    la_index: -1,
                    folder_index: -1,
                    home_shown: true,
                    pressed: -1,
                    mu_scale: 1.0,
                    mu_icon: slint::Color::from_rgb_u8(255, 255, 255),
                    motion_x: motion.0,
                    motion_y: motion.1,
                    depth_style: depth,
                    depth_strength: 1,
                    show: true,
                    plugin: true,
                };
                img = render(&f, &bubbles, &fonts);
            }
            let buf = img.to_rgba8_premultiplied().unwrap();
            let mut rgba = image::RgbaImage::new(960, 544);
            for (i, p) in rgba.pixels_mut().enumerate() {
                let s = buf.as_slice()[i];
                // over a dark blue, like the stock wave
                let a = s.a as f32 / 255.0;
                let bg = [20.0, 40.0, 90.0];
                *p = image::Rgba([(s.r as f32 + bg[0] * (1.0 - a)) as u8, (s.g as f32 + bg[1] * (1.0 - a)) as u8, (s.b as f32 + bg[2] * (1.0 - a)) as u8, 255]);
            }
            rgba.save(format!("{out}/h3d-{name}.png")).unwrap();
        }
    }

    #[test]
    fn a_flat_quad_lands_where_the_grid_says() {
        let mut px = vec![0u8; 960 * 544 * 4];
        let mut t = Target { px: &mut px, w: 960, h: 544, kx: 1.0, ky: 1.0, d: eye() };
        let mut tex = Tex::new(4, 4);
        tex.px.iter_mut().for_each(|p| *p = [255, 255, 255, 255]);
        let m = widget(HOME_SLOTS[1][0], HOME_SLOTS[1][1], 1.0, 1.0, 0.0, 0.0, 0.0);
        draw(&mut t, &tex, &m, [-10.0, 10.0, 20.0, 20.0], 1.0, [1.0; 3]).unwrap();
        // slot 1 is at (0, 158): screen (480, 272 - 158)
        let at = |x: usize, y: usize| px[(y * 960 + x) * 4 + 3];
        assert_eq!(at(480, 114), 255);
        assert_eq!(at(480, 140), 0);
    }
}
