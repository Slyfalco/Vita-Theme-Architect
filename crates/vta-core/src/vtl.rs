//! Layered videos (`.vtl`): a clip rebuilt from pictures (backgrounds, the parts that move, what
//! stays put on the screen) and where each one is at every step. The plugin reads the file once
//! when its page's effects load and keeps it in memory: nothing more is read while it plays,
//! however long that is. Song timing works as a `.vtv`'s (the same block), on its steps.
//!
//! `.vtl` (little endian):
//!   0  "VTL1"          4  u16 width, u16 height (the screen it was made for: 960 x 544)
//!   8  u32 steps       12 u32 steps a second x 1000   16 u32 flags (2, 4: song timing, as .vtv)
//!   20 u32 loop start step                            24 u16 pictures, u16 layers
//!   28 u32 keys (all layers')
//!   32 flags & 2: the song timing block, as a .vtv's (sections in steps)
//!   then everything needed to set it up, in one piece (read at once):
//!     pictures x {u16 w (a multiple of 16), u16 h, u32 offset (from where the picture data
//!       starts), u32 stored bytes}
//!     layers x {u16 keys, u16 0}, drawn in turn (later ones in front)
//!     keys x {u32 step, u16 picture, i16 centre x, i16 centre y, u16 w, u16 h, u16 flags}, each
//!       layer's in turn: from a key's step the layer shows that picture there (flags & 1: it's
//!       hidden instead), moving in a straight line to the next key's place if that one shows;
//!       flags >> 1 (signed, 15 bits): how far it's turned, clockwise, in pi/16384 (a rigged
//!       piece; a plugin that doesn't know it shows it unturned)
//!   then the picture data: each zlib of 256 x RGBA + w*h indices (colour 0 clear); or, when
//!   w has its top bit set (`BLOCKS`), of the picture in 4 x 4 blocks of 8 bytes, row by row
//!   (the Vita's own UBC1/DXT1: half a byte a px, no palette; opaque, sides a power of two)
//!   then, right after the last picture's data, if any layer bends: "MESH", u32 bent layers,
//!     then each: u16 layer, u8 cols, u8 rows, then for each of the layer's keys in turn
//!     (cols+1) x (rows+1) points {i16 x, i16 y} in quarter px, row by row from the top left:
//!     where the corners of the picture's cells are (the picture cut evenly into cols x rows),
//!     then cols x rows u16: the picture each cell shows instead, whole (a patch: where the
//!     drawing changed), or 0xFFFF for its own piece of the key's picture;
//!     a key's own centre and size are the box round them, which a plugin that doesn't know
//!     bending shows the picture in, unbent

use std::io::{Read, Write};
use std::path::Path;

use image::RgbaImage;

use crate::video_import::Rebuilt;
use crate::vtv::{self, Palette, SongTiming};

/// What all of a layered video's pictures may take on the Vita (8-bit: a byte a pixel), so the
/// plugin's picture memory has room for it beside the page's other pictures.
pub const MAX_BYTES: u64 = 1200 * 1024;
/// What each picture costs the home screen besides its pixels and palette (its picture and
/// palette objects).
pub const PICTURE_OBJECT: u64 = 1280;
/// The most it may ever take (all the plugin's own memory but a little; it's only given this on
/// a page with nothing else).
pub const MOST_BYTES: u64 = 1700 * 1024;
/// What the plugin works in while it unpacks the pictures (a piece read in, a piece unpacked),
/// held with them until they're all in.
pub const UNPACK_BYTES: u64 = 16 * 1024;
/// The longest side a picture may have.
pub const MAX_SIDE: u32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub step: u32,
    pub picture: u16,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub hidden: bool,
    /// Turned clockwise round its centre (radians; a rigged piece).
    pub angle: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layer {
    pub keys: Vec<Key>,
    /// Bent: where its picture's cells' corners are at each key.
    pub mesh: Option<Mesh>,
}

/// A layer that bends: its picture cut evenly into `cols` x `rows` cells, each drawn by the
/// plugin as a sprite of its own with its four corners where the key puts them, so the cells
/// stay joined however they move (the Vita's plane draws its four corners as two triangles,
/// split from the top right to the bottom left).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    pub cols: u8,
    pub rows: u8,
    /// One grid per key (screen px, (cols+1) x (rows+1), row by row from the top left).
    pub points: Vec<Vec<(f32, f32)>>,
    /// Per key, the picture each cell shows whole instead of its piece of the key's picture
    /// (`OWN_CELL`: its own piece); empty: all their own.
    pub cells: Vec<Vec<u16>>,
}

/// A cell showing its own piece of the key's picture.
pub const OWN_CELL: u16 = u16::MAX;

/// The sprites a layered video has on the Vita.
pub const SPRITES: usize = 32;
/// The cells one sprite bends (the plugin draws a bent layer in tiles of this many cols x rows).
pub const TILE: (usize, usize) = (5, 3);
/// The most points a bent layer's grid may have.
pub const MAX_POINTS: usize = 256;
/// The most bent layers a video may have, and the most their grids may take (bytes): what the
/// plugin keeps (its LAY_BENT and LAY_MESH).
pub const MAX_BENT: usize = 256;
pub const MAX_MESH_BYTES: usize = 256 * 1024;

/// The sprites a bent layer of cols x rows cells takes on the Vita.
pub fn sprites_for(cols: usize, rows: usize) -> usize {
    cols.div_ceil(TILE.0) * rows.div_ceil(TILE.1)
}

impl Mesh {
    /// The points of a grid laid evenly over the box at (cx, cy), w x h.
    pub fn flat(cols: u8, rows: u8, cx: f32, cy: f32, w: f32, h: f32) -> Vec<(f32, f32)> {
        let (gw, gh) = (cols as usize + 1, rows as usize + 1);
        (0..gw * gh)
            .map(|i| (cx - w * 0.5 + w * (i % gw) as f32 / cols as f32, cy - h * 0.5 + h * (i / gw) as f32 / rows as f32))
            .collect()
    }

    /// The box round some points: centre x, y, w, h.
    pub fn bounds(p: &[(f32, f32)]) -> (f32, f32, f32, f32) {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in p {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        ((x0 + x1) * 0.5, (y0 + y1) * 0.5, x1 - x0, y1 - y0)
    }
}

impl Layer {
    /// Where it is at `step` (a fraction between steps moves it on): picture, centre x, y, w, h.
    pub fn at(&self, step: f32) -> Option<(u16, f32, f32, f32, f32)> {
        let i = self.keys.iter().rposition(|k| k.step as f32 <= step + 1e-4)?;
        let k = self.keys[i];
        if k.hidden {
            return None;
        }
        match self.keys.get(i + 1).filter(|n| !n.hidden && n.step > k.step) {
            Some(n) => {
                let f = ((step - k.step as f32) / (n.step - k.step) as f32).clamp(0.0, 1.0);
                let l = |a: f32, b: f32| a + (b - a) * f;
                // (towards another picture only its place moves: its size is that picture's)
                let g = if n.picture == k.picture { f } else { 0.0 };
                let m = |a: f32, b: f32| a + (b - a) * g;
                Some((k.picture, l(k.x, n.x), l(k.y, n.y), m(k.w, n.w), m(k.h, n.h)))
            }
            None => Some((k.picture, k.x, k.y, k.w, k.h)),
        }
    }

    /// The pictures a bent layer's cells show at `step` (`OWN_CELL`: their piece of the key's).
    pub fn cells_at(&self, step: f32) -> Vec<u16> {
        let Some(m) = &self.mesh else { return Vec::new() };
        let i = self.keys.iter().rposition(|k| k.step as f32 <= step + 1e-4);
        i.and_then(|i| m.cells.get(i)).cloned().unwrap_or_default()
    }

