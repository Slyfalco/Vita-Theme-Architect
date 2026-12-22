//! Ready-made motions for a picture (an animation starts from one, or an animation already on
//! a page takes one), and sample pictures to start from.

use crate::anim::{new_anim, Anim, Ease, Key, Loop, Track};

/// A ready-made motion: `build` puts picture `image` (drawn `w` x `h` px) on it.
pub struct Motion {
    pub key: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    /// The sample picture it's shown with.
    pub sample: &'static str,
    /// How big it's drawn (the longer side, px).
    pub size: f32,
    pub build: fn(image: &str, w: f32, h: f32) -> Anim,
}

pub const MOTIONS: [Motion; 10] = [
    Motion { key: "rise", name: "Rise and set", about: "Climbs over the sky in an arc and sinks on the other side, slowly: a moon, a sun.", sample: "moon", size: 120.0, build: rise },
    Motion { key: "pass", name: "Passing by", about: "Crosses the screen and comes round again, three at a time: clouds, birds.", sample: "cloud", size: 170.0, build: pass },
    Motion { key: "float", name: "Floating", about: "Bobs gently up and down in place.", sample: "orb", size: 110.0, build: float },
    Motion { key: "drift", name: "Drifting across", about: "Glides across the page and back.", sample: "cloud", size: 150.0, build: drift },
    Motion { key: "fall", name: "Falling", about: "Drifts down from the top, swaying, again and again.", sample: "leaf", size: 60.0, build: fall },
    Motion { key: "spin", name: "Spinning", about: "Turns round and round in place.", sample: "sparkle", size: 110.0, build: spin },
    Motion { key: "sway", name: "Swaying", about: "Rocks from side to side, like in a breeze.", sample: "leaf", size: 110.0, build: sway },
    Motion { key: "twinkle", name: "Twinkling", about: "Fades and shrinks a little, and back.", sample: "star", size: 90.0, build: twinkle },
    Motion { key: "orbit", name: "Circling", about: "Goes round in a circle.", sample: "star", size: 70.0, build: orbit },
    Motion { key: "beat", name: "Beating with the music", about: "Stays in place and grows with the theme's music.", sample: "heart", size: 110.0, build: beat },
];

pub fn motion(key: &str) -> Option<&'static Motion> {
    MOTIONS.iter().find(|m| m.key == key)
}

/// `image` (`pw` x `ph` px) sized for `m`: its longer side `m.size`.
pub fn fit(m: &Motion, pw: f32, ph: f32) -> (f32, f32) {
    let k = m.size / pw.max(ph).max(1.0);
    ((pw * k).max(4.0), (ph * k).max(4.0))
}

/// The motion `m` given to animation `a` (its picture, size, place on the page and timing stay;
/// its paths are replaced).
pub fn apply(m: &Motion, a: &Anim) -> Anim {
    let k = a.tracks.first().and_then(|t| t.keys.first()).copied().unwrap_or(crate::anim::FIRST_KEY);
    let made = (m.build)(&a.image, k.w, k.h);
    Anim { tracks: made.tracks, pulse: made.pulse, tile: false, scroll: [0.0; 2], ..a.clone() }
}

fn one(image: &str, w: f32, h: f32, looping: Loop, keys: Vec<Key>) -> Anim {
    let mut a = new_anim(image, keys[0].x, keys[0].y, w, h);
    a.tracks = vec![Track { looping, keys, ..Track::default() }];
    a
}

fn key(t: f32, x: f32, y: f32, w: f32, h: f32) -> Key {
    Key { t, x, y, w, h, ..crate::anim::FIRST_KEY }
}

fn rise(image: &str, w: f32, h: f32) -> Anim {
    // an arc over 40 s: in from the lower left, high in the middle, down to the lower right
    let pts = [(0.0, 90.0, 470.0, 0.0), (3.0, 150.0, 380.0, 1.0), (10.0, 270.0, 210.0, 1.0), (20.0, 480.0, 120.0, 1.0), (30.0, 690.0, 210.0, 1.0), (37.0, 810.0, 380.0, 1.0), (40.0, 870.0, 470.0, 0.0)];
    let keys = pts.iter().map(|&(t, x, y, a)| Key { alpha: a, ..key(t, x, y, w, h) }).collect();
    one(image, w, h, Loop::Repeat, keys)
}

fn pass(image: &str, w: f32, h: f32) -> Anim {
    let mut a = one(image, w, h, Loop::Repeat, vec![key(0.0, -w, 120.0, w, h), key(36.0, 960.0 + w, 150.0, w, h)]);
    (a.tracks[0].copies, a.tracks[0].offset) = (3, 12.0);
    a
}

