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

use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use slint::{Image, Model, Rgba8Pixel, SharedPixelBuffer};
use vta_core::home_anim::{AppStrip, FolderView, Home, HomeAnims, APP_PAGE_STEP, PAGE_H};

use crate::{BubbleHit, FolderFrame, HomeFrame, SimBubble};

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

/// A game placeholder: as on the Vita, a plain white face over the whole bubble (the lens
/// shades it). (Any see-through edge would show black on a solid bubble.)
fn game_tex(size: usize, pad: usize) -> Tex {
    let mut t = Tex::new(size + 2 * pad, size + 2 * pad);
    for y in 0..t.h {
        for x in 0..t.w {
            over(&mut t.px[y * t.w + x], [1.0, 1.0, 1.0], 1.0);
        }
    }
    t
}

fn font() -> FontRef<'static> {
    FontRef::try_from_slice(include_bytes!("../ui/fonts/Inter-Regular.ttf")).expect("the bundled font")
}

/// A label as the simulator draws it: the text centred in its box (cut short with an ellipsis
/// when too long), in the page's font colour over the console's soft shadow.
fn label_tex(text: &str, color: [f32; 3], box_w: f32) -> Tex {
    let f = font();
    let em = LABEL_EM * TEX_K;
    let sf = f.as_scaled(PxScale::from(em * f.height_unscaled() / f.units_per_em().unwrap_or(2048.0)));
    let (w, h) = ((box_w * TEX_K) as usize, (LABEL_H * TEX_K) as usize);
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

/// The screen-to-rectangle mapping (rectangle units 0..1) of the local rectangle (left, top,
/// width, height; y up) of the widget `m`, and its pixel bounds (x0, x1, y0, y1).
fn project(t: &Target, m: &Aff, rect: [f32; 4]) -> Option<([[f32; 3]; 3], [usize; 4])> {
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
    Some((inv, [x0, x1, y0, y1]))
}

/// Draws `tex` over the local rectangle (left, top, width, height; y up) of the widget `m`.
/// Returns the screen-to-texture mapping (texture units 0..1).
fn draw(t: &mut Target, tex: &Tex, m: &Aff, rect: [f32; 4], alpha: f32, tint: [f32; 3]) -> Option<[[f32; 3]; 3]> {
    if alpha <= 0.002 {
        return None;
    }
    let (inv, [x0, x1, y0, y1]) = project(t, m, rect)?;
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

// ------------------------------------------------------------------ the bubble lens

/// A home icon as Paf draws it (its BubbleObj): a lens, the flattened ellipsoid made by turning
/// the profile (sin a, 0.3 cos a) round the axis toward the viewer, its radius half the icon's
/// size. It turns with the icon in 3D (only the widget's x scale sizes it, so it stays round).
/// The shading is Paf's own bubble shaders (bubble_opaque / bubble_opaque_folder), with the
/// values of its "bubble" light and its default "bubble_opaque" material:
/// - the icon is laid straight onto the face (uv = 0.5 + 0.5 * x, nudged by the refraction),
///   lit by the light as half-Lambert squared (no ambient);
/// - toward the back the lens turns to the grey back colour;
/// - the rim reflects the environment map (the screen behind, as a sphere map) by a fresnel
///   term, and a normalised Blinn-Phong highlight is added on top;
/// - a home icon is solid (the icon's own alpha isn't used); the folder blends by it.
mod lens {
    /// half-thickness of the lens relative to its radius
    pub const THICK: f32 = 0.3;
    /// the bubble light, as Paf places it (distance 939.06 at theta 1.15005, phi -0.0561; y up)
    pub const LIGHT: [f32; 3] = [-48.06, 383.4, 855.8];
    /// material colour x diffuse coefficient x the panel light's diffuse colour (1)
    pub const DIFFUSE: f32 = 0.9643;
    /// the highlight's strength (SpecularFactor) and power. The material's specular coefficient
    /// is 0.02904; this strength is matched to the console's own home screen (a soft spot
    /// adding about a quarter at most), where the coefficient x4 would burn it white.
    pub const SPECULAR: f32 = 0.029_04 * 0.5;
    pub const POWER: f32 = 153.76;
    pub const FRESNEL_CONTROL: f32 = 0.5171;
    pub const FRESNEL: f32 = 0.7219;
    pub const REFRACTION_COEFF: f32 = 1.0015;
    pub const REFRACTION: f32 = -0.03;
    /// the back colour, and where the face takes over (BackColorZRange: begin, 1 / (end - begin))
    pub const BACK: f32 = 0.6;
    pub const BACK_BEGIN: f32 = 0.05;
    pub const BACK_END: f32 = 0.37;
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

/// The bubble mesh: 19 rows down the profile (10 degrees apart), 32 columns round it.
const LENS_ROW: f32 = std::f32::consts::PI / 18.0;
const LENS_ROWS: f32 = 18.0;
const LENS_COLS: f32 = 31.0;

/// What the bubble vertex shader hands on at a vertex.
#[derive(Clone, Copy)]
struct LensVertex {
    lit: f32,
    spec: f32,
    fres: f32,
    front: f32,
    env: [f32; 2],
    uv: [f32; 2],
}

impl LensVertex {
    /// Across a triangle: `self` + wb * (b - self) + wc * (c - self).
    fn mix(&self, b: &LensVertex, c: &LensVertex, wb: f32, wc: f32) -> LensVertex {
        let f = |x: f32, y: f32, z: f32| x + wb * (y - x) + wc * (z - x);
        LensVertex {
            lit: f(self.lit, b.lit, c.lit),
            spec: f(self.spec, b.spec, c.spec),
            fres: f(self.fres, b.fres, c.fres),
            front: f(self.front, b.front, c.front),
            env: [f(self.env[0], b.env[0], c.env[0]), f(self.env[1], b.env[1], c.env[1])],
            uv: [f(self.uv[0], b.uv[0], c.uv[0]), f(self.uv[1], b.uv[1], c.uv[1])],
        }
    }
}

/// The bubbles' environment map: the screen behind them (the page picture), small and soft.
struct Env {
    tex: Tex,
    key: Image,
}

const ENV_W: usize = 48;
const ENV_H: usize = 27;

fn env_tex(img: &Image) -> Tex {
    let mut t = Tex::new(ENV_W, ENV_H);
    let grey = [38u8, 40, 46, 255];
    let Some((px, w, h)) = pixels(img) else {
        t.px.fill(grey);
        return t;
    };
    let Some(src) = image::RgbaImage::from_raw(w as u32, h as u32, px.into_iter().flatten().collect()) else {
        t.px.fill(grey);
        return t;
    };
    let small = image::imageops::resize(&src, ENV_W as u32, ENV_H as u32, image::imageops::FilterType::Triangle);
    let small = image::imageops::blur(&small, 1.2);
    for (x, y, p) in small.enumerate_pixels() {
        // (a picture's see-through parts show the dark home behind)
        let a = p[3] as f32 / 255.0;
        let mix = |c: u8, g: u8| (c as f32 * a + g as f32 * (1.0 - a)).round() as u8;
        t.px[y as usize * ENV_W + x as usize] = [mix(p[0], grey[0]), mix(p[1], grey[1]), mix(p[2], grey[2]), 255];
    }
    t
}

/// Draws `tex` (a square face of `face` texels inside `pad` clear ones) on the lens of the
/// widget `m`, `radius` Vita pixels out from its middle. `folder`: the see-through folder
/// bubble. Returns the screen-to-face mapping (for taps, as [`draw`] does).
#[allow(clippy::too_many_arguments)]
fn draw_lens(t: &mut Target, tex: &Tex, env: &Tex, face: f32, pad: f32, m: &Aff, radius: f32, alpha: f32, tint: [f32; 3], folder: bool) -> Option<[[f32; 3]; 3]> {
    if alpha < 0.05 {
        // (Paf skips a bubble this faint)
        return None;
    }
    let (inv, _) = project(t, m, [-radius, radius, 2.0 * radius, 2.0 * radius])?;
    // the widget's turn (its axes made square) and its x scale
    let col = |j: usize| [m[0][j], m[1][j], m[2][j]];
    let (c0, c1) = (col(0), col(1));
    let s = dot(c0, c0).sqrt() * radius;
    if s < 1e-3 {
        return None;
    }
    let r0 = norm(c0);
    let k = dot(c1, r0);
    let r1 = norm([c1[0] - k * r0[0], c1[1] - k * r0[1], c1[2] - k * r0[2]]);
    let r2 = [r0[1] * r1[2] - r0[2] * r1[1], r0[2] * r1[0] - r0[0] * r1[2], r0[0] * r1[1] - r0[1] * r1[0]];
    let o = [m[0][3], m[1][3], m[2][3]];
    let to_obj = |v: [f32; 3]| [dot(v, r0) / s, dot(v, r1) / s, dot(v, r2) / s];
    let to_world = |v: [f32; 3]| {
        [
            r0[0] * v[0] + r1[0] * v[1] + r2[0] * v[2],
            r0[1] * v[0] + r1[1] * v[1] + r2[1] * v[2],
            r0[2] * v[0] + r1[2] * v[1] + r2[2] * v[2],
        ]
    };

    // its pixel bounds: the corners of the box round it, all in front of the eye
    let (cx, cy, d) = (t.w as f32 / 2.0, t.h as f32 / 2.0, t.d);
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for i in 0..8 {
        let p = [if i & 1 == 0 { -s } else { s }, if i & 2 == 0 { -s } else { s }, if i & 4 == 0 { -s } else { s } * lens::THICK];
        let w = to_world(p);
        let z = d - (o[2] + w[2]);
        if z < 100.0 {
            return None;
        }
        let (sx, sy) = (cx + t.kx * d * (o[0] + w[0]) / z, cy - t.ky * d * (o[1] + w[1]) / z);
        (x0, x1, y0, y1) = (x0.min(sx), x1.max(sx), y0.min(sy), y1.max(sy));
    }
    let x0 = x0.floor().max(0.0) as usize;
    let x1 = (x1.ceil() as isize).clamp(0, t.w as isize) as usize;
    let y0 = y0.floor().max(0.0) as usize;
    let y1 = (y1.ceil() as isize).clamp(0, t.h as isize) as usize;

    // rays from the eye, in the lens's own space (its depth stretched to make it a unit sphere)
    let eye_w = [0.0, 0.0, d];
    let e = to_obj([-o[0], -o[1], d - o[2]]);
    let es = [e[0], e[1], e[2] / lens::THICK];
    let c = dot(es, es) - 1.0;
    let (kx, ky) = (t.kx, t.ky);
    let hit = |fx: f32, fy: f32| -> Option<[f32; 3]> {
        let dir = to_obj([(fx - cx) / kx, -(fy - cy) / ky, -d]);
        let ds = [dir[0], dir[1], dir[2] / lens::THICK];
        let a = dot(ds, ds);
        let b = dot(es, ds);
        let disc = b * b - a * c;
        if disc <= 0.0 {
            return None;
        }
        let tt = (-b - disc.sqrt()) / a;
        (tt > 0.0).then(|| [e[0] + tt * dir[0], e[1] + tt * dir[1], e[2] + tt * dir[2]])
    };
    // Paf's bubble vertex shader, at one mesh vertex (column i, row j)
    let vertex = |i: f32, j: f32| -> LensVertex {
        let (st, ct) = (j * LENS_ROW).sin_cos();
        let (sp, cp) = ((1.0 - i / LENS_COLS) * std::f32::consts::TAU).sin_cos();
        let q = [st * cp, st * sp, lens::THICK * ct];
        // (the profile's normal: (0.3 sin, cos) turned round, made unit)
        let nr = norm([lens::THICK * st, ct, 0.0]);
        let n = to_world([nr[0] * cp, nr[0] * sp, nr[1]]);
        let pw = to_world([q[0] * s, q[1] * s, q[2] * s]);
        let pw = [pw[0] + o[0], pw[1] + o[1], pw[2] + o[2]];
        let v = norm([eye_w[0] - pw[0], eye_w[1] - pw[1], eye_w[2] - pw[2]]);
        let l = norm([lens::LIGHT[0] - pw[0], lens::LIGHT[1] - pw[1], lens::LIGHT[2] - pw[2]]);
        let ndv = dot(n, v);
        // the light: half-Lambert, squared
        let hl = 0.5 * dot(n, l) + 0.5;
        let lit = lens::DIFFUSE * hl * hl;
        // the highlight (normalised Blinn-Phong), faded where the light doesn't reach
        let hv = norm([l[0] + v[0], l[1] + v[1], l[2] + v[2]]);
        let dark = 1.0 - hl * hl;
        let spec = (lens::POWER + 2.0) * 0.125 * dot(n, hv).max(0.0).powf(lens::POWER) * (1.0 - dark * dark * dark) * lens::SPECULAR;
        // the rim's reflection: how much, and where in the sphere map
        let fl = ((ndv - lens::FRESNEL_CONTROL) / (1.0 - lens::FRESNEL_CONTROL)).clamp(0.0, 1.0);
        let fres = lens::FRESNEL * (1.0 - fl * fl * (3.0 - 2.0 * fl));
        let k = 0.05 + 0.95 * (2.0 * ndv).abs();
        let r = [k * n[0] - v[0], k * n[1] - v[1], k * n[2] - v[2]];
        let rl = (r[0] * r[0] + r[1] * r[1]).sqrt();
        let a = rl.atan2(r[2]) / std::f32::consts::TAU / rl.max(1e-6);
        // the icon's place: straight on, nudged by the refraction (view-space normal)
        let uv = [0.5 + 0.5 * lens::REFRACTION_COEFF * q[0] + lens::REFRACTION * n[0], 0.5 + 0.5 * lens::REFRACTION_COEFF * q[1] + lens::REFRACTION * n[1]];
        let depth = (ct + 1.0) * 0.5;
        let front = ((depth - lens::BACK_BEGIN) / (lens::BACK_END - lens::BACK_BEGIN)).clamp(0.0, 1.0);
        LensVertex { lit, spec, fres, front, env: [0.5 + a * r[0], 0.5 + a * r[1]], uv }
    };
    // (the shader's outputs at every mesh vertex, worked out once: each pixel blends three)
    let (nc, nr) = (LENS_COLS as usize + 1, LENS_ROWS as usize + 1);
    let mesh: Vec<LensVertex> = (0..nr).flat_map(|j| (0..nc).map(move |i| (i, j))).map(|(i, j)| vertex(i as f32, j as f32)).collect();
    let back = lens::BACK * 255.0;
    let (ew, eh) = (env.w as f32, env.h as f32);
    // (each row on its own: they're shared out over the processor's cores)
    let w = t.w;
    let rows = if y1 > y0 { &mut t.px[y0 * w * 4..y1 * w * 4] } else { &mut t.px[0..0] };
    rows.par_chunks_mut(w * 4).enumerate().for_each(|(ry, row)| {
        let y = y0 + ry;
        for x in x0..x1 {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // coverage from four samples, so the outline is smooth
            let mut cover = 0.0;
            let mut first = None;
            for (dx, dy) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                if let Some(h) = hit(fx + dx, fy + dy) {
                    cover += 0.25;
                    first.get_or_insert(h);
                }
            }
            let Some(p) = hit(fx, fy).or(first) else { continue };
            // where it is on the mesh (profile angle down from the front, turn round the axis),
            // and its triangle there: the vertex shader's outputs blend across it
            let th = (p[2] / lens::THICK).clamp(-1.0, 1.0).acos() / LENS_ROW;
            let ph = (1.0 - p[1].atan2(p[0]).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU) * LENS_COLS;
            let (j0, i0) = (th.floor().min(LENS_ROWS - 1.0), ph.floor().min(LENS_COLS - 1.0));
            let (fj, fi) = (th - j0, ph - i0);
            let at = |i: f32, j: f32| mesh[j as usize * nc + i as usize];
            let vo = if fi + fj <= 1.0 {
                let (a0, a1, a2) = (at(i0, j0), at(i0 + 1.0, j0), at(i0, j0 + 1.0));
                a0.mix(&a1, &a2, fi, fj)
            } else {
                let (a0, a1, a2) = (at(i0 + 1.0, j0 + 1.0), at(i0, j0 + 1.0), at(i0 + 1.0, j0));
                a0.mix(&a1, &a2, 1.0 - fi, 1.0 - fj)
            };
            let en = env.sample(vo.env[0] * ew - 0.5, (1.0 - vo.env[1]) * eh - 0.5);
            // the icon on the face (y flipped), and the back colour behind
            let (u, vv) = (vo.uv[0].clamp(0.0, 1.0), vo.uv[1].clamp(0.0, 1.0));
            let ic = tex.sample(pad + u * face - 0.5, pad + (1.0 - vv) * face - 0.5);
            let (lit, spec, fres, front) = (vo.lit, vo.spec, vo.fres, vo.front);
            let i = x * 4;
            let k_out = cover * alpha;
            if folder {
                // see-through: the face blends by its alpha, the rim and highlight add on top
                let ia = ic[3] / 255.0;
                let a = ((ia * lit * front + (1.0 - front)) * k_out).clamp(0.0, 1.0);
                let keep = 1.0 - a;
                for ch in 0..3 {
                    // (premultiplied texel: its colour already carries its alpha)
                    let base = if ia > 0.0 { ic[ch] / ia * tint[ch] * lit * front + back * (1.0 - front) } else { back * (1.0 - front) };
                    let add = (en[ch] * fres + spec * 255.0) * k_out;
                    row[i + ch] = (base * a + row[i + ch] as f32 * keep + add).round().min(255.0) as u8;
                }
                row[i + 3] = (a * 255.0 + row[i + 3] as f32 * keep).round().min(255.0) as u8;
            } else {
                // solid: the texel's colour as it is (a see-through texel shows its black)
                let keep = 1.0 - k_out;
                for ch in 0..3 {
                    let c = ic[ch] * tint[ch] * lit * front + back * (1.0 - front) + en[ch] * fres + spec * 255.0;
                    row[i + ch] = (c.min(255.0) * k_out + row[i + ch] as f32 * keep).round().min(255.0) as u8;
                }
                row[i + 3] = (k_out * 255.0 + row[i + 3] as f32 * keep).round().min(255.0) as u8;
            }
        }
    });
    Some(inv)
}

// ------------------------------------------------------------------ the simulators' state

#[derive(Default)]
struct Faces {
    /// per bubble: what it was made from, and the texture
    faces: Vec<Option<(Image, i32, Vec<Image>, Tex)>>,
    labels: HashMap<(String, [u8; 3], u32), Tex>,
    /// the LiveArea card of an app (its label, its face's bubble index)
    card: Option<(String, usize, Tex)>,
    /// the open folder's apps
    minis: Vec<(Image, Tex)>,
}

struct Stage {
    home: Home,
    folder: FolderView,
    strip: AppStrip,
    last_t: f32,
    last_folder_t: f32,
    /// the idle clock (ms): stands still while the preview is paused
    idle_t: f32,
    drawn: Vec<Drawn>,
    folder_drawn: Vec<Drawn>,
    out: (usize, usize),
    /// the bubbles' environment map (from the page picture)
    env: Option<Env>,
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

/// The theme swipes between LiveArea pages with an animation.
pub fn has_app_anim() -> bool {
    ANIMS.with(|a| {
        let a = a.borrow();
        a.app.is_some() || a.app_keys.is_some()
    })
}

const TEX_PAD: usize = 2;

fn face<'a>(faces: &'a mut Faces, i: usize, b: &SimBubble) -> &'a Tex {
    let minis: Vec<Image> = b.minis.iter().collect();
    if faces.faces.len() <= i {
        faces.faces.resize_with(i + 1, || None);
    }
    // (the theme's icon as it is: the lens lights it)
    let src = if b.flat.size().width > 0 { &b.flat } else { &b.icon };
    let fresh = match &faces.faces[i] {
        Some((img, kind, m, _)) => img != src || *kind != b.kind || *m != minis,
        None => true,
    };
    if fresh {
        let size = (FACE * TEX_K) as usize;
        let tex = match b.kind {
            1 => folder_tex(&minis, size, TEX_PAD),
            4 => game_tex(size, TEX_PAD),
            _ => tex_from_image(src, size, TEX_PAD),
        };
        faces.faces[i] = Some((src.clone(), b.kind, minis, tex));
    }
    &faces.faces[i].as_ref().expect("made").3
}

fn label<'a>(faces: &'a mut Faces, text: &str, col: slint::Color, width: f32) -> &'a Tex {
    let key = (text.to_string(), [col.red(), col.green(), col.blue()], width.to_bits());
    faces.labels.entry(key).or_insert_with(|| label_tex(text, [col.red() as f32 / 255.0, col.green() as f32 / 255.0, col.blue() as f32 / 255.0], width))
}

