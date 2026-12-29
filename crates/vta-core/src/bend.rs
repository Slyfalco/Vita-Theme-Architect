//! Bent parts: a part's picture laid over a grid whose points move on their own, so the picture
//! bends to where the drawing went (an arm swinging, hair swaying, a body leaning) instead of
//! only moving. The grid's cells are drawn by the plugin as sprites of their own with their four
//! corners placed (`vtl::Mesh`), each as two triangles split from the top right to the bottom
//! left, which is how the grid is fitted here too.
//!
//! The fit is dense (every few px of the picture take part): Gauss-Newton on the grid points,
//! coarse to fine, with neighbouring points kept moving alike, and px whose drawing changed
//! (a mouth opening) counting little so they don't pull the grid about.

use image::{imageops, Rgba, RgbaImage};

/// It works first at half the screen's size, then at its own (where it's judged: as shown).
const SCALE: f32 = 0.5;
/// Every this many px of the picture take part (at each size).
const STEP: usize = 2;
const FULL_STEP: usize = 3;
/// How strongly neighbouring points move alike.
const STIFF: f64 = 400.0;

pub type Pt = (f32, f32);

/// A picture to bend, prepared: its px with their triangle's corners and weights.
pub struct Bendable {
    cols: usize,
    rows: usize,
    /// at half size and at its own: the picture and its px that take part
    half: Level,
    full: Level,
    edges: Vec<(usize, usize)>,
}

struct Level {
    scale: f32,
    pic: RgbaImage,
    /// (x, y in the picture at this size, corners, weights)
    px: Vec<(f32, f32, [usize; 3], [f32; 3])>,
}

impl Level {
    fn new(picture: &RgbaImage, scale: f32, step: usize, cols: usize, rows: usize) -> Level {
        let (w, h) = (((picture.width() as f32 * scale).round() as u32).max(2), ((picture.height() as f32 * scale).round() as u32).max(2));
        let pic = if scale == 1.0 { picture.clone() } else { imageops::resize(picture, w, h, imageops::FilterType::Triangle) };
        let mut px = Vec::new();
        for y in (0..h as usize).step_by(step) {
            for x in (0..w as usize).step_by(step) {
                if pic.get_pixel(x as u32, y as u32)[3] < 200 {
                    continue;
                }
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let (vs, ws) = corners(cols, rows, fx / w as f32 * cols as f32, fy / h as f32 * rows as f32);
                px.push((fx, fy, vs, ws));
            }
        }
        Level { scale, pic, px }
    }
}

/// The grid a picture of `w` x `h` is cut into for at most `sprites` sprites on the Vita: whole
/// tiles (`vtl::TILE`), their cells as square as they can be, within `vtl::MAX_POINTS`: (cols, rows).
pub fn grid_for(w: f32, h: f32, sprites: usize) -> (usize, usize) {
    let (tw, th) = crate::vtl::TILE;
    let mut best = (0, 0, f32::MAX);
    for tc in 1..=sprites.max(1) {
        for tr in 1..=sprites.max(1) / tc {
            let (cols, rows) = (tc * tw, tr * th);
            if (cols + 1) * (rows + 1) > crate::vtl::MAX_POINTS {
                continue;
            }
            // (more cells first, then the squarest)
            let squareness = ((w / cols as f32) / (h / rows as f32)).ln().abs();
            let score = -((cols * rows) as f32) + squareness * 40.0;
            if score < best.2 {
                best = (cols, rows, score);
            }
        }
    }
    if best.0 == 0 { (1, 1) } else { (best.0, best.1) }
}

pub(crate) fn corners(cols: usize, rows: usize, u: f32, v: f32) -> ([usize; 3], [f32; 3]) {
    let gw = cols + 1;
    let u = u.clamp(0.0, cols as f32 - 1e-3);
    let v = v.clamp(0.0, rows as f32 - 1e-3);
    let (c, r) = (u as usize, v as usize);
    let (fu, fv) = (u - c as f32, v - r as f32);
    let i = r * gw + c;
    // (the top-left triangle is tl, tr, bl; the other tr, br, bl)
    if fu + fv <= 1.0 {
        ([i, i + 1, i + gw], [1.0 - fu - fv, fu, fv])
    } else {
        ([i + 1, i + gw + 1, i + gw], [1.0 - fv, fu + fv - 1.0, 1.0 - fu])
    }
}