    /// Where a bent layer's grid points are at `step` when it's drawn bent; None when it
    /// doesn't show, or its grid lies flat over its box (then it's drawn as unbent).
    pub fn bend_at(&self, step: f32) -> Option<Vec<(f32, f32)>> {
        let g = self.grid_at(step)?;
        // (a grid flat over the key's box is the picture shown as it would be unbent)
        let m = self.mesh.as_ref()?;
        let (_, x, y, w, h) = self.at(step)?;
        let flat = Mesh::flat(m.cols, m.rows, x, y, w, h);
        let cells = self.cells_at(step);
        if cells.iter().all(|&c| c == OWN_CELL) && g.iter().zip(&flat).all(|(a, b)| (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05) {
            return None;
        }
        Some(g)
    }

    /// Where a bent layer's grid points are at `step`, flat or not (towards the next key with
    /// the same picture they move in straight lines; towards another, the grid only slides).
    pub fn grid_at(&self, step: f32) -> Option<Vec<(f32, f32)>> {
        let m = self.mesh.as_ref()?;
        let i = self.keys.iter().rposition(|k| k.step as f32 <= step + 1e-4)?;
        let k = self.keys[i];
        if k.hidden {
            return None;
        }
        let a = m.points.get(i)?;
        match self.keys.get(i + 1).filter(|n| !n.hidden && n.step > k.step) {
            Some(n) if n.picture == k.picture => {
                let b = m.points.get(i + 1)?;
                let f = ((step - k.step as f32) / (n.step - k.step) as f32).clamp(0.0, 1.0);
                Some(a.iter().zip(b).map(|(p, q)| (p.0 + (q.0 - p.0) * f, p.1 + (q.1 - p.1) * f)).collect())
            }
            // (towards another picture only its place moves, as `at` has it)
            Some(n) => {
                let f = ((step - k.step as f32) / (n.step - k.step) as f32).clamp(0.0, 1.0);
                let (dx, dy) = ((n.x - k.x) * f, (n.y - k.y) * f);
                Some(a.iter().map(|p| (p.0 + dx, p.1 + dy)).collect())
            }
            None => Some(a.clone()),
        }
    }

    /// How far it's turned at `step` (it turns towards the next key with the same picture, the
    /// short way round).
    pub fn angle_at(&self, step: f32) -> f32 {
        let Some(i) = self.keys.iter().rposition(|k| k.step as f32 <= step + 1e-4) else { return 0.0 };
        let k = self.keys[i];
        match self.keys.get(i + 1).filter(|n| !n.hidden && !k.hidden && n.step > k.step && n.picture == k.picture) {
            Some(n) => {
                let f = ((step - k.step as f32) / (n.step - k.step) as f32).clamp(0.0, 1.0);
                k.angle + wrap_angle(n.angle - k.angle) * f
            }
            None => k.angle,
        }
    }
}

/// An angle brought to -pi..pi.
pub fn wrap_angle(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    a - t * ((a + std::f32::consts::PI) / t).floor()
}

/// An angle as the key's flags carry it (bits 1-15) and back.
const ANGLE_UNIT: f32 = std::f32::consts::PI / 16384.0;
fn angle_bits(a: f32) -> u16 {
    let q = (wrap_angle(a) / ANGLE_UNIT).round().clamp(-16384.0, 16383.0) as i16;
    (q as u16) << 1
}
fn angle_of(flags: u16) -> f32 {
    ((flags as i16) >> 1) as f32 * ANGLE_UNIT
}

/// A layered video (pictures straight RGBA, as they'll show).
#[derive(Debug, Clone, Default)]
pub struct Layered {
    pub w: u32,
    pub h: u32,
    pub fps: f32,
    pub count: u32,
    pub loop_start: u32,
    pub pictures: Vec<RgbaImage>,
    pub layers: Vec<Layer>,
    pub timing: Option<SongTiming>,
}

impl Layered {
    /// What a rebuilt clip becomes: each scene's background on the camera's path, its moving
    /// parts, then what stays put, each shown only in its own scene.
    pub fn from_rebuilt(r: &Rebuilt) -> Layered {
        let mut layers = Vec::new();
        for s in &r.shots {
            // each run of the scene's steps (more than one when the clip cuts back to it)
            let mut runs: Vec<(usize, usize)> = Vec::new();
            for i in 0..s.steps.len() {
                match runs.last_mut() {
                    Some(r) if s.steps[i] == s.steps[r.1 - 1] + 1 => r.1 = i + 1,
                    _ => runs.push((i, i + 1)),
                }
            }
            // the background, every step of each run (the camera's path), hidden after it
            let mut keys = Vec::new();
            for &(a, b) in &runs {
                let run: Vec<Key> = (a..b)
                    .map(|i| {
                        let p = s.path[i];
                        Key { step: s.steps[i], picture: s.plate as u16, x: p.0, y: p.1, w: p.2, h: p.3, hidden: false, angle: s.turn }
                    })
                    .collect();
                // (a step that only carries the line on is left out)
                keys.extend(thin(run));
                keys.push(hide(s.steps[b - 1] + 1, s.plate));
            }
            layers.push(Layer { keys, mesh: None });
            for part in s.parts.iter().chain(&s.overlay) {
                let mut keys = Vec::new();
                // (bent: a grid for each key, the one of the part's key it comes from)
                let bend = part.bend.as_ref();
                let mut grids: Vec<Vec<(f32, f32)>> = Vec::new();
                let grid_of = |i: usize| bend.and_then(|b| b.points.get(i)).cloned().unwrap_or_default();
                for (i, k) in part.keys.iter().enumerate() {
                    // (gone for a step or more: hidden until it's back)
                    if i > 0 && k.step > part.keys[i - 1].step + 1 {
                        keys.push(hide(part.keys[i - 1].step + 1, part.keys[i - 1].picture));
                        grids.push(grid_of(i - 1));
                    } else if i > 0 {
                        // (further than its own size since the step before: it shows there
                        // straight away, never sliding across the screen between the two places)
                        let p = part.keys[i - 1];
                        let size = p.w.max(p.h).max(k.w).max(k.h);
                        if (k.x - p.x).hypot(k.y - p.y) > 0.75 * size {
                            keys.push(Key { step: k.step, picture: p.picture as u16, x: p.x, y: p.y, w: p.w, h: p.h, hidden: false, angle: p.angle });
                            grids.push(grid_of(i - 1));
                        }
                    }
                    // (a bent key's box is the box round its grid: where an older plugin shows it)
                    let g = grid_of(i);
                    let (x, y, w, h) = if bend.is_some() && !g.is_empty() { Mesh::bounds(&g) } else { (k.x, k.y, k.w, k.h) };
                    keys.push(Key { step: k.step, picture: k.picture as u16, x, y, w, h, hidden: false, angle: k.angle });
                    grids.push(g);
                }
                if let Some(l) = part.keys.last() {
                    keys.push(hide(l.step + 1, l.picture));
                    grids.push(grid_of(part.keys.len() - 1));
                }
                let mesh = bend.map(|b| Mesh { cols: b.cols, rows: b.rows, points: grids, cells: Vec::new() });
                layers.push(Layer { keys, mesh });
            }
            for &(pic, x, y) in &s.fixed {
                let (w, h) = r.pictures[pic].dimensions();
                let mut keys = Vec::new();
                for &(a, b) in &runs {
                    keys.push(Key { step: s.steps[a], picture: pic as u16, x: x as f32 + w as f32 * 0.5, y: y as f32 + h as f32 * 0.5, w: w as f32, h: h as f32, hidden: false, angle: 0.0 });
                    keys.push(hide(s.steps[b - 1] + 1, pic));
                }
                layers.push(Layer { keys, mesh: None });
            }
        }
        // (no more bent layers, nor grids, than the plugin keeps: the rest are drawn whole, here as
        // there; the ones bent at the most keys keep their grids)
        let mut order: Vec<usize> = (0..layers.len()).filter(|&i| layers[i].mesh.is_some()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(layers[i].keys.len()));
        let mut bytes = 0usize;
        let mut kept = 0usize;
        for i in order {
            let m = layers[i].mesh.as_ref().unwrap();
            let per_key = (m.cols as usize + 1) * (m.rows as usize + 1) * 4 + m.cols as usize * m.rows as usize * 2;
            let cost = 4 + per_key * layers[i].keys.len();
            if kept < MAX_BENT && bytes + cost <= MAX_MESH_BYTES {
                kept += 1;
                bytes += cost;
            } else {
                layers[i].mesh = None;
            }
        }
        Layered { w: 960, h: 544, fps: r.fps, count: r.count, loop_start: 0, pictures: r.pictures.clone(), layers, timing: None }
    }