fn float(image: &str, w: f32, h: f32) -> Anim {
    let k0 = Key { ease: Ease::InOut, rot: -2.0, ..key(0.0, 480.0, 200.0, w, h) };
    one(image, w, h, Loop::PingPong, vec![k0, Key { t: 2.5, y: 218.0, rot: 2.0, ..k0 }])
}

fn drift(image: &str, w: f32, h: f32) -> Anim {
    let k0 = Key { ease: Ease::InOut, ..key(0.0, 260.0, 280.0, w, h) };
    one(image, w, h, Loop::PingPong, vec![k0, Key { t: 6.0, x: 700.0, ..k0 }])
}

fn fall(image: &str, w: f32, h: f32) -> Anim {
    let top = -h;
    let keys = vec![
        Key { rot: -20.0, ..key(0.0, 300.0, top, w, h) },
        Key { rot: 25.0, ..key(2.5, 380.0, 130.0, w, h) },
        Key { rot: -15.0, ..key(5.0, 290.0, 270.0, w, h) },
        Key { rot: 30.0, ..key(7.5, 390.0, 410.0, w, h) },
        Key { rot: -10.0, ..key(10.0, 310.0, 544.0 + h, w, h) },
    ];
    let mut a = one(image, w, h, Loop::Repeat, keys);
    (a.tracks[0].copies, a.tracks[0].offset) = (4, 2.5);
    // (the copies start further along, one under the other: spread them across)
    let mut more = a.tracks[0].clone();
    for k in &mut more.keys {
        k.x += 330.0;
    }
    more.copies = 3;
    more.offset = 3.3;
    a.tracks.push(more);
    a
}

fn spin(image: &str, w: f32, h: f32) -> Anim {
    let k0 = key(0.0, 480.0, 200.0, w, h);
    one(image, w, h, Loop::Repeat, vec![k0, Key { t: 8.0, rot: 360.0, ..k0 }])
}

fn sway(image: &str, w: f32, h: f32) -> Anim {
    let k0 = Key { ease: Ease::InOut, rot: -10.0, ..key(0.0, 480.0, 220.0, w, h) };
    one(image, w, h, Loop::PingPong, vec![k0, Key { t: 1.8, rot: 10.0, ..k0 }])
}

fn twinkle(image: &str, w: f32, h: f32) -> Anim {
    let k0 = Key { ease: Ease::InOut, ..key(0.0, 480.0, 180.0, w, h) };
    one(image, w, h, Loop::PingPong, vec![k0, Key { t: 1.2, w: w * 0.8, h: h * 0.8, alpha: 0.35, ..k0 }])
}

fn orbit(image: &str, w: f32, h: f32) -> Anim {
    let n = 8;
    let keys = (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            key(i as f32 * 1.25, 480.0 + 110.0 * a.cos(), 220.0 + 70.0 * a.sin(), w, h)
        })
        .collect();
    one(image, w, h, Loop::Repeat, keys)
}

fn beat(image: &str, w: f32, h: f32) -> Anim {
    let mut a = one(image, w, h, Loop::Repeat, vec![key(0.0, 480.0, 200.0, w, h)]);
    a.pulse = Some((4, 0.35, 0.0)); // the beat, up to 35% bigger
    a
}

// ------------------------------------------------------------------ sample pictures

/// A sample picture to start an animation from.
pub struct Sample {
    pub key: &'static str,
    pub name: &'static str,
}