impl Bendable {
    pub fn new(picture: &RgbaImage, cols: usize, rows: usize) -> Bendable {
        let half = Level::new(picture, SCALE, STEP, cols, rows);
        let full = Level::new(picture, 1.0, FULL_STEP, cols, rows);
        let gw = cols + 1;
        let mut edges = Vec::new();
        for v in 0..gw * (rows + 1) {
            if v % gw + 1 < gw {
                edges.push((v, v + 1));
            }
            if v / gw < rows {
                edges.push((v, v + gw));
            }
        }
        Bendable { cols, rows, half, full, edges }
    }

    /// The grid unbent, the picture's centre at (cx, cy) on the screen at its own size.
    pub fn flat(&self, cx: f32, cy: f32, w: f32, h: f32) -> Vec<Pt> {
        crate::vtl::Mesh::flat(self.cols as u8, self.rows as u8, cx, cy, w, h)
    }

    /// The grid (screen px) that best lays the picture over the screen, from `start`: first
    /// over `half` (the screen at half size), then over `full` (at its own).
    pub fn fit(&self, half: &RgbaImage, full: &RgbaImage, start: &[Pt]) -> Vec<Pt> {
        let g = self.fit_level(&self.half, half, start, &[(3.0, 6), (1.5, 5), (0.0, 6)]);
        self.fit_level(&self.full, full, &g, &[(0.0, 4)])
    }

    fn fit_level(&self, lv: &Level, frame: &RgbaImage, start: &[Pt], stages: &[(f32, usize)]) -> Vec<Pt> {
        let nv = (self.cols + 1) * (self.rows + 1);
        let n2 = nv * 2;
        if lv.px.len() < 16 || start.len() != nv {
            return start.to_vec();
        }
        let sc = lv.scale;
        let mut g: Vec<Pt> = start.iter().map(|p| (p.0 * sc, p.1 * sc)).collect();
        let rest = g.clone();
        for &(rad, iters) in stages {
            let (tgt, src) = if rad > 0.0 { (imageops::blur(frame, rad), imageops::blur(&lv.pic, rad)) } else { (frame.clone(), lv.pic.clone()) };
            let own: Vec<[f32; 3]> = lv.px.iter().map(|p| rgb_at(&src, p.0 - 0.5, p.1 - 0.5)).collect();
            for _ in 0..iters {
                let mut rows: Vec<([f32; 3], [f32; 3], [f32; 3], f32)> = Vec::with_capacity(lv.px.len());
                for (i, p) in lv.px.iter().enumerate() {
                    let (wx, wy) = at(&g, p);
                    let c = rgb_at(&tgt, wx - 0.5, wy - 0.5);
                    let (x1, x0) = (rgb_at(&tgt, wx + 0.5, wy - 0.5), rgb_at(&tgt, wx - 1.5, wy - 0.5));
                    let (y1, y0) = (rgb_at(&tgt, wx - 0.5, wy + 0.5), rgb_at(&tgt, wx - 0.5, wy - 1.5));
                    let mut e = [0f32; 3];
                    let mut gx = [0f32; 3];
                    let mut gy = [0f32; 3];
                    for ch in 0..3 {
                        e[ch] = c[ch] - own[i][ch];
                        gx[ch] = (x1[ch] - x0[ch]) * 0.5;
                        gy[ch] = (y1[ch] - y0[ch]) * 0.5;
                    }
                    rows.push((e, gx, gy, e[0].abs() + e[1].abs() + e[2].abs()));
                }
                let mut sorted: Vec<f32> = rows.iter().map(|r| r.3).collect();
                sorted.sort_by(|a, b| a.total_cmp(b));
                let scale = (sorted[sorted.len() / 2] * 3.0).max(15.0);
                let mut m = vec![0f64; n2 * n2];
                let mut b = vec![0f64; n2];
                for (i, p) in lv.px.iter().enumerate() {
                    let (e, gx, gy, res) = rows[i];
                    let wgt = if res <= scale { 1.0 } else { (scale / res) as f64 };
                    for ch in 0..3 {
                        let (ex, gxx, gyy) = (e[ch] as f64, gx[ch] as f64, gy[ch] as f64);
                        for a in 0..3 {
                            let (ia, wa) = (p.2[a], p.3[a] as f64);
                            let (jx, jy) = (gxx * wa, gyy * wa);
                            b[ia * 2] -= wgt * jx * ex;
                            b[ia * 2 + 1] -= wgt * jy * ex;
                            for c in 0..3 {
                                let (ib, wb) = (p.2[c], p.3[c] as f64);
                                let (kx, ky) = (gxx * wb, gyy * wb);
                                m[(ia * 2) * n2 + ib * 2] += wgt * jx * kx;
                                m[(ia * 2) * n2 + ib * 2 + 1] += wgt * jx * ky;
                                m[(ia * 2 + 1) * n2 + ib * 2] += wgt * jy * kx;
                                m[(ia * 2 + 1) * n2 + ib * 2 + 1] += wgt * jy * ky;
                            }
                        }
                    }
                }
                // (neighbours move alike: the difference of their moves from where they started;
                // at full size there are more px with gentler slopes, about half the pull keeps
                // the same balance)
                let stiff = if lv.scale == 1.0 { STIFF * 0.5 } else { STIFF };
                for &(i, j) in &self.edges {
                    for ax in 0..2 {
                        let (a, c) = (i * 2 + ax, j * 2 + ax);
                        let d = if ax == 0 { (g[i].0 - rest[i].0) - (g[j].0 - rest[j].0) } else { (g[i].1 - rest[i].1) - (g[j].1 - rest[j].1) } as f64;
                        m[a * n2 + a] += stiff;
                        m[c * n2 + c] += stiff;
                        m[a * n2 + c] -= stiff;
                        m[c * n2 + a] -= stiff;
                        b[a] -= stiff * d;
                        b[c] += stiff * d;
                    }
                }
                for d in 0..n2 {
                    m[d * n2 + d] += 1.0;
                }
                let Some(dx) = solve(&m, &b, n2) else { break };
                let mut most = 0f64;
                for v in 0..nv {
                    let (x, y) = (dx[v * 2].clamp(-3.0, 3.0), dx[v * 2 + 1].clamp(-3.0, 3.0));
                    g[v].0 += x as f32;
                    g[v].1 += y as f32;
                    most = most.max(x.abs()).max(y.abs());
                }
                if most < 0.02 {
                    break;
                }
            }
        }
        g.iter().map(|p| (p.0 / sc, p.1 / sc)).collect()
    }