    /// Step `step` drawn (straight RGBA, w x h; clear where no layer shows), as the plugin
    /// shows it: each layer's picture stretched over its place, later ones in front.
    pub fn draw(&self, step: f32) -> RgbaImage {
        let mut img = RgbaImage::new(self.w, self.h);
        let (dw, dh) = (self.w as i32, self.h as i32);
        for l in &self.layers {
            let Some((pic, cx, cy, w, h)) = l.at(step) else { continue };
            let Some(p) = self.pictures.get(pic as usize) else { continue };
            if let (Some(m), Some(g)) = (&l.mesh, l.bend_at(step)) {
                draw_bent(&mut img, p, &self.pictures, &l.cells_at(step), m.cols as usize, m.rows as usize, &g);
                continue;
            }
            let (pw, ph) = p.dimensions();
            let (x0, y0) = ((cx - w * 0.5).round() as i32, (cy - h * 0.5).round() as i32);
            let (wi, hi) = (w.round().max(1.0) as i32, h.round().max(1.0) as i32);
            // (the Vita reads a picture drawn at another size smoothly - Paf sets every surface's
            // filter to linear - so between its 4 nearest px, edges held)
            let near = |at: f32, n: u32| -> (u32, u32, f32) {
                let a = at.max(0.0);
                let i = (a as u32).min(n - 1);
                (i, (i + 1).min(n - 1), a - i as f32)
            };
            // (turned: each screen px read from where it comes from in the picture; unturned
            // exactly as before)
            let angle = l.angle_at(step);
            let (sn, cs) = angle.sin_cos();
            let turned = angle.abs() > 1e-5;
            let (bx0, by0, bx1, by1) = if turned {
                let (ex, ey) = ((w * cs).abs() * 0.5 + (h * sn).abs() * 0.5, (w * sn).abs() * 0.5 + (h * cs).abs() * 0.5);
                ((cx - ex).floor() as i32, (cy - ey).floor() as i32, (cx + ex).ceil() as i32, (cy + ey).ceil() as i32)
            } else {
                (x0, y0, x0 + wi, y0 + hi)
            };
            for y in by0.max(0)..by1.min(dh) {
                for x in bx0.max(0)..bx1.min(dw) {
                    let ((x1, x2, fx), (y1, y2, fy)) = if turned {
                        let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                        let (u, v) = (dx * cs + dy * sn + w * 0.5, -dx * sn + dy * cs + h * 0.5);
                        if u < 0.0 || v < 0.0 || u >= w || v >= h {
                            continue;
                        }
                        (near(u * pw as f32 / w - 0.5, pw), near(v * ph as f32 / h - 0.5, ph))
                    } else {
                        (near(((x - x0) as f32 + 0.5) * pw as f32 / wi as f32 - 0.5, pw), near(((y - y0) as f32 + 0.5) * ph as f32 / hi as f32 - 0.5, ph))
                    };
                    let (a, b, c, d) = (p.get_pixel(x1, y1), p.get_pixel(x2, y1), p.get_pixel(x1, y2), p.get_pixel(x2, y2));
                    let mut px = image::Rgba([0u8; 4]);
                    for k in 0..4 {
                        let top = a[k] as f32 + (b[k] as f32 - a[k] as f32) * fx;
                        let low = c[k] as f32 + (d[k] as f32 - c[k] as f32) * fx;
                        px[k] = (top + (low - top) * fy + 0.5) as u8;
                    }
                    let s = &px;
                    if s[3] == 0 {
                        continue;
                    }
                    let d = img.get_pixel_mut(x as u32, y as u32);
                    if s[3] == 255 {
                        *d = *s;
                    } else {
                        let a = s[3] as u32;
                        for c in 0..3 {
                            d[c] = ((s[c] as u32 * a + d[c] as u32 * (255 - a)) / 255) as u8;
                        }
                        d[3] = d[3].max(s[3]);
                    }
                }
            }
        }
        img
    }

    /// Layer `layer` drawn onto `img` at `step` if it bends there (true), as `draw` does.
    pub fn draw_bent_layer(&self, img: &mut RgbaImage, layer: usize, step: f32) -> bool {
        let Some(l) = self.layers.get(layer) else { return false };
        let (Some(m), Some(g)) = (&l.mesh, l.bend_at(step)) else { return false };
        let Some((pic, ..)) = l.at(step) else { return false };
        let Some(p) = self.pictures.get(pic as usize) else { return false };
        draw_bent(img, p, &self.pictures, &l.cells_at(step), m.cols as usize, m.rows as usize, &g);
        true
    }

    /// What its bent layers' grids take on the Vita (kept with the pictures).
    pub fn mesh_bytes(&self) -> u64 {
        self.layers
            .iter()
            .filter_map(|l| l.mesh.as_ref())
            .map(|m| 8 + m.points.len() as u64 * ((m.cols as u64 + 1) * (m.rows as u64 + 1) * 4 + m.cols as u64 * m.rows as u64 * 2))
            .sum()
    }

    /// What its pictures take on the Vita (a byte a pixel and a palette each).
    pub fn picture_bytes(&self) -> u64 {
        self.pictures.iter().map(|p| { let (w, h) = stored_size(p); picture_cost(w, h) }).sum()
    }

    /// Its pictures made to fit the Vita: no side over `MAX_SIDE`, and all of them together
    /// within `MAX_BYTES`. They're drawn at the same size whatever they're kept at, so the
    /// memory goes where it shows most: a picture on screen big and for long (a background)
    /// keeps more of its detail than a look of a part seen for a moment.
    pub fn fit_pictures(&mut self) {
        self.fit_pictures_within(MAX_BYTES);
    }