pub const SAMPLES: [Sample; 10] = [
    Sample { key: "moon", name: "Moon" },
    Sample { key: "cloud", name: "Cloud" },
    Sample { key: "star", name: "Star" },
    Sample { key: "sparkle", name: "Sparkle" },
    Sample { key: "orb", name: "Glowing orb" },
    Sample { key: "leaf", name: "Leaf" },
    Sample { key: "petal", name: "Petal" },
    Sample { key: "snowflake", name: "Snowflake" },
    Sample { key: "bubble", name: "Bubble" },
    Sample { key: "heart", name: "Heart" },
];

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Sample `key`'s picture (128 x 128, or 192 x 112 for the cloud), drawn here.
pub fn sample_picture(key: &str) -> Option<image::RgbaImage> {
    let (w, h) = if key == "cloud" { (192u32, 112u32) } else { (128, 128) };
    // (u, v): -1..1 over the square's shorter side, centred; returns colour and coverage
    let shade: Box<dyn Fn(f32, f32) -> ([f32; 3], f32)> = match key {
        "moon" => Box::new(|u, v| {
            let r = (u * u + v * v).sqrt();
            let disc = 1.0 - smooth(0.78, 0.82, r);
            let bite = 1.0 - smooth(0.74, 0.78, ((u - 0.34) * (u - 0.34) + (v + 0.16) * (v + 0.16)).sqrt());
            let body = disc * (1.0 - bite);
            // a soft glow round the lit side only
            let glow = (1.0 - (r - 0.8).max(0.0) / 0.2).clamp(0.0, 1.0).powi(2) * 0.3 * smooth(0.8, 0.84, r) * (1.0 - bite);
            let spot = 1.0 - 0.12 * (1.0 - smooth(0.0, 0.14, ((u + 0.45) * (u + 0.45) + (v - 0.25) * (v - 0.25)).sqrt()));
            ([1.0 * spot, 0.95 * spot, 0.78 * spot], (body + glow).min(1.0))
        }),
        "cloud" => Box::new(|u, v| {
            let puffs = [(-0.75, 0.12, 0.42), (-0.25, -0.18, 0.55), (0.35, -0.12, 0.5), (0.85, 0.18, 0.36)];
            let mut d = f32::MAX;
            for (cx, cy, r) in puffs {
                d = d.min(((u - cx) * (u - cx) + (v - cy) * (v - cy)).sqrt() - r);
            }
            // a rounded base under them
            let bx = (u.abs() - 0.95).max(0.0);
            let by = (v - 0.32).abs();
            d = d.min((bx * bx + by * by).sqrt() - 0.26);
            let a = 1.0 - smooth(-0.04, 0.03, d);
            let sh = 0.84 + 0.16 * smooth(0.55, -0.55, v);
            ([sh, sh, (sh * 1.03).min(1.0)], a)
        }),
        "star" => Box::new(|u, v| {
            let ang = v.atan2(u) + std::f32::consts::FRAC_PI_2;
            let r = (u * u + v * v).sqrt();
            let k = (ang * 5.0 / std::f32::consts::TAU).rem_euclid(1.0);
            let dk = k.min(1.0 - k) * 2.0; // 0 at a point, 1 between
            let edge = 0.92 - (0.92 - 0.4) * dk.powf(0.75);
            let a = 1.0 - smooth(edge - 0.035, edge + 0.015, r);
            let s = 1.0 - 0.22 * r;
            ([(1.0 * s + 0.15).min(1.0), 0.84 * s, 0.3 * s], a)
        }),
        "sparkle" => Box::new(|u, v| {
            let r = (u * u + v * v).sqrt();
            let ray = (-(u.abs() * 18.0)).exp() * (1.0 - v.abs()).max(0.0) + (-(v.abs() * 18.0)).exp() * (1.0 - u.abs()).max(0.0);
            let core = 1.0 - smooth(0.0, 0.3, r);
            ([1.0, 1.0, 1.0], (ray * 1.3 + core).min(1.0))
        }),
        "orb" => Box::new(|u, v| {
            let r = (u * u + v * v).sqrt();
            let a = (1.0 - r).max(0.0).powf(1.6) + (1.0 - smooth(0.0, 0.35, r)) * 0.5;
            ([0.75 + 0.25 * (1.0 - r), 0.9, 1.0], a.min(1.0))
        }),
        "leaf" => Box::new(|u, v| {
            // a leaf along the diagonal, with a vein
            let (pu, pv) = ((u - v) * 0.7071, (u + v) * 0.7071);
            let half = 0.42 * (1.0 - (pu / 0.95).powi(2)).max(0.0).sqrt();
            let a = (1.0 - smooth(-0.03, 0.03, pv.abs() - half)) * (1.0 - smooth(0.92, 0.97, pu.abs()));
            let vein = 1.0 - smooth(0.0, 0.035, pv.abs());
            let g = 0.55 + 0.25 * (pv / 0.42);
            ([0.35 + 0.3 * vein, g + 0.2 * vein, 0.22 + 0.2 * vein], a)
        }),
        "petal" => Box::new(|u, v| {
            // round at the top, coming to a point at the bottom, a small notch in its round end
            let (pu, pv) = ((v + u) * 0.7071, (u - v) * 0.7071);
            let half = 0.5 * (1.0 - (pu / 0.9).powi(2)).max(0.0).sqrt() * (0.4 + 0.6 * (0.5 - pu * 0.5));
            let a = (1.0 - smooth(-0.03, 0.03, pv.abs() - half)) * (1.0 - smooth(0.86, 0.9, pu.abs()));
            let s = 0.82 + 0.18 * (0.5 - pu * 0.5);
            ([1.0 * s, 0.74 * s, 0.84 * s], a)
        }),
        "snowflake" => Box::new(|u, v| {
            let r = (u * u + v * v).sqrt();
            let ang = v.atan2(u);
            let k = (ang / (std::f32::consts::TAU / 6.0)).round() * (std::f32::consts::TAU / 6.0);
            let (along, across) = (u * k.cos() + v * k.sin(), (-u * k.sin() + v * k.cos()).abs());
            let arm = (1.0 - smooth(0.04, 0.07, across)) * (1.0 - smooth(0.86, 0.9, along));
            // a little V on each arm, half way along
            let (bx, by) = (along - 0.5, across);
            let t = (bx * 0.5 + by * 0.866).clamp(0.0, 0.28);
            let br = 1.0 - smooth(0.035, 0.065, ((bx - 0.5 * t).powi(2) + (by - 0.866 * t).powi(2)).sqrt());
            let hub = 1.0 - smooth(0.1, 0.14, r);
            ([0.92, 0.97, 1.0], (arm + br + hub).min(1.0))
        }),
        "bubble" => Box::new(|u, v| {
            let r = (u * u + v * v).sqrt();
            let rim = (1.0 - smooth(0.04, 0.09, (r - 0.82).abs())) * 0.85;
            let fill = (1.0 - smooth(0.8, 0.84, r)) * 0.12;
            let shine = 1.0 - smooth(0.05, 0.16, ((u + 0.35) * (u + 0.35) + (v + 0.38) * (v + 0.38)).sqrt());
            ([0.85, 0.95, 1.0], (rim + fill + shine * 0.9).min(1.0))
        }),
        "heart" => Box::new(|u, v| {
            let c = |cx: f32| ((u - cx) * (u - cx) + (v + 0.22) * (v + 0.22)).sqrt() - 0.42;
            // the point: a triangle under the two rounds
            let hw = 0.8 * (0.78 - v) / 0.98;
            let tri = (u.abs() - hw).max(-0.2 - v).max(v - 0.78) * 0.75;
            let d = c(-0.36).min(c(0.36)).min(tri);
            let a = 1.0 - smooth(-0.03, 0.02, d);
            let s = 0.86 + 0.14 * smooth(0.6, -0.6, u + v);
            ([1.0 * s, 0.3 * s, 0.42 * s], a)
        }),
        _ => return None,
    };
    let side = w.min(h) as f32;
    let mut img = image::RgbaImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        // (4 samples a pixel)
        let (mut c, mut a) = ([0.0f32; 3], 0.0f32);
        for (ox, oy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            let u = ((x as f32 + ox) - w as f32 / 2.0) / (side / 2.0);
            let v = ((y as f32 + oy) - h as f32 / 2.0) / (side / 2.0);
            let (col, cov) = shade(u, v);
            let cov = cov.clamp(0.0, 1.0);
            for i in 0..3 {
                c[i] += col[i].clamp(0.0, 1.0) * cov;
            }
            a += cov;
        }
        *px = if a > 0.0 {
            image::Rgba([(c[0] / a * 255.0) as u8, (c[1] / a * 255.0) as u8, (c[2] / a * 255.0) as u8, (a / 4.0 * 255.0).round() as u8])
        } else {
            image::Rgba([0, 0, 0, 0])
        };
    }
    Some(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_motion_makes_an_animation_the_plugin_takes() {
        for m in &MOTIONS {
            let a = (m.build)("x.png", 100.0, 80.0);
            let n = crate::anim::anim_node(&a);
            let back = Anim::read(&n).unwrap_or_else(|| panic!("{} doesn't read back", m.key));
            assert!(back.tracks.iter().all(|t| t.keys.len() <= crate::anim::KEYS && t.copies <= crate::anim::COPIES), "{}", m.key);
            assert!(SAMPLES.iter().any(|s| s.key == m.sample), "{}", m.key);
        }
    }

    #[test]
    fn every_sample_has_a_picture() {
        for s in &SAMPLES {
            let img = sample_picture(s.key).unwrap();
            let seen = img.pixels().filter(|p| p.0[3] > 128).count();
            assert!(seen > 200, "{} is almost empty ({seen})", s.key);
            assert!(img.pixels().any(|p| p.0[3] == 0), "{} fills its square", s.key);
        }
    }

    #[test]
    fn a_motion_keeps_the_picture_and_its_size() {
        let a = new_anim("moon.png", 100.0, 100.0, 64.0, 48.0);
        let b = apply(motion("spin").unwrap(), &a);
        assert_eq!(b.image, "moon.png");
        assert_eq!((b.tracks[0].keys[0].w, b.tracks[0].keys[0].h), (64.0, 48.0));
        assert_eq!(b.tracks[0].keys[1].rot, 360.0);
    }
}
