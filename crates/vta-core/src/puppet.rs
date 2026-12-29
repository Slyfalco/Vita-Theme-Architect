//! Puppets: a clip whose figure is a few drawings bent from frame to frame (head swaying, hair
//! swinging, a fist bobbing) rather than drawn again each time. Its figure is cut whole from a
//! few frames, and each frame shows the one that, bent through a fine grid (`crate::bend`), lays
//! over it best. A handful of whole pictures, kept sharp, then stand for what would otherwise be
//! a picture or more for every step.

use image::{imageops, Rgba, RgbaImage};
use rayon::prelude::*;

use crate::bend::{Bendable, Pt};

/// Flat colour: no neighbouring px differs by more than this (summed over r, g, b).
const FLAT: f32 = 24.0;
/// ...or whose figure's box covers more than this share of it.
const MOST_FIGURE: f32 = 0.7;
/// A frame whose figure covers less than this share of the screen has none.
const LEAST_FIGURE: f32 = 0.01;
/// No more pictures once every frame's figure is shown this well (mean colour difference, summed
/// over r, g, b)...
const GOOD_ENOUGH: f64 = 12.0;
/// ...or once another would make the worst frames less than this much better (a share).
const LEAST_GAIN: f64 = 0.03;
/// The most pictures it has.
const MOST_PICTURES: usize = 16;
/// A frame this far off (misfit) is wrong to look at, whatever the rest of the clip gains.
const FAR_OFF: f64 = 40.0;

/// A clip's figure as a puppet: its pictures, and for each frame the one it shows and the grid
/// that bends it there (screen px), or None where there's no figure.
pub struct Puppet {
    pub cols: usize,
    pub rows: usize,
    pub pictures: Vec<RgbaImage>,
    pub frames: Vec<Option<(usize, Vec<Pt>)>>,
    /// each scene's background without the figure, and where it is on the screen at each of
    /// its frames (it slides when the scenery behind the figure does)
    pub backgrounds: Vec<RgbaImage>,
    pub paths: Vec<Vec<(f32, f32, f32, f32)>>,
    /// each scene's background (scenes one after another on the same scenery share one)
    pub scene_bg: Vec<usize>,
    /// how far each background is turned clockwise (radians; see `Shot::turn`)
    pub turns: Vec<f32>,
}

/// How far the scenery behind the figure moves from frame to frame (screen px), found where
/// neither frame has its figure: each frame's shift from the one before.
fn scenery_shifts(frames: &[&RgbaImage], figs: &[&Figure]) -> Vec<(i32, i32)> {
    scenery_moves(frames, figs).into_iter().map(|m| m.0).collect()
}

/// `scenery_shifts`, and how far each frame's scenery is then from the one before's (mean
/// colour difference where neither has its figure; `f32::MAX` where there was too little to go
/// by).
fn scenery_moves(frames: &[&RgbaImage], figs: &[&Figure]) -> Vec<((i32, i32), f32)> {
    const K: u32 = 4;
    const REACH: i32 = 12;
    let (sw, sh) = (frames[0].width(), frames[0].height());
    let (gw, gh) = (sw / K, sh / K);
    let small: Vec<(Vec<f32>, Vec<bool>)> = frames
        .par_iter()
        .zip(figs.par_iter())
        .map(|(f, fig)| {
            let g = imageops::resize(*f, gw, gh, imageops::FilterType::Triangle);
            let grey: Vec<f32> = g.pixels().map(|p| p[0] as f32 * 0.3 + p[1] as f32 * 0.59 + p[2] as f32 * 0.11).collect();
            let back: Vec<bool> = (0..gw * gh)
                .map(|i| {
                    let (x, y) = ((i % gw) * K, (i / gw) * K);
                    (0..K).all(|dy| (0..K).all(|dx| !fig.mask[((y + dy) * sw + x + dx) as usize]))
                })
                .collect();
            (grey, back)
        })
        .collect();
    let mut out = vec![((0, 0), 0.0)];
    for j in 1..frames.len() {
        let (a, am) = &small[j - 1];
        let (b, bm) = &small[j];
        let mut errs: Vec<(f32, i32, i32)> = Vec::new();
        for dy in -REACH..=REACH {
            for dx in -REACH..=REACH {
                let (mut sum, mut cnt) = (0f32, 0u32);
                for y in (0..gh as i32).step_by(2) {
                    let sy = y - dy;
                    if sy < 0 || sy >= gh as i32 {
                        continue;
                    }
                    for x in (0..gw as i32).step_by(2) {
                        let sx = x - dx;
                        if sx < 0 || sx >= gw as i32 {
                            continue;
                        }
                        let (i, k) = ((y * gw as i32 + x) as usize, (sy * gw as i32 + sx) as usize);
                        if bm[i] && am[k] {
                            sum += (b[i] - a[k]).abs();
                            cnt += 1;
                        }
                    }
                }
                if cnt > 200 {
                    errs.push((sum / cnt as f32, dx, dy));
                }
            }
        }
        // (the smallest move of those that fit about as well as the best: a flat band fits
        // sliding along itself just as well, and it hasn't moved that way)
        let least = errs.iter().map(|e| e.0).fold(f32::MAX, f32::min);
        let best = errs
            .iter()
            .filter(|e| e.0 <= least * 1.15 + 0.5)
            .min_by_key(|e| e.1 * e.1 + e.2 * e.2)
            .copied()
            .unwrap_or((0.0, 0, 0));
        // (then to the px at full size, round that: moves in whole steps of K stack band edges
        // into stairs)
        let (fa, fb) = (frames[j - 1], frames[j]);
        let (ma, mb) = (&figs[j - 1].mask, &figs[j].mask);
        let (cx, cy) = (best.1 * K as i32, best.2 * K as i32);
        let mut fine = (f32::MAX, cx, cy);
        let mut all: Vec<(f32, i32, i32)> = Vec::new();
        for dy in cy - K as i32..=cy + K as i32 {
            for dx in cx - K as i32..=cx + K as i32 {
                let (mut sum, mut cnt) = (0f32, 0u32);
                for y in (0..sh as i32).step_by(3) {
                    let sy = y - dy;
                    if sy < 0 || sy >= sh as i32 {
                        continue;
                    }
                    for x in (0..sw as i32).step_by(3) {
                        let sx = x - dx;
                        if sx < 0 || sx >= sw as i32 {
                            continue;
                        }
                        let (i, k) = ((y as u32 * sw + x as u32) as usize, (sy as u32 * sw + sx as u32) as usize);
                        if !mb[i] && !ma[k] {
                            sum += colour_diff(fb.get_pixel(x as u32, y as u32), fa.get_pixel(sx as u32, sy as u32));
                            cnt += 1;
                        }
                    }
                }
                if cnt > 500 {
                    all.push((sum / cnt as f32, dx, dy));
                }
            }
        }
        let least = all.iter().map(|e| e.0).fold(f32::MAX, f32::min);
        for &(e, dx, dy) in &all {
            if e <= least * 1.05 + 0.5 && (fine.0 == f32::MAX || dx * dx + dy * dy < fine.1 * fine.1 + fine.2 * fine.2) {
                fine = (e, dx, dy);
            }
        }
        out.push(if fine.0 == f32::MAX { ((cx, cy), f32::MAX) } else { ((fine.1, fine.2), fine.0) });
    }
    out
}

/// A frame's background as bands (stripes): the angle across them (radians), and its main
/// colours.
struct BandFit {
    th: f32,
    colours: Vec<[f32; 3]>,
}

/// Of the px of `frame` the figure leaves, every `step`th, the colour along each line at angle
/// `th` across them (1 px apart), and how far the px are from their line's colour (variance).
fn band_lines(frame: &RgbaImage, fig: &Figure, th: f32, step: u32) -> (Vec<[f32; 4]>, f32, f32) {
    let (sw, sh) = frame.dimensions();
    let (c, s) = (th.cos(), th.sin());
    let reach = (sw + sh) as f32;
    let len = (2.0 * reach) as usize + 2;
    let mut sum = vec![[0f32; 4]; len];
    let mut sq = vec![0f32; len];
    for y in (0..sh).step_by(step as usize) {
        for x in (0..sw).step_by(step as usize) {
            if fig.mask[(y * sw + x) as usize] {
                continue;
            }
            let t = (x as f32 * c + y as f32 * s + reach).round() as usize;
            let p = frame.get_pixel(x, y);
            for k in 0..3 {
                sum[t][k] += p[k] as f32;
                sq[t] += p[k] as f32 * p[k] as f32;
            }
            sum[t][3] += 1.0;
        }
    }
    let (mut var, mut n) = (0f32, 0f32);
    for t in 0..len {
        let m = sum[t][3];
        if m > 0.0 {
            var += sq[t] - (0..3).map(|k| sum[t][k] * sum[t][k]).sum::<f32>() / m;
            n += m;
        }
    }
    (sum, var / n.max(1.0), n)
}

