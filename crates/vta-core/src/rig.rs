//! Rigging a moving part: a stretch of its frames shown as a few pieces of its first look (a
//! head, an arm, a curl of hair), each turned, moved and sized on its own every step, like the
//! bones of a puppet. The pieces are found by how the part moves: points on it are followed
//! frame to frame, grouped by the turn-and-move that carries them, and every pixel of the look
//! goes to the piece that explains it best, cut along the drawing's own lines.
//!
//! It holds only while the part moves rather than being drawn again: a stretch ends where the
//! pieces stop matching (a blink, a new pose), and the next one starts from the look there.

use image::{Rgba, RgbaImage};
use rayon::prelude::*;

/// It works at half the screen (480 x 272).
const DOWN: f32 = 2.0;
/// A step the pieces match worse than this (mean colour misfit over the part, 0..765) ends the
/// stretch.
pub const MISFIT: f32 = 30.0;
/// The fewest steps a stretch is rigged for (fewer: their own looks are as cheap).
pub const MIN_STEPS: usize = 4;
/// The most pieces a part is cut into.
pub const MAX_PIECES: usize = 8;

/// A piece's place: x' = a x - b y + tx, y' = b x + a y + ty (screen px): turned, sized, moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sim {
    pub a: f32,
    pub b: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Sim {
    pub const NONE: Sim = Sim { a: 1.0, b: 0.0, tx: 0.0, ty: 0.0 };
    pub fn ap(&self, p: (f32, f32)) -> (f32, f32) {
        (self.a * p.0 - self.b * p.1 + self.tx, self.b * p.0 + self.a * p.1 + self.ty)
    }
    pub fn inv(&self) -> Sim {
        let n = (self.a * self.a + self.b * self.b).max(1e-6);
        let (a, b) = (self.a / n, -self.b / n);
        Sim { a, b, tx: -(a * self.tx - b * self.ty), ty: -(b * self.tx + a * self.ty) }
    }
    /// Its turn (clockwise, radians) and size.
    pub fn angle(&self) -> f32 {
        self.b.atan2(self.a)
    }
    pub fn scale(&self) -> f32 {
        self.a.hypot(self.b)
    }
    /// The same at a scale `k` times the size it was worked out at.
    fn scaled(&self, k: f32) -> Sim {
        Sim { tx: self.tx * k, ty: self.ty * k, ..*self }
    }
}

/// A piece: its picture (cut from the first look) and that picture's centre there (screen px).
pub struct Piece {
    pub picture: RgbaImage,
    pub cx: f32,
    pub cy: f32,
}

/// A rigged stretch: its pieces, back to front, and each one's place at each of its steps.
pub struct Rig {
    /// What's behind the pieces, still: the flat background the part was cut out with (its
    /// colours where it showed, carried on smoothly where it never did), small; drawn first
    /// over (centre x, y, width, height).
    pub backdrop: Option<(RgbaImage, f32, f32, f32, f32)>,
    pub pieces: Vec<Piece>,
    /// [step of the stretch][piece]
    pub at: Vec<Vec<Sim>>,
}

/// One step of the part: the frame (screen size) and its look there (centre, cut-out).
pub struct Seen<'a> {
    pub frame: &'a RgbaImage,
    pub cx: f32,
    pub cy: f32,
    pub look: &'a RgbaImage,
}

#[derive(Clone)]
struct Grey {
    w: usize,
    h: usize,
    p: Vec<f32>,
}

impl Grey {
    fn at(&self, x: f32, y: f32) -> f32 {
        let x = x.clamp(0.0, self.w as f32 - 1.001);
        let y = y.clamp(0.0, self.h as f32 - 1.001);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let i = y0 * self.w + x0;
        let a = self.p[i] + (self.p[i + 1] - self.p[i]) * fx;
        let b = self.p[i + self.w] + (self.p[i + self.w + 1] - self.p[i + self.w]) * fx;
        a + (b - a) * fy
    }
    fn half(&self) -> Grey {
        let (w, h) = (self.w / 2, self.h / 2);
        let mut p = vec![0.0; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = 2 * y * self.w + 2 * x;
                p[y * w + x] = (self.p[i] + self.p[i + 1] + self.p[i + self.w] + self.p[i + self.w + 1]) / 4.0;
            }
        }
        Grey { w, h, p }
    }
}

/// The frame small (half size) as colour and grey levels (4 of them, each half the last).
fn small(f: &RgbaImage) -> (RgbaImage, Vec<Grey>) {
    let (w, h) = (f.width() / DOWN as u32, f.height() / DOWN as u32);
    let img = image::imageops::resize(f, w, h, image::imageops::FilterType::Triangle);
    let g = Grey { w: w as usize, h: h as usize, p: img.pixels().map(|q| 0.299 * q[0] as f32 + 0.587 * q[1] as f32 + 0.114 * q[2] as f32).collect() };
    let mut lv = vec![g];
    for _ in 0..3 {
        let n = lv.last().unwrap().half();
        lv.push(n);
    }
    (img, lv)
}

