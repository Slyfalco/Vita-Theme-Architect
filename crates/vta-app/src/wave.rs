//! The Vita's animated home-screen background wave (theme.xml `m_waveType`),
//! drawn procedurally for the simulator. It shows through transparent parts of
//! the wallpapers. Each wave type is a palette — five colours from the top of
//! the screen to the bottom, the colour of the bright wave sheet, and where that
//! sheet sits — measured from screenshots of the console's waves 0-30; the
//! motion is drawn here (slow drifting light sheets), not copied.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Render size; the simulator scales it up (the wave is soft, so this is plenty).
pub const W: u32 = 192;
pub const H: u32 = 109;

/// How lively the sheets move (measured against the console's wave).
const SPEED: f32 = 5.5;

/// Rows (fractions of the height) where the five palette colours sit.
const STOPS: [f32; 5] = [0.03, 0.25, 0.5, 0.72, 0.97];

/// (top..bottom colours, sheet colour, sheet height) per wave type 0-30, fitted
/// to the console's own wave pictures (Scrxtchy's PSVita m_waveType gallery)
/// by rendering each with this module and minimising the difference.
const PALETTES: [([u32; 5], u32, f32); 31] = [
    // (type 0 from 30 s of console footage: the bright band comes from the
    // swelling light, over a deeper blue)
    ([0x0a1b85, 0x1937ad, 0x195bf8, 0x5a9ef6, 0x509ef2], 0xd6ffff, 0.83),
    ([0xb5c5e1, 0xa1b0e0, 0x8f9fe1, 0xcfe2ff, 0xc8d2f7], 0xfcffff, 0.82),
    ([0xff6049, 0xff4835, 0xff3a2a, 0xffc2c3, 0xfe5337], 0xffe0e5, 0.78),
    ([0xc62222, 0xb5162a, 0xb70b33, 0xfd344a, 0xd30e3f], 0xff5d60, 0.82),
    ([0x002e53, 0x005479, 0x07b0df, 0x3ee4ff, 0x15abe2], 0x4ff0ff, 0.84),
    ([0x410822, 0x4b0f25, 0x60142f, 0x7b143a, 0x54142e], 0x961547, 0.62),
    ([0x1b84fa, 0x354cf0, 0x2b28fa, 0x96baff, 0x429afe], 0xeeffff, 0.80),
    ([0xc6d5e5, 0x7fa7d2, 0x5d97c7, 0xa5d0eb, 0xacc6dc], 0xcef1ff, 0.74),
    ([0x030f26, 0x06183c, 0x072050, 0x072051, 0x071e4b], 0x0c3382, 1.00),
    ([0xde2543, 0xea425d, 0xfa9bae, 0xfff9fd, 0xf1789a], 0xfffeff, 0.82),
    ([0xdfb600, 0xd6ab02, 0xf1e543, 0xffbe27, 0xf49f13], 0xfcf965, 0.60),
    ([0x000000, 0x000000, 0x000000, 0x000000, 0x000000], 0x000000, 0.50),
    ([0x191e3d, 0x2f408b, 0xd3eaff, 0x506ac8, 0x283e92], 0xedfeff, 0.54),
    ([0x000000, 0x060927, 0x1d2d75, 0x152067, 0x06092b], 0x4776c5, 0.42),
    ([0xf7f2ce, 0xe6d560, 0xea9231, 0xfe7b46, 0xae1329], 0xf9f6dc, 0.88),
    ([0xfbc7b6, 0xf4a292, 0xf08275, 0xffe2e1, 0xfca892], 0xfff8f8, 0.80),
    ([0x158175, 0x228c67, 0x9bebca, 0x61b495, 0x319069], 0xd5fffa, 0.60),
    ([0x0091c1, 0x019fce, 0x55ffff, 0x16daff, 0x05b1fc], 0x61ffff, 0.50),
    ([0x130a37, 0x2c0741, 0x4b025a, 0x7a029c, 0x420764], 0x8a12b1, 0.86),
    ([0xd0bdb6, 0xb8a19b, 0xac8b8a, 0xd6b9b6, 0xdebec1], 0xffdfd2, 0.82),
    ([0x3e2e21, 0x403427, 0x3e352e, 0x62473b, 0x41362e], 0x845e4e, 0.70),
    ([0x3f0251, 0x7a16a6, 0xb12ee0, 0xff38fb, 0xd835f8], 0xff3fff, 0.80),
    ([0xd74464, 0xd6224d, 0xff6898, 0xff6b95, 0xff1e40], 0xffcac5, 0.64),
    ([0xd9dfe6, 0xc3c6cc, 0xb2b3b9, 0xccced7, 0xc3c5ce], 0xfbfdff, 0.74),
    ([0xd39fd4, 0xc9a4e7, 0xedc4fe, 0xffe2ff, 0xcda8fe], 0xfff2ff, 0.84),
    ([0x98cc11, 0x5ea810, 0x6aad14, 0x85ce1e, 0x52a812], 0xfeff38, 0.64),
    ([0x01acd4, 0x14a1c8, 0x49c8f1, 0x7bdaff, 0x4cc4ef], 0x99efff, 0.84),
    ([0xdad904, 0xced20b, 0xdce24b, 0xf7faae, 0xd0db54], 0xffffd1, 0.80),
    ([0x3b4625, 0x4a593b, 0x667a5e, 0xadaf9c, 0x647b61], 0xd5d8cb, 0.76),
    ([0x628e8e, 0x719b9e, 0xa3cac8, 0xd0edea, 0x6fbeb9], 0xeaffff, 0.78),
    ([0x505360, 0x495063, 0x7a838f, 0xb6bfc2, 0x798995], 0xe7f1ec, 0.88),
];