/// Whether `frame`'s background (what its figure leaves) is bands - two or more colours, each
/// the same all along lines at one angle - and if so which.
fn band_fit(frame: &RgbaImage, fig: &Figure) -> Option<BandFit> {
    let deg = |d: f32| d.to_radians();
    let (_, _, n) = band_lines(frame, fig, 0.0, 4);
    if n < 2000.0 {
        return None;
    }
    let mut best = (f32::MAX, 0f32);
    for d in 0..180 {
        let v = band_lines(frame, fig, deg(d as f32), 4).1;
        if v < best.0 {
            best = (v, d as f32);
        }
    }
    let mut fine = (f32::MAX, best.1);
    for i in -10..=10 {
        let d = best.1 + i as f32 * 0.1;
        let v = band_lines(frame, fig, deg(d), 2).1;
        if v < fine.0 {
            fine = (v, d);
        }
    }
    let th = deg(fine.1);
    // (how many px are their line's colour, and the main colours)
    let (sw, sh) = frame.dimensions();
    let (lines, _, _) = band_lines(frame, fig, th, 2);
    let (c, s) = (th.cos(), th.sin());
    let reach = (sw + sh) as f32;
    let (mut near, mut all) = (0usize, 0usize);
    let mut bins: std::collections::HashMap<[u8; 3], usize> = std::collections::HashMap::new();
    for y in (0..sh).step_by(2) {
        for x in (0..sw).step_by(2) {
            if fig.mask[(y * sw + x) as usize] {
                continue;
            }
            let t = (x as f32 * c + y as f32 * s + reach).round() as usize;
            let l = lines[t];
            let p = frame.get_pixel(x, y);
            let d: f32 = (0..3).map(|k| (p[k] as f32 - l[k] / l[3]).abs()).sum();
            all += 1;
            if d <= BAND_NEAR {
                near += 1;
            }
            *bins.entry([p[0] >> 5, p[1] >> 5, p[2] >> 5]).or_default() += 1;
        }
    }
    if (near as f32) < all as f32 * BAND_AGREE {
        return None;
    }
    let colours: Vec<[f32; 3]> = bins.iter().filter(|b| *b.1 as f32 >= all as f32 * 0.1).map(|b| [b.0[0] as f32 * 32.0 + 16.0, b.0[1] as f32 * 32.0 + 16.0, b.0[2] as f32 * 32.0 + 16.0]).collect();
    (colours.len() >= 2).then_some(BandFit { th, colours })
}

/// Whether two frames' bands are the same scenery: the same angle and colours.
fn same_bands(a: &BandFit, b: &BandFit) -> bool {
    let turn = (a.th - b.th).abs();
    let turn = turn.min(std::f32::consts::PI - turn);
    let has = |x: &BandFit, y: &BandFit| x.colours.iter().all(|c| y.colours.iter().any(|d| (0..3).map(|k| (c[k] - d[k]).abs()).sum::<f32>() <= 64.0));
    turn <= BAND_TURN && has(a, b) && has(b, a)
}

/// One frame's bands: the colour along each line across them (1 px apart from the line through
/// the screen's corner nearest, `None` where the figure covers it all).
fn band_profile(frame: &RgbaImage, fig: &Figure, th: f32) -> (Vec<Option<[f32; 3]>>, f32) {
    let (sw, sh) = frame.dimensions();
    let (c, s) = (th.cos(), th.sin());
    let corners = [(0f32, 0f32), (sw as f32, 0.0), (0.0, sh as f32), (sw as f32, sh as f32)];
    let lo = corners.iter().map(|p| p.0 * c + p.1 * s).fold(f32::MAX, f32::min);
    let hi = corners.iter().map(|p| p.0 * c + p.1 * s).fold(f32::MIN, f32::max);
    let len = (hi - lo).ceil() as usize + 1;
    let mut sum = vec![[0f32; 4]; len];
    let at = |x: u32, y: u32| ((x as f32 + 0.5) * c + (y as f32 + 0.5) * s - lo).round().clamp(0.0, (len - 1) as f32) as usize;
    for y in 0..sh {
        for x in 0..sw {
            if !fig.mask[(y * sw + x) as usize] {
                let p = frame.get_pixel(x, y);
                let t = at(x, y);
                for k in 0..3 {
                    sum[t][k] += p[k] as f32;
                }
                sum[t][3] += 1.0;
            }
        }
    }
    // (again with only the px near their line's colour: a figure's px the cut missed would tint it)
    let mean: Vec<Option<[f32; 3]>> = sum.iter().map(|m| (m[3] >= 2.0).then(|| [m[0] / m[3], m[1] / m[3], m[2] / m[3]])).collect();
    let mut sum = vec![[0f32; 4]; len];
    for y in 0..sh {
        for x in 0..sw {
            if !fig.mask[(y * sw + x) as usize] {
                let t = at(x, y);
                let Some(m) = mean[t] else { continue };
                let p = frame.get_pixel(x, y);
                if (0..3).map(|k| (p[k] as f32 - m[k]).abs()).sum::<f32>() <= BAND_NEAR * 2.0 {
                    for k in 0..3 {
                        sum[t][k] += p[k] as f32;
                    }
                    sum[t][3] += 1.0;
                }
            }
        }
    }
    (sum.iter().map(|m| (m[3] >= 2.0).then(|| [m[0] / m[3], m[1] / m[3], m[2] / m[3]])).collect(), lo)
}

/// How `prof` might sit on `onto`: the zooms and shifts (`onto`'s line s·t + o is `prof`'s t)
/// that fit about as well as the best, each the best near it, with how far off it is (bands
/// repeat, so more than one place fits).
fn band_places(prof: &[Option<[f32; 3]>], onto: &[Option<[f32; 3]>]) -> Vec<(f32, f32, f32)> {
    let diff = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|k| (a[k] - b[k]).abs()).sum::<f32>();
    let have = prof.iter().filter(|p| p.is_some()).count();
    let cost = |s: f32, o: f32, step: usize| -> Option<f32> {
        let (mut sum, mut cnt) = (0f32, 0usize);
        for t in (0..prof.len()).step_by(step) {
            let Some(p) = &prof[t] else { continue };
            let q = (s * t as f32 + o).round();
            if q < 0.0 || q as usize >= onto.len() {
                continue;
            }
            if let Some(r) = &onto[q as usize] {
                sum += diff(p, r);
                cnt += 1;
            }
        }
        (cnt * step * 2 >= have).then(|| sum / cnt as f32)
    };
    let len = onto.len() as f32;
    let mut got: Vec<(f32, f32, f32)> = Vec::new();
    for si in 0..=50 {
        let s = 0.6 + si as f32 * 0.02;
        let mut o = -len;
        while o <= len {
            if let Some(c) = cost(s, o, 8) {
                got.push((c, s, o));
            }
            o += 4.0;
        }
    }
    let least = got.iter().map(|g| g.0).fold(f32::MAX, f32::min);
    got.retain(|g| g.0 <= least * 1.3 + 3.0);
    got.sort_by(|a, b| a.0.total_cmp(&b.0));
    // (the best of each place: none within a band's reach of a better one)
    let mut picks: Vec<(f32, f32, f32)> = Vec::new();
    for g in got {
        if picks.len() < 8 && picks.iter().all(|p| (p.2 - g.2).abs() + (p.1 - g.1).abs() * len > 40.0) {
            picks.push(g);
        }
    }
    picks
        .into_iter()
        .map(|(c0, s0, o0)| {
            let mut best = (c0, s0, o0);
            for si in -12..=12 {
                let s = s0 + si as f32 * 0.002;
                for oi in -16..=16 {
                    let o = o0 + oi as f32 * 0.5;
                    if let Some(c) = cost(s, o, 1) {
                        if c < best.0 || best == (c0, s0, o0) {
                            best = (c, s, o);
                        }
                    }
                }
            }
            best
        })
        .collect()
}

/// Of each frame's places (in turn), the one that carries on from the frame before: of those
/// about as good as its best, where the screen's middle line lands nearest where it did (the
/// bands move smoothly; a repeat of them a band away fits as well).
fn band_track(places: &[Vec<(f32, f32, f32)>], middle: f32) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    for p in places {
        let least = p.iter().map(|g| g.0).fold(f32::MAX, f32::min);
        let good = p.iter().filter(|g| g.0 <= least * 1.1 + 1.0);
        let pick = match out.last() {
            Some(&(s, o)) => {
                let was = s * middle + o;
                good.min_by(|a, b| (a.1 * middle + a.2 - was).abs().total_cmp(&(b.1 * middle + b.2 - was).abs()))
            }
            None => good.min_by(|a, b| a.1.ln().abs().total_cmp(&b.1.ln().abs())),
        };
        out.push(pick.map(|g| (g.1, g.2)).unwrap_or_else(|| out.last().copied().unwrap_or((1.0, 0.0))));
    }
    out
}

/// How many px across a band strip is (it's the same all across).
const BAND_STRIP: u32 = 4;