/// Lucas-Kanade, coarse to fine: where the point at `p` in `a` is in `b`.
fn track(a: &[Grey], b: &[Grey], p: (f32, f32)) -> Option<(f32, f32)> {
    const R: i32 = 5;
    let mut d = (0.0f32, 0.0f32);
    for lv in (0..a.len()).rev() {
        let s = (1 << lv) as f32;
        let (px, py) = (p.0 / s, p.1 / s);
        let (ga, gb) = (&a[lv], &b[lv]);
        if lv + 1 < a.len() {
            d = (d.0 * 2.0, d.1 * 2.0);
        }
        let (mut gxx, mut gxy, mut gyy) = (0.0, 0.0, 0.0);
        let mut grads = Vec::with_capacity(((2 * R + 1) * (2 * R + 1)) as usize);
        for j in -R..=R {
            for i in -R..=R {
                let (x, y) = (px + i as f32, py + j as f32);
                let ix = (ga.at(x + 1.0, y) - ga.at(x - 1.0, y)) / 2.0;
                let iy = (ga.at(x, y + 1.0) - ga.at(x, y - 1.0)) / 2.0;
                gxx += ix * ix;
                gxy += ix * iy;
                gyy += iy * iy;
                grads.push((ix, iy, ga.at(x, y)));
            }
        }
        let det = gxx * gyy - gxy * gxy;
        if det < 1.2 {
            return None;
        }
        for _ in 0..12 {
            let (mut bx, mut by) = (0.0, 0.0);
            let mut k = 0;
            for j in -R..=R {
                for i in -R..=R {
                    let (ix, iy, va) = grads[k];
                    k += 1;
                    let e = va - gb.at(px + i as f32 + d.0, py + j as f32 + d.1);
                    bx += e * ix;
                    by += e * iy;
                }
            }
            let (ux, uy) = ((gyy * bx - gxy * by) / det, (gxx * by - gxy * bx) / det);
            d = (d.0 + ux, d.1 + uy);
            if ux * ux + uy * uy < 0.0009 {
                break;
            }
        }
    }
    let q = (p.0 + d.0, p.1 + d.1);
    let (w, h) = (a[0].w as f32, a[0].h as f32);
    (q.0 >= 0.0 && q.1 >= 0.0 && q.0 < w && q.1 < h).then_some(q)
}

/// The best turn-and-move taking the points to where they went (least squares).
fn fit(pairs: &[((f32, f32), (f32, f32))]) -> Option<Sim> {
    if pairs.len() < 3 {
        return None;
    }
    let n = pairs.len() as f32;
    let (mut mx, mut my, mut mu, mut mv) = (0.0, 0.0, 0.0, 0.0);
    for &((x, y), (u, v)) in pairs {
        mx += x;
        my += y;
        mu += u;
        mv += v;
    }
    let (mx, my, mu, mv) = (mx / n, my / n, mu / n, mv / n);
    let (mut na, mut nb, mut den) = (0.0, 0.0, 0.0);
    for &((x, y), (u, v)) in pairs {
        let (x, y, u, v) = (x - mx, y - my, u - mu, v - mv);
        na += x * u + y * v;
        nb += x * v - y * u;
        den += x * x + y * y;
    }
    if den < 1e-3 {
        return Some(Sim { a: 1.0, b: 0.0, tx: mu - mx, ty: mv - my });
    }
    let (a, b) = (na / den, nb / den);
    Some(Sim { a, b, tx: mu - (a * mx - b * my), ty: mv - (b * mx + a * my) })
}

struct Tracks {
    start: Vec<(f32, f32)>,
    at: Vec<Vec<Option<(f32, f32)>>>,
}