fn stage(st: &mut HashMap<i32, Stage>, sim: i32, t: f32) -> &mut Stage {
    st.entry(sim).or_insert_with(|| Stage {
        home: Home::new(),
        folder: FolderView::default(),
        strip: AppStrip::default(),
        last_t: t,
        last_folder_t: t,
        idle_t: t,
        drawn: Vec::new(),
        folder_drawn: Vec::new(),
        out: (1, 1),
        env: None,
    })
}

fn centre_of(m: &Aff, t: &Target) -> [f32; 2] {
    let c = apply(m, [0.0, 0.0, 0.0]);
    let s = t.d / (t.d - c[2]);
    [(t.w as f32 / 2.0 + t.kx * c[0] * s) / t.w as f32, (t.h as f32 / 2.0 - t.ky * c[1] * s) / t.h as f32]
}

/// The home icons of one frame, drawn into a `w` x `h` premultiplied buffer (steps the stage).
fn draw_home(f: &HomeFrame, bubbles: &[SimBubble], fonts: &slint::ModelRc<slint::Color>, picture: &Image, w: usize, h: usize) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let d = eye();
    let pages = f.page_count.max(1) as usize;
    // the home grid's icons, in the order Paf draws them (page by page)
    let home: Vec<usize> = (0..bubbles.len()).filter(|&i| bubbles[i].page >= 0 && (bubbles[i].page as usize) < pages).collect();
    let icons: Vec<(usize, usize)> = home.iter().map(|&i| (bubbles[i].page as usize, bubbles[i].slot.clamp(0, 9) as usize)).collect();
    let mut anims = if f.plugin { ANIMS.with(|a| a.borrow().clone()) } else { HomeAnims::default() };
    anims.depth_style = f.depth_style.clamp(0, 3) as u8;
    anims.depth_strength = f.depth_strength.clamp(0, 3) as u8;

    STAGES.with(|st| {
        let mut st = st.borrow_mut();
        let stage = stage(&mut st, f.sim, f.t);
        let mut dt = ((f.t - stage.last_t) / 1000.0).clamp(0.0, 0.1);
        stage.last_t = f.t;
        // (paused: what moves by itself stands still; swipes and the Vita's turn still work)
        if f.paused {
            dt = 0.0;
        }
        stage.idle_t += dt * 1000.0;
        let idle = stage.idle_t;
        let (page_out, icon_out) = stage.home.frame(&anims, f.plane * PAGE_H, pages, &icons, (f.motion_x, f.motion_y), dt);
        stage.drawn.clear();
        stage.out = (w, h);
        if stage.env.as_ref().is_none_or(|e| e.key != *picture) {
            stage.env = Some(Env { tex: env_tex(picture), key: picture.clone() });
        }
        let env = &stage.env.as_ref().expect("made").tex;
        if !f.show {
            return;
        }

        // the stock idle sway: the whole home plane tilting slowly in 3D (a 12.55 s cycle)
        let sway = idle / 12550.0 * std::f32::consts::TAU;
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
                let tex = face(&mut faces, i, b);
                if let Some(inv) = draw_lens(&mut target, tex, env, FACE * TEX_K, TEX_PAD as f32, &m, FACE / 2.0, alpha, tint, b.kind == 1) {
                    stage.drawn.push(Drawn { bubble: i, inv, centre: centre_of(&m, &target) });
                }
                let col = fonts.row_data(b.page.max(0) as usize).unwrap_or(slint::Color::from_rgb_u8(255, 255, 255));
                let lt = label(&mut faces, &b.label, col, LABEL_W);
                draw(&mut target, lt, &m, [-LABEL_W / 2.0, -LABEL_DY + LABEL_H / 2.0, LABEL_W, LABEL_H], alpha, [1.0; 3]);
            }
            if faces.labels.len() > 400 {
                faces.labels.clear();
            }
        });
    });
    buf
}