/// (slant, sheet thickness, sheet strength) per wave type, fitted the same way.
const SHAPES: [(f32, f32, f32); 31] = [
    (0.0, 1.0, 1.0),
    (-0.00, 0.6, 0.50),
    (0.25, 0.6, 0.50),
    (-0.20, 1.3, 0.50),
    (0.20, 1.7, 1.30),
    (0.15, 1.7, 0.75),
    (-0.10, 1.0, 1.30),
    (0.05, 1.7, 0.50),
    (-0.00, 0.6, 0.50),
    (0.05, 1.3, 0.50),
    (-0.15, 0.6, 0.75),
    (0.0, 1.0, 1.0),
    (0.10, 0.6, 0.50),
    (-0.25, 0.6, 0.50),
    (0.05, 0.6, 0.50),
    (0.20, 1.0, 0.75),
    (-0.20, 0.8, 0.75),
    (-0.25, 0.6, 0.50),
    (0.05, 1.3, 1.30),
    (0.25, 2.2, 1.00),
    (0.25, 1.7, 0.50),
    (-0.05, 0.8, 0.75),
    (0.10, 1.3, 1.30),
    (0.20, 1.7, 0.75),
    (0.25, 2.2, 0.50),
    (0.15, 0.8, 1.30),
    (0.20, 2.2, 0.75),
    (0.05, 1.7, 0.50),
    (-0.00, 2.2, 1.00),
    (-0.25, 1.7, 0.50),
    (0.05, 1.0, 1.00),
];

/// A wave type's colours as floats.
#[derive(Clone, Copy)]
struct Palette {
    stops: [[f32; 3]; 5],
    glow: [f32; 3],
    glow_y: f32,
}

fn rgb(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32]
}