    /// How far the picture drawn through grid `g` (screen px, as the Vita draws it) is from
    /// the look `look` with its centre at (cx, cy): mean colour difference where both show, 300
    /// where only one does.
    pub fn misfit(&self, g: &[Pt], look: &RgbaImage, cx: f32, cy: f32) -> f32 {
        let (lw, lh) = look.dimensions();
        let gs = g.to_vec();
        // (a window round both)
        let (lx0, ly0) = (cx - lw as f32 * 0.5, cy - lh as f32 * 0.5);
        let gx0 = gs.iter().map(|p| p.0).fold(f32::MAX, f32::min).min(lx0).floor() as i64 - 1;
        let gy0 = gs.iter().map(|p| p.1).fold(f32::MAX, f32::min).min(ly0).floor() as i64 - 1;
        let gx1 = gs.iter().map(|p| p.0).fold(f32::MIN, f32::max).max(lx0 + lw as f32).ceil() as i64 + 1;
        let gy1 = gs.iter().map(|p| p.1).fold(f32::MIN, f32::max).max(ly0 + lh as f32).ceil() as i64 + 1;
        let (ww, wh) = ((gx1 - gx0).clamp(1, 4096) as u32, (gy1 - gy0).clamp(1, 4096) as u32);
        let mut made = RgbaImage::new(ww, wh);
        let local: Vec<Pt> = gs.iter().map(|p| (p.0 - gx0 as f32, p.1 - gy0 as f32)).collect();
        self.draw(&local, &mut made);
        let mut want = RgbaImage::new(ww, wh);
        imageops::overlay(&mut want, look, (lx0 - gx0 as f32).round() as i64, (ly0 - gy0 as f32).round() as i64);
        let (mut sum, mut n) = (0f64, 0u32);
        for (p, q) in made.pixels().zip(want.pixels()) {
            let (a, b) = (p[3] >= 128, q[3] >= 128);
            if a || b {
                n += 1;
                sum += if a && b { (0..3).map(|c| (p[c] as f32 - q[c] as f32).abs()).sum::<f32>() as f64 } else { 300.0 };
            }
        }
        if n == 0 { f32::MAX } else { (sum / n as f64) as f32 }
    }