/// A scene's background when it's bands (at angle `th`) that zoom and slide: every frame's
/// lines fitted onto one set of lines (what the figure hides in one frame shows in another),
/// drawn as one picture of straight bands placed, zoomed, at each frame.
fn banded_background(frames: &[&RgbaImage], figs: &[&Figure], th: f32) -> (RgbaImage, Vec<(f32, f32, f32, f32)>) {
    let (sw, sh) = frames[0].dimensions();
    let profs: Vec<(Vec<Option<[f32; 3]>>, f32)> = frames.par_iter().zip(figs.par_iter()).map(|(f, g)| band_profile(f, g, th)).collect();
    // (onto the frame that shows the most of them, then onto all of them put together, twice)
    let first = (0..profs.len()).max_by_key(|&i| profs[i].0.iter().filter(|p| p.is_some()).count()).unwrap_or(0);
    let mut onto: Vec<Option<[f32; 3]>> = profs[first].0.clone();
    let mut start = 0f32; // onto's line 0 in the first frame's lines
    let mut fits: Vec<(f32, f32)> = vec![(1.0, 0.0); profs.len()];
    for _ in 0..3 {
        let places: Vec<Vec<(f32, f32, f32)>> = profs.par_iter().map(|p| band_places(&p.0, &onto)).collect();
        let middle = profs[0].0.len() as f32 * 0.5;
        fits = band_track(&places, middle).into_iter().map(|(s, o)| (s, o + start)).collect();
        // (all of them in the first frame's lines; each line the middle of what the frames show there)
        let lo = fits.iter().zip(&profs).map(|(f, p)| f.1.min(f.0 * p.0.len() as f32 + f.1)).fold(f32::MAX, f32::min).floor();
        let hi = fits.iter().zip(&profs).map(|(f, p)| f.1.max(f.0 * p.0.len() as f32 + f.1)).fold(f32::MIN, f32::max).ceil();
        let len = (hi - lo) as usize + 1;
        let merged: Vec<Option<[f32; 3]>> = (0..len)
            .into_par_iter()
            .map(|q| {
                let q = q as f32 + lo;
                let mut seen: Vec<[f32; 3]> = fits
                    .iter()
                    .zip(&profs)
                    .filter_map(|(f, p)| {
                        let t = ((q - f.1) / f.0).round();
                        (t >= 0.0 && (t as usize) < p.0.len()).then(|| p.0[t as usize]).flatten()
                    })
                    .collect();
                if seen.is_empty() {
                    return None;
                }
                let mut out = [0f32; 3];
                for k in 0..3 {
                    seen.sort_by(|a, b| a[k].total_cmp(&b[k]));
                    out[k] = seen[seen.len() / 2][k];
                }
                Some(out)
            })
            .collect();
        onto = merged;
        start = lo;
    }
    // (lines no frame shows: the nearest that one does)
    let known: Vec<usize> = (0..onto.len()).filter(|&i| onto[i].is_some()).collect();
    let line: Vec<[f32; 3]> = (0..onto.len())
        .map(|i| match onto[i] {
            Some(c) => c,
            None => known.iter().min_by_key(|&&k| k.abs_diff(i)).map(|&k| onto[k].unwrap()).unwrap_or([0.0; 3]),
        })
        .collect();
    // (a little more of the end colours each side: the strip reaches past the screen)
    const PAST: usize = 64;
    let mut line = line;
    let (a, b) = (line[0], line[line.len() - 1]);
    line.splice(0..0, std::iter::repeat(a).take(PAST));
    line.extend(std::iter::repeat(b).take(PAST));
    let start = start - PAST as f32;
    // the strip: px u is line u, turned so it runs across the bands; at frame f, zoomed and its
    // middle where that puts the frame's lines on its own
    let (c, s) = (th.cos(), th.sin());
    let mid = start + line.len() as f32 * 0.5;
    let along = sw as f32 * 0.5 * -s + sh as f32 * 0.5 * c;
    let reach = (sw + sh) as f32 * 2.0;
    let path: Vec<(f32, f32, f32, f32)> = fits
        .iter()
        .zip(&profs)
        .map(|(f, p)| {
            // (screen line x·c + y·s is the frame's line (that - lo); the strip's (q - mid) is
            // s·(screen line - (middle · across)))
            let lam = p.1 - (f.1 - mid) / f.0;
            (lam * c - along * s, lam * s + along * c, line.len() as f32 / f.0, reach)
        })
        .collect();
    let strip = RgbaImage::from_fn(line.len() as u32, BAND_STRIP, |u, _| {
        let px = |k: usize| line[u as usize][k].round().clamp(0.0, 255.0) as u8;
        Rgba([px(0), px(1), px(2), 255])
    });
    (strip, path)
}

struct Figure {
    mask: Vec<bool>,
    /// its box: x0, y0, x1, y1
    bx: (u32, u32, u32, u32),
    centre: Pt,
    area: usize,
}

/// A scene for `puppet`: its frames, the size of its background, and where that is on the
/// screen at each of its frames (middle x, y, width, height).
pub struct Scene {
    pub frames: Vec<usize>,
    pub size: (u32, u32),
    pub path: Vec<(f32, f32, f32, f32)>,
}

/// Where px (u, v) of a background `size` big is on the screen when it's at `at`.
fn on_screen(u: f32, v: f32, size: (u32, u32), at: (f32, f32, f32, f32)) -> (f32, f32) {
    let (mx, my, w, h) = at;
    (u * w / size.0 as f32 + mx - w * 0.5, v * h / size.1 as f32 + my - h * 0.5)
}

/// A scene's background without its figure: each px as its frames show it where the figure
/// isn't (the middle of what they show, where a third of them or more do), and the rest the
/// nearest px that's known.
fn plain_background(frames: &[&RgbaImage], figs: &[&Figure], size: (u32, u32), path: &[(f32, f32, f32, f32)]) -> RgbaImage {
    let (sw, sh) = (frames[0].width() as i64, frames[0].height() as i64);
    let (w, h) = (size.0 as usize, size.1 as usize);
    let rows: Vec<Vec<Option<[u8; 3]>>> = (0..h)
        .into_par_iter()
        .map(|y| {
            let mut vals: Vec<[u8; 3]> = Vec::with_capacity(frames.len());
            (0..w)
                .map(|x| {
                    vals.clear();
                    let mut seen = 0usize;
                    for ((f, fig), &at) in frames.iter().zip(figs).zip(path) {
                        let (fx, fy) = on_screen(x as f32 + 0.5, y as f32 + 0.5, size, at);
                        let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
                        if ix < 0 || iy < 0 || ix >= sw || iy >= sh {
                            continue;
                        }
                        seen += 1;
                        if !fig.mask[(iy * sw + ix) as usize] {
                            let p = f.get_pixel(ix as u32, iy as u32);
                            vals.push([p[0], p[1], p[2]]);
                        }
                    }
                    if vals.is_empty() || vals.len() * 3 < seen {
                        return None;
                    }
                    let mid = |c: usize, v: &mut Vec<[u8; 3]>| {
                        v.sort_unstable_by_key(|p| p[c]);
                        v[v.len() / 2][c]
                    };
                    let m = [mid(0, &mut vals), mid(1, &mut vals), mid(2, &mut vals)];
                    // (only when most frames agree: frames that don't line up give a colour none of
                    // them had)
                    let near = vals.iter().filter(|p| (0..3).map(|c| (p[c] as i32 - m[c] as i32).abs()).sum::<i32>() < 48).count();
                    if near * 10 < vals.len() * 6 {
                        return None;
                    }
                    Some(m)
                })
                .collect()
        })
        .collect();
    let mut known: Vec<Option<[u8; 3]>> = rows.into_iter().flatten().collect();
    // (the gaps filled from their known neighbours, ring by ring)
    let mut queue: std::collections::VecDeque<usize> = (0..w * h).filter(|&i| known[i].is_some()).collect();
    if queue.is_empty() {
        return RgbaImage::from_pixel(w as u32, h as u32, Rgba([0, 0, 0, 255]));
    }
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % w, i / w);
        let c = known[i];
        for j in [if x > 0 { i - 1 } else { i }, if x + 1 < w { i + 1 } else { i }, if y > 0 { i - w } else { i }, if y + 1 < h { i + w } else { i }] {
            if known[j].is_none() {
                known[j] = c;
                queue.push_back(j);
            }
        }
    }
    RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let c = known[y as usize * w + x as usize].unwrap();
        Rgba([c[0], c[1], c[2], 255])
    })
}

/// The background `plate` on the screen (`sw` x `sh`) where `at` has it.
fn place(plate: &RgbaImage, at: (f32, f32, f32, f32), turn: f32, sw: u32, sh: u32) -> RgbaImage {
    let (mx, my, w, h) = at;
    let (pw, ph) = (plate.width() as f32, plate.height() as f32);
    let (sn, cs) = turn.sin_cos();
    RgbaImage::from_fn(sw, sh, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - mx, y as f32 + 0.5 - my);
        let (dx, dy) = (dx * cs + dy * sn, -dx * sn + dy * cs);
        let u = (dx + w * 0.5) * pw / w.max(1.0);
        let v = (dy + h * 0.5) * ph / h.max(1.0);
        if u < 0.0 || v < 0.0 || u >= pw || v >= ph {
            Rgba([0, 0, 0, 255])
        } else {
            *plate.get_pixel(u as u32, v as u32)
        }
    })
}