    /// `fit_pictures` with room for `bytes` (what the page has free; the unpacking's share
    /// kept out of it).
    pub fn fit_pictures_within(&mut self, bytes: u64) {
        let bytes = bytes.saturating_sub(UNPACK_BYTES).saturating_sub(self.mesh_bytes());
        let n = self.pictures.len();
        if n == 0 {
            return;
        }
        // how much each one shows: screen pixels times steps
        let mut seen = vec![0f64; n];
        let mut as_is = vec![0u32; n]; // steps shown at its own size
        let mut shown = vec![0u32; n];
        for l in &self.layers {
            for step in 0..self.count.max(1) {
                if let Some((pic, _, _, w, h)) = l.at(step as f32) {
                    if let Some(v) = seen.get_mut(pic as usize) {
                        *v += (w * h).max(1.0) as f64;
                        shown[pic as usize] += 1;
                        let (pw, ph) = self.pictures[pic as usize].dimensions();
                        if (w - pw as f32).abs() < 1.0 && (h - ph as f32).abs() < 1.0 {
                            as_is[pic as usize] += 1;
                        }
                    }
                }
            }
        }
        // the scale of each: a sharper picture costs its area, and the detail lost shows as much
        // as it's seen, so the best split keeps (seen / area)^(1/3) in proportion (never above
        // its own size, nor any side over MAX_SIDE)
        let size: Vec<(u32, u32)> = self.pictures.iter().map(|p| p.dimensions()).collect();
        let most: Vec<f64> = size.iter().map(|&(w, h)| (MAX_SIDE as f64 / w.max(h) as f64).min(1.0)).collect();
        let want: Vec<f64> = size.iter().zip(&seen).map(|(&(w, h), &v)| (v.max(1.0) / (w as f64 * h as f64)).cbrt()).collect();
        // (what stays put on the screen at its own size while it shows, a HUD or a logo, keeps
        // its own size: shrunk, its lettering turns to blocks; small ones, a figure or an
        // object, are never less sharp than the sharpest background: shrunk, they smear)
        let whole: Vec<bool> =
            size.iter().enumerate().map(|(i, &(w, h))| shown[i] >= 8 && as_is[i] * 2 >= shown[i] && w * h * 4 <= self.w * self.h).collect();
        let small: Vec<bool> = size.iter().map(|&(w, h)| w * h <= SMALL_PICTURE).collect();
        let top = (0..n).filter(|&i| !whole[i] && !small[i]).map(|i| want[i]).fold(1.0, f64::max);
        let want: Vec<f64> = (0..n).map(|i| if whole[i] { 1e9 } else if small[i] { want[i].max(top) } else { want[i] }).collect();
        // (a big opaque one - a background - is kept in blocks, twice the px in the same memory,
        // when the memory is what holds it back: one that fits as sharp as it can be anyway is
        // kept a byte a px, which loses less)
        let mut blocks = vec![false; n];
        let lo = fit_scale(&size, &want, &most, &blocks, bytes);
        for (i, p) in self.pictures.iter().enumerate() {
            blocks[i] = p.width() * p.height() >= BLOCKS_FROM && lo * want[i] < most[i] * 0.95 && opaque(p);
        }
        let lo = if blocks.iter().any(|&b| b) { fit_scale(&size, &want, &most, &blocks, bytes) } else { lo };
        for (i, p) in self.pictures.iter_mut().enumerate() {
            let (nw, nh) = fitted_size(size[i], (lo * want[i]).min(most[i]), blocks[i]);
            if (nw, nh) != size[i] {
                *p = image::imageops::resize(p, nw, nh, image::imageops::FilterType::Triangle);
            }
            // (as the Vita will show it: blocks lose a little)
            if in_blocks(p) {
                *p = unblock(&to_blocks(p), nw, nh);
            }
        }
    }

}

/// The common scale (see `Layered::fit_pictures_within`) that puts the pictures within `bytes`,
/// those marked in `blocks` kept in blocks.
fn fit_scale(size: &[(u32, u32)], want: &[f64], most: &[f64], blocks: &[bool], bytes: u64) -> f64 {
    let n = size.len();
    let fitted = |i: usize, c: f64| -> (u32, u32) { fitted_size(size[i], (c * want[i]).min(most[i]), blocks[i]) };
    let cost = |c: f64| -> u64 {
        (0..n)
            .map(|i| {
                let (nw, nh) = fitted(i, c);
                if blocks[i] { picture_cost(nw | BLOCKS, nh) } else { picture_cost(stored_w(nw), nh) }
            })
            .sum()
    };
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    while cost(hi) <= bytes && hi < 1e6 && size.iter().enumerate().any(|(i, _)| hi * want[i] < most[i]) {
        hi *= 2.0;
    }
    for _ in 0..40 {
        let mid = (lo + hi) * 0.5;
        if cost(mid) <= bytes {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Fixes made by hand when the result is looked over. Each changes what one step (or a stretch)
/// shows; the steps around it keep what they had.
impl Layered {
    /// The front-most layer that shows something at (x, y) at `step` (not just its clear
    /// surround: rain laid over a whole scene doesn't hide the figures under it).
    pub fn layer_at(&self, step: u32, x: f32, y: f32) -> Option<usize> {
        self.layers.iter().enumerate().rev().find(|(_, l)| {
            l.at(step as f32).is_some_and(|(pic, cx, cy, w, h)| {
                let (u, v) = ((x - (cx - w * 0.5)) / w, (y - (cy - h * 0.5)) / h);
                let Some(p) = self.pictures.get(pic as usize) else { return false };
                (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) && {
                    // (a few px round the point: a thin part is easy to miss by one)
                    let (px, py) = ((u * p.width() as f32) as i32, (v * p.height() as f32) as i32);
                    (-2..=2).any(|dy| (-2..=2).any(|dx| {
                        let (qx, qy) = (px + dx, py + dy);
                        qx >= 0 && qy >= 0 && (qx as u32) < p.width() && (qy as u32) < p.height() && p.get_pixel(qx as u32, qy as u32)[3] > 64
                    }))
                }
            })
        }).map(|(i, _)| i)
    }

    /// The pictures layer `layer` shows, in the order it first shows them.
    pub fn looks_of(&self, layer: usize) -> Vec<u16> {
        let mut out: Vec<u16> = Vec::new();
        for k in self.layers.get(layer).map_or(&[][..], |l| &l.keys[..]) {
            if !k.hidden && !out.contains(&k.picture) {
                out.push(k.picture);
            }
        }
        out
    }

    /// Layer `layer` shows nothing from `from` to `to` (steps), then as before.
    pub fn hide_steps(&mut self, layer: usize, from: u32, to: u32) {
        let count = self.count;
        let Some(l) = self.layers.get_mut(layer) else { return };
        if to + 1 < count {
            own_key(l, to + 1);
        }
        // (the step before keeps gliding to where it was: a hidden key isn't one to glide to)
        if from > 0 {
            own_key(l, from - 1);
        }
        let i = own_key(l, from);
        l.keys[i].hidden = true;
        let keep: Vec<bool> = l.keys.iter().enumerate().map(|(n, k)| n <= i || k.step > to).collect();
        let mut n = 0;
        l.keys.retain(|_| {
            n += 1;
            keep[n - 1]
        });
        if let Some(m) = &mut l.mesh {
            let mut n = 0;
            m.points.retain(|_| {
                n += 1;
                keep.get(n - 1).copied().unwrap_or(false)
            });
            if !m.cells.is_empty() {
                let mut n = 0;
                m.cells.retain(|_| {
                    n += 1;
                    keep.get(n - 1).copied().unwrap_or(false)
                });
            }
        }
    }

    /// Layer `layer` shows picture `picture` at `step` only (at the size that picture is shown
    /// elsewhere, on the same centre).
    pub fn set_look(&mut self, layer: usize, step: u32, picture: u16) {
        let count = self.count;
        let Some(l) = self.layers.get_mut(layer) else { return };
        if l.at(step as f32).is_none() {
            return;
        }
        let size = l.keys.iter().find(|k| !k.hidden && k.picture == picture).map(|k| (k.w, k.h));
        if step + 1 < count {
            own_key(l, step + 1);
        }
        let i = own_key(l, step);
        let k = &mut l.keys[i];
        k.picture = picture;
        if let Some((w, h)) = size {
            (k.w, k.h) = (w, h);
        }
        // (bent: the other picture shows flat in the key's box)
        let k = *k;
        if let Some(m) = &mut l.mesh {
            if let Some(g) = m.points.get_mut(i) {
                *g = Mesh::flat(m.cols, m.rows, k.x, k.y, k.w, k.h);
            }
            if let Some(c) = m.cells.get_mut(i) {
                c.clear();
            }
        }
    }

    /// Layer `layer` moved by (dx, dy) at `step`; the steps either side glide to and from it.
    pub fn nudge(&mut self, layer: usize, step: u32, dx: f32, dy: f32) {
        let Some(l) = self.layers.get_mut(layer) else { return };
        if l.at(step as f32).is_none() {
            return;
        }
        let i = own_key(l, step);
        l.keys[i].x += dx;
        l.keys[i].y += dy;
        if let Some(g) = l.mesh.as_mut().and_then(|m| m.points.get_mut(i)) {
            for p in g.iter_mut() {
                p.0 += dx;
                p.1 += dy;
            }
        }
    }
}

/// Picture `p` cut into cols x rows cells, each drawn with its corners at grid `g` (screen px),
/// as the plugin does: each cell's four corners as two triangles split from the top right to the
/// bottom left, the picture read smoothly between its 4 nearest px.
fn draw_bent(img: &mut RgbaImage, own: &RgbaImage, all: &[RgbaImage], cells: &[u16], cols: usize, rows: usize, g: &[(f32, f32)]) {
    let gw = cols + 1;
    if g.len() != gw * (rows + 1) || cols == 0 || rows == 0 {
        return;
    }
    let (dw, dh) = (img.width() as i32, img.height() as i32);
    for cell in 0..cols * rows {
        let v = (cell / cols) * gw + cell % cols;
        // (its piece of the key's picture, or a patch picture whole)
        let patch = cells.get(cell).copied().filter(|&c| c != OWN_CELL).and_then(|c| all.get(c as usize));
        let p = patch.unwrap_or(own);
        let (pw, ph) = (p.width() as f32, p.height() as f32);
        let (c0, r0) = (cell % cols, cell / cols);
        let tex = |t: usize| {
            let (c, r) = (t % gw, t / gw);
            if patch.is_some() {
                ((c - c0) as f32 * pw, (r - r0) as f32 * ph)
            } else {
                (c as f32 / cols as f32 * pw, r as f32 / rows as f32 * ph)
            }
        };
        for tri in [[v, v + 1, v + gw], [v + 1, v + gw + 1, v + gw]] {
            let d = [g[tri[0]], g[tri[1]], g[tri[2]]];
            let t = [tex(tri[0]), tex(tri[1]), tex(tri[2])];
            let den = (d[1].0 - d[0].0) * (d[2].1 - d[0].1) - (d[2].0 - d[0].0) * (d[1].1 - d[0].1);
            if den.abs() < 1e-6 {
                continue;
            }
            let x0 = d.iter().map(|q| q.0).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
            let x1 = (d.iter().map(|q| q.0).fold(f32::MIN, f32::max).ceil() as i32).min(dw - 1);
            let y0 = d.iter().map(|q| q.1).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
            let y1 = (d.iter().map(|q| q.1).fold(f32::MIN, f32::max).ceil() as i32).min(dh - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let l1 = ((px - d[0].0) * (d[2].1 - d[0].1) - (d[2].0 - d[0].0) * (py - d[0].1)) / den;
                    let l2 = ((d[1].0 - d[0].0) * (py - d[0].1) - (px - d[0].0) * (d[1].1 - d[0].1)) / den;
                    let l0 = 1.0 - l1 - l2;
                    // (a px on the line between two triangles is drawn once: by the one on its
                    // lower right, as a GPU's fill rule does)
                    if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 || (l2 == 0.0 && tri[0] == v + 1) {
                        continue;
                    }
                    let u = l0 * t[0].0 + l1 * t[1].0 + l2 * t[2].0;
                    let w = l0 * t[0].1 + l1 * t[1].1 + l2 * t[2].1;
                    let s = sample(p, u - 0.5, w - 0.5);
                    blend(img.get_pixel_mut(x as u32, y as u32), &s);
                }
            }
        }
    }
}

/// `p` read between its 4 nearest px at (x, y) (px centres at whole numbers), edges held.
fn sample(p: &RgbaImage, x: f32, y: f32) -> image::Rgba<u8> {
    let (w, h) = (p.width(), p.height());
    let near = |a: f32, n: u32| -> (u32, u32, f32) {
        let a = a.max(0.0);
        let i = (a as u32).min(n - 1);
        (i, (i + 1).min(n - 1), (a - i as f32).min(1.0))
    };
    let ((x1, x2, fx), (y1, y2, fy)) = (near(x, w), near(y, h));
    let (a, b, c, d) = (p.get_pixel(x1, y1), p.get_pixel(x2, y1), p.get_pixel(x1, y2), p.get_pixel(x2, y2));
    let mut px = image::Rgba([0u8; 4]);
    for k in 0..4 {
        let top = a[k] as f32 + (b[k] as f32 - a[k] as f32) * fx;
        let low = c[k] as f32 + (d[k] as f32 - c[k] as f32) * fx;
        px[k] = (top + (low - top) * fy + 0.5) as u8;
    }
    px
}

/// `s` laid over `d` (straight alpha).
fn blend(d: &mut image::Rgba<u8>, s: &image::Rgba<u8>) {
    if s[3] == 0 {
        return;
    }
    if s[3] == 255 {
        *d = *s;
        return;
    }
    let a = s[3] as u32;
    for c in 0..3 {
        d[c] = ((s[c] as u32 * a + d[c] as u32 * (255 - a)) / 255) as u8;
    }
    d[3] = d[3].max(s[3]);
}

/// A key of the layer's own at `step`, as it shows there now (the index of the one that counts).
fn own_key(l: &mut Layer, step: u32) -> usize {
    if let Some(i) = l.keys.iter().rposition(|k| k.step == step) {
        return i;
    }
    let i = l.keys.iter().rposition(|k| k.step < step).map_or(0, |i| i + 1);
    let k = match l.at(step as f32) {
        Some((picture, x, y, w, h)) => Key { step, picture, x, y, w, h, hidden: false, angle: l.angle_at(step as f32) },
        None => hide(step, l.keys.get(i.wrapping_sub(1)).map_or(0, |k| k.picture as usize)),
    };
    // (a bent layer's grid where it is then; a hidden key's is never drawn)
    let bend = l.grid_at(step as f32);
    if let Some(m) = &mut l.mesh {
        let g = bend.or_else(|| m.points.get(i.wrapping_sub(1)).or(m.points.get(i)).cloned()).unwrap_or_default();
        m.points.insert(i.min(m.points.len()), g);
        if !m.cells.is_empty() {
            let c = m.cells.get(i.wrapping_sub(1)).cloned().unwrap_or_default();
            m.cells.insert(i.min(m.cells.len()), c);
        }
    }
    l.keys.insert(i, k);
    i
}

/// A picture of `size` at scale `k`: in blocks, its sides powers of two.
fn fitted_size((w, h): (u32, u32), k: f64, blocks: bool) -> (u32, u32) {
    if blocks {
        (block_side(w as f64 * k, w), block_side(h as f64 * k, h))
    } else {
        (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1))
    }
}

/// A picture this small (px) is kept at its own size when the pictures are fitted to memory.
const SMALL_PICTURE: u32 = 96 * 96;

fn hide(step: u32, picture: usize) -> Key {
    Key { step, picture: picture as u16, x: 0.0, y: 0.0, w: 0.0, h: 0.0, hidden: true, angle: 0.0 }
}

/// Leaves out keys that lie on the straight line between their neighbours (within half a px).
fn thin(keys: Vec<Key>) -> Vec<Key> {
    if keys.len() < 3 {
        return keys;
    }
    let mut out = vec![keys[0]];
    for i in 1..keys.len() - 1 {
        let (a, k, b) = (*out.last().unwrap(), keys[i], keys[i + 1]);
        let f = (k.step - a.step) as f32 / (b.step - a.step).max(1) as f32;
        let l = |p: f32, q: f32, v: f32| (v - (p + (q - p) * f)).abs();
        let off = l(a.x, b.x, k.x).max(l(a.y, b.y, k.y)).max(l(a.w, b.w, k.w)).max(l(a.h, b.h, k.h)).max(l(a.angle, b.angle, k.angle) * 100.0);
        if off > 0.5 || k.picture != a.picture {
            out.push(k);
        }
    }
    out.push(*keys.last().unwrap());
    out
}

/// A picture's width as stored: a multiple of 16 (it's resized to it; drawn at its own size).
fn stored_w(w: u32) -> u32 {
    w.div_ceil(16).max(1) * 16
}

/// The picture table's mark (on the width) for a picture kept in blocks.
pub const BLOCKS: u32 = 0x8000;
/// The smallest picture (px) the fitting keeps in blocks.
const BLOCKS_FROM: u32 = 128 * 128;

fn opaque(p: &RgbaImage) -> bool {
    p.pixels().all(|px| px[3] == 255)
}

/// Whether `p` is stored in blocks: opaque, its sides powers of two from 16 to `MAX_SIDE`.
fn in_blocks(p: &RgbaImage) -> bool {
    let side = |v: u32| v.is_power_of_two() && (16..=MAX_SIDE).contains(&v);
    side(p.width()) && side(p.height()) && opaque(p)
}

/// A side for a picture kept in blocks, about `want` px: the nearest power of two (16 to
/// `MAX_SIDE`), never much over the `own` side it has.
fn block_side(want: f64, own: u32) -> u32 {
    let mut s = 16u32;
    while s < MAX_SIDE && (s * 2) as f64 <= want * 1.41 && s * 2 <= own.next_power_of_two() {
        s *= 2;
    }
    s
}

/// How `p` is stored: its size in the picture table (the width marked when in blocks).
fn stored_size(p: &RgbaImage) -> (u32, u32) {
    if in_blocks(p) { (p.width() | BLOCKS, p.height()) } else { (stored_w(p.width()), p.height()) }
}

/// What a picture of the table's size (`w` marked or not) takes on the Vita.
pub fn picture_cost(w: u32, h: u32) -> u64 {
    if w & BLOCKS != 0 {
        (w & !BLOCKS) as u64 * h as u64 / 2 + PICTURE_OBJECT
    } else {
        w as u64 * h as u64 + 1024 + PICTURE_OBJECT
    }
}

/// `p` (sides multiples of 4) in 4 x 4 blocks, row by row.
fn to_blocks(p: &RgbaImage) -> Vec<u8> {
    let f = texpresso::Format::Bc1;
    let (w, h) = (p.width() as usize, p.height() as usize);
    let mut out = vec![0u8; f.compressed_size(w, h)];
    f.compress(p.as_raw(), w, h, texpresso::Params::default(), &mut out);
    out
}

fn unblock(b: &[u8], w: u32, h: u32) -> RgbaImage {
    let mut px = vec![0u8; (w * h * 4) as usize];
    texpresso::Format::Bc1.decompress(b, w as usize, h as usize, &mut px);
    let mut img = RgbaImage::from_raw(w, h, px).unwrap_or_else(|| RgbaImage::new(w, h));
    img.pixels_mut().for_each(|p| p[3] = 255);
    img
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    b.get(i..i + 2).map(|v| u16::from_le_bytes([v[0], v[1]]))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    b.get(i..i + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

/// Writes `v` (its pictures fitted first) as a `.vtl`.
pub fn write(path: &Path, v: &Layered) -> Result<(), String> {
    if v.pictures.is_empty() || v.pictures.len() > u16::MAX as usize || v.layers.len() > u16::MAX as usize || v.count == 0 {
        return Err("Nothing to save.".into());
    }
    let keys: Vec<&[Key]> = v.layers.iter().map(|l| &l.keys[..l.keys.len().min(u16::MAX as usize)]).collect();
    let nkeys: usize = keys.iter().map(|k| k.len()).sum();
    let mut out = Vec::new();
    out.extend_from_slice(b"VTL1");
    out.extend_from_slice(&(v.w as u16).to_le_bytes());
    out.extend_from_slice(&(v.h as u16).to_le_bytes());
    out.extend_from_slice(&v.count.to_le_bytes());
    out.extend_from_slice(&((v.fps * 1000.0).round() as u32).to_le_bytes());
    let flags: u32 = match &v.timing {
        Some(t) if t.own => 6,
        Some(_) => 2,
        None => 0,
    };
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&v.loop_start.to_le_bytes());
    out.extend_from_slice(&(v.pictures.len() as u16).to_le_bytes());
    out.extend_from_slice(&(v.layers.len() as u16).to_le_bytes());
    out.extend_from_slice(&(nkeys as u32).to_le_bytes());
    if let Some(t) = &v.timing {
        out.extend_from_slice(&t.bytes());
    }
    // the pictures packed first (the table needs their sizes)
    let mut data = Vec::new();
    for p in &v.pictures {
        let (w, h) = p.dimensions();
        let (sw, _) = stored_size(p);
        let mut raw = Vec::new();
        if sw & BLOCKS != 0 {
            raw = to_blocks(p);
        } else {
            let img = if sw != w { image::imageops::resize(p, sw, h, image::imageops::FilterType::Triangle) } else { p.clone() };
            indexed(&img, &mut raw);
        }
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
        z.write_all(&raw).map_err(|e| e.to_string())?;
        let packed = z.finish().map_err(|e| e.to_string())?;
        out.extend_from_slice(&(sw as u16).to_le_bytes());
        out.extend_from_slice(&(h as u16).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        data.extend_from_slice(&packed);
    }
    for k in &keys {
        out.extend_from_slice(&(k.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    for k in keys.iter().flat_map(|k| k.iter()) {
        out.extend_from_slice(&k.step.to_le_bytes());
        out.extend_from_slice(&k.picture.to_le_bytes());
        out.extend_from_slice(&(k.x.round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
        out.extend_from_slice(&(k.y.round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
        out.extend_from_slice(&(k.w.round().clamp(0.0, 65535.0) as u16).to_le_bytes());
        out.extend_from_slice(&(k.h.round().clamp(0.0, 65535.0) as u16).to_le_bytes());
        out.extend_from_slice(&(k.hidden as u16 | if k.hidden { 0 } else { angle_bits(k.angle) }).to_le_bytes());
    }
    out.extend_from_slice(&data);
    let bent: Vec<(usize, &Mesh)> = v.layers.iter().enumerate().filter_map(|(i, l)| l.mesh.as_ref().map(|m| (i, m))).collect();
    if !bent.is_empty() {
        out.extend_from_slice(b"MESH");
        out.extend_from_slice(&(bent.len() as u32).to_le_bytes());
        for (i, m) in bent {
            let n = (m.cols as usize + 1) * (m.rows as usize + 1);
            out.extend_from_slice(&(i as u16).to_le_bytes());
            out.push(m.cols);
            out.push(m.rows);
            for k in 0..keys[i].len() {
                let g = m.points.get(k).or(m.points.last());
                for j in 0..n {
                    let p = g.and_then(|g| g.get(j)).copied().unwrap_or((0.0, 0.0));
                    out.extend_from_slice(&((p.0 * 4.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
                    out.extend_from_slice(&((p.1 * 4.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
                }
                let c = m.cells.get(k);
                for j in 0..m.cols as usize * m.rows as usize {
                    out.extend_from_slice(&c.and_then(|c| c.get(j)).copied().unwrap_or(OWN_CELL).to_le_bytes());
                }
            }
        }
    }
    let tmp = path.with_extension("vtl.part");
    std::fs::write(&tmp, out).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Clear colours kept for the edges of what shows (see `indexed`).
const EDGE_COLOURS: usize = 24;

/// A picture as stored: its palette (256 x RGBA) then a colour per px, onto `out`. The Vita
/// reads a picture drawn at another size between its 4 nearest px, colour and see-through-ness
/// each on its own, so a clear px beside one that shows lends it its colour: clear black would
/// edge everything in a dark rim. So the clear px round what shows are clear in their
/// neighbours' colour (a few clear colours of their own), the rest clear black.
fn indexed(img: &RgbaImage, out: &mut Vec<u8>) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let shows = |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && img.get_pixel(x as u32, y as u32)[3] >= vtv::CLEAR;
    // (each clear px beside what shows: their colour, the more they show the more it counts)
    let mut edge: Vec<(usize, [u8; 4])> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if shows(x, y) {
                continue;
            }
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                if shows(x + dx, y + dy) {
                    let p = img.get_pixel((x + dx) as u32, (y + dy) as u32);
                    let a = p[3] as u32;
                    (0..3).for_each(|c| sum[c] += p[c] as u32 * a);
                    n += a;
                }
            }
            if n > 0 {
                edge.push(((y * w + x) as usize, [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255]));
            }
        }
    }
    let raw = img.as_raw().as_slice();
    if edge.is_empty() {
        let mut pal = Palette::new(&[raw]);
        out.extend_from_slice(pal.rgba());
        out.extend(img.pixels().map(|px| pal.index(&px.0)));
        return;
    }
    let shown = 255 - EDGE_COLOURS;
    let mut pal = Palette::with(&[raw], shown);
    let edge_px: Vec<u8> = edge.iter().flat_map(|e| e.1).collect();
    let nq = color_quant::NeuQuant::new(10, EDGE_COLOURS, &edge_px);
    let mut rgba = pal.rgba().to_vec();
    for (i, c) in nq.color_map_rgba().chunks_exact(4).enumerate() {
        let at = (1 + shown + i) * 4;
        rgba[at..at + 3].copy_from_slice(&c[..3]);
        rgba[at + 3] = 0;
    }
    out.extend_from_slice(&rgba);
    let start = out.len();
    out.extend(img.pixels().map(|px| pal.index(&px.0)));
    for (i, c) in &edge {
        out[start + i] = (1 + shown + nq.index_of(c)) as u8;
    }
}

/// Reads a `.vtl` (its pictures unpacked to straight RGBA).
pub fn read(path: &Path) -> Option<Layered> {
    let b = std::fs::read(path).ok()?;
    if b.get(0..4)? != b"VTL1" {
        return None;
    }
    let (w, h, count) = (u16_at(&b, 4)? as u32, u16_at(&b, 6)? as u32, u32_at(&b, 8)?);
    let fps = u32_at(&b, 12)? as f32 / 1000.0;
    let flags = u32_at(&b, 16)?;
    let loop_start = u32_at(&b, 20)?;
    let (np, nl) = (u16_at(&b, 24)? as usize, u16_at(&b, 26)? as usize);
    let mut at = 32;
    let mut timing = None;
    if flags & 2 != 0 {
        let n = (u32_at(&b, at + 12)? as usize).min(crate::vtv::MAX_SECTIONS);
        let mut t = SongTiming::parse(b.get(at..at + 16 + n * 16)?, count)?;
        t.own = flags & 4 != 0;
        timing = Some(t);
        at += 16 + n * 16;
    }
    let table = at;
    let counts = table + np * 12;
    let keys_at = counts + nl * 4;
    let data = keys_at + u32_at(&b, 28)? as usize * 16;
    let mut pictures = Vec::with_capacity(np);
    let mut data_end = data;
    for i in 0..np {
        let e = table + i * 12;
        data_end = data_end.max(data + u32_at(&b, e + 4)? as usize + u32_at(&b, e + 8)? as usize);
        let (pw, ph) = (u16_at(&b, e)? as u32, u16_at(&b, e + 2)? as u32);
        let (off, n) = (u32_at(&b, e + 4)? as usize, u32_at(&b, e + 8)? as usize);
        let packed = b.get(data + off..data + off + n)?;
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(packed).read_to_end(&mut raw).ok()?;
        if pw & BLOCKS != 0 {
            let pw = pw & !BLOCKS;
            if raw.len() != (pw * ph / 2) as usize {
                return None;
            }
            pictures.push(unblock(&raw, pw, ph));
            continue;
        }
        if raw.len() != 1024 + (pw * ph) as usize {
            return None;
        }
        let (pal, idx) = raw.split_at(1024);
        let px: Vec<u8> = idx.iter().flat_map(|&i| pal[i as usize * 4..i as usize * 4 + 4].iter().copied()).collect();
        pictures.push(RgbaImage::from_raw(pw, ph, px)?);
    }
    let mut layers = Vec::with_capacity(nl);
    let mut at = keys_at;
    for l in 0..nl {
        let n = u16_at(&b, counts + l * 4)? as usize;
        let mut keys = Vec::with_capacity(n);
        for _ in 0..n {
            let k = b.get(at..at + 16)?;
            let i16_at = |i: usize| i16::from_le_bytes([k[i], k[i + 1]]) as f32;
            let u16k = |i: usize| u16::from_le_bytes([k[i], k[i + 1]]);
            keys.push(Key {
                step: u32::from_le_bytes([k[0], k[1], k[2], k[3]]),
                picture: u16k(4),
                x: i16_at(6),
                y: i16_at(8),
                w: u16k(10) as f32,
                h: u16k(12) as f32,
                hidden: u16k(14) & 1 != 0,
                angle: angle_of(u16k(14)),
            });
            at += 16;
        }
        layers.push(Layer { keys, mesh: None });
    }
    if b.get(data_end..data_end + 4) == Some(b"MESH".as_slice()) {
        let n = u32_at(&b, data_end + 4)? as usize;
        let mut at = data_end + 8;
        for _ in 0..n.min(nl) {
            let li = u16_at(&b, at)? as usize;
            let (cols, rows) = (*b.get(at + 2)?, *b.get(at + 3)?);
            at += 4;
            let pts = (cols as usize + 1) * (rows as usize + 1);
            let nk = layers.get(li)?.keys.len();
            let mut points = Vec::with_capacity(nk);
            let mut cells = Vec::with_capacity(nk);
            let nc = cols as usize * rows as usize;
            for _ in 0..nk {
                let mut g = Vec::with_capacity(pts);
                for j in 0..pts {
                    let q = at + j * 4;
                    let x = i16::from_le_bytes([*b.get(q)?, *b.get(q + 1)?]) as f32 / 4.0;
                    let y = i16::from_le_bytes([*b.get(q + 2)?, *b.get(q + 3)?]) as f32 / 4.0;
                    g.push((x, y));
                }
                at += pts * 4;
                points.push(g);
                let c: Option<Vec<u16>> = (0..nc).map(|j| u16_at(&b, at + j * 2)).collect();
                let c = c?;
                at += nc * 2;
                cells.push(if c.iter().all(|&x| x == OWN_CELL) { Vec::new() } else { c });
            }
            let cells = if cells.iter().all(|c| c.is_empty()) { Vec::new() } else { cells };
            layers[li].mesh = Some(Mesh { cols, rows, points, cells });
        }
    }
    Some(Layered { w, h, fps, count, loop_start, pictures, layers, timing })
}

/// The size of each picture in a `.vtl` as its table has it (the width marked `BLOCKS` for one
/// kept in blocks; `picture_cost` reads it), headers only: nothing unpacked.
pub fn picture_sizes(path: &Path) -> Option<Vec<(u32, u32)>> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut hd = [0u8; 32];
    f.read_exact(&mut hd).ok()?;
    if &hd[0..4] != b"VTL1" {
        return None;
    }
    let np = u16_at(&hd, 24)? as usize;
    if u32_at(&hd, 16)? & 2 != 0 {
        let mut top = [0u8; 16];
        f.read_exact(&mut top).ok()?;
        let n = (u32_at(&top, 12)? as usize).min(crate::vtv::MAX_SECTIONS);
        f.seek(SeekFrom::Current((n * 16) as i64)).ok()?;
    }
    let mut table = vec![0u8; np * 12];
    f.read_exact(&mut table).ok()?;
    table.chunks(12).map(|p| Some((u16_at(p, 0)? as u32, u16_at(p, 2)? as u32))).collect()
}

/// Gives an existing layered video new song timing (None: none), keeping the rest as it is.
pub fn set_timing(path: &Path, timing: Option<&SongTiming>) -> Result<(), String> {
    let b = std::fs::read(path).map_err(|e| e.to_string())?;
    if b.get(0..4) != Some(b"VTL1".as_slice()) {
        return Err("Not a layered video the plugin plays.".into());
    }
    let short = || "The layered video is cut short.".to_string();
    let flags = u32_at(&b, 16).ok_or_else(short)?;
    let mut rest = 32;
    if flags & 2 != 0 {
        let n = (u32_at(&b, 44).ok_or_else(short)? as usize).min(crate::vtv::MAX_SECTIONS);
        rest += 16 + n * 16;
    }
    let mut out = b.get(..32).ok_or_else(short)?.to_vec();
    let flags = (flags & !6) | match timing {
        Some(t) if t.own => 6,
        Some(_) => 2,
        None => 0,
    };
    out[16..20].copy_from_slice(&flags.to_le_bytes());
    if let Some(t) = timing {
        out.extend_from_slice(&t.bytes());
    }
    out.extend_from_slice(b.get(rest..).ok_or_else(short)?);
    let tmp = path.with_extension("vtl.part");
    std::fs::write(&tmp, out).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving() -> Layered {
        // one part gliding from x 100 to 200 over steps 0..10, two looks (0 then 1 from step 5)
        let k = |step, picture, x| Key { step, picture, x, y: 50.0, w: 20.0, h: 20.0, hidden: false, angle: 0.0 };
        let pics = vec![RgbaImage::from_pixel(20, 20, image::Rgba([255, 0, 0, 255])), RgbaImage::from_pixel(20, 20, image::Rgba([0, 255, 0, 255]))];
        let layers = vec![Layer { keys: vec![k(0, 0, 100.0), k(5, 1, 150.0), k(10, 1, 200.0), hide(11, 1)], mesh: None }];
        Layered { w: 960, h: 544, fps: 12.0, count: 12, loop_start: 0, pictures: pics, layers, timing: None }
    }

    fn all(v: &Layered) -> Vec<Option<(u16, f32, f32, f32, f32)>> {
        (0..v.count).map(|s| v.layers[0].at(s as f32)).collect()
    }

    #[test]
    fn hand_fixes_touch_only_their_steps() {
        let before = all(&moving());
        let mut v = moving();
        v.hide_steps(0, 3, 6);
        let after = all(&v);
        for s in 0..12 {
            if (3..=6).contains(&s) { assert!(after[s].is_none(), "step {s} shown"); } else { assert_eq!(after[s], before[s], "step {s}"); }
        }
        let mut v = moving();
        v.set_look(0, 2, 1);
        let after = all(&v);
        for s in 0..12 {
            if s == 2 { assert_eq!(after[s].map(|a| a.0), Some(1)); assert_eq!(after[s].map(|a| a.1), before[s].map(|b| b.1)); } else { assert_eq!(after[s], before[s], "step {s}"); }
        }
        let mut v = moving();
        v.nudge(0, 5, 0.0, 30.0);
        let after = all(&v);
        assert_eq!(after[5].map(|a| a.2), Some(80.0));
        assert_eq!(after[0], before[0]);
        assert_eq!(after[10], before[10]);
        assert_eq!(v.layer_at(5, 150.0, 80.0), Some(0));
        assert_eq!(v.layer_at(5, 150.0, 50.0), None);
    }

    #[test]
    fn bent_layers_keep_their_grid_and_hand_fixes_keep_it_in_step() {
        let mut v = moving();
        // keys 0 and 1 (steps 0 and 5) bent: a 2 x 1 grid whose middle column sags at step 5
        let flat = |x: f32| Mesh::flat(2, 1, x, 50.0, 20.0, 20.0);
        let mut sag = flat(150.0);
        sag[1].1 += 8.0;
        sag[4].1 += 8.0;
        v.layers[0].mesh = Some(Mesh { cols: 2, rows: 1, points: vec![flat(100.0), sag.clone(), flat(200.0), flat(200.0)], cells: vec![vec![], vec![OWN_CELL, 0], vec![], vec![]] });
        let file = std::env::temp_dir().join(format!("vta_bent_{}.vtl", std::process::id()));
        write(&file, &v).unwrap();
        let back = read(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        let mut want = v.layers[0].mesh.clone().unwrap();
        want.cells = vec![vec![], vec![OWN_CELL, 0], vec![], vec![]];
        assert_eq!(back.layers[0].mesh, Some(want), "the grid comes back as it went (quarter px)");
        // (step 5's right cell shows picture 0 - red - whole, the left its piece of picture 1)
        let img5 = back.draw(5.0);
        assert_eq!(img5.get_pixel(155, 50)[0], 255);
        assert_eq!(img5.get_pixel(145, 50)[1], 255);
        // step 7.5: picture 1 from key 5 to key 10, half way: the sag half gone
        let g = back.layers[0].bend_at(7.5).unwrap();
        assert!((g[1].1 - (40.0 + 4.0)).abs() < 0.01, "{:?}", g[1]);
        // drawn: the sagging middle reaches lower than the flat ends
        let img = back.draw(5.0);
        assert!(img.get_pixel(150, 64)[3] > 0 && img.get_pixel(141, 64)[3] == 0, "the cell's middle sags");
        // hand fixes keep one grid per key
        let mut h = back.clone();
        h.nudge(0, 3, 5.0, 0.0);
        h.hide_steps(0, 6, 8);
        h.set_look(0, 2, 1);
        let l = &h.layers[0];
        assert_eq!(l.mesh.as_ref().unwrap().points.len(), l.keys.len());
        assert_eq!(l.grid_at(0.0).unwrap(), flat(100.0));
        assert!(l.bend_at(0.0).is_none(), "a flat grid draws as unbent");
    }

    #[test]
    fn turned_pieces_keep_their_angle_and_turn_the_short_way() {
        let mut v = moving();
        // 170 degrees then -170: the short way is 20 degrees through 180, not 340 back
        let (a, b) = (170f32.to_radians(), (-170f32).to_radians());
        v.layers[0].keys[1].angle = a;
        v.layers[0].keys[2].angle = b;
        let file = std::env::temp_dir().join(format!("vta_turn_{}.vtl", std::process::id()));
        write(&file, &v).unwrap();
        let back = read(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        let ks = &back.layers[0].keys;
        assert!((ks[1].angle - a).abs() < 0.001 && (ks[2].angle - b).abs() < 0.001);
        assert_eq!(ks[0].angle, 0.0);
        let mid = back.layers[0].angle_at(7.5).to_degrees();
        assert!((mid.abs() - 180.0).abs() < 0.5, "{mid}");
        // a turned piece draws inside its turned box only: a 20x20 square turned 45 degrees
        let mut sq = moving();
        sq.layers[0].keys[0].angle = 45f32.to_radians();
        let img = sq.draw(0.0);
        assert!(img.get_pixel(100, 50 - 13)[3] > 0, "the top corner reaches up");
        assert_eq!(img.get_pixel(100 - 9, 50 - 9)[3], 0, "the unturned corner is empty");
    }
}