    /// Grid `bent` against grid `flat`, judged against the frame itself (`frame`, the screen) as
    /// the part's look `look` centred at (cx, cy) shows where it is: where the picture is drawn
    /// its colours against the frame's, and where the part is but the picture isn't, a hole
    /// (300). Each's mean, and how much worse `bent` is than `flat` in its worst 32 px block of
    /// the screen (blocks where either covers at least a quarter of their px).
    pub fn compare(&self, flat: &[Pt], bent: &[Pt], look: &RgbaImage, cx: f32, cy: f32, frame: &RgbaImage) -> (f32, f32, f32) {
        let (a, b, w, _) = self.compare_blocks(flat, bent, look, cx, cy, frame, f32::MAX);
        (a, b, w)
    }

    /// A bent grid mended where it tears: the points round each 32 px block where it's more
    /// than `limit` worse than `flat` go back to their flat places (the rest stay bent), until
    /// none is or nothing more can go back. The grid, and `compare` of it.
    #[allow(clippy::too_many_arguments)]
    pub fn mend(&self, flat: &[Pt], bent: &[Pt], look: &RgbaImage, cx: f32, cy: f32, frame: &RgbaImage, limit: f32) -> (Vec<Pt>, f32, f32, f32) {
        let gw = self.cols + 1;
        let mut g = bent.to_vec();
        loop {
            let (m0, m1, worst, bad) = self.compare_blocks(flat, &g, look, cx, cy, frame, limit);
            if bad.is_empty() {
                return (g, m0, m1, worst);
            }
            // (each cell over a bad block, in either place: its corners go back)
            let mut moved = false;
            for r in 0..self.rows {
                for c in 0..self.cols {
                    let vs = [r * gw + c, r * gw + c + 1, (r + 1) * gw + c, (r + 1) * gw + c + 1];
                    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                    for &v in &vs {
                        for p in [g[v], flat[v]] {
                            x0 = x0.min(p.0);
                            y0 = y0.min(p.1);
                            x1 = x1.max(p.0);
                            y1 = y1.max(p.1);
                        }
                    }
                    if bad.iter().any(|&(bx, by)| (bx as f32) < x1 && (bx + 32) as f32 > x0 && (by as f32) < y1 && (by + 32) as f32 > y0) {
                        for &v in &vs {
                            if g[v] != flat[v] {
                                g[v] = flat[v];
                                moved = true;
                            }
                        }
                    }
                }
            }
            if !moved {
                return (g, m0, m1, worst);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn compare_blocks(&self, flat: &[Pt], bent: &[Pt], look: &RgbaImage, cx: f32, cy: f32, frame: &RgbaImage, limit: f32) -> (f32, f32, f32, Vec<(i64, i64)>) {
        let (lw, lh) = look.dimensions();
        let (lx0, ly0) = (cx - lw as f32 * 0.5, cy - lh as f32 * 0.5);
        let all = flat.iter().chain(bent.iter());
        let gx0 = (all.clone().map(|p| p.0).fold(f32::MAX, f32::min).min(lx0).floor() as i64 - 1).div_euclid(32) * 32;
        let gy0 = (all.clone().map(|p| p.1).fold(f32::MAX, f32::min).min(ly0).floor() as i64 - 1).div_euclid(32) * 32;
        let gx1 = all.clone().map(|p| p.0).fold(f32::MIN, f32::max).max(lx0 + lw as f32).ceil() as i64 + 1;
        let gy1 = all.map(|p| p.1).fold(f32::MIN, f32::max).max(ly0 + lh as f32).ceil() as i64 + 1;
        let (ww, wh) = ((gx1 - gx0).clamp(1, 4096) as u32, (gy1 - gy0).clamp(1, 4096) as u32);
        let mut want = RgbaImage::new(ww, wh);
        imageops::overlay(&mut want, look, (lx0 - gx0 as f32).round() as i64, (ly0 - gy0 as f32).round() as i64);
        let made = |g: &[Pt]| {
            let mut c = RgbaImage::new(ww, wh);
            let local: Vec<Pt> = g.iter().map(|p| (p.0 - gx0 as f32, p.1 - gy0 as f32)).collect();
            self.draw(&local, &mut c);
            c
        };
        let (a, b) = (made(flat), made(bent));
        let (bx, by) = (ww.div_ceil(32) as usize, wh.div_ceil(32) as usize);
        let mut blocks = vec![(0f64, 0f64, 0u32); bx * by];
        let (mut sa, mut sb, mut na, mut nb) = (0f64, 0f64, 0u32, 0u32);
        let (fw, fh) = (frame.width() as i64, frame.height() as i64);
        let cost = |p: &Rgba<u8>, q: &Rgba<u8>, x: u32, y: u32| -> Option<f64> {
            let (sx, sy) = (gx0 + x as i64, gy0 + y as i64);
            if sx < 0 || sy < 0 || sx >= fw || sy >= fh {
                return None;
            }
            if p[3] >= 128 {
                let f = frame.get_pixel(sx as u32, sy as u32);
                Some((0..3).map(|c| (p[c] as f32 - f[c] as f32).abs()).sum::<f32>() as f64)
            } else if q[3] >= 128 {
                Some(300.0)
            } else {
                None
            }
        };
        for (x, y, q) in want.enumerate_pixels() {
            let blk = &mut blocks[(y / 32) as usize * bx + (x / 32) as usize];
            let ca = cost(a.get_pixel(x, y), q, x, y);
            let cb = cost(b.get_pixel(x, y), q, x, y);
            if let Some(c) = ca {
                sa += c;
                na += 1;
            }
            if let Some(c) = cb {
                sb += c;
                nb += 1;
            }
            if ca.is_some() || cb.is_some() {
                blk.0 += ca.unwrap_or(0.0);
                blk.1 += cb.unwrap_or(0.0);
                blk.2 += 1;
            }
        }
        let worse = |b: &(f64, f64, u32)| if b.2 >= 256 { ((b.1 - b.0) / b.2 as f64) as f32 } else { 0.0 };
        let worst = blocks.iter().map(worse).fold(0.0, f32::max);
        let bad = blocks.iter().enumerate().filter(|(_, b)| worse(b) >= limit).map(|(i, _)| (gx0 + (i % bx) as i64 * 32, gy0 + (i / bx) as i64 * 32)).collect();
        let mean = |s: f64, n: u32| if n == 0 { f32::MAX } else { (s / n as f64) as f32 };
        (mean(sa, na), mean(sb, nb), worst, bad)
    }

    /// What the picture drawn through grid `g` costs in each 32 px block of the screen, judged
    /// against the frame as `compare` does (the look `look` centred at (cx, cy) says where the
    /// part is): per block (its top left), the summed cost and the px counted.
    pub fn costs(&self, g: &[Pt], look: &RgbaImage, cx: f32, cy: f32, frame: &RgbaImage) -> Costs {
        let (lw, lh) = look.dimensions();
        let (lx0, ly0) = (cx - lw as f32 * 0.5, cy - lh as f32 * 0.5);
        let gx0 = (g.iter().map(|p| p.0).fold(f32::MAX, f32::min).min(lx0).floor() as i64 - 1).div_euclid(32) * 32;
        let gy0 = (g.iter().map(|p| p.1).fold(f32::MAX, f32::min).min(ly0).floor() as i64 - 1).div_euclid(32) * 32;
        let gx1 = g.iter().map(|p| p.0).fold(f32::MIN, f32::max).max(lx0 + lw as f32).ceil() as i64 + 1;
        let gy1 = g.iter().map(|p| p.1).fold(f32::MIN, f32::max).max(ly0 + lh as f32).ceil() as i64 + 1;
        let (ww, wh) = ((gx1 - gx0).clamp(1, 4096) as u32, (gy1 - gy0).clamp(1, 4096) as u32);
        let mut want = RgbaImage::new(ww, wh);
        imageops::overlay(&mut want, look, (lx0 - gx0 as f32).round() as i64, (ly0 - gy0 as f32).round() as i64);
        let mut c = RgbaImage::new(ww, wh);
        let local: Vec<Pt> = g.iter().map(|p| (p.0 - gx0 as f32, p.1 - gy0 as f32)).collect();
        self.draw(&local, &mut c);
        let (fw, fh) = (frame.width() as i64, frame.height() as i64);
        let mut out = Costs::new();
        for (x, y, q) in want.enumerate_pixels() {
            let (sx, sy) = (gx0 + x as i64, gy0 + y as i64);
            if sx < 0 || sy < 0 || sx >= fw || sy >= fh {
                continue;
            }
            let p = c.get_pixel(x, y);
            let cost = if p[3] >= 128 {
                let f = frame.get_pixel(sx as u32, sy as u32);
                (0..3).map(|ch| (p[ch] as f32 - f[ch] as f32).abs()).sum::<f32>() as f64
            } else if q[3] >= 128 {
                300.0
            } else {
                continue;
            };
            let e = out.entry((sx.div_euclid(32) * 32, sy.div_euclid(32) * 32)).or_insert((0.0, 0));
            e.0 += cost;
            e.1 += 1;
        }
        out
    }

    /// The picture drawn through grid `g` onto `canvas` (read smoothly, as the Vita does).
    pub fn draw(&self, g: &[Pt], canvas: &mut RgbaImage) {
        let gw = self.cols + 1;
        let pic = &self.full.pic;
        let (pw, ph) = (pic.width() as f32, pic.height() as f32);
        let tex = |v: usize| ((v % gw) as f32 / self.cols as f32 * pw, (v / gw) as f32 / self.rows as f32 * ph);
        let (cw, ch) = (canvas.width() as i64, canvas.height() as i64);
        for cell in 0..self.cols * self.rows {
            let v = (cell / self.cols) * gw + cell % self.cols;
            for tri in [[v, v + 1, v + gw], [v + 1, v + gw + 1, v + gw]] {
                let d = [g[tri[0]], g[tri[1]], g[tri[2]]];
                let t = [tex(tri[0]), tex(tri[1]), tex(tri[2])];
                let den = (d[1].0 - d[0].0) * (d[2].1 - d[0].1) - (d[2].0 - d[0].0) * (d[1].1 - d[0].1);
                if den.abs() < 1e-6 {
                    continue;
                }
                let x0 = (d.iter().map(|p| p.0).fold(f32::MAX, f32::min).floor() as i64).max(0);
                let x1 = (d.iter().map(|p| p.0).fold(f32::MIN, f32::max).ceil() as i64).min(cw - 1);
                let y0 = (d.iter().map(|p| p.1).fold(f32::MAX, f32::min).floor() as i64).max(0);
                let y1 = (d.iter().map(|p| p.1).fold(f32::MIN, f32::max).ceil() as i64).min(ch - 1);
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let l1 = ((px - d[0].0) * (d[2].1 - d[0].1) - (d[2].0 - d[0].0) * (py - d[0].1)) / den;
                        let l2 = ((d[1].0 - d[0].0) * (py - d[0].1) - (px - d[0].0) * (d[1].1 - d[0].1)) / den;
                        let l0 = 1.0 - l1 - l2;
                        if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                            continue;
                        }
                        let u = l0 * t[0].0 + l1 * t[1].0 + l2 * t[2].0;
                        let w = l0 * t[0].1 + l1 * t[1].1 + l2 * t[2].1;
                        let s = rgba_at(pic, u - 0.5, w - 0.5);
                        if s[3] > 0 {
                            canvas.put_pixel(x as u32, y as u32, s);
                        }
                    }
                }
            }
        }
    }
}