fn out_size(f: &HomeFrame) -> (usize, usize) {
    (f.px_w.clamp(16, 2400) as usize, f.px_h.clamp(9, 1400) as usize)
}

/// One frame of a simulator's home icons, drawn into an image the stage's size.
pub fn render(f: &HomeFrame, bubbles: &slint::ModelRc<SimBubble>, fonts: &slint::ModelRc<slint::Color>, picture: &Image) -> Image {
    let (w, h) = out_size(f);
    let bubbles: Vec<SimBubble> = bubbles.iter().collect();
    Image::from_rgba8_premultiplied(draw_home(f, &bubbles, fonts, picture, w, h))
}

// ------------------------------------------------------------------ an open folder

/// The open folder's icon container below the screen centre (its first row measured on the console).
const FOLDER_CY: f32 = -15.0;
/// A folder icon, Vita pixels across, and its label (white, 192 px wide) below it.
const FOLDER_FACE: f32 = 125.4;
const FOLDER_LABEL_W: f32 = 192.0;
const FOLDER_LABEL_DY: f32 = 80.0;

/// The open folder's apps: growing out of the folder bubble as it opens (SceShell's own
/// animation), then on the folder grid, in the theme's folder layout once open.
pub fn render_folder(f: &FolderFrame, bubbles: &slint::ModelRc<SimBubble>) -> Image {
    let (w, h) = (f.px_w.clamp(16, 2400) as usize, f.px_h.clamp(9, 1400) as usize);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let bubbles: Vec<SimBubble> = bubbles.iter().collect();
    let Some(fold) = usize::try_from(f.folder_index).ok().and_then(|i| bubbles.get(i)) else { return Image::from_rgba8_premultiplied(buf) };
    let n = fold.minis.row_count().min(10);
    let anims = if f.plugin { ANIMS.with(|a| a.borrow().clone()) } else { HomeAnims::default() };
    let d = eye();
    STAGES.with(|st| {
        let mut st = st.borrow_mut();
        let stage = stage(&mut st, f.sim, f.t);
        let dt = ((f.t - stage.last_folder_t) / 1000.0).clamp(0.0, 0.1);
        stage.last_folder_t = f.t;
        let fe = f.open.clamp(0.0, 1.0);
        let icons = stage.folder.frame(&anims, n, fe >= 1.0 && f.settled, dt);
        stage.folder_drawn.clear();
        // (the folder's apps reflect what the home screen's bubbles do)
        let env = &stage.env.get_or_insert_with(|| Env { tex: env_tex(&Image::default()), key: Image::default() }).tex;
        let mut target = Target { px: buf.make_mut_bytes(), w, h, kx: w as f32 / SCREEN_W, ky: h as f32 / SCREEN_H, d };
        // where the folder bubble sits (the minis start inside it, as it draws them)
        let (bx, by) = (f.from_x * SCREEN_W - SCREEN_W / 2.0, SCREEN_H / 2.0 - f.from_y * SCREEN_H);
        let d0 = FACE;
        let (m0, s0) = (d0 * 0.22, d0 * 0.235);
        FACES.with(|faces| {
            let mut faces = faces.borrow_mut();
            for (j, io) in icons.iter().enumerate() {
                let i = f.folder_first.max(0) as usize + j;
                let Some(mut img) = fold.minis.row_data(j) else { continue };
                if let Some(flat) = bubbles.get(i).map(|b| b.flat.clone()).filter(|f| f.size().width > 0) {
                    img = flat;
                }
                let name = fold.mini_labels.row_data(j).unwrap_or_default();
                let sx = bx - d0 / 2.0 + d0 * 0.16 + (j % 3) as f32 * s0 + m0 / 2.0;
                let sy = by + d0 / 2.0 - d0 * 0.26 - if j < 3 { 0.0 } else { s0 } - m0 / 2.0;
                let (ex, ey) = (io.x, io.y + FOLDER_CY);
                let size = (m0 + (FOLDER_FACE - m0) * fe) / FACE;
                let m = widget(sx + (ex - sx) * fe, sy + (ey - sy) * fe, io.sx * size, io.sy * size, io.rx, io.ry, io.rz);
                if faces.minis.len() <= j {
                    faces.minis.resize_with(j + 1, || (Image::default(), Tex::new(1, 1)));
                }
                if faces.minis[j].0 != img || faces.minis[j].1.w == 1 {
                    let size = (FACE * TEX_K) as usize;
                    faces.minis[j] = (img.clone(), tex_from_image(&img, size, TEX_PAD));
                }
                if let Some(inv) = draw_lens(&mut target, &faces.minis[j].1, env, FACE * TEX_K, TEX_PAD as f32, &m, FACE / 2.0, 1.0, [1.0; 3], false) {
                    stage.folder_drawn.push(Drawn { bubble: i, inv, centre: centre_of(&m, &target) });
                }
                if fe > 0.0 {
                    // (the label keeps its size as the icon grows)
                    let lm = mul(&m, &scale(1.0 / size.max(0.01), 1.0 / size.max(0.01)));
                    let lt = label(&mut faces, &name, slint::Color::from_rgb_u8(255, 255, 255), FOLDER_LABEL_W);
                    draw(&mut target, lt, &lm, [-FOLDER_LABEL_W / 2.0, -FOLDER_LABEL_DY + LABEL_H / 2.0, FOLDER_LABEL_W, LABEL_H], fe, [1.0; 3]);
                }
            }
        });
    });
    Image::from_rgba8_premultiplied(buf)
}