fn colour_diff(a: &Rgba<u8>, b: &Rgba<u8>) -> f32 {
    (0..3).map(|c| (a[c] as f32 - b[c] as f32).abs()).sum()
}

/// The figure of `frame`: what isn't the flat colour that reaches the screen's edge (a plain or
/// banded background, moving or not, ends at the outlines a drawn figure has all round it), thin
/// lines left between bands of it taken out, and only the figure's big pieces kept.
fn figure(frame: &RgbaImage) -> Figure {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let px = |i: usize| frame.get_pixel((i % w) as u32, (i / w) as u32);
    let flat: Vec<bool> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let p = px(i);
            let mut most = 0f32;
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if nx < w && ny < h {
                    most = most.max(colour_diff(p, frame.get_pixel(nx as u32, ny as u32)));
                }
            }
            most < FLAT
        })
        .collect();
    // (the background's colours: what fills a good share of three sides of the screen or more; a
    // figure the screen cuts off reaches one or two)
    let quant = |p: &Rgba<u8>| ((p[0] as usize >> 5) << 6) | ((p[1] as usize >> 5) << 3) | (p[2] as usize >> 5);
    let edge = |i: usize| i % w == 0 || i / w == 0 || i % w == w - 1 || i / w == h - 1;
    let mut sides = [[0u32; 512]; 4];
    let side_px: [Vec<usize>; 4] = [(0..w).collect(), ((h - 1) * w..h * w).collect(), (0..h).map(|y| y * w).collect(), (0..h).map(|y| y * w + w - 1).collect()];
    for (s, pxs) in side_px.iter().enumerate() {
        for &i in pxs {
            sides[s][quant(px(i))] += 1;
        }
    }
    let lens: Vec<u32> = side_px.iter().map(|v| v.len() as u32).collect();
    let common = |p: &Rgba<u8>| (0..4).filter(|&s| sides[s][quant(p)] * 25 >= lens[s]).count() >= 3;
    let mut back = vec![false; w * h];
    let mut stack: Vec<usize> = (0..w * h).filter(|&i| edge(i) && flat[i] && common(px(i))).collect();
    for &i in &stack {
        back[i] = true;
    }
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        for j in [if x > 0 { i - 1 } else { i }, if x + 1 < w { i + 1 } else { i }, if y > 0 { i - w } else { i }, if y + 1 < h { i + w } else { i }] {
            if !back[j] && flat[j] {
                back[j] = true;
                stack.push(j);
            }
        }
    }
    let mut mask: Vec<bool> = back.iter().map(|b| !b).collect();
    // (the soft edge between two bands is no figure: a px whose colour is a mix of the background
    // on its two sides; a tail's stem, dark between light and light, is no mix)
    let blend: Vec<usize> = (0..w * h)
        .into_par_iter()
        .filter(|&i| {
            if !mask[i] {
                return false;
            }
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            let p = px(i);
            [(1i64, 0i64), (0, 1), (1, 1), (1, -1)].iter().any(|&(dx, dy)| {
                (1..=3i64).any(|d| {
                    let (ax, ay, bx, by) = (x - dx * d, y - dy * d, x + dx * d, y + dy * d);
                    if ax < 0 || ay < 0 || bx < 0 || by < 0 || ax >= w as i64 || bx >= w as i64 || ay >= h as i64 || by >= h as i64 {
                        return false;
                    }
                    let (ia, ib) = ((ay * w as i64 + ax) as usize, (by * w as i64 + bx) as usize);
                    if !back[ia] || !back[ib] {
                        return false;
                    }
                    let (ca, cb) = (px(ia), px(ib));
                    // (p near the line from a's colour to b's, and a and b unlike: a band edge)
                    let ab: Vec<f32> = (0..3).map(|c| cb[c] as f32 - ca[c] as f32).collect();
                    let len2: f32 = ab.iter().map(|v| v * v).sum();
                    if len2 < 40.0 * 40.0 {
                        return false;
                    }
                    let t = ((0..3).map(|c| (p[c] as f32 - ca[c] as f32) * ab[c]).sum::<f32>() / len2).clamp(0.0, 1.0);
                    let off: f32 = (0..3).map(|c| (p[c] as f32 - (ca[c] as f32 + ab[c] * t)).powi(2)).sum::<f32>().sqrt();
                    off < 24.0
                })
            })
        })
        .collect();
    for i in blend {
        mask[i] = false;
    }
    // (thin lines out - what doesn't survive being worn away a px: the edges between bands; a
    // figure's thin parts, a tail's stem, are thicker)
    let grow = |m: &[bool], on: bool, times: usize| -> Vec<bool> {
        let mut m = m.to_vec();
        for _ in 0..times {
            let o = m.clone();
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let i = y * w + x;
                    if o[i] != on && (o[i - 1] == on || o[i + 1] == on || o[i - w] == on || o[i + w] == on) {
                        m[i] = on;
                    }
                }
            }
        }
        m
    };
    let core = grow(&mask, false, 1);
    // (its big pieces: each at least a fifth of the biggest)
    let mut label = vec![0u32; w * h];
    let mut sizes: Vec<usize> = vec![0];
    for start in 0..w * h {
        if !core[start] || label[start] != 0 {
            continue;
        }
        let id = sizes.len() as u32;
        let mut st = vec![start];
        label[start] = id;
        let mut size = 0;
        while let Some(i) = st.pop() {
            size += 1;
            let (x, y) = (i % w, i / w);
            for j in [if x > 0 { i - 1 } else { i }, if x + 1 < w { i + 1 } else { i }, if y > 0 { i - w } else { i }, if y + 1 < h { i + w } else { i }] {
                if core[j] && label[j] == 0 {
                    label[j] = id;
                    st.push(j);
                }
            }
        }
        sizes.push(size);
    }
    let biggest = sizes.iter().copied().max().unwrap_or(0);
    let keep: Vec<bool> = sizes.iter().map(|&s| s > 0 && s * 5 >= biggest).collect();
    let kept: Vec<bool> = label.iter().map(|&l| l > 0 && keep[l as usize]).collect();
    // (back to its size, with a little round it so its outline is all in, never past what it was
    // and a px or two)
    let grown = grow(&kept, true, 3);
    let wide = grow(&mask, true, 2);
    for i in 0..w * h {
        mask[i] = grown[i] && wide[i];
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    let (mut sx, mut sy, mut n) = (0f64, 0f64, 0usize);
    for (i, &m) in mask.iter().enumerate() {
        if m {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
            sx += x as f64;
            sy += y as f64;
            n += 1;
        }
    }
    let centre = if n == 0 { (w as f32 * 0.5, h as f32 * 0.5) } else { ((sx / n as f64) as f32, (sy / n as f64) as f32) };
    Figure { mask, bx: (x0 as u32, y0 as u32, x1.max(x0) as u32, y1.max(y0) as u32), centre, area: n }
}

/// The figure of `frame` cut out (see-through round it).
fn cut(frame: &RgbaImage, f: &Figure) -> RgbaImage {
    let (x0, y0, x1, y1) = f.bx;
    let w = frame.width() as usize;
    let h = frame.height() as usize;
    let on = |x: i64, y: i64| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && f.mask[y as usize * w + x as usize];
    RgbaImage::from_fn(x1 - x0, y1 - y0, |x, y| {
        let (sx, sy) = ((x + x0) as i64, (y + y0) as i64);
        if !on(sx, sy) {
            return Rgba([0, 0, 0, 0]);
        }
        // (its edge: the mask reaches a little past the figure to keep thin parts whole, so its
        // outer ring is the old background - left out, and the next ring half there, so it
        // sits on any background without a fringe)
        let ring = (1..=2i64).find(|&d| (-d..=d).any(|dy| (-d..=d).any(|dx| !on(sx + dx, sy + dy)))).unwrap_or(3);
        let mut p = *frame.get_pixel(sx as u32, sy as u32);
        p[3] = match ring {
            1 => 0,
            2 => 128,
            _ => 255,
        };
        p
    })
}