fn at(g: &[Pt], p: &(f32, f32, [usize; 3], [f32; 3])) -> Pt {
    let (v, w) = (&p.2, &p.3);
    (w[0] * g[v[0]].0 + w[1] * g[v[1]].0 + w[2] * g[v[2]].0, w[0] * g[v[0]].1 + w[1] * g[v[1]].1 + w[2] * g[v[2]].1)
}

/// Per 32 px block of the screen (its top left): summed cost and px counted.
pub type Costs = std::collections::HashMap<(i64, i64), (f64, u32)>;

/// `b` against `a` (two ways of showing the same thing, from `Bendable::costs`): each's mean
/// cost, and how much worse `b` is in its worst block (blocks where either counts 256 px or more).
pub fn judge(a: &Costs, b: &Costs) -> (f32, f32, f32) {
    let mean = |c: &Costs| {
        let (s, n) = c.values().fold((0f64, 0u32), |t, v| (t.0 + v.0, t.1 + v.1));
        if n == 0 { 0.0 } else { (s / n as f64) as f32 }
    };
    let mut worst = 0f32;
    for (k, &(sb, nb)) in b {
        let (sa, na) = a.get(k).copied().unwrap_or((0.0, 0));
        let n = na.max(nb);
        if n >= 256 {
            worst = worst.max(((sb - sa) / n as f64) as f32);
        }
    }
    (mean(a), mean(b), worst)
}