// ------------------------------------------------------------------ the LiveArea strip

/// Straight-alpha pixels of an image, with its size.
fn pixels(img: &Image) -> Option<(Vec<[u8; 4]>, usize, usize)> {
    let b = img.to_rgba8()?;
    let (w, h) = (b.width() as usize, b.height() as usize);
    (w > 0 && h > 0).then(|| (b.as_slice().iter().map(|p| [p.r, p.g, p.b, p.a]).collect(), w, h))
}

/// An image over the texture: stretched to fill it, or scaled to cover it (centred).
fn blit(t: &mut Tex, img: &Image, cover: bool) {
    // (read straight from the image's pixels: this runs for every layer every frame)
    let Some(b) = img.to_rgba8() else { return };
    let (sw, sh) = (b.width() as usize, b.height() as usize);
    if sw == 0 || sh == 0 {
        return;
    }
    let px = b.as_slice();
    let (tw, th) = (t.w as f32, t.h as f32);
    let (kx, ky, ox, oy) = if cover {
        let k = (tw / sw as f32).max(th / sh as f32);
        (1.0 / k, 1.0 / k, (sw as f32 - tw / k) / 2.0, (sh as f32 - th / k) / 2.0)
    } else {
        (sw as f32 / tw, sh as f32 / th, 0.0, 0.0)
    };
    for y in 0..t.h {
        let sy = ((y as f32 + 0.5) * ky + oy) as usize;
        if sy >= sh {
            continue;
        }
        for x in 0..t.w {
            let sx = ((x as f32 + 0.5) * kx + ox) as usize;
            if sx >= sw {
                continue;
            }
            let p = px[sy * sw + sx];
            if p.a == 0 {
                continue;
            }
            over(&mut t.px[y * t.w + x], [p.r as f32 / 255.0, p.g as f32 / 255.0, p.b as f32 / 255.0], p.a as f32 / 255.0);
        }
    }
}