/// How far picture `b` bent through `g` over the background is from the frame, round its
/// figure (mean colour difference over the figure's box and the grid's, every other px; per px of
/// the figure's box, so frames compare).
fn misfit(b: &Bendable, g: &[Pt], frame: &RgbaImage, bg: &RgbaImage, f: &Figure) -> f64 {
    let (fw, fh) = (frame.width() as i64, frame.height() as i64);
    let (gx0, gy0, gx1, gy1) = g.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |a, p| (a.0.min(p.0), a.1.min(p.1), a.2.max(p.0), a.3.max(p.1)));
    let x0 = (f.bx.0 as i64).min(gx0.floor() as i64).clamp(0, fw);
    let y0 = (f.bx.1 as i64).min(gy0.floor() as i64).clamp(0, fh);
    let x1 = (f.bx.2 as i64).max(gx1.ceil() as i64).clamp(0, fw);
    let y1 = (f.bx.3 as i64).max(gy1.ceil() as i64).clamp(0, fh);
    if x1 <= x0 || y1 <= y0 {
        return f64::MAX;
    }
    let mut c = RgbaImage::new((x1 - x0) as u32, (y1 - y0) as u32);
    let local: Vec<Pt> = g.iter().map(|p| (p.0 - x0 as f32, p.1 - y0 as f32)).collect();
    b.draw(&local, &mut c);
    let mut sum = 0f64;
    for y in (y0..y1).step_by(2) {
        for x in (x0..x1).step_by(2) {
            let d = c.get_pixel((x - x0) as u32, (y - y0) as u32);
            let shown = if d[3] >= 128 { *d } else { *bg.get_pixel(x as u32, y as u32) };
            sum += colour_diff(&shown, frame.get_pixel(x as u32, y as u32)) as f64;
        }
    }
    let area = ((f.bx.2 - f.bx.0).max(1) as f64 * (f.bx.3 - f.bx.1).max(1) as f64 / 4.0).max(1.0);
    sum / area
}

/// How far grid `g` is twisted from the picture's own shape `home` (px, the mean, after the
/// nearest move, turn and size), weighted to count against a misfit: a drawing that only fits
/// a frame bent far out of shape is the wrong drawing for it.
fn twist(home: &[Pt], g: &[Pt]) -> f64 {
    let m = Sim::fit(home, g);
    let d: f32 = home.iter().zip(g).map(|(&h, q)| { let p = m.apply(h); (p.0 - q.0).hypot(p.1 - q.1) }).sum::<f32>() / home.len().max(1) as f32;
    d as f64 * TWIST_WEIGHT
}

/// What a px of twist counts as against a misfit.
const TWIST_WEIGHT: f64 = 0.5;

/// The clip's frames (screen size) as a puppet, its scenes (`scenes`: each one's frames) each
/// over a background of its own without the figure; its pictures within `bytes` (a byte a px)
/// and its grids within `sprites` sprites. None when its frames have no figure.
pub fn puppet(frames: &[&RgbaImage], scenes: &[Scene], sprites: usize, bytes: u64, cancel: &(dyn Fn() -> bool + Sync)) -> Option<Puppet> {
    let n = frames.len();
    let figs: Vec<Figure> = (0..n).into_par_iter().map(|i| figure(frames[i])).collect();
    let (sw, sh) = frames[0].dimensions();
    let screen = frames.first()?.width() as f32 * frames[0].height() as f32;
    // (a figure over most of the screen is no figure: scenery with no plain background behind it)
    let has: Vec<bool> = figs.iter().map(|f| f.area as f32 >= screen * LEAST_FIGURE && f.area as f32 <= screen * MOST_FIGURE).collect();
    if has.iter().filter(|&&h| h).count() * 2 < n {
        return None;
    }
    let bands: Vec<Option<BandFit>> = (0..n).into_par_iter().map(|i| band_fit(frames[i], &figs[i])).collect();
    // (scenes one after another on the same scenery - cut apart where the figure changed - are
    // one background: made from them all, the scenery the figure hides in one is seen in
    // another as it slides by)
    // (a scene's bands: those most of its frames show)
    let scene_band = |fs: &[usize]| -> Option<&BandFit> {
        let mut got: Vec<&BandFit> = fs.iter().filter_map(|&i| bands[i].as_ref()).collect();
        got.sort_by(|a, b| a.th.total_cmp(&b.th));
        let mid = *got.get(got.len() / 2)?;
        let like = got.iter().filter(|b| same_bands(mid, b)).count();
        (like as f32 >= fs.len() as f32 * BAND_MOST).then_some(mid)
    };
    let mut scene_bg = vec![0usize; scenes.len()];
    let mut groups: Vec<Scene> = Vec::new();
    let mut members: Vec<Vec<usize>> = Vec::new();
    for (si, sc) in scenes.iter().enumerate() {
        if sc.frames.is_empty() {
            continue;
        }
        let joins = groups.last().is_some_and(|g: &Scene| {
            let (a, b) = (*g.frames.last().unwrap(), sc.frames[0]);
            let e = scenery_moves(&[frames[a], frames[b]], &[&figs[a], &figs[b]])[1];
            // (bands are the same scenery when they're the same bands, however far they zoomed)
            match (scene_band(&g.frames), scene_band(&sc.frames)) {
                (Some(x), Some(y)) => same_bands(x, y),
                (None, None) => e.1 <= SAME_SCENERY,
                _ => false,
            }
        });
        if joins {
            let g = groups.last_mut().unwrap();
            g.frames.extend_from_slice(&sc.frames);
            g.path.clear();
            members.last_mut().unwrap().push(si);
        } else {
            groups.push(Scene { frames: sc.frames.clone(), size: sc.size, path: sc.path.clone() });
            members.push(vec![si]);
        }
        scene_bg[si] = groups.len() - 1;
    }
    // (each scene's background: as its path had it, or sliding with the scenery behind the
    // figure when that's found to move)
    let made: Vec<(RgbaImage, Vec<(f32, f32, f32, f32)>, f32)> = groups
        .iter()
        .map(|sc| {
            let fr: Vec<&RgbaImage> = sc.frames.iter().map(|&i| frames[i]).collect();
            let fg: Vec<&Figure> = sc.frames.iter().map(|&i| &figs[i]).collect();
            // (bands - stripes - are drawn as such: straight through where the figure hides them,
            // however they zoom and slide)
            // (most of its frames: one caught mid-change isn't, and is placed as the rest are)
            {
                if let Some(b) = scene_band(&sc.frames) {
                    let (plate, path) = banded_background(&fr, &fg, b.th);
                    return (plate, path, b.th);
                }
            }
            // (across a cut away and back too: the scenery went on moving meanwhile)
            let shifts = if fr.len() > 1 { scenery_shifts(&fr, &fg) } else { vec![(0, 0); fr.len()] };
            if shifts.iter().all(|&s| s == (0, 0)) && !sc.path.is_empty() {
                return (plain_background(&fr, &fg, sc.size, &sc.path), sc.path.clone(), 0.0);
            }
            let mut c = (0i32, 0i32);
            let cum: Vec<(i32, i32)> = shifts.iter().map(|s| { c = (c.0 + s.0, c.1 + s.1); c }).collect();
            let (x0, x1) = (cum.iter().map(|c| c.0).min().unwrap(), cum.iter().map(|c| c.0).max().unwrap());
            let (y0, y1) = (cum.iter().map(|c| c.1).min().unwrap(), cum.iter().map(|c| c.1).max().unwrap());
            let size = ((sw as i32 + x1 - x0) as u32, (sh as i32 + y1 - y0) as u32);
            // (frame j's px (x, y) is the background's (x - cum.x + x1, y - cum.y + y1))
            let path: Vec<(f32, f32, f32, f32)> = cum.iter().map(|c| ((c.0 - x1) as f32 + size.0 as f32 * 0.5, (c.1 - y1) as f32 + size.1 as f32 * 0.5, size.0 as f32, size.1 as f32)).collect();
            (plain_background(&fr, &fg, size, &path), path, 0.0)
        })
        .collect();
    let mut backgrounds = Vec::new();
    let mut group_paths = Vec::new();
    let mut turns = Vec::new();
    for (b, p, t) in made {
        backgrounds.push(b);
        group_paths.push(p);
        turns.push(t);
    }
    // (each scene's own part of its group's path)
    let mut paths: Vec<Vec<(f32, f32, f32, f32)>> = scenes.iter().map(|sc| sc.path.clone()).collect();
    for (gi, m) in members.iter().enumerate() {
        let mut j = 0;
        for &si in m {
            let len = scenes[si].frames.len();
            paths[si] = group_paths[gi][j..j + len].to_vec();
            j += len;
        }
    }
    let mut at = vec![(0usize, 0usize); n];
    for (si, sc) in scenes.iter().enumerate() {
        for (j, &i) in sc.frames.iter().enumerate() {
            at[i] = (si, j);
        }
    }
    let bgs: Vec<RgbaImage> = (0..n)
        .into_par_iter()
        .map(|i| {
            let (si, j) = at[i];
            place(&backgrounds[scene_bg[si]], paths[si][j.min(paths[si].len() - 1)], turns[scene_bg[si]], sw, sh)
        })
        .collect();
    let halves: Vec<RgbaImage> = frames.par_iter().map(|f| imageops::resize(*f, f.width() / 2, f.height() / 2, imageops::FilterType::Triangle)).collect();
    // (frames that are a mix of the one before and after - a cross-fade between two drawings -
    // are never a picture: cut into parts they'd show two half faces)
    let mixed: Vec<bool> = (0..n)
        .into_par_iter()
        .map(|i| {
            if i == 0 || i + 1 >= n {
                return false;
            }
            let (a, b, c) = (&halves[i - 1], &halves[i], &halves[i + 1]);
            let (mut apart, mut off, mut to_a, mut to_c, mut cnt) = (0f64, 0f64, 0f64, 0f64, 0f64);
            for y in (0..b.height()).step_by(2) {
                for x in (0..b.width()).step_by(2) {
                    let (pa, pb, pc) = (a.get_pixel(x, y), b.get_pixel(x, y), c.get_pixel(x, y));
                    cnt += 1.0;
                    for k in 0..3 {
                        let (va, vb, vc) = (pa[k] as f64, pb[k] as f64, pc[k] as f64);
                        apart += (va - vc).abs();
                        off += (vb - (va + vc) * 0.5).abs();
                        to_a += (vb - va).abs();
                        to_c += (vb - vc).abs();
                    }
                }
            }
            // (the two around it unlike, it like their mix, and like neither alone)
            // (and the two around it far apart: a drawing swapped, not a small move)
            apart > cnt * 30.0 && off < apart * 0.3 && to_a.min(to_c) > apart * 0.3
        })
        .collect();
    let first = (0..n).filter(|&i| has[i] && !mixed[i]).max_by_key(|&i| figs[i].area)?;
    let pic0 = cut(frames[first], &figs[first]);
    let (cols, rows) = crate::bend::grid_for(pic0.width() as f32, pic0.height() as f32, sprites);
    // (each picture: where it came from, the picture, it ready to bend)
    let mut keys: Vec<(usize, RgbaImage, Bendable)> = Vec::new();
    let add = |keys: &mut Vec<(usize, RgbaImage, Bendable)>, f: usize| {
        let p = cut(frames[f], &figs[f]);
        let b = Bendable::new(&p, cols, rows);
        keys.push((f, p, b));
    };
    add(&mut keys, first);
    // every frame bent from picture k: from the frame it came from outward, each frame starting
    // from its neighbour's grid, or from the picture moved to the frame's figure when that's
    // closer
    let fit_all = |k: usize, keys: &[(usize, RgbaImage, Bendable)]| -> Vec<Option<(Vec<Pt>, f64)>> {
        let (kf, ref pic, ref b) = keys[k];
        let (bx0, by0) = (figs[kf].bx.0 as f32, figs[kf].bx.1 as f32);
        let home = b.flat(bx0 + pic.width() as f32 * 0.5, by0 + pic.height() as f32 * 0.5, pic.width() as f32, pic.height() as f32);
        let moved = |f: usize| -> Vec<Pt> {
            let (dx, dy) = (figs[f].centre.0 - figs[kf].centre.0, figs[f].centre.1 - figs[kf].centre.1);
            home.iter().map(|p| (p.0 + dx, p.1 + dy)).collect()
        };
        let mut out: Vec<Option<(Vec<Pt>, f64)>> = vec![None; n];
        out[kf] = Some((home.clone(), misfit(b, &home, frames[kf], &bgs[kf], &figs[kf])));
        // (the two directions side by side)
        let side = |dir: i64| -> Vec<(usize, Vec<Pt>, f64)> {
            let mut got = Vec::new();
            let mut prev = home.clone();
            let mut f = kf as i64 + dir;
            while f >= 0 && (f as usize) < n {
                let fu = f as usize;
                f += dir;
                if !has[fu] || cancel() {
                    continue;
                }
                let a = b.fit(&halves[fu], frames[fu], &prev);
                let ea = misfit(b, &a, frames[fu], &bgs[fu], &figs[fu]) + twist(&home, &a);
                let (g, e) = if ea > GOOD_ENOUGH * 2.0 {
                    let m = b.fit(&halves[fu], frames[fu], &moved(fu));
                    let em = misfit(b, &m, frames[fu], &bgs[fu], &figs[fu]) + twist(&home, &m);
                    if em < ea { (m, em) } else { (a, ea) }
                } else {
                    (a, ea)
                };
                prev = g.clone();
                got.push((fu, g, e));
            }
            got
        };
        let (l, r) = rayon::join(|| side(-1), || side(1));
        for (f, g, e) in l.into_iter().chain(r) {
            out[f] = Some((g, e));
        }
        out
    };
    let mut best: Vec<Option<(usize, Vec<Pt>, f64)>> = fit_all(0, &keys).into_iter().map(|o| o.map(|(g, e)| (0usize, g, e))).collect();
    let mut used = (keys[0].1.width() * keys[0].1.height()) as u64;
    loop {
        if cancel() {
            return None;
        }
        let worst = (0..n).filter(|&i| has[i] && !mixed[i]).max_by(|&a, &b| {
            let ea = best[a].as_ref().map_or(f64::MAX, |x| x.2);
            let eb = best[b].as_ref().map_or(f64::MAX, |x| x.2);
            ea.total_cmp(&eb)
        });
        let Some(worst) = worst else { break };
        let we = best[worst].as_ref().map_or(f64::MAX, |x| x.2);
        if we <= GOOD_ENOUGH {
            break;
        }
        let f = &figs[worst];
        let cost = ((f.bx.2 - f.bx.0) * (f.bx.3 - f.bx.1)) as u64;
        if used + cost > bytes || keys.len() >= MOST_PICTURES {
            break;
        }
        let before: f64 = best.iter().flatten().map(|x| x.2).sum();
        add(&mut keys, worst);
        let k = keys.len() - 1;
        let mine = fit_all(k, &keys);
        let mut after = best.clone();
        for (i, m) in mine.into_iter().enumerate() {
            if let Some((g, e)) = m {
                if after[i].as_ref().is_none_or(|x| e < x.2) {
                    after[i] = Some((k, g, e));
                }
            }
        }
        let now: f64 = after.iter().flatten().map(|x| x.2).sum();
        // (a frame still far off gets its picture even when the clip as a whole hardly gains: a
        // few frames showing the wrong drawing are what's seen)
        let fixed = after[worst].as_ref().is_some_and(|x| x.2 < we * 0.7);
        if now > before * (1.0 - LEAST_GAIN) && !(we > FAR_OFF && fixed) {
            keys.pop();
            break;
        }
        best = after;
        used += cost;
    }
    // (pictures no frame ended up showing left out)
    let mut to = vec![usize::MAX; keys.len()];
    let mut pictures = Vec::new();
    for (k, (_, p, _)) in keys.into_iter().enumerate() {
        if best.iter().flatten().any(|x| x.0 == k) {
            to[k] = pictures.len();
            pictures.push(p);
        }
    }
    let frames_out = best.into_iter().map(|o| o.map(|(k, g, _)| (to[k], g))).collect();
    Some(Puppet { cols, rows, pictures, frames: frames_out, backgrounds, paths, scene_bg, turns })
}