fn point_cost(t: &Tracks, i: usize, m: &[Sim]) -> f32 {
    let (mut c, mut n) = (0.0, 0);
    for (f, row) in t.at.iter().enumerate() {
        if let Some(q) = row[i] {
            let p = m[f].ap(t.start[i]);
            c += ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).min(100.0);
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { c / n as f32 }
}

fn fit_models(t: &Tracks, members: &[usize]) -> Option<Vec<Sim>> {
    if members.len() < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(t.at.len());
    let mut last = Sim::NONE;
    for row in &t.at {
        let pairs: Vec<_> = members.iter().filter_map(|&i| row[i].map(|q| (t.start[i], q))).collect();
        last = fit(&pairs).unwrap_or(last);
        out.push(last);
    }
    Some(out)
}

/// The points in `k` groups that each move as one: each point's group, the groups' places, and
/// how badly they fit in all.
fn cluster(t: &Tracks, k: usize, nbr: &[Vec<usize>], seed: u64) -> (Vec<usize>, Vec<Vec<Sim>>, f32) {
    let n = t.start.len();
    let mut rng = seed | 1;
    let mut rand = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut models: Vec<Vec<Sim>> = Vec::new();
    let mut best = vec![f32::MAX; n];
    let mut tries = 0;
    while models.len() < k && tries < 4 * k {
        tries += 1;
        let i = if models.is_empty() {
            (rand() % n as u64) as usize
        } else {
            let tot: f32 = best.iter().sum();
            let mut r = (rand() % 1_000_000) as f32 / 1_000_000.0 * tot;
            let mut pick = n - 1;
            for (j, b) in best.iter().enumerate() {
                r -= b;
                if r <= 0.0 {
                    pick = j;
                    break;
                }
            }
            pick
        };
        let c = t.start[i];
        let near: Vec<usize> = (0..n).filter(|&j| (t.start[j].0 - c.0).powi(2) + (t.start[j].1 - c.1).powi(2) < 18.0 * 18.0).collect();
        if let Some(m) = fit_models(t, &near) {
            for j in 0..n {
                best[j] = best[j].min(point_cost(t, j, &m));
            }
            models.push(m);
        }
    }
    if models.is_empty() {
        models.push(fit_models(t, &(0..n).collect::<Vec<_>>()).unwrap_or_else(|| vec![Sim::NONE; t.at.len()]));
    }
    let mut label = vec![0usize; n];
    let mut total = 0.0;
    for _ in 0..12 {
        let cost: Vec<Vec<f32>> = (0..n).map(|i| models.iter().map(|m| point_cost(t, i, m)).collect()).collect();
        for i in 0..n {
            label[i] = (0..models.len()).min_by(|&a, &b| cost[i][a].total_cmp(&cost[i][b])).unwrap();
        }
        for _ in 0..3 {
            let old = label.clone();
            for i in 0..n {
                label[i] = (0..models.len())
                    .min_by(|&a, &b| {
                        let ca = cost[i][a] + 0.6 * nbr[i].iter().filter(|&&j| old[j] != a).count() as f32;
                        let cb = cost[i][b] + 0.6 * nbr[i].iter().filter(|&&j| old[j] != b).count() as f32;
                        ca.total_cmp(&cb)
                    })
                    .unwrap();
            }
        }
        total = (0..n).map(|i| cost[i][label[i]]).sum();
        let mut changed = false;
        for (l, m) in models.iter_mut().enumerate() {
            let mem: Vec<usize> = (0..n).filter(|&i| label[i] == l).collect();
            if let Some(nm) = fit_models(t, &mem) {
                changed |= nm != *m;
                *m = nm;
            }
        }
        if !changed {
            break;
        }
    }
    // (groups left with too few points fold into their neighbours' best)
    let keep: Vec<usize> = (0..models.len()).filter(|&l| label.iter().filter(|&&x| x == l).count() >= 6).collect();
    if keep.len() < models.len() && !keep.is_empty() {
        let models2: Vec<Vec<Sim>> = keep.iter().map(|&l| models[l].clone()).collect();
        for i in 0..n {
            label[i] = (0..models2.len()).min_by(|&a, &b| point_cost(t, i, &models2[a]).total_cmp(&point_cost(t, i, &models2[b]))).unwrap();
        }
        models = models2;
    }
    (label, models, total)
}

fn cdiff(a: &Rgba<u8>, b: &Rgba<u8>) -> f32 {
    (0..3).map(|c| (a[c] as f32 - b[c] as f32).abs()).sum()
}

/// The look laid where it is on a screen-sized canvas (clear elsewhere), small.
fn placed(s: &Seen, w: u32, h: u32) -> RgbaImage {
    let mut c = RgbaImage::new(w, h);
    let (lw, lh) = s.look.dimensions();
    let (x0, y0) = ((s.cx - lw as f32 * 0.5).round() as i64, (s.cy - lh as f32 * 0.5).round() as i64);
    image::imageops::overlay(&mut c, s.look, x0, y0);
    c
}

/// The look (small) without its background: what runs in from its edge (from where it's cut off,
/// or from the screen's edge) through one flat colour, stopping at the drawn lines. Returns the
/// character alone and where the background was.
fn strip_background(look: &RgbaImage, w: usize, h: usize) -> (RgbaImage, Vec<bool>) {
    let on = |i: usize| look.get_pixel((i % w) as u32, (i / w) as u32)[3] >= 128;
    let px = |i: usize| look.get_pixel((i % w) as u32, (i / w) as u32);
    let area = (0..w * h).filter(|&i| on(i)).count();
    let mut bg = vec![false; w * h];
    let mut seen = vec![false; w * h];
    for s0 in 0..w * h {
        if !on(s0) || seen[s0] {
            continue;
        }
        let (x, y) = (s0 % w, s0 / w);
        let edge = x == 0 || y == 0 || x + 1 == w || y + 1 == h || !on(s0 - 1) || !on(s0 + 1) || !on(s0 - w) || !on(s0 + w);
        if !edge {
            continue;
        }
        let c0 = *px(s0);
        let (mut stack, mut mem) = (vec![s0], Vec::new());
        seen[s0] = true;
        while let Some(i) = stack.pop() {
            mem.push(i);
            let (x, y) = (i % w, i / w);
            let c = *px(i);
            let mut nb = [usize::MAX; 4];
            if x > 0 { nb[0] = i - 1; }
            if x + 1 < w { nb[1] = i + 1; }
            if y > 0 { nb[2] = i - w; }
            if y + 1 < h { nb[3] = i + w; }
            for j in nb {
                if j != usize::MAX && !seen[j] && on(j) && cdiff(&c, px(j)) < 18.0 && cdiff(&c0, px(j)) < 45.0 {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        // (a big flat stretch: background; a little one is the character's own edge)
        if mem.len() * 50 >= area {
            for i in mem {
                bg[i] = true;
            }
        }
    }
    let mut out = look.clone();
    for (i, p) in out.pixels_mut().enumerate() {
        if bg[i] {
            p[3] = 0;
        }
    }
    (out, bg)
}

/// The still background behind a stretch's pieces: each px's colour where the background
/// showed there, carried on smoothly where it never did; a quarter of the screen's size, over
/// where the part was. None when there's none.
fn backdrop_of(looks: &[RgbaImage], stripped: &[(RgbaImage, Vec<bool>)], w: usize, h: usize) -> Option<(RgbaImage, f32, f32, f32, f32)> {
    let (bw, bh) = (w / 2, h / 2);
    let mut sum = vec![[0f32; 3]; bw * bh];
    let mut cnt = vec![0f32; bw * bh];
    let mut cover = vec![false; bw * bh];
    for (l, (_, bg)) in looks.iter().zip(stripped) {
        for (i, p) in l.pixels().enumerate() {
            if p[3] < 128 {
                continue;
            }
            let j = (i / w / 2).min(bh - 1) * bw + (i % w / 2).min(bw - 1);
            cover[j] = true;
            if bg[i] {
                for c in 0..3 {
                    sum[j][c] += p[c] as f32;
                }
                cnt[j] += 1.0;
            }
        }
    }
    if !cnt.iter().any(|&c| c > 0.0) {
        return None;
    }
    let mut col: Vec<Option<[f32; 3]>> = (0..bw * bh).map(|j| (cnt[j] > 0.0).then(|| [sum[j][0] / cnt[j], sum[j][1] / cnt[j], sum[j][2] / cnt[j]])).collect();
    // (carried on from the px round it into where it never showed)
    for _ in 0..(bw + bh) {
        let old = col.clone();
        let mut left = false;
        for j in 0..bw * bh {
            if old[j].is_some() || !cover[j] {
                continue;
            }
            let (x, y) = (j % bw, j / bw);
            let (mut s, mut n) = ([0f32; 3], 0.0);
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                if xx >= 0 && yy >= 0 && xx < bw as i64 && yy < bh as i64 {
                    if let Some(c) = old[yy as usize * bw + xx as usize] {
                        for k in 0..3 {
                            s[k] += c[k];
                        }
                        n += 1.0;
                    }
                }
            }
            if n > 0.0 {
                col[j] = Some([s[0] / n, s[1] / n, s[2] / n]);
            } else {
                left = true;
            }
        }
        if !left {
            break;
        }
    }
    let (mut x0, mut y0, mut x1, mut y1) = (bw, bh, 0, 0);
    for j in 0..bw * bh {
        if cover[j] {
            (x0, y0, x1, y1) = (x0.min(j % bw), y0.min(j / bw), x1.max(j % bw), y1.max(j / bw));
        }
    }
    if x0 > x1 {
        return None;
    }
    let mut img = RgbaImage::new((x1 - x0 + 1) as u32, (y1 - y0 + 1) as u32);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let j = y * bw + x;
            if let (true, Some(c)) = (cover[j], col[j]) {
                img.put_pixel((x - x0) as u32, (y - y0) as u32, Rgba([c[0] as u8, c[1] as u8, c[2] as u8, 255]));
            }
        }
    }
    // (screen px: a small px is DOWN * 2 screen px)
    let k = DOWN * 2.0;
    Some((img, (x0 + x1 + 1) as f32 * 0.5 * k, (y0 + y1 + 1) as f32 * 0.5 * k, (x1 - x0 + 1) as f32 * k, (y1 - y0 + 1) as f32 * k))
}

/// The stretch `seen` (from its first look) rigged, and how well each step matches; None when
/// there's too little on it to follow.
pub fn rig(seen: &[Seen]) -> Option<(Rig, Vec<f32>)> {
    let n = seen.len();
    if n < 2 {
        return None;
    }
    let (fw, fh) = seen[0].frame.dimensions();
    let smalls: Vec<(RgbaImage, Vec<Grey>)> = seen.par_iter().map(|s| small(s.frame)).collect();
    let (w, h) = (smalls[0].1[0].w, smalls[0].1[0].h);
    // the part in each step, small (alpha: where it is)
    let looks: Vec<RgbaImage> = seen
        .par_iter()
        .map(|s| image::imageops::resize(&placed(s, fw, fh), w as u32, h as u32, image::imageops::FilterType::Triangle))
        .collect();
    // the character alone: what runs in from the look's edge in one flat colour is background
    let stripped: Vec<(RgbaImage, Vec<bool>)> = looks.par_iter().map(|l| strip_background(l, w, h)).collect();
    let bg_px: usize = stripped.iter().map(|s| s.1.iter().filter(|&&b| b).count()).sum();
    let look_px: usize = looks.iter().map(|l| l.pixels().filter(|p| p[3] >= 128).count()).sum();
    // (a backdrop is kept only for a part that's mostly its own background: there the scene's
    // background can't be trusted behind it)
    let backdrop = (bg_px * 2 > look_px).then(|| backdrop_of(&looks, &stripped, w, h)).flatten();
    // (otherwise the whole look is rigged, as it's shown now: what's round a thing that moves
    // over a background that moves too isn't to be left to the scene's background)
    let stripped: Vec<(RgbaImage, Vec<bool>)> = if backdrop.is_some() { stripped } else { looks.iter().map(|l| (l.clone(), vec![false; w * h])).collect() };
    let full_looks = looks;
    let looks: Vec<RgbaImage> = stripped.iter().map(|s| s.0.clone()).collect();
    let mask0: Vec<bool> = looks[0].pixels().map(|p| p[3] >= 128).collect();
    let inside = |m: &[bool], x: usize, y: usize, r: usize| -> bool {
        (y.saturating_sub(r)..=(y + r).min(h - 1)).all(|yy| (x.saturating_sub(r)..=(x + r).min(w - 1)).all(|xx| m[yy * w + xx]))
    };
    // points on it, where there's a corner to follow
    let g0 = &smalls[0].1[0];
    let mut start = Vec::new();
    for y in (6..h - 6).step_by(4) {
        for x in (6..w - 6).step_by(4) {
            if !inside(&mask0, x, y, 2) {
                continue;
            }
            let (xf, yf) = (x as f32, y as f32);
            let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
            for j in -3..=3 {
                for i in -3..=3 {
                    let ix = (g0.at(xf + i as f32 + 1.0, yf + j as f32) - g0.at(xf + i as f32 - 1.0, yf + j as f32)) / 2.0;
                    let iy = (g0.at(xf + i as f32, yf + j as f32 + 1.0) - g0.at(xf + i as f32, yf + j as f32 - 1.0)) / 2.0;
                    xx += ix * ix;
                    xy += ix * iy;
                    yy += iy * iy;
                }
            }
            let tr = (xx + yy) / 2.0;
            if (tr - ((xx - yy).powi(2) / 4.0 + xy * xy).sqrt()) / 49.0 > 12.0 {
                start.push((xf, yf));
            }
        }
    }
    if start.len() < 12 {
        return None;
    }
    let np = start.len();
    let mut at = vec![start.iter().map(|&p| Some(p)).collect::<Vec<_>>()];
    for f in 1..n {
        let prev = &at[f - 1];
        let row: Vec<Option<(f32, f32)>> = prev
            .par_iter()
            .map(|p| {
                let p = (*p)?;
                let q = track(&smalls[f - 1].1, &smalls[f].1, p)?;
                let back = track(&smalls[f].1, &smalls[f - 1].1, q)?;
                ((back.0 - p.0).powi(2) + (back.1 - p.1).powi(2) < 1.0).then_some(q)
            })
            .collect();
        at.push(row);
    }
    let tr = Tracks { start, at };
    let nbr: Vec<Vec<usize>> = (0..np).map(|i| (0..np).filter(|&j| j != i && (tr.start[j].0 - tr.start[i].0).abs() <= 4.1 && (tr.start[j].1 - tr.start[i].1).abs() <= 4.1).collect()).collect();
    // how many pieces: until another one hardly helps
    let mut chosen = None;
    let mut prev = f32::MAX;
    for k in 1..=MAX_PIECES.min(np / 12).max(1) {
        let best = (0..3u64).into_par_iter().map(|s| cluster(&tr, k, &nbr, 0x9E37_79B9_7F4A_7C15 ^ (s * 7919 + k as u64))).min_by(|a, b| a.2.total_cmp(&b.2)).unwrap();
        if k > 1 && best.2 > prev * 0.75 {
            break;
        }
        prev = best.2;
        chosen = Some(best);
    }
    let (label, models, _) = chosen?;
    let k = models.len();

    // every pixel of the first look: the piece that best explains it (its colour where that
    // piece carries it, within a px; and near that piece's points), cut along the drawn lines
    let r = &looks[0];
    let dist: Vec<Vec<f32>> = (0..k)
        .into_par_iter()
        .map(|l| {
            let mut d = vec![1e6f32; w * h];
            for (i, p) in tr.start.iter().enumerate() {
                if label[i] == l {
                    d[p.1 as usize * w + p.0 as usize] = 0.0;
                }
            }
            for pass in 0..2 {
                let ys: Vec<usize> = if pass == 0 { (0..h).collect() } else { (0..h).rev().collect() };
                for &y in &ys {
                    let xs: Vec<usize> = if pass == 0 { (0..w).collect() } else { (0..w).rev().collect() };
                    for &x in &xs {
                        let i = y * w + x;
                        let mut v = d[i];
                        let (dx, dy): (i64, i64) = if pass == 0 { (-1, -1) } else { (1, 1) };
                        for (ox, oy, c) in [(dx, 0, 1.0), (0, dy, 1.0), (dx, dy, 1.414), (-dx, dy, 1.414)] {
                            let (xx, yy) = (x as i64 + ox, y as i64 + oy);
                            if xx >= 0 && yy >= 0 && xx < w as i64 && yy < h as i64 {
                                v = v.min(d[yy as usize * w + xx as usize] + c);
                            }
                        }
                        d[i] = v;
                    }
                }
            }
            d
        })
        .collect();
    let used: Vec<usize> = (1..n).step_by(if n > 12 { 2 } else { 1 }).collect();
    let cost: Vec<Vec<f32>> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            if !mask0[i] {
                return Vec::new();
            }
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let rp = r.get_pixel((i % w) as u32, (i / w) as u32);
            (0..k)
                .map(|l| {
                    if dist[l][i] > 60.0 {
                        return 1e6;
                    }
                    let mut c = 0.0;
                    for &f in &used {
                        let q = models[l][f].ap((x, y));
                        let mut m = 150.0f32;
                        for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                            let (qx, qy) = ((q.0 + dx).round() as i64, (q.1 + dy).round() as i64);
                            if qx >= 0 && qy >= 0 && qx < w as i64 && qy < h as i64 {
                                let p = looks[f].get_pixel(qx as u32, qy as u32);
                                if p[3] >= 64 {
                                    m = m.min(cdiff(rp, p));
                                }
                            }
                        }
                        c += m;
                    }
                    c / used.len().max(1) as f32 + 0.8 * dist[l][i]
                })
                .collect()
        })
        .collect();
    let best_of = |c: &[f32]| (0..k).min_by(|&a, &b| c[a].total_cmp(&c[b])).unwrap();
    let mut pix: Vec<usize> = (0..w * h).map(|i| if mask0[i] { best_of(&cost[i]) } else { usize::MAX }).collect();
    for _ in 0..4 {
        let old = pix.clone();
        pix = (0..w * h)
            .into_par_iter()
            .map(|i| {
                if !mask0[i] {
                    return usize::MAX;
                }
                let (x, y) = ((i % w) as i64, (i / w) as i64);
                let mut cnt = vec![0f32; k];
                for j in -2..=2i64 {
                    for ii in -2..=2i64 {
                        let (xx, yy) = (x + ii, y + j);
                        if xx >= 0 && yy >= 0 && xx < w as i64 && yy < h as i64 && (ii, j) != (0, 0) {
                            let o = old[yy as usize * w + xx as usize];
                            if o != usize::MAX {
                                cnt[o] += 1.0;
                            }
                        }
                    }
                }
                (0..k).min_by(|&a, &b| (cost[i][a] - 4.0 * cnt[a]).total_cmp(&(cost[i][b] - 4.0 * cnt[b]))).unwrap()
            })
            .collect();
    }
    // (patches of one flat colour, bounded by the drawn lines and 16 px cells, go whole to one piece)
    let lum = |p: &Rgba<u8>| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
    let mut reg = vec![false; w * h];
    for s0 in 0..w * h {
        if !mask0[s0] || reg[s0] || lum(r.get_pixel((s0 % w) as u32, (s0 / w) as u32)) < 110.0 {
            continue;
        }
        let c0 = *r.get_pixel((s0 % w) as u32, (s0 / w) as u32);
        let cell = ((s0 % w) / 16, (s0 / w) / 16);
        let (mut stack, mut mem) = (vec![s0], Vec::new());
        reg[s0] = true;
        while let Some(i) = stack.pop() {
            mem.push(i);
            let (x, y) = (i % w, i / w);
            for j in [i.wrapping_sub(1), i + 1, i.wrapping_sub(w), i + w] {
                if j >= w * h || (j % w).abs_diff(x) > 1 || (j / w).abs_diff(y) > 1 {
                    continue;
                }
                let q = r.get_pixel((j % w) as u32, (j / w) as u32);
                if !reg[j] && mask0[j] && ((j % w) / 16, (j / w) / 16) == cell && lum(q) >= 110.0 && cdiff(&c0, q) < 36.0 {
                    reg[j] = true;
                    stack.push(j);
                }
            }
        }
        let b = (0..k).min_by(|&a, &b| {
            let ca: f32 = mem.iter().map(|&i| cost[i][a].min(1e4)).sum();
            let cb: f32 = mem.iter().map(|&i| cost[i][b].min(1e4)).sum();
            ca.total_cmp(&cb)
        });
        if let Some(b) = b {
            for &i in &mem {
                pix[i] = b;
            }
        }
    }
    // (the faint edges round it - a glow, soft hair - go to the piece nearest them, so they come
    // along instead of leaving a hole)
    let faint: Vec<bool> = r.pixels().map(|p| p[3] > 0).collect();
    let mut frontier: Vec<usize> = (0..w * h).filter(|&i| pix[i] != usize::MAX).collect();
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for &i in &frontier {
            let (x, y) = (i % w, i / w);
            let mut nb = [usize::MAX; 4];
            if x > 0 { nb[0] = i - 1; }
            if x + 1 < w { nb[1] = i + 1; }
            if y > 0 { nb[2] = i - w; }
            if y + 1 < h { nb[3] = i + w; }
            for j in nb {
                if j != usize::MAX && faint[j] && pix[j] == usize::MAX {
                    pix[j] = pix[i];
                    next.push(j);
                }
            }
        }
        frontier = next;
    }
    // back to front: where two overlap, the one whose colour shows there is in front
    let mut wins = vec![vec![0u32; k]; k];
    for &f in &used {
        let mut cover: Vec<Vec<(usize, f32)>> = vec![Vec::new(); w * h];
        for i in 0..w * h {
            let l = pix[i];
            if l == usize::MAX {
                continue;
            }
            let q = models[l][f].ap(((i % w) as f32, (i / w) as f32));
            let (qx, qy) = (q.0.round() as i64, q.1.round() as i64);
            if qx >= 0 && qy >= 0 && qx < w as i64 && qy < h as i64 {
                let d = cdiff(r.get_pixel((i % w) as u32, (i / w) as u32), looks[f].get_pixel(qx as u32, qy as u32));
                cover[qy as usize * w + qx as usize].push((l, d));
            }
        }
        for c in &cover {
            for a in c {
                for b in c {
                    if a.0 != b.0 && a.1 + 20.0 < b.1 {
                        wins[a.0][b.0] += 1;
                    }
                }
            }
        }
    }
    let area: Vec<usize> = (0..k).map(|l| pix.iter().filter(|&&p| p == l).count()).collect();
    let mut order: Vec<usize> = (0..k).filter(|&l| area[l] > 0).collect();
    order.sort_by(|&a, &b| {
        let sa: i64 = (0..k).map(|o| wins[a][o] as i64 - wins[o][a] as i64).sum();
        let sb: i64 = (0..k).map(|o| wins[b][o] as i64 - wins[o][b] as i64).sum();
        sa.cmp(&sb).then(area[b].cmp(&area[a]))
    });

    // the pieces at full size, cut from the first look; each reaches a little over its border
    // (under the piece beside it) so no crack shows where they meet as they turn
    let mut full = placed(&seen[0], fw, fh);
    // (its background left out, as small)
    for (x, y, p) in full.enumerate_pixels_mut() {
        let (sx, sy) = (((x as f32 / DOWN) as usize).min(w - 1), ((y as f32 / DOWN) as usize).min(h - 1));
        if stripped[0].1[sy * w + sx] {
            p[3] = 0;
        }
    }
    let mut pieces = Vec::new();
    for &l in &order {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
        let mut mask = vec![false; (fw * fh) as usize];
        for y in 0..fh {
            for x in 0..fw {
                if full.get_pixel(x, y)[3] == 0 {
                    continue;
                }
                let (sx, sy) = (((x as f32 / DOWN) as usize).min(w - 1), ((y as f32 / DOWN) as usize).min(h - 1));
                // (its own px, or within 2 small px of one)
                let mut mine = false;
                'n: for j in -2i64..=2 {
                    for i in -2i64..=2 {
                        let (xx, yy) = (sx as i64 + i, sy as i64 + j);
                        if xx >= 0 && yy >= 0 && xx < w as i64 && yy < h as i64 && pix[yy as usize * w + xx as usize] == l {
                            mine = true;
                            break 'n;
                        }
                    }
                }
                if mine {
                    mask[(y * fw + x) as usize] = true;
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
        }
        if x0 > x1 {
            continue;
        }
        let mut pic = RgbaImage::new(x1 - x0 + 1, y1 - y0 + 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                if mask[(y * fw + x) as usize] {
                    pic.put_pixel(x - x0, y - y0, *full.get_pixel(x, y));
                }
            }
        }
        pieces.push((l, Piece { picture: pic, cx: (x0 + x1 + 1) as f32 * 0.5, cy: (y0 + y1 + 1) as f32 * 0.5 }));
    }
    let at: Vec<Vec<Sim>> = (0..n).map(|f| pieces.iter().map(|(l, _)| models[*l][f].scaled(DOWN)).collect()).collect();
    let rig = Rig { backdrop, pieces: pieces.into_iter().map(|(_, p)| p).collect(), at };
    // (against what will show: the whole look over its backdrop, or the character alone over
    // the scene's own background)
    // (a thing that grows or shrinks much isn't one that only moves: a burst, a fade)
    let size = |l: &RgbaImage| l.pixels().filter(|p| p[3] >= 128).count().max(1) as f32;
    let s0 = size(&looks[0]);
    let misfit: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|f| {
            let r = size(&looks[f]) / s0;
            if !(0.7..=1.4).contains(&r) {
                return f32::MAX;
            }
            let m = step_misfit(&rig, f, &full_looks[f], w, h);
            // (and it must explain the change: clearly closer than the first look just moved to
            // where the part is now, which is what one picture would show; a flicker, a fire, a
            // face drawn again isn't a move)
            let (dx, dy) = ((seen[f].cx - seen[0].cx) / DOWN, (seen[f].cy - seen[0].cy) / DOWN);
            let still = shifted_misfit(&full_looks[0], &full_looks[f], dx, dy);
            if f > 0 && m > still * 0.8 {
                return f32::MAX;
            }
            m
        })
        .collect();
    Some((rig, misfit))
}