/// Text in `t` at (x, top) in texture pixels, `em` px; centred in `width` when given.
fn draw_text(t: &mut Tex, text: &str, em: f32, x: f32, top: f32, color: [f32; 4], width: Option<f32>) {
    let f = font();
    let sf = f.as_scaled(PxScale::from(em * f.height_unscaled() / f.units_per_em().unwrap_or(2048.0)));
    let tw: f32 = text.chars().map(|c| sf.h_advance(f.glyph_id(c))).sum();
    let mut pen = x + width.map(|w| (w - tw) / 2.0).unwrap_or(0.0);
    let base = top + sf.ascent();
    for ch in text.chars() {
        let id = f.glyph_id(ch);
        let g = id.with_scale_and_position(sf.scale(), ab_glyph::point(pen, base));
        pen += sf.h_advance(id);
        if let Some(o) = f.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, c| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px >= 0 && py >= 0 && (px as usize) < t.w && (py as usize) < t.h {
                    let i = py as usize * t.w + px as usize;
                    over(&mut t.px[i], [color[0], color[1], color[2]], color[3] * c.min(1.0));
                }
            });
        }
    }
}

/// Coverage of a rounded rectangle at (px, py).
fn rounded(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let qx = (px - (x + w / 2.0)).abs() - (w / 2.0 - r);
    let qy = (py - (y + h / 2.0)).abs() - (h / 2.0 - r);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
    (0.5 - out).clamp(0.0, 1.0)
}