fn rgba_at(img: &RgbaImage, x: f32, y: f32) -> Rgba<u8> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x = x.clamp(0.0, w - 1.001);
    let y = y.clamp(0.0, h - 1.001);
    let (x0, y0) = (x as u32, y as u32);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (a, b, c, d) = (img.get_pixel(x0, y0), img.get_pixel(x0 + 1, y0), img.get_pixel(x0, y0 + 1), img.get_pixel(x0 + 1, y0 + 1));
    let mut o = Rgba([0u8; 4]);
    for ch in 0..4 {
        let t = a[ch] as f32 + (b[ch] as f32 - a[ch] as f32) * fx;
        let l = c[ch] as f32 + (d[ch] as f32 - c[ch] as f32) * fx;
        o[ch] = (t + (l - t) * fy + 0.5) as u8;
    }
    o
}

fn rgb_at(img: &RgbaImage, x: f32, y: f32) -> [f32; 3] {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x = x.clamp(0.0, w - 1.001);
    let y = y.clamp(0.0, h - 1.001);
    let (x0, y0) = (x as u32, y as u32);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (a, b, c, d): (&Rgba<u8>, &Rgba<u8>, &Rgba<u8>, &Rgba<u8>) = (img.get_pixel(x0, y0), img.get_pixel(x0 + 1, y0), img.get_pixel(x0, y0 + 1), img.get_pixel(x0 + 1, y0 + 1));
    let mut o = [0f32; 3];
    for ch in 0..3 {
        let t = a[ch] as f32 + (b[ch] as f32 - a[ch] as f32) * fx;
        let l = c[ch] as f32 + (d[ch] as f32 - c[ch] as f32) * fx;
        o[ch] = t + (l - t) * fy;
    }
    o
}