/// How well the pieces match the look at step `f` (small): mean colour misfit over where either
/// shows (one showing where the other doesn't counts as far off).
fn step_misfit(rig: &Rig, f: usize, look: &RgbaImage, w: usize, h: usize) -> f32 {
    let made = draw(rig, f, w as u32, h as u32, 1.0 / DOWN);
    let (mut sum, mut n) = (0.0f64, 0u32);
    for (p, q) in made.pixels().zip(look.pixels()) {
        let (a, b) = (p[3] >= 128, q[3] >= 128);
        if a || b {
            n += 1;
            sum += if a && b { cdiff(p, q) as f64 } else { 300.0 };
        }
    }
    if n == 0 { f32::MAX } else { (sum / n as f64) as f32 }
}

/// How well look `a` moved by (dx, dy) (small px) matches look `b`, as `step_misfit` counts.
fn shifted_misfit(a: &RgbaImage, b: &RgbaImage, dx: f32, dy: f32) -> f32 {
    let (w, h) = (b.width() as i64, b.height() as i64);
    let (ox, oy) = (dx.round() as i64, dy.round() as i64);
    let (mut sum, mut n) = (0.0f64, 0u32);
    for y in 0..h {
        for x in 0..w {
            let q = b.get_pixel(x as u32, y as u32);
            let (sx, sy) = (x - ox, y - oy);
            let p = (sx >= 0 && sy >= 0 && sx < w && sy < h).then(|| a.get_pixel(sx as u32, sy as u32));
            let pa = p.is_some_and(|p| p[3] >= 128);
            let qa = q[3] >= 128;
            if pa || qa {
                n += 1;
                sum += if pa && qa { cdiff(p.unwrap(), q) as f64 } else { 300.0 };
            }
        }
    }
    if n == 0 { f32::MAX } else { (sum / n as f64) as f32 }
}