/// The card's place on the screen (Vita px): left, top, right, bottom.
const CARD: [f32; 4] = [0.06 * SCREEN_W, 32.0, 0.94 * SCREEN_W, SCREEN_H];
const CARD_K: f32 = 1.5;

/// The open app's LiveArea card as the simulator draws it: the sheet with its folded corner,
/// the app's name, and the gate (its bubble and a Start button).
fn card_tex(name: &str, face: &Tex) -> Tex {
    let k = CARD_K;
    let (cw, ch) = (CARD[2] - CARD[0], CARD[3] - CARD[1]);
    let mut t = Tex::new((cw * k) as usize, (ch * k) as usize);
    let s = 0.045 * SCREEN_W;
    // see-through, as the stage draws it: the wave layer shows behind a LiveArea
    let sheet = [(0.0, hex(0x2a355040)), (0.55, hex(0x151c2e59)), (1.0, hex(0x0b102080))];
    let flap = [(0.0, hex(0x5a6a8cff)), (1.0, hex(0x2c3650ff))];
    for y in 0..t.h {
        for x in 0..t.w {
            let (vx, vy) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            let p = &mut t.px[y * t.w + x];
            if (cw - vx) + vy >= s {
                let c = stops(vy / ch, &sheet);
                over(p, [c[0], c[1], c[2]], c[3]);
            } else if vx >= cw - s && vy <= s && vy >= vx - (cw - s) {
                // the flap: the peeled corner folded over (gradient at 135 degrees)
                let u = ((vx - (cw - s)) + vy) / (2.0 * s);
                let c = stops(u, &flap);
                over(p, [c[0], c[1], c[2]], 1.0);
            }
        }
    }
    draw_text(&mut t, name, 0.04 * SCREEN_H * k, 0.02 * SCREEN_W * k, 0.015 * SCREEN_H * k, [1.0, 1.0, 1.0, 0xd0 as f32 / 255.0], None);
    // the gate
    let (gw, gh) = (0.3 * SCREEN_W, 0.3 * SCREEN_H);
    let (gx, gy) = ((SCREEN_W - gw) / 2.0 - CARD[0], 0.38 * SCREEN_H - gh / 2.0 - CARD[1]);
    let r = 0.02 * SCREEN_H;
    let (bw, bh) = (gw * 0.42, gh * 0.17);
    let (bx, by) = (gx + (gw - bw) / 2.0, gy + gh * 0.76);
    let fd = gh * 0.62;
    let (fx, fy) = (gx + (gw - fd) / 2.0, gy + gh * 0.08);
    for y in 0..t.h {
        for x in 0..t.w {
            let (vx, vy) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            let p = &mut t.px[y * t.w + x];
            let outer = rounded(vx, vy, gx, gy, gw, gh, r);
            if outer > 0.0 {
                let inner = rounded(vx, vy, gx + 1.0, gy + 1.0, gw - 2.0, gh - 2.0, r - 1.0);
                over(p, [1.0, 1.0, 1.0], 0x14 as f32 / 255.0 * inner);
                over(p, [1.0, 1.0, 1.0], 0x70 as f32 / 255.0 * (outer - inner).max(0.0));
            }
            if vx >= fx && vx < fx + fd && vy >= fy && vy < fy + fd {
                let s = face.sample((vx - fx) / fd * face.w as f32 - 0.5, (vy - fy) / fd * face.h as f32 - 0.5);
                if s[3] > 0.0 {
                    premul_over(p, s);
                }
            }
            let btn = rounded(vx, vy, bx, by, bw, bh, bh / 2.0);
            if btn > 0.0 {
                over(p, [0x1f as f32 / 255.0, 0x7a as f32 / 255.0, 0xe0 as f32 / 255.0], btn);
            }
        }
    }
    let em = 0.035 * SCREEN_H;
    let f = font();
    let sf = f.as_scaled(PxScale::from(em * k * f.height_unscaled() / f.units_per_em().unwrap_or(2048.0)));
    let line = (sf.ascent() - sf.descent()) / k;
    draw_text(&mut t, "Start", em * k, bx * k, (by + (bh - line) / 2.0) * k, [1.0; 4], Some(bw * k));
    t
}