/// m x = b for a symmetric positive m (n x n), by Cholesky.
fn solve(m: &[f64], b: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut l = vec![0f64; n * n];
    for i in 0..n {
        for j in 0..=i {
            let mut s = m[i * n + j];
            for k in 0..j {
                s -= l[i * n + k] * l[j * n + k];
            }
            if i == j {
                if s <= 0.0 {
                    return None;
                }
                l[i * n + i] = s.sqrt();
            } else {
                l[i * n + j] = s / l[j * n + j];
            }
        }
    }
    let mut y = vec![0f64; n];
    for i in 0..n {
        let mut s = b[i];
        for k in 0..i {
            s -= l[i * n + k] * y[k];
        }
        y[i] = s / l[i * n + i];
    }
    let mut x = vec![0f64; n];
    for i in (0..n).rev() {
        let mut s = y[i];
        for k in i + 1..n {
            s -= l[k * n + i] * x[k];
        }
        x[i] = s / l[i * n + i];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bent_picture_is_found_where_it_bent() {
        // a striped bar whose right half is moved down 6 px in the frame: the fitted grid's
        // right points move down, its left ones stay, and it fits better than unbent
        let mut pic = RgbaImage::new(80, 20);
        for (x, y, p) in pic.enumerate_pixels_mut() {
            // (no repeats: a pattern that repeats lets a fit slide by a whole repeat)
            *p = Rgba([(x * 3) as u8, (y * 12) as u8, if ((x / 7) + (y / 4) * 3) % 5 < 2 { 220 } else { 40 }, 255]);
        }
        let (cx, cy) = (200.0f32, 120.0f32);
        let mut big = RgbaImage::from_pixel(480, 272, Rgba([0, 0, 0, 255]));
        for x in 0..80u32 {
            let drop = if x >= 40 { ((x - 40) as f32 * 0.15) as u32 } else { 0 };
            for y in 0..20u32 {
                big.put_pixel(160 + x, 110 + y + drop, *pic.get_pixel(x, y));
            }
        }
        let screen = imageops::resize(&big, 240, 136, imageops::FilterType::Triangle);
        let b = Bendable::new(&pic, 4, 1);
        let flat = b.flat(cx, cy, 80.0, 20.0);
        let g = b.fit(&screen, &big, &flat);
        let mut look = RgbaImage::new(80, 26);
        imageops::overlay(&mut look, &imageops::crop_imm(&big, 160, 110, 80, 26).to_image(), 0, 0);
        assert!(g[4].1 - flat[4].1 > 3.0, "the right end went down: {:?} from {:?}", g[4], flat[4]);
        assert!((g[0].1 - flat[0].1).abs() < 1.5 && (g[0].0 - flat[0].0).abs() < 1.5, "the left end stayed: {:?}", g[0]);
        assert!(b.misfit(&g, &look, cx, cy + 3.0) < b.misfit(&flat, &look, cx, cy + 3.0));
    }
}