fn palette(kind: i32) -> Palette {
    let (stops, glow, glow_y) = PALETTES[kind.clamp(0, 30) as usize];
    Palette { stops: stops.map(rgb), glow: rgb(glow), glow_y }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn mix(a: Palette, b: Palette, t: f32) -> Palette {
    Palette {
        stops: std::array::from_fn(|i| lerp3(a.stops[i], b.stops[i], t)),
        glow: lerp3(a.glow, b.glow, t),
        glow_y: a.glow_y + (b.glow_y - a.glow_y) * t,
    }
}

/// The sheet shapes of a wave type: (offset from the glow line, thickness,
/// strength, x frequency, speed, phase) for three sheets. Varied per type from a
/// fixed seed, around the base look.
fn sheets(kind: i32) -> [(f32, f32, f32, f32, f32, f32); 3] {
    const BASE: [(f32, f32, f32, f32, f32, f32); 3] = [
        (0.0, 0.055, 0.85, 0.9, 0.21, 0.0),
        (-0.07, 0.09, 0.35, 0.6, -0.13, 1.7),
        (0.06, 0.12, 0.30, 1.3, 0.09, 4.1),
    ];
    let mut seed = (kind.clamp(0, 31) as u32 + 1).wrapping_mul(2_654_435_761);
    let mut r = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 10_000) as f32 / 10_000.0 * 2.0 - 1.0
    };
    // Each type's fitted thickness and strength (SHAPES) on top.
    let (_, tk, sk) = SHAPES[kind.clamp(0, 30) as usize];
    BASE.map(|(o, th, st, fq, sp, ph)| {
        (o + 0.03 * r(), th * (1.0 + 0.35 * r()) * tk, st * (1.0 + 0.2 * r()) * sk, fq * (1.0 + 0.45 * r()), sp * (1.0 + 0.4 * r()), ph + 3.0 * r())
    })
}

/// How steeply a wave type's sheets rise to the right (fitted, SHAPES).
fn slant_of(kind: i32) -> f32 {
    match kind.clamp(0, 30) {
        0 => 0.02, // (wave 0 kept as tuned against console footage)
        k => SHAPES[k as usize].0,
    }
}

/// The one wave that doesn't move (the gallery's wave 8; a console screenshot
/// for its colours): the middle goes from navy at the top to a brighter blue
/// near the bottom, falling off to black towards both sides.
const STILL_WAVE: i32 = 8;

/// The still wave at (u, v).
fn wave7(u: f32, v: f32) -> [f32; 3] {
    const ROWS: [(f32, u32); 5] = [(0.0, 0x071d48), (0.45, 0x09255b), (0.7, 0x0c3078), (0.9, 0x1044a8), (1.0, 0x0c3689)];
    let i = ROWS.iter().rposition(|(s, _)| v >= *s).unwrap_or(0).min(ROWS.len() - 2);
    let (s0, c0) = ROWS[i];
    let (s1, c1) = ROWS[i + 1];
    let centre = lerp3(rgb(c0), rgb(c1), ((v - s0) / (s1 - s0)).clamp(0.0, 1.0));
    let side = (-((u - 0.5) / 0.165).powi(2)).exp();
    lerp3([0.0, 1.0, 3.0], centre, side)
}