/// The home screen and the open app's LiveArea card while the strip between them moves, each
/// turned, moved and faded as one card by the theme's AppPageAnimation (the plugin's maths).
/// `layers`: the home screen's pictures bottom to top (effects behind the picture, the
/// picture, effects behind the icons, effects in front); the icons go between the last two.
pub fn render_strip(f: &HomeFrame, bubbles: &slint::ModelRc<SimBubble>, fonts: &slint::ModelRc<slint::Color>, layers: &slint::ModelRc<Image>) -> Image {
    let (w, h) = out_size(f);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let bubbles: Vec<SimBubble> = bubbles.iter().collect();
    let anims = if f.plugin { ANIMS.with(|a| a.borrow().clone()) } else { HomeAnims::default() };
    // the strip: the home screen in front at 0, the app a page to the right
    let d_home = f.home_x * APP_PAGE_STEP;
    let d = [d_home, d_home + APP_PAGE_STEP];
    let pages = STAGES.with(|st| stage(&mut st.borrow_mut(), f.sim, f.t).strip.frame(&anims, &d));

    // the home screen as one picture (its icons as drawn at rest in place)
    let (tw, th) = ((w as f32).min(1280.0) as usize, (h as f32).min(726.0) as usize);
    let mut home = Tex::new(tw, th);
    let layers: Vec<Image> = layers.iter().collect();
    for (i, img) in layers.iter().enumerate().take(3) {
        blit(&mut home, img, i == 1);
    }
    let icons = draw_home(&HomeFrame { home_x: 0.0, ..f.clone() }, &bubbles, fonts, &layers.get(1).cloned().unwrap_or_default(), tw, th);
    for (p, s) in home.px.iter_mut().zip(icons.as_slice()) {
        premul_over(p, [s.r as f32, s.g as f32, s.b as f32, s.a as f32]);
    }
    if let Some(front) = layers.get(3) {
        blit(&mut home, front, false);
    }

    let mut target = Target { px: buf.make_mut_bytes(), w, h, kx: w as f32 / SCREEN_W, ky: h as f32 / SCREEN_H, d: eye() };
    let at = |p: &vta_core::home_anim::StripPage, dx: f32| widget(p.x + dx, p.y, p.sx, p.sy, p.rx, p.ry, p.rz);
    draw(&mut target, &home, &at(&pages[0], 0.0), [-SCREEN_W / 2.0, SCREEN_H / 2.0, SCREEN_W, SCREEN_H], pages[0].alpha, [1.0; 3]);
    if let Some(b) = usize::try_from(f.la_index).ok().and_then(|i| bubbles.get(i)) {
        let i = f.la_index as usize;
        FACES.with(|faces| {
            let mut faces = faces.borrow_mut();
            let fresh = !matches!(&faces.card, Some((name, j, _)) if *name == b.label.as_str() && *j == i);
            if fresh {
                // (the LiveArea shows the icon as its round picture)
                let tex = if b.icon.size().width > 0 {
                    card_tex(&b.label, &tex_from_image(&b.icon, (FACE * TEX_K) as usize, TEX_PAD))
                } else {
                    card_tex(&b.label, face(&mut faces, i, b))
                };
                faces.card = Some((b.label.to_string(), i, tex));
            }
            let card = &faces.card.as_ref().expect("made").2;
            // (the simulator parks the open app with its edge showing: 0.94 of the way across)
            let m = at(&pages[1], -0.06 * d[1]);
            let rect = [CARD[0] - SCREEN_W / 2.0, SCREEN_H / 2.0 - CARD[1], CARD[2] - CARD[0], CARD[3] - CARD[1]];
            draw(&mut target, card, &m, rect, pages[1].alpha, [1.0; 3]);
        });
    }
    Image::from_rgba8_premultiplied(buf)
}

/// Gives a window's simulators their home icons.
pub fn install(c: &crate::Creator) {
    c.on_sim_home_icons(|f, bubbles, fonts, picture| render(&f, &bubbles, &fonts, &picture));
    c.on_sim_folder_icons(|f, bubbles| render_folder(&f, &bubbles));
    c.on_sim_app_strip(|f, bubbles, fonts, layers| render_strip(&f, &bubbles, &fonts, &layers));
    c.on_sim_bubble_hit(hit);
}