/// A puppet taken apart into parts that move each as a whole (a 2D rig): its pictures' pixels
/// grouped by how they move from frame to frame (the head, each lock of hair, an arm, a fist,
/// the body), each group a picture of its own, and for each frame where each part is: no bending,
/// so the figure never changes shape.
pub struct Rig {
    /// each part: its picture (a little past its edges so no gap opens where it joins another)
    /// and the puppet picture it was cut from
    pub parts: Vec<(RgbaImage, usize)>,
    /// for each frame, each part it shows (back to front): part, centre x, y, size (1 its
    /// own), clockwise turn
    pub frames: Vec<Vec<(usize, f32, f32, f32, f32)>>,
    /// each part's centre in the puppet picture it was cut from
    pub centres: Vec<Pt>,
    /// for each puppet picture, each point of its grid (`Puppet::cols` x `rows`, row by row):
    /// the parts that move it and how much (a skin: points inside a part go with it, points
    /// where two meet go part with each, so the picture bends there instead of coming apart)
    pub skin: Vec<Vec<Vec<(usize, f32)>>>,
}

/// Two frames are on the same scenery when, moved to fit, it's no further apart than this
/// (mean colour difference, the three channels added, where neither has its figure).
const SAME_SCENERY: f32 = 12.0;
/// A background is bands when this share of its px are their line's colour...
const BAND_AGREE: f32 = 0.8;
/// ...this near (the three channels added).
const BAND_NEAR: f32 = 36.0;
/// Bands at angles this close (radians) are the same bands.
const BAND_TURN: f32 = 0.026;
/// A scene's background is bands when this share of its frames show them.
const BAND_MOST: f32 = 0.8;

/// How far (px, in the picture) a part's pull reaches past where it ends: where two parts meet,
/// the picture bends over about this much.
const SKIN_REACH: f32 = 14.0;

/// The most parts one picture is taken into.
const MOST_PARTS: usize = 8;
/// Parts are added while the moves they leave out shrink by this much (a share)...
const PART_GAIN: f64 = 0.05;
/// A frame counts at most this far off (px): one where the bending went wrong mustn't decide.
const PART_CAP: f32 = 30.0;
/// Parts reach this far past where they meet (px), so no gap opens at a join.
const JOIN: i64 = 6;
/// ...and while they're further off than this (px, the mean).
const PART_CLOSE: f64 = 1.0;

/// A move that keeps shape: turned by `a` (clockwise, y down), sized by `s`, then moved by (tx, ty).
#[derive(Clone, Copy, Debug)]
struct Sim {
    a: f32,
    s: f32,
    tx: f32,
    ty: f32,
}