/// Step `f` of the rig drawn on a `w` x `h` canvas at scale `k` of the screen (nearest px).
pub fn draw(rig: &Rig, f: usize, w: u32, h: u32, k: f32) -> RgbaImage {
    let mut img = RgbaImage::new(w, h);
    if let Some((b, cx, cy, bw, bh)) = &rig.backdrop {
        let (pw, ph) = b.dimensions();
        let (x0, y0) = (cx - bw * 0.5, cy - bh * 0.5);
        for y in ((y0 * k).floor().max(0.0) as u32)..(((y0 + bh) * k).ceil().max(0.0) as u32).min(h) {
            for x in ((x0 * k).floor().max(0.0) as u32)..(((x0 + bw) * k).ceil().max(0.0) as u32).min(w) {
                let (u, v) = (((x as f32 + 0.5) / k - x0) / bw, ((y as f32 + 0.5) / k - y0) / bh);
                if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                    let q = b.get_pixel((u * pw as f32) as u32, (v * ph as f32) as u32);
                    if q[3] >= 128 {
                        img.put_pixel(x, y, *q);
                    }
                }
            }
        }
    }
    for (pi, p) in rig.pieces.iter().enumerate() {
        let m = rig.at[f][pi];
        let inv = m.inv();
        let (pw, ph) = p.picture.dimensions();
        let (x0, y0) = (p.cx - pw as f32 * 0.5, p.cy - ph as f32 * 0.5);
        // (its box on the screen, turned)
        let cs: Vec<(f32, f32)> = [(x0, y0), (x0 + pw as f32, y0), (x0, y0 + ph as f32), (x0 + pw as f32, y0 + ph as f32)].iter().map(|&c| m.ap(c)).collect();
        let lo_x = (cs.iter().map(|c| c.0).fold(f32::MAX, f32::min) * k).floor().max(0.0) as u32;
        let hi_x = ((cs.iter().map(|c| c.0).fold(f32::MIN, f32::max) * k).ceil().max(0.0) as u32).min(w);
        let lo_y = (cs.iter().map(|c| c.1).fold(f32::MAX, f32::min) * k).floor().max(0.0) as u32;
        let hi_y = ((cs.iter().map(|c| c.1).fold(f32::MIN, f32::max) * k).ceil().max(0.0) as u32).min(h);
        for y in lo_y..hi_y {
            for x in lo_x..hi_x {
                let s = inv.ap(((x as f32 + 0.5) / k, (y as f32 + 0.5) / k));
                let (u, v) = ((s.0 - x0).floor(), (s.1 - y0).floor());
                if u < 0.0 || v < 0.0 || u >= pw as f32 || v >= ph as f32 {
                    continue;
                }
                let q = p.picture.get_pixel(u as u32, v as u32);
                if q[3] >= 128 {
                    img.put_pixel(x, y, *q);
                }
            }
        }
    }
    img
}

/// A part's frames cut into rigged stretches: each (first, last+1) index into `seen` with its
/// rig, for the stretches that hold for at least `MIN_STEPS` steps.
pub fn stretches(seen: &[Seen], cancel: &(dyn Fn() -> bool + Sync)) -> Vec<(usize, usize, Rig)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + MIN_STEPS <= seen.len() {
        if cancel() {
            break;
        }
        let Some((rig, misfit)) = rig(&seen[i..]) else {
            i += 1;
            continue;
        };
        // (it holds until the first step it doesn't match)
        let end = misfit.iter().position(|&m| m > MISFIT).unwrap_or(misfit.len());
        if end >= MIN_STEPS {
            if end == misfit.len() {
                out.push((i, i + end, rig));
            } else {
                // (rigged again over just its own steps: the pieces fit those better)
                match self::rig(&seen[i..i + end]) {
                    Some((r2, m2)) if m2.iter().all(|&m| m <= MISFIT) => out.push((i, i + end, r2)),
                    _ => out.push((i, i + end, Rig { backdrop: rig.backdrop, pieces: rig.pieces, at: rig.at[..end].to_vec() })),
                }
            }
            i += end;
        } else {
            i += end.max(1);
        }
    }
    out
}