/// The bubble drawn at (x, y) (fractions of the stage) on the home screen (layer 0) or in the
/// open folder (1), with its centre; topmost first.
pub fn hit(sim: i32, layer: i32, x: f32, y: f32) -> BubbleHit {
    STAGES.with(|st| {
        let st = st.borrow();
        let none = BubbleHit { index: -1, x: 0.0, y: 0.0 };
        let Some(stage) = st.get(&sim) else { return none };
        let (w, h) = (stage.out.0 as f32, stage.out.1 as f32);
        let (px, py) = (x * w, y * h);
        let drawn = if layer == 1 { &stage.folder_drawn } else { &stage.drawn };
        for dr in drawn.iter().rev() {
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
        none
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
        let flat = |name: &str| {
            let p = format!("{}/../../Assets/SimIcons/{name}", env!("CARGO_MANIFEST_DIR"));
            let img = image::open(p).unwrap().to_rgba8();
            Image::from_rgba8(SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height()))
        };
        let icon = |name: &str| crate::sim_art::sphere(&flat(name));
        let names = ["icon_video.png", "icon_music.png", "icon_photos.png", "icon_email.png", "icon_calendar.png", "icon_near.png", "icon_settings.png", "icon_web.png", "icon_trophy.png", "icon_friend.png"];
        let mut bubbles = Vec::new();
        for page in 0..2 {
            for (slot, n) in names.iter().enumerate() {
                bubbles.push(SimBubble {
                    page,
                    slot: slot as i32,
                    icon: icon(n),
                    flat: flat(n),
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
        // (VTA_H3D_PIC=<png>: a page picture for the bubbles to reflect)
        let picture = std::env::var("VTA_H3D_PIC")
            .ok()
            .and_then(|p| image::open(p).ok())
            .map(|i| {
                let i = i.to_rgba8();
                Image::from_rgba8(SharedPixelBuffer::clone_from_slice(i.as_raw(), i.width(), i.height()))
            })
            .unwrap_or_default();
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
                    paused: false,
                    mu_icon: slint::Color::from_rgb_u8(255, 255, 255),
                    motion_x: motion.0,
                    motion_y: motion.1,
                    depth_style: depth,
                    depth_strength: 1,
                    show: true,
                    plugin: true,
                };
                img = render(&f, &bubbles, &fonts, &picture);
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

        let save = |img: &Image, name: &str| {
            let buf = img.to_rgba8_premultiplied().unwrap();
            let mut rgba = image::RgbaImage::new(960, 544);
            for (i, p) in rgba.pixels_mut().enumerate() {
                let s = buf.as_slice()[i];
                let a = s.a as f32 / 255.0;
                let bg = [20.0, 40.0, 90.0];
                *p = image::Rgba([(s.r as f32 + bg[0] * (1.0 - a)) as u8, (s.g as f32 + bg[1] * (1.0 - a)) as u8, (s.b as f32 + bg[2] * (1.0 - a)) as u8, 255]);
            }
            rgba.save(format!("{out}/h3d-{name}.png")).unwrap();
        };

        // an open folder (its ten apps), plain and in the book and sphere layouts
        let minis: Vec<Image> = names.iter().map(|n| icon(n)).collect();
        let labels: Vec<slint::SharedString> = names.iter().map(|n| n.trim_start_matches("icon_").trim_end_matches(".png").into()).collect();
        let mut fb: Vec<SimBubble> = bubbles.iter().collect();
        fb[0].kind = 1;
        fb[0].minis = ModelRc::new(VecModel::from(minis));
        fb[0].mini_labels = ModelRc::new(VecModel::from(labels));
        let fb = ModelRc::new(VecModel::from(fb));
        for (k, (name, layout)) in [("folder", 0u8), ("folder_book", 1), ("folder_sphere", 2)].into_iter().enumerate() {
            set_anims(HomeAnims { folder_layout: layout, folder_strength: 2, ..HomeAnims::default() });
            let mut img = Image::default();
            for i in 0..=40 {
                let f = FolderFrame {
                    sim: 200 + k as i32,
                    t: 3000.0 + i as f32 * 16.7,
                    px_w: 960,
                    px_h: 544,
                    folder_index: 0,
                    folder_first: 0,
                    open: (i as f32 / 15.0).min(1.0),
                    settled: true,
                    from_x: 0.26,
                    from_y: 0.25,
                    plugin: true,
                };
                img = render_folder(&f, &fb);
            }
            save(&img, name);
        }

        // the home screen and an open app's LiveArea half-way across, cube_in and shrink
        let app = |e: &str| Anim { fx: vec![vta_core::plugin_settings::SCROLL_EFFECTS.iter().position(|x| *x == e).unwrap()], ..Anim::default() };
        for (k, (name, a)) in [("la_cube_in", app("cube_in")), ("la_shrink", app("shrink"))].into_iter().enumerate() {
            set_anims(HomeAnims { app: Some(a), ..HomeAnims::default() });
            let mut img = Image::default();
            for i in 0..=20 {
                let f = HomeFrame {
                    sim: 300 + k as i32,
                    t: 3000.0 + i as f32 * 16.7,
                    px_w: 960,
                    px_h: 544,
                    page_count: 2,
                    plane: 0.0,
                    home_x: -0.4 * i as f32 / 20.0,
                    intro_at: -100000.0,
                    away_at: -1.0,
                    la_index: 3,
                    folder_index: -1,
                    home_shown: true,
                    pressed: -1,
                    mu_scale: 1.0,
                    paused: false,
                    mu_icon: slint::Color::from_rgb_u8(255, 255, 255),
                    motion_x: 0.0,
                    motion_y: 0.0,
                    depth_style: 0,
                    depth_strength: 1,
                    show: true,
                    plugin: true,
                };
                let layers = ModelRc::new(VecModel::from(vec![Image::default(); 4]));
                img = render_strip(&f, &bubbles, &fonts, &layers);
            }
            save(&img, name);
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