impl Sim {
    fn apply(&self, p: Pt) -> Pt {
        let (sn, cs) = self.a.sin_cos();
        (self.s * (cs * p.0 - sn * p.1) + self.tx, self.s * (sn * p.0 + cs * p.1) + self.ty)
    }

    /// The one that takes `from` closest to `to` (least squares).
    fn fit(from: &[Pt], to: &[Pt]) -> Sim {
        let n = from.len().max(1) as f32;
        let (fx, fy) = from.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        let (gx, gy) = to.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        let (fx, fy, gx, gy) = (fx / n, fy / n, gx / n, gy / n);
        let (mut a, mut b, mut d) = (0f32, 0f32, 0f32);
        for (p, q) in from.iter().zip(to) {
            let (px, py, qx, qy) = (p.0 - fx, p.1 - fy, q.0 - gx, q.1 - gy);
            a += px * qx + py * qy;
            b += px * qy - py * qx;
            d += px * px + py * py;
        }
        let ang = b.atan2(a);
        let s = if d > 1e-6 { (a * a + b * b).sqrt() / d } else { 1.0 };
        let (sn, cs) = ang.sin_cos();
        Sim { a: ang, s, tx: gx - s * (cs * fx - sn * fy), ty: gy - s * (sn * fx + cs * fy) }
    }
}

/// Where px p of a picture `size` big goes when the picture is bent through grid `g`.
fn through(p: Pt, size: (u32, u32), cols: usize, rows: usize, g: &[Pt]) -> Pt {
    let (vs, ws) = crate::bend::corners(cols, rows, p.0 / size.0 as f32 * cols as f32, p.1 / size.1 as f32 * rows as f32);
    let mut o = (0.0, 0.0);
    for k in 0..3 {
        o.0 += g[vs[k]].0 * ws[k];
        o.1 += g[vs[k]].1 * ws[k];
    }
    o
}

/// The puppet taken apart into rigid parts (see `Rig`), from how its grids move each picture.
pub fn rig(p: &Puppet) -> Rig {
    let mut parts: Vec<(RgbaImage, usize)> = Vec::new();
    let mut centres: Vec<Pt> = Vec::new();
    let mut skin: Vec<Vec<Vec<(usize, f32)>>> = vec![Vec::new(); p.pictures.len()];
    let mut frames: Vec<Vec<(usize, f32, f32, f32, f32)>> = vec![Vec::new(); p.frames.len()];
    for (k, pic) in p.pictures.iter().enumerate() {
        let mine: Vec<usize> = (0..p.frames.len()).filter(|&f| p.frames[f].as_ref().is_some_and(|x| x.0 == k)).collect();
        if mine.is_empty() {
            continue;
        }
        let size = pic.dimensions();
        // (its px every 4, and where each frame's grid takes them)
        let mut pts: Vec<Pt> = Vec::new();
        for y in (0..size.1).step_by(4) {
            for x in (0..size.0).step_by(4) {
                if pic.get_pixel(x, y)[3] >= 128 {
                    pts.push((x as f32 + 0.5, y as f32 + 0.5));
                }
            }
        }
        if pts.len() < 32 {
            continue;
        }
        let goes: Vec<Vec<Pt>> = mine.iter().map(|&f| {
            let g = &p.frames[f].as_ref().unwrap().1;
            pts.iter().map(|&q| through(q, size, p.cols, p.rows, g)).collect()
        }).collect();
        // groups: start as one; each round the worst-fitting px start a new group, then px go to
        // the group whose moves fit them best and each group's moves are fitted again
        let fit_group = |label: &[usize], gi: usize| -> Vec<Sim> {
            let idx: Vec<usize> = (0..pts.len()).filter(|&i| label[i] == gi).collect();
            let from: Vec<Pt> = idx.iter().map(|&i| pts[i]).collect();
            goes.iter().map(|to| {
                let to: Vec<Pt> = idx.iter().map(|&i| to[i]).collect();
                Sim::fit(&from, &to)
            }).collect()
        };
        let off = |sims: &[Sim], i: usize| -> f64 {
            sims.iter().zip(&goes).map(|(s, to)| {
                let q = s.apply(pts[i]);
                ((q.0 - to[i].0).powi(2) + (q.1 - to[i].1).powi(2)).sqrt().min(PART_CAP) as f64
            }).sum::<f64>() / goes.len() as f64
        };
        let mut label = vec![0usize; pts.len()];
        let mut groups = vec![fit_group(&label, 0)];
        let mean_off = |label: &[usize], groups: &[Vec<Sim>]| (0..pts.len()).map(|i| off(&groups[label[i]], i)).sum::<f64>() / pts.len() as f64;
        let mut err = mean_off(&label, &groups);
        while groups.len() < MOST_PARTS && err > PART_CLOSE {
            let (mut l2, mut g2) = (label.clone(), groups.clone());
            // (the worst px seed a new group: the worst tenth that sit near the very worst)
            let offs: Vec<f64> = (0..pts.len()).map(|i| off(&g2[l2[i]], i)).collect();
            let worst = (0..pts.len()).max_by(|&a, &b| offs[a].total_cmp(&offs[b])).unwrap();
            let mut order: Vec<usize> = (0..pts.len()).collect();
            order.sort_by(|&a, &b| offs[b].total_cmp(&offs[a]));
            let cut = offs[order[pts.len() / 10]];
            let reach = (size.0.max(size.1) as f32) * 0.25;
            let ng = g2.len();
            for i in 0..pts.len() {
                let d = (pts[i].0 - pts[worst].0).hypot(pts[i].1 - pts[worst].1);
                if offs[i] >= cut && d < reach {
                    l2[i] = ng;
                }
            }
            g2.push(fit_group(&l2, ng));
            for _ in 0..6 {
                for i in 0..pts.len() {
                    l2[i] = (0..g2.len()).min_by(|&a, &b| off(&g2[a], i).total_cmp(&off(&g2[b], i))).unwrap();
                }
                // (one px's neighbours mostly in another group: it goes with them)
                let gw = size.0.div_ceil(4) as i64;
                let at: std::collections::HashMap<(i64, i64), usize> = pts.iter().enumerate().map(|(i, q)| (((q.0 / 4.0) as i64, (q.1 / 4.0) as i64), i)).collect();
                let l3 = l2.clone();
                for (i, q) in pts.iter().enumerate() {
                    let (cx, cy) = ((q.0 / 4.0) as i64, (q.1 / 4.0) as i64);
                    let mut votes = vec![0u32; g2.len()];
                    for dy in -2..=2 {
                        for dx in -2..=2 {
                            if let Some(&j) = at.get(&(cx + dx, cy + dy)) {
                                votes[l3[j]] += 1;
                            }
                        }
                    }
                    let top = (0..g2.len()).max_by_key(|&g| votes[g]).unwrap();
                    if votes[top] > votes[l3[i]] * 2 {
                        l2[i] = top;
                    }
                }
                let _ = gw;
                for gi in 0..g2.len() {
                    if l2.iter().any(|&l| l == gi) {
                        g2[gi] = fit_group(&l2, gi);
                    }
                }
            }
            let e2 = mean_off(&l2, &g2);
            if e2 > err * (1.0 - PART_GAIN) {
                break;
            }
            label = l2;
            groups = g2;
            err = e2;
        }
        // every px of the picture: the group of the nearest sampled px (each picture's own)
        let at: std::collections::HashMap<(u32, u32), usize> = pts.iter().enumerate().map(|(i, q)| (((q.0 / 4.0) as u32, (q.1 / 4.0) as u32), label[i])).collect();
        let group_of = |x: u32, y: u32| -> Option<usize> {
            let (cx, cy) = (x / 4, y / 4);
            for r in 0..4i64 {
                for dy in -r..=r {
                    for dx in -r..=r {
                        let (nx, ny) = (cx as i64 + dx, cy as i64 + dy);
                        if nx >= 0 && ny >= 0 {
                            if let Some(&g) = at.get(&(nx as u32, ny as u32)) {
                                return Some(g);
                            }
                        }
                    }
                }
            }
            None
        };
        let lab: Vec<Option<usize>> = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))).map(|(x, y)| if pic.get_pixel(x, y)[3] > 0 { group_of(x, y) } else { None }).collect();
        // (cut lines smoothed: each px goes with most of its neighbours, not the 4-px steps)
        let (w0, h0) = size;
        let lab: Vec<Option<usize>> = (0..h0 as i64)
            .into_par_iter()
            .flat_map_iter(|y| {
                let lab = &lab;
                (0..w0 as i64).map(move |x| {
                    let me = lab[(y * w0 as i64 + x) as usize]?;
                    let mut votes = [0u32; MOST_PARTS];
                    for dy in -3..=3i64 {
                        for dx in -3..=3i64 {
                            let (nx, ny) = (x + dx, y + dy);
                            if nx >= 0 && ny >= 0 && nx < w0 as i64 && ny < h0 as i64 {
                                if let Some(g) = lab[(ny * w0 as i64 + nx) as usize] {
                                    votes[g] += 1;
                                }
                            }
                        }
                    }
                    let top = (0..MOST_PARTS).max_by_key(|&g| votes[g]).unwrap();
                    Some(if votes[top] > votes[me] { top } else { me })
                })
            })
            .collect();
        // (parts back to front: the biggest first)
        let mut ids: Vec<usize> = (0..groups.len()).filter(|&g| lab.iter().any(|&l| l == Some(g))).collect();
        ids.sort_by_key(|&g| std::cmp::Reverse(lab.iter().filter(|&&l| l == Some(g)).count()));
        let mut part_of: Vec<(usize, usize)> = Vec::new();
        for &g in &ids {
            // (its px and a few px past where it meets another part, so joins stay covered)
            let (w, h) = size;
            let mine_px = |x: u32, y: u32| lab[(y * w + x) as usize] == Some(g);
            let near = |x: u32, y: u32| -> bool {
                for dy in -JOIN..=JOIN {
                    for dx in -JOIN..=JOIN {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        if nx >= 0 && ny >= 0 && (nx as u32) < w && (ny as u32) < h && mine_px(nx as u32, ny as u32) {
                            return true;
                        }
                    }
                }
                false
            };
            let img = RgbaImage::from_fn(w, h, |x, y| {
                let q = *pic.get_pixel(x, y);
                if q[3] > 0 && (mine_px(x, y) || near(x, y)) { q } else { Rgba([0, 0, 0, 0]) }
            });
            // (cropped to what it shows)
            let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
            for (x, y, q) in img.enumerate_pixels() {
                if q[3] > 0 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
            if x1 <= x0 {
                continue;
            }
            let crop = imageops::crop_imm(&img, x0, y0, x1 - x0, y1 - y0).to_image();
            let centre = (x0 as f32 + (x1 - x0) as f32 * 0.5, y0 as f32 + (y1 - y0) as f32 * 0.5);
            let pi = parts.len();
            parts.push((crop, k));
            centres.push(centre);
            part_of.push((g, pi));
            for (fi, &f) in mine.iter().enumerate() {
                let s = groups[g][fi];
                let c = s.apply(centre);
                frames[f].push((pi, c.0, c.1, s.s, s.a));
            }
        }
        // (the skin: each grid point's pull from each part, by how far the part is from it)
        let (w, h) = size;
        let pxs: Vec<Vec<Pt>> = part_of
            .iter()
            .map(|&(g, _)| {
                let mut v = Vec::new();
                for y in (0..h).step_by(3) {
                    for x in (0..w).step_by(3) {
                        if lab[(y * w + x) as usize] == Some(g) {
                            v.push((x as f32, y as f32));
                        }
                    }
                }
                v
            })
            .collect();
        let points: Vec<Vec<(usize, f32)>> = (0..=p.rows)
            .flat_map(|r| (0..=p.cols).map(move |c| (c, r)))
            .collect::<Vec<_>>()
            .par_iter()
            .map(|&(c, r)| {
                let v = (c as f32 * w as f32 / p.cols as f32, r as f32 * h as f32 / p.rows as f32);
                let d: Vec<f32> = pxs.iter().map(|ps| ps.iter().map(|q| (q.0 - v.0).hypot(q.1 - v.1)).fold(f32::MAX, f32::min)).collect();
                let near = d.iter().copied().fold(f32::MAX, f32::min);
                let ws: Vec<(usize, f32)> = part_of
                    .iter()
                    .zip(&d)
                    .map(|(&(_, pi), &dg)| (pi, (-((dg - near) / SKIN_REACH).powi(2)).exp()))
                    .filter(|&(_, wt)| wt > 0.01)
                    .collect();
                let sum: f32 = ws.iter().map(|x| x.1).sum();
                ws.into_iter().map(|(pi, wt)| (pi, wt / sum)).collect()
            })
            .collect();
        skin[k] = points;
    }
    Rig { parts, frames, centres, skin }
}