/// Vertical gradient of a palette at `v`.
fn base_at(p: &Palette, v: f32) -> [f32; 3] {
    let seg = STOPS.iter().rposition(|s| v >= *s).unwrap_or(0).min(3);
    let span = STOPS[seg + 1] - STOPS[seg];
    let k = ((v - STOPS[seg]) / span).clamp(0.0, 1.0);
    lerp3(p.stops[seg], p.stops[seg + 1], k * k * (3.0 - 2.0 * k))
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// One frame of the wave at `secs`, morphing from wave `from` to `to` by `fade`
/// (0..1). A change is a morph, not a cross-fade: the new colours wash in from
/// the bottom up along a rippling edge; the light sheets surge and ripple while
/// they travel to their new height, slant and thickness; into the still wave
/// the dark closes in from the sides (out of it, it opens from the middle).
pub fn frame(from: i32, to: i32, fade: f32, secs: f32) -> Image {
    let f = fade.clamp(0.0, 1.0);
    let fe = smooth(f);
    let (pa, pb) = (palette(from), palette(to));
    let p = mix(pa, pb, fe);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(W, H);
    let px = buf.make_mut_slice();
    // Three soft light sheets drifting at different speeds. Each wave type has
    // its own sheet shapes (not just colours); during a change they morph from
    // one type's shapes into the next.
    let (sa, sb) = (sheets(from), sheets(to));
    let lerp = |a: f32, b: f32| a + (b - a) * fe;
    // How hard the sheets churn: none at rest, most in the middle of a change.
    let surge = (std::f32::consts::PI * f).sin();
    let changing = from != to && f > 0.0 && f < 1.0;
    let shapes: [(f32, f32, f32, f32, f32, f32); 3] = std::array::from_fn(|i| {
        let (a, b) = (sa[i], sb[i]);
        (lerp(a.0, b.0), lerp(a.1, b.1), lerp(a.2, b.2), lerp(a.3, b.3), lerp(a.4, b.4), lerp(a.5, b.5))
    });
    let slant = lerp(slant_of(from), slant_of(to));
    let tau = std::f32::consts::TAU;
    // The edge the new colours wash in along (bottom to top), rippling.
    let front = f * 1.6 - 0.3;
    // Into the still wave the sheets gather into its glow at the bottom middle
    // (out of it they spread out of it again): how far they are drawn in.
    let pull = if to == STILL_WAVE && from != STILL_WAVE {
        fe
    } else if from == STILL_WAVE && to != STILL_WAVE {
        1.0 - fe
    } else {
        0.0
    };
    // Radius of the still wave's edge around its glow (bottom middle): closing
    // in from the far corners when entering it, opening outwards when leaving.
    let still_edge = if to == STILL_WAVE { 1.75 - 2.2 * f } else { -0.45 + 2.2 * f };
    for y in 0..H {
        let v = y as f32 / (H - 1) as f32;
        // Vertical gradient through the five palette stops, of both waves.
        let (base_a, base_b) = (base_at(&pa, v), base_at(&pb, v));
        for x in 0..W {
            let u = x as f32 / (W - 1) as f32;
            // How far the new wave's colours have reached this point.
            let lf = if !changing {
                f
            } else {
                smooth((front - (1.0 - v) + 0.09 * (tau * 1.1 * u + secs * 2.0).sin() + 0.04 * (tau * 2.7 * u - secs * 3.1).sin()) / 0.45 + 0.5)
            };
            let base = lerp3(base_a, base_b, lf);
            let glow = lerp3(pa.glow, pb.glow, lf);
            let mut light = 0.0;
            // (sheets drawn in towards the middle and down into the still glow)
            let us = 0.5 + (u - 0.5) * (1.0 + 2.5 * pull);
            let face_fade = (1.0 - ((u - 0.5) * 2.0 * pull * 1.6).powi(2)).max(0.0);
            for (off, thick, strength, freq, speed, phase) in shapes {
                let u = us;
                // Motion measured over 10 s of a console recording (100 frames):
                // the sheets undulate up and down in place (no sideways drift)
                // about five times livelier than a slow sway, and the light
                // swells brighter and dimmer over ~7 s.
                let t = secs * SPEED;
                // Sheets slant gently upward to the right, as on the console.
                // (during a change the sheets churn harder and a ripple runs
                // across them as they travel to the new wave's place)
                let centre = p.glow_y + off - slant * (u - 0.5)
                    + (1.0 + 1.8 * surge) * 0.045 * (tau * freq * u + t * speed * tau * 0.25 + phase).sin()
                    + 0.02 * (tau * freq * 2.3 * u - t * speed * tau * 0.4 + phase * 2.0).sin()
                    + surge * 0.06 * (tau * (2.0 * u - secs * 1.2) + phase).sin()
                    + pull * 0.3;
                let d = (v - centre) / (thick * (1.0 + 0.6 * surge));
                // Brighter where the sheet faces the viewer (across the middle).
                let face = 0.65 + 0.35 * (std::f32::consts::PI * u).sin();
                // (measured over 30 s: deep swells on ~10 s and ~15 s cycles)
                let swell = (0.72 + 0.5 * (tau * secs / 10.0 + 2.2 * u + phase).sin() + 0.2 * (tau * secs / 15.0 + 1.3 * u + phase * 1.7).sin()).max(0.0);
                light += strength * face * face_fade * swell * (-d * d).exp();
            }
            let mut c = lerp3(base, glow, light.min(1.0));
            // The still wave: a blue glow rising from the bottom of the screen,
            // black towards the sides. Its edge is a soft, wobbling ring around
            // the glow: into it the dark closes in from the far corners, out of
            // it the new wave opens outwards from the glow.
            let w7 = if from != STILL_WAVE && to != STILL_WAVE {
                0.0
            } else if from == to {
                1.0
            } else if !changing {
                if (to == STILL_WAVE) == (f >= 1.0) { 1.0 } else { 0.0 }
            } else {
                let (dx, dy) = ((u - 0.5) * 2.0, (1.0 - v) * 0.9);
                let r = (dx * dx + dy * dy).sqrt();
                // (no wobble right at the glow's core, where the angle is unsteady)
                let wobble = (r / 0.35).min(1.0)
                    * (0.08 * (3.0 * dy.atan2(dx) + secs * 2.0).sin() + 0.05 * (5.0 * dy.atan2(dx) - secs * 2.7).sin());
                smooth((r + wobble - still_edge) / 0.45 + 0.5)
            };
            if w7 > 0.0 {
                c = lerp3(c, wave7(u, v), w7);
            }
            let i = (y * W + x) as usize;
            px[i] = Rgba8Pixel { r: c[0] as u8, g: c[1] as u8, b: c[2] as u8, a: 255 };
        }
    }
    Image::from_rgba8(buf)
}

#[cfg(test)]
mod tests {
    /// Writes 10 s of a wave type at 10 fps as raw RGB to $VTA_WAVE_FRAMES
    /// (type from $VTA_WAVE_TYPE), to compare its motion with the console (dev aid).
    #[test]
    #[ignore = "writes frames"]
    fn wave_frames() {
        let Ok(out) = std::env::var("VTA_WAVE_FRAMES") else { return };
        let kind: i32 = std::env::var("VTA_WAVE_TYPE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let count: u32 = std::env::var("VTA_WAVE_COUNT").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
        let mut raw = Vec::new();
        for i in 0..count {
            let buf = super::frame(kind, kind, 1.0, i as f32 * 0.1).to_rgba8().unwrap();
            for p in buf.as_slice() {
                raw.extend_from_slice(&[p.r, p.g, p.b]);
            }
        }
        std::fs::write(out, raw).unwrap();
    }

    /// Writes a strip of a page change from wave $VTA_MORPH_FROM to
    /// $VTA_MORPH_TO (fade 0 -> 1 in 7 steps) to $VTA_MORPH_OUT (dev aid).
    #[test]
    #[ignore = "writes a preview image"]
    fn wave_morph() {
        let Ok(out) = std::env::var("VTA_MORPH_OUT") else { return };
        let get = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        let (from, to) = (get("VTA_MORPH_FROM"), get("VTA_MORPH_TO"));
        let (w, h) = (super::W, super::H);
        let mut strip = image::RgbaImage::new(w * 7, h);
        for s in 0..7 {
            let buf = super::frame(from, to, s as f32 / 6.0, 3.0 + s as f32 / 6.0).to_rgba8().unwrap();
            for y in 0..h {
                for x in 0..w {
                    let p = buf.as_slice()[(y * w + x) as usize];
                    strip.put_pixel(s * w + x, y, image::Rgba([p.r, p.g, p.b, 255]));
                }
            }
        }
        strip.save(out).unwrap();
    }

    /// Writes a contact sheet of every wave type to $VTA_WAVE_SHEET (dev aid).
    #[test]
    #[ignore = "writes a preview image"]
    fn wave_sheet() {
        let Ok(out) = std::env::var("VTA_WAVE_SHEET") else { return };
        let (w, h) = (super::W, super::H);
        let mut sheet = image::RgbaImage::new(w * 4, h * 8);
        for k in 0..31 {
            let img = super::frame(k, k, 1.0, 3.0);
            let buf = img.to_rgba8().unwrap();
            for y in 0..h {
                for x in 0..w {
                    let p = buf.as_slice()[(y * w + x) as usize];
                    sheet.put_pixel((k as u32 % 4) * w + x, (k as u32 / 4) * h + y, image::Rgba([p.r, p.g, p.b, 255]));
                }
            }
        }
        sheet.save(out).unwrap();
    }
}