/// The puppet's grids made from its rig: each picture whole, each grid point moved by the parts
/// it belongs to (rigid inside a part, blended where parts meet), so the figure keeps its shape
/// and shows no joins. Frames whose picture has no skin keep their own grid.
pub fn skinned(rig: &Rig, p: &Puppet) -> Vec<Option<(usize, Vec<Pt>)>> {
    p.frames
        .iter()
        .enumerate()
        .map(|(f, fr)| {
            let (k, g) = fr.as_ref()?;
            let sk = &rig.skin[*k];
            if sk.is_empty() || rig.frames[f].is_empty() {
                return Some((*k, g.clone()));
            }
            let (w, h) = p.pictures[*k].dimensions();
            let place: std::collections::HashMap<usize, (f32, f32, f32, f32)> = rig.frames[f].iter().map(|&(pi, x, y, s, a)| (pi, (x, y, s, a))).collect();
            let mut out = Vec::with_capacity(sk.len());
            for (vi, ws) in sk.iter().enumerate() {
                let (c, r) = (vi % (p.cols + 1), vi / (p.cols + 1));
                let v = (c as f32 * w as f32 / p.cols as f32, r as f32 * h as f32 / p.rows as f32);
                let (mut sx, mut sy, mut sw) = (0f32, 0f32, 0f32);
                for &(pi, wt) in ws {
                    let Some(&(x, y, s, a)) = place.get(&pi) else { continue };
                    let (lx, ly) = (v.0 - rig.centres[pi].0, v.1 - rig.centres[pi].1);
                    let (sn, cs) = a.sin_cos();
                    sx += wt * (s * (cs * lx - sn * ly) + x);
                    sy += wt * (s * (sn * lx + cs * ly) + y);
                    sw += wt;
                }
                out.push(if sw > 0.0 { (sx / sw, sy / sw) } else { g[vi] });
            }
            Some((*k, out))
        })
        .collect()
}

/// The rig's parts each bent a little where they're placed (a lock of hair curving as it
/// swings), through one tile's grid (`vtl::TILE`): for each frame, each of its parts' grid (as
/// `Rig::frames` lists them), fitted to the frame from where the part is placed whole.
pub fn bend_rig(rig: &Rig, frames: &[&RgbaImage]) -> Vec<Vec<Vec<Pt>>> {
    let (cols, rows) = crate::vtl::TILE;
    let bends: Vec<Bendable> = rig.parts.par_iter().map(|(p, _)| Bendable::new(p, cols, rows)).collect();
    (0..frames.len())
        .into_par_iter()
        .map(|f| {
            if rig.frames[f].is_empty() {
                return Vec::new();
            }
            let half = imageops::resize(frames[f], frames[f].width() / 2, frames[f].height() / 2, imageops::FilterType::Triangle);
            rig.frames[f]
                .iter()
                .map(|&(pi, cx, cy, s, a)| {
                    let (w, h) = rig.parts[pi].0.dimensions();
                    let (sn, cs) = a.sin_cos();
                    let start: Vec<Pt> = (0..=rows)
                        .flat_map(|r| (0..=cols).map(move |c| (c, r)))
                        .map(|(c, r)| {
                            let (qx, qy) = (c as f32 * w as f32 / cols as f32 - w as f32 * 0.5, r as f32 * h as f32 / rows as f32 - h as f32 * 0.5);
                            (cx + s * (cs * qx - sn * qy), cy + s * (sn * qx + cs * qy))
                        })
                        .collect();
                    bends[pi].fit(&half, frames[f], &start)
                })
                .collect()
        })
        .collect()
}

/// Each rig part lined up with the frame itself (from where the bent grids put it), still only
/// moved, turned and sized as a whole: a corner-only grid fitted, then the nearest such move.
pub fn settle_rig(rig: &mut Rig, frames: &[&RgbaImage]) {
    let bends: Vec<Bendable> = rig.parts.par_iter().map(|(p, _)| Bendable::new(p, 1, 1)).collect();
    let parts = &rig.parts;
    rig.frames.par_iter_mut().enumerate().for_each(|(f, list)| {
        if list.is_empty() {
            return;
        }
        let half = imageops::resize(frames[f], frames[f].width() / 2, frames[f].height() / 2, imageops::FilterType::Triangle);
        for e in list.iter_mut() {
            let (pi, cx, cy, s, a) = *e;
            let (w, h) = parts[pi].0.dimensions();
            let (hw, hh) = (w as f32 * 0.5, h as f32 * 0.5);
            let local = [(-hw, -hh), (hw, -hh), (-hw, hh), (hw, hh)];
            let place = Sim { a, s, tx: cx, ty: cy };
            let start: Vec<Pt> = local.iter().map(|&q| place.apply(q)).collect();
            let got = bends[pi].fit(&half, frames[f], &start);
            let m = Sim::fit(&local, &got);
            // (a part doesn't grow or shrink much, nor jump: a fit that wandered keeps the start)
            if (m.s / s - 1.0).abs() < 0.15 && (m.tx - cx).hypot(m.ty - cy) < hw.max(hh) * 0.5 {
                *e = (pi, m.tx, m.ty, m.s, m.a);
            }
        }
    });
}

