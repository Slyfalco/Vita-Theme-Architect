//! The plugin's home screen icon animations, for the previews: the scroll effects, Icon
//! Placement and Motion Depth, worked out exactly as the plugin works them out on the Vita
//! (vtatheme's anim.cpp, whose effects and layouts are engram-vita's: MIT License,
//! Copyright (c) 2026 badmanwazzy37). Each icon ends up with what the plugin gives its
//! widget (position, scale, Euler turn, alpha) and each page's container likewise; drawing
//! them in 3D is the previews' part.
//!
//! Coordinates are the Vita's UI pixels: origin the screen centre, y up.

use crate::plugin_settings as ps;
use crate::theme::PluginData;

pub const PAGE_H: f32 = 512.0;
pub const PAGE_W: f32 = 960.0;
pub const PERSPECTIVE: f32 = 1000.0;
pub const BUBBLE_SIZE: f32 = 138.0;
const REST_EPSILON: f32 = 0.5;

/// Where the home grid's ten icons rest, in the page's icon container.
pub const HOME_SLOTS: [[f32; 2]; 10] = [
    [-229.0, 158.0],
    [0.0, 158.0],
    [229.0, 158.0],
    [-336.0, 4.0],
    [-112.0, 4.0],
    [112.0, 4.0],
    [336.0, 4.0],
    [-229.0, -150.0],
    [0.0, -150.0],
    [229.0, -150.0],
];

const PI: f32 = std::f32::consts::PI;
const HALF_PI: f32 = std::f32::consts::FRAC_PI_2;
const TWO_PI: f32 = std::f32::consts::TAU;
const GRID_LEFT: f32 = -336.0;
const GRID_RIGHT: f32 = 336.0;
const GRID_TOP: f32 = 158.0;
const GRID_BOTTOM: f32 = -150.0;

const FX_STAY_PUT: usize = 0;
const FX_STAIRS: usize = 1;
const FX_CASCADE: usize = 2;
const FX_WAVE: usize = 3;
const FX_CHOMP: usize = 4;
const FX_VORTEX: usize = 5;
const FX_SCATTER: usize = 6;
const FX_CUBE_OUT: usize = 7;
const FX_CUBE_IN: usize = 8;
const FX_HINGE: usize = 9;
const FX_CARD: usize = 10;
const FX_BLINDS: usize = 11;
const FX_SPIN: usize = 12;
const FX_SHRINK: usize = 13;
const FX_FADE: usize = 14;

/// What the plugin sets on a widget: position, scale, turn (radians, Paf's Euler angles) and alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xform {
    pub x: f32,
    pub y: f32,
    pub sx: f32,
    pub sy: f32,
    pub rx: f32,
    pub ry: f32,
    pub rz: f32,
    pub alpha: f32,
}

impl Xform {
    pub const IDENTITY: Xform = Xform { x: 0.0, y: 0.0, sx: 1.0, sy: 1.0, rx: 0.0, ry: 0.0, rz: 0.0, alpha: 1.0 };
}

/// A ScrollAnimation, as the plugin reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Anim {
    pub id: i32,
    pub fx: Vec<usize>,
    pub random: bool,
    pub intensity: f32,
    pub fade_out: u8,
    pub tilt: bool,
    pub fade_in: u8,
    pub ease: u8,
    pub spread: f32,
    pub eye: f32,
    pub overlap_fade: bool,
}

impl Default for Anim {
    fn default() -> Self {
        Anim {
            id: 0,
            fx: Vec::new(),
            random: false,
            intensity: 1.0,
            fade_out: 0,
            tilt: true,
            fade_in: 0,
            ease: 0,
            spread: 0.5,
            eye: PERSPECTIVE,
            overlap_fade: true,
        }
    }
}

/// The theme's home screen animation settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeAnims {
    pub anims: Vec<Anim>,
    /// m_customAnimations scroll="id": every page's unless it sets its own (0 = stock)
    pub default: i32,
    /// each home page's own m_scrollAnimation (index 0 = page 1)
    pub pages: Vec<Option<i32>>,
    /// MotionDepth: 0 off, 1 float, 2 turn, 3 both; strength 0..3
    pub depth_style: u8,
    pub depth_strength: u8,
    /// IconLayout: 0 grid, 1 book, 2 sphere, 3 inside a sphere; strength 0..3
    pub layout: u8,
    pub layout_strength: u8,
    pub folder_layout: u8,
    pub folder_strength: u8,
    /// AppPageAnimation: the LiveArea pages' effects (cube_in, shrink), fades and ease
    pub app: Option<Anim>,
    /// or a swipe made by hand: keys for forward leaving / arriving, back leaving / arriving
    pub app_keys: Option<[Vec<PageKey>; 4]>,
}

/// A key of a hand-made app page swipe (turns in radians).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageKey {
    pub at: f32,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub rx: f32,
    pub ry: f32,
    pub rz: f32,
    pub alpha: f32,
    pub slide: f32,
    pub ease: u8,
}

impl Default for PageKey {
    fn default() -> Self {
        PageKey { at: 0.0, x: 0.0, y: 0.0, scale: 1.0, rx: 0.0, ry: 0.0, rz: 0.0, alpha: 1.0, slide: 1.0, ease: 0 }
    }
}

fn kids(n: &crate::theme::XmlNode) -> &[crate::theme::XmlNode] {
    match n {
        crate::theme::XmlNode::Element { children, .. } => children,
        _ => &[],
    }
}

fn named<'a>(n: &'a crate::theme::XmlNode, name: &str) -> Option<&'a crate::theme::XmlNode> {
    kids(n).iter().find(|c| matches!(c, crate::theme::XmlNode::Element { name: m, .. } if m == name))
}

/// <Leaving>/<Arriving> keys, as page_track reads them: keys go forward, a key only sets
/// what it lists (the rest carry over), at most 8.
fn page_track(tr: &crate::theme::XmlNode) -> Vec<PageKey> {
    let mut out: Vec<PageKey> = Vec::new();
    let mut cur = PageKey::default();
    let num = |n: &crate::theme::XmlNode, k: &str| ps::node_attr(n, k).and_then(|v| v.trim().parse::<f32>().ok());
    for k in kids(tr) {
        if out.len() >= 8 || !matches!(k, crate::theme::XmlNode::Element { name, .. } if name == "Key") {
            continue;
        }
        let Some(at) = num(k, "at").filter(|a| (0.0..=1.0).contains(a)) else { continue };
        if out.last().is_some_and(|l| at < l.at) {
            continue;
        }
        cur.at = at;
        let deg = std::f32::consts::PI / 180.0;
        if let Some(v) = num(k, "x") {
            cur.x = v;
        }
        if let Some(v) = num(k, "y") {
            cur.y = v;
        }
        if let Some(v) = num(k, "scale") {
            cur.scale = v;
        }
        if let Some(v) = num(k, "rotX") {
            cur.rx = v * deg;
        }
        if let Some(v) = num(k, "rotY") {
            cur.ry = v * deg;
        }
        if let Some(v) = num(k, "rotZ") {
            cur.rz = v * deg;
        }
        if let Some(v) = num(k, "alpha") {
            cur.alpha = v;
        }
        if let Some(v) = num(k, "slide") {
            cur.slide = v;
        }
        if ps::node_attr(k, "ease").is_some() {
            cur.ease = 0;
            for (i, e) in ["linear", "in", "out", "inOut", "outBack", "step"].iter().enumerate() {
                if word(ps::node_attr(k, "ease"), e) {
                    cur.ease = i as u8;
                }
            }
        }
        let clamp = |v: f32, lo: f32, hi: f32| if v >= lo && v <= hi { v } else if v > hi { hi } else { lo };
        cur.x = clamp(cur.x, -2000.0, 2000.0);
        cur.y = clamp(cur.y, -2000.0, 2000.0);
        cur.scale = clamp(cur.scale, 0.0, 4.0);
        cur.rx = clamp(cur.rx, -6.2832, 6.2832);
        cur.ry = clamp(cur.ry, -6.2832, 6.2832);
        cur.rz = clamp(cur.rz, -6.2832, 6.2832);
        cur.alpha = clamp(cur.alpha, 0.0, 1.0);
        cur.slide = clamp(cur.slide, -1.0, 2.0);
        out.push(cur);
    }
    out
}

fn mirror(t: &[PageKey]) -> Vec<PageKey> {
    t.iter().map(|k| PageKey { x: -k.x, ry: -k.ry, rz: -k.rz, ..*k }).collect()
}

/// <Forward>/<Back> each with <Leaving>/<Arriving>; one missing = the other mirrored.
fn app_tracks(n: &crate::theme::XmlNode) -> Option<[Vec<PageKey>; 4]> {
    let read = |dir: &str| named(n, dir).map(|d| [named(d, "Leaving").map(page_track).unwrap_or_default(), named(d, "Arriving").map(page_track).unwrap_or_default()]);
    let (f, b) = (read("Forward"), read("Back"));
    let t = match (f, b) {
        (Some([fl, fa]), Some([bl, ba])) => [fl, fa, bl, ba],
        (Some([fl, fa]), None) => {
            let (bl, ba) = (mirror(&fl), mirror(&fa));
            [fl, fa, bl, ba]
        }
        (None, Some([bl, ba])) => [mirror(&bl), mirror(&ba), bl, ba],
        (None, None) => return None,
    };
    t.iter().any(|k| !k.is_empty()).then_some(t)
}

fn word(v: Option<&str>, w: &str) -> bool {
    v.map(str::trim) == Some(w)
}

fn float_in(v: Option<&str>, lo: f32, hi: f32, into: &mut f32) {
    if let Some(x) = v.and_then(|s| s.trim().parse::<f32>().ok()) {
        if x >= lo && x <= hi {
            *into = x;
        }
    }
}

fn strength(v: Option<&str>) -> u8 {
    const WORDS: [&str; 4] = ["subtle", "normal", "strong", "max"];
    (0..4u8).find(|&k| word(v, WORDS[k as usize]) || word(v, &k.to_string())).unwrap_or(1)
}

/// A ScrollAnimation's attributes, as anim_attrs reads them; `None` when it does nothing.
fn anim_from(n: &crate::theme::XmlNode) -> Option<Anim> {
    let id: i32 = ps::node_attr(n, "id")?.trim().parse().ok().filter(|v| *v > 0)?;
    anim_attrs(n, id, false)
}

/// The settings (app pages take only the whole-page effects that work on them: cube_in, shrink).
fn anim_attrs(n: &crate::theme::XmlNode, id: i32, app: bool) -> Option<Anim> {
    let a = |k: &str| ps::node_attr(n, k);
    let mut an = Anim { id, ..Anim::default() };
    for w in a("effects").unwrap_or("").split_whitespace() {
        if an.fx.len() >= 4 {
            break;
        }
        if let Some(i) = ps::SCROLL_EFFECTS.iter().position(|e| *e == w) {
            if !app || i == FX_CUBE_IN || i == FX_SHRINK {
                an.fx.push(i);
            }
        }
    }
    an.random = word(a("random"), "1");
    float_in(a("intensity"), 0.0, 2.0, &mut an.intensity);
    an.fade_out = if word(a("fadeOut"), "during") { 1 } else if word(a("fadeOut"), "landing") { 2 } else { 0 };
    an.tilt = !word(a("tilt"), "0");
    an.fade_in = if word(a("fadeIn"), "during") { 1 } else if word(a("fadeIn"), "landing") { 2 } else { 0 };
    for (k, e) in ["linear", "in", "out", "inOut", "outBack"].iter().enumerate() {
        if word(a("ease"), e) {
            an.ease = k as u8;
        }
    }
    float_in(a("spread"), 0.0, 0.9, &mut an.spread);
    float_in(a("perspective"), 300.0, 5000.0, &mut an.eye);
    an.overlap_fade = !word(a("overlapFade"), "0");
    (!an.fx.is_empty() || an.fade_out != 0 || an.fade_in != 0).then_some(an)
}

impl HomeAnims {
    pub fn from(p: &PluginData) -> HomeAnims {
        let mut h = HomeAnims { default: ps::default_scroll(p), ..HomeAnims::default() };
        let is = |n: &crate::theme::XmlNode, name: &str| matches!(n, crate::theme::XmlNode::Element { name: m, .. } if m == name);
        for n in ps::animation_nodes(p) {
            if is(n, "ScrollAnimation") && h.anims.len() < 8 {
                if let Some(a) = anim_from(n) {
                    h.anims.push(a);
                }
            } else if is(n, "MotionDepth") {
                h.depth_style = 1;
                for (k, s) in ["off", "float", "turn", "both"].iter().enumerate() {
                    if word(ps::node_attr(n, "style"), s) {
                        h.depth_style = k as u8;
                    }
                }
                h.depth_strength = strength(ps::node_attr(n, "strength"));
            } else if is(n, "IconLayout") {
                let l = ps::node_attr(n, "layout");
                h.layout = if word(l, "book") {
                    1
                } else if word(l, "sphere") {
                    2
                } else if word(l, "sphereInside") {
                    3
                } else {
                    0
                };
                h.layout_strength = strength(ps::node_attr(n, "strength"));
                let f = ps::node_attr(n, "folders");
                h.folder_layout = if word(f, "book") {
                    1
                } else if word(f, "sphere") {
                    2
                } else if word(f, "sphereInside") {
                    3
                } else {
                    0
                };
                h.folder_strength = strength(ps::node_attr(n, "folderStrength"));
            } else if is(n, "AppPageAnimation") {
                h.app = anim_attrs(n, 0, true);
                h.app_keys = app_tracks(n);
            }
        }
        h.pages = (1..=10).map(|pg| ps::page_scroll(p, pg)).collect();
        h
    }

    /// Home page `page`'s (1-based) scroll animation, if it has one.
    pub fn for_page(&self, page: usize) -> Option<&Anim> {
        let own = self.pages.get(page.wrapping_sub(1)).copied().flatten();
        let id = own.unwrap_or(self.default);
        if id <= 0 {
            return None;
        }
        self.anims.iter().find(|a| a.id == id)
    }
}

// ------------------------------------------------------------------ the effects (engram's maths)

struct IconCtx {
    bx: f32,
    by: f32,
    p: f32,
    d: f32,
    span: f32,
    across: f32,
    eye: f32,
    spread: f32,
    dir: f32,
    incoming: bool,
    seed: u32,
    tilt: bool,
}

fn signf(x: f32) -> f32 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn smooth(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

fn mix_hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

fn unit(h: u32) -> f32 {
    (h & 0xFFFF) as f32 / 65535.0
}

fn xform_identity(c: &IconCtx) -> Xform {
    Xform { x: c.bx, y: c.by + c.d, ..Xform::IDENTITY }
}

fn stagger(t: &mut Xform, c: &IconCtx, k: f32) {
    let q = smooth(((c.p.abs() - k * c.spread) / (1.0 - c.spread)).clamp(0.0, 1.0));
    t.y += signf(c.p) * q * c.span - c.d;
}

fn turn_page(t: &mut Xform, c: &IconCtx, pivot_y: f32, pivot_z: f32, phi: f32) {
    let (s, co) = phi.sin_cos();
    let yr = (t.y - c.d) - pivot_y;
    let zr = -pivot_z;
    let y2 = yr * co - zr * s;
    let z2 = yr * s + zr * co;
    let depth = pivot_z + z2;
    let eye = if c.eye > 0.0 { c.eye } else { PERSPECTIVE };
    let view = (eye - depth).max(200.0);
    let scale = eye / view;
    t.x *= scale;
    t.y = (pivot_y + y2) * scale;
    t.sx *= scale;
    t.sy *= scale;
    if c.tilt {
        t.rx += phi;
    } else {
        t.sy *= co.abs();
    }
    if co < 0.0 {
        t.alpha = 0.0;
    }
}

fn effect_apply(effect: usize, t: &mut Xform, c: &IconCtx) {
    let p = c.p;
    let ap = p.abs();
    let xfrac = ((c.bx - GRID_LEFT) / (GRID_RIGHT - GRID_LEFT)).clamp(0.0, 1.0);
    match effect {
        FX_STAY_PUT => {
            t.y -= c.d;
            t.alpha *= 1.0 - ap;
        }
        FX_STAIRS => stagger(t, c, xfrac),
        FX_CASCADE => {
            let s = c.dir;
            if s == 0.0 {
                return;
            }
            let lead = (if s > 0.0 { GRID_TOP - c.by } else { c.by - GRID_BOTTOM } / (GRID_TOP - GRID_BOTTOM)).clamp(0.0, 1.0);
            let k = (0.85 * lead + 0.15 * xfrac).clamp(0.0, 1.0);
            let st = (c.spread * 0.8).clamp(0.0, 0.72);
            let dur = 0.9 - st;
            let when = if c.incoming { 1.0 - ap } else { ap };
            let h = smooth(((when - k * st) / dur).clamp(0.0, 1.0));
            let off = if c.incoming { (1.0 - h).max(ap) } else { h.max(ap) };
            t.y = c.by + if c.incoming { -s } else { s } * off * c.span;
            let extra = ((off - ap) * 3.0).clamp(0.0, 1.0);
            let sc = 1.0 - 0.2 * extra;
            t.sx *= sc;
            t.sy *= sc;
        }
        FX_WAVE => t.y += 70.0 * (PI * ap).sin() * (TWO_PI * 1.25 * xfrac + 7.0 * ap).sin(),
        FX_CHOMP => t.x += signf(c.bx) * ap * c.across * 0.5,
        FX_VORTEX => {
            let angle = p * PI * 1.25;
            let r = 1.0 - ap;
            let (lx, ly) = (t.x, t.y - c.d);
            let (s, co) = angle.sin_cos();
            t.x = (lx * co - ly * s) * r;
            t.y = (lx * s + ly * co) * r;
            t.sx *= r;
            t.sy *= r;
            t.rz += angle;
        }
        FX_SCATTER => {
            let h = mix_hash(c.seed);
            let dir = unit(h) * TWO_PI;
            let reach = (0.6 + 0.6 * unit(h >> 16)) * c.across * ap;
            t.x += dir.cos() * reach;
            t.y += dir.sin() * reach - c.d;
            t.rz += (unit(mix_hash(h)) - 0.5) * 2.0 * PI * p;
            t.alpha *= 1.0 - ap;
        }
        FX_CUBE_OUT => turn_page(t, c, 0.0, -c.span * 0.5, -p * HALF_PI),
        FX_CUBE_IN => turn_page(t, c, 0.0, c.span * 0.5, p * HALF_PI),
        FX_HINGE => turn_page(t, c, signf(p) * c.span * 0.5, 0.0, p * HALF_PI),
        FX_CARD => turn_page(t, c, 0.0, 0.0, p * PI),
        FX_BLINDS => {
            let phi = p * PI;
            t.y -= c.d;
            if c.tilt {
                t.rx += phi;
            } else {
                t.sy *= phi.cos().abs();
            }
            if ap > 0.5 {
                t.alpha = 0.0;
            }
        }
        FX_SPIN => t.rz += p * TWO_PI,
        FX_SHRINK => {
            t.sx *= 1.0 - ap;
            t.sy *= 1.0 - ap;
        }
        FX_FADE => t.alpha *= 1.0 - ap,
        _ => {}
    }
}

const FADE_SPLIT: f32 = 0.6;

fn fade_in_alpha(ap: f32, mode: u8) -> f32 {
    match mode {
        1 => 1.0 - smooth(((ap - (1.0 - FADE_SPLIT)) / FADE_SPLIT).clamp(0.0, 1.0)),
        2 => 1.0 - smooth((ap / FADE_SPLIT).clamp(0.0, 1.0)),
        _ => 1.0,
    }
}

fn fade_out_alpha(ap: f32, mode: u8) -> f32 {
    match mode {
        1 => 1.0 - smooth((ap / FADE_SPLIT).clamp(0.0, 1.0)),
        2 => 1.0 - smooth(((ap - FADE_SPLIT) / (1.0 - FADE_SPLIT)).clamp(0.0, 1.0)),
        _ => 1.0,
    }
}

fn ease_p(p: f32, ease: u8) -> f32 {
    let s = if p < 0.0 { -1.0 } else { 1.0 };
    let mut a = (p * s).clamp(0.0, 1.0);
    match ease {
        1 => a *= a,
        2 => a = 1.0 - (1.0 - a) * (1.0 - a),
        3 => a = smooth(a),
        4 => {
            let k = 1.70158;
            let u = a - 1.0;
            a = 1.0 + (k + 1.0) * u * u * u + k * u * u;
        }
        _ => {}
    }
    a * s
}

fn effect_intensity(t: &mut Xform, c: &IconCtx, k: f32) {
    if k == 1.0 {
        return;
    }
    let rest_y = c.by + c.d;
    t.x = c.bx + (t.x - c.bx) * k;
    t.y = rest_y + (t.y - rest_y) * k;
    t.sx = (1.0 + (t.sx - 1.0) * k).max(0.0);
    t.sy = (1.0 + (t.sy - 1.0) * k).max(0.0);
    t.rx *= k;
    t.ry *= k;
    t.rz *= k;
    t.alpha = (1.0 + (t.alpha - 1.0) * k).clamp(0.0, 1.0);
}

fn overlap_alpha(rel_y: f32, d: f32) -> f32 {
    if d.abs() < REST_EPSILON {
        return 1.0;
    }
    let u = rel_y * if d > 0.0 { -1.0 } else { 1.0 };
    let edge = PAGE_H / 2.0 - BUBBLE_SIZE / 2.0;
    1.0 - smooth(((u - edge) / BUBBLE_SIZE).clamp(0.0, 1.0))
}

// ------------------------------------------------------------------ Icon Placement

struct Placement {
    x: f32,
    y: f32,
    s: f32,
    rx: f32,
    ry: f32,
}

const HOME_REACH: f32 = 336.0;
const SLOT_TOLERANCE: f32 = 20.0;
const BOOK_EYE: f32 = 700.0;
const BOOK_INNER: f32 = 130.0;
const BOOK_MIDDLE: f32 = 235.0;
const BOOK_OUTER: f32 = 340.0;
const BOOK_ROWS: [f32; 3] = [154.0, 0.0, -154.0];
const BOOK_ANGLE: [f32; 4] = [0.30, 0.45, 0.60, 0.80];
const BOOK_PLACES: [[usize; 2]; 5] = [[0, 0], [0, 2], [1, 1], [2, 0], [2, 2]];
const BALL_RADIUS: [f32; 4] = [900.0, 620.0, 460.0, 360.0];
const BALL_ZOOM: [f32; 4] = [1.04, 1.08, 1.11, 1.14];
const BALL_EYE: f32 = 0.6;
const BOWL_BACK: f32 = 0.75;
const PLACE_STEP: f32 = 1.0 / 15.0;

/// Where an open folder's ten icons rest, in its icon container.
pub const FOLDER_SLOTS: [[f32; 2]; 10] = [
    [-200.0, 124.0],
    [0.0, 124.0],
    [200.0, 124.0],
    [-300.0, -16.0],
    [-100.0, -16.0],
    [100.0, -16.0],
    [300.0, -16.0],
    [-200.0, -156.0],
    [0.0, -156.0],
    [200.0, -156.0],
];

/// The grids icons rest on: the home screen's and an open folder's (centre y, reach).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grid {
    Home,
    Folder,
}

impl Grid {
    fn slots(self) -> &'static [[f32; 2]; 10] {
        match self {
            Grid::Home => &HOME_SLOTS,
            Grid::Folder => &FOLDER_SLOTS,
        }
    }
    fn cy(self) -> f32 {
        match self {
            Grid::Home => 4.0,
            Grid::Folder => -16.0,
        }
    }
    fn reach(self) -> f32 {
        match self {
            Grid::Home => 336.0,
            Grid::Folder => 300.0,
        }
    }
}

fn grid_slot(grid: Grid, bx: f32, by: f32) -> Option<usize> {
    grid.slots().iter().position(|s| {
        let (dx, dy) = (bx - s[0], by - s[1]);
        dx * dx + dy * dy <= SLOT_TOLERANCE * SLOT_TOLERANCE
    })
}

fn place_book(strength: usize, slot: usize) -> Placement {
    let angle = BOOK_ANGLE[strength];
    let side = if slot < 5 { -1.0 } else { 1.0 };
    let [row, col] = BOOK_PLACES[slot % 5];
    let outer = if side < 0.0 { col == 0 } else { col == 2 };
    let u = if col == 1 {
        BOOK_MIDDLE
    } else if outer {
        BOOK_OUTER
    } else {
        BOOK_INNER
    };
    let (s, co) = angle.sin_cos();
    let z = (u - BOOK_OUTER) * s;
    let scale = BOOK_EYE / (BOOK_EYE - z);
    Placement { x: side * u * co * scale, y: BOOK_ROWS[row] * scale, s: scale, rx: 0.0, ry: -side * angle }
}

fn ball_project(strength: usize, inside: bool, r: f32) -> (f32, f32) {
    let radius = BALL_RADIUS[strength];
    let eye = BALL_EYE * radius;
    let theta = r / radius;
    let rho = radius * theta.sin();
    let depth = radius * (1.0 - theta.cos());
    let scale = if !inside {
        BALL_ZOOM[strength] * eye / (eye + depth)
    } else {
        let back = BOWL_BACK * radius * (1.0 - (HOME_REACH / radius).cos());
        eye / (eye + back - depth)
    };
    (rho * scale, scale)
}

fn place_ball(strength: usize, inside: bool, dx: f32, dy: f32) -> Placement {
    let r = (dx * dx + dy * dy).max(0.0).sqrt();
    let (drawn, scale) = ball_project(strength, inside, r);
    let k = if r > 0.5 { drawn / r } else { scale };
    let mut wide = 1.0;
    if !inside {
        let stretch = ball_project(strength, true, HOME_REACH).0 / ball_project(strength, false, HOME_REACH).0;
        let f = dx / HOME_REACH;
        wide = 1.0 + (stretch - 1.0) * f * f;
    }
    let theta = r / BALL_RADIUS[strength];
    let tx = if r > 0.5 { theta * dx / r } else { 0.0 };
    let ty = if r > 0.5 { theta * dy / r } else { 0.0 };
    let sign = if inside { -1.0 } else { 1.0 };
    Placement { x: dx * k * wide, y: dy * k, s: scale, rx: -sign * ty, ry: sign * tx }
}

/// A layout is designed on the home grid and scaled to a folder's.
fn place_icon(grid: Grid, layout: u8, strength: u8, bx: f32, by: f32) -> Option<Placement> {
    let strength = if strength < 4 { strength as usize } else { 1 };
    let unit = grid.reach() / HOME_REACH;
    let (dx, dy) = (bx / unit, (by - grid.cy()) / unit);
    let p = match layout {
        1 => place_book(strength, grid_slot(grid, bx, by)?),
        2 => place_ball(strength, false, dx, dy),
        3 => place_ball(strength, true, dx, dy),
        _ => return None,
    };
    Some(Placement { x: p.x * unit, y: grid.cy() + p.y * unit, ..p })
}

// ------------------------------------------------------------------ Motion Depth

const DEPTH_REST: f32 = 0.003;
const DEPTH_PX: f32 = 40.0;
const DEPTH_TURN_K: f32 = 0.5;
const DEPTH_MAX_TURN: f32 = 0.3;

fn depth_apply(x: &mut Xform, style: u8, strength: u8, shown_x: f32, shown_y: f32) {
    let k = [0.5, 1.0, 1.6, 2.4].get(strength as usize).copied().unwrap_or(1.0);
    if style != 2 {
        x.x += DEPTH_PX * k * shown_y.tan();
        x.y -= DEPTH_PX * k * shown_x.tan();
    }
    if style != 1 {
        x.rx -= (shown_x * k * DEPTH_TURN_K).clamp(-DEPTH_MAX_TURN, DEPTH_MAX_TURN);
        x.ry -= (shown_y * k * DEPTH_TURN_K).clamp(-DEPTH_MAX_TURN, DEPTH_MAX_TURN);
    }
}

// ------------------------------------------------------------------ each frame

fn page_follows(fx: usize) -> bool {
    matches!(fx, FX_STAY_PUT | FX_VORTEX | FX_CUBE_OUT | FX_CUBE_IN | FX_HINGE | FX_CARD | FX_FADE)
}

/// One home page this frame: where it is (`d`, 0 in front, Paf's y up) and how its own
/// container (icons and effects as one card) is moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageOut {
    pub d: f32,
    pub card: Xform,
}

/// One icon this frame, in its page's container: what the plugin sets on its widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconOut {
    pub x: f32,
    pub y: f32,
    pub sx: f32,
    pub sy: f32,
    pub rx: f32,
    pub ry: f32,
    pub rz: f32,
    pub alpha: f32,
}

/// The animation state of one home screen (the plugin keeps it across frames).
#[derive(Default)]
pub struct Home {
    rng: u32,
    was_moving: bool,
    origin: Option<usize>,
    swipe_dir: f32,
    random_pick: Vec<usize>,
    view_layout: u8,
    view_strength: u8,
    master: f32,
    /// each icon's way into the layout (None: not animated last frame)
    place: Vec<Option<f32>>,
}

impl Home {
    pub fn new() -> Home {
        Home { rng: 0x1234_5678, view_strength: 1, ..Home::default() }
    }

    /// The Motion Depth the theme asks for has moved the icons off level.
    pub fn depth_moving(h: &HomeAnims, shown: (f32, f32)) -> bool {
        h.depth_style != 0 && (shown.0.abs() > DEPTH_REST || shown.1.abs() > DEPTH_REST)
    }

    /// Steps one frame of `dt` seconds. `plane_y`: how far the pages have scrolled (page n,
    /// 0-based, is in front at n * PAGE_H); `pages`: home pages; `icons`: each icon's page
    /// (0-based) and grid slot; `shown`: the Vita's turn as Motion Depth sees it.
    pub fn frame(&mut self, h: &HomeAnims, plane_y: f32, pages: usize, icons: &[(usize, usize)], shown: (f32, f32), dt: f32) -> (Vec<PageOut>, Vec<IconOut>) {
        let frames = (dt * 60.0).clamp(0.0, 4.0);
        let d_of = |k: usize| plane_y - k as f32 * PAGE_H;
        let front = (0..pages).min_by(|a, b| d_of(*a).abs().total_cmp(&d_of(*b).abs()));

        let depth_moving = Home::depth_moving(h, shown);
        // the layout eased in and out as a whole (a new one waits for the old to ease out)
        let want = h.layout != 0;
        if self.master <= 0.0 && want && (self.view_layout != h.layout || self.view_strength != h.layout_strength) {
            self.view_layout = h.layout;
            self.view_strength = h.layout_strength;
        }
        let target = if want && self.view_layout == h.layout && self.view_strength == h.layout_strength { 1.0 } else { 0.0 };
        if self.master < target {
            self.master = (self.master + PLACE_STEP * frames).min(target);
        } else if self.master > target {
            self.master = (self.master - PLACE_STEP * frames).max(target);
        }
        let place_run = want || self.master > 0.0;

        let nearest = (plane_y / PAGE_H).round() * PAGE_H;
        let moving = (plane_y - nearest).abs() > REST_EPSILON;
        let started = moving && !self.was_moving;
        self.was_moving = moving;
        if started {
            self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.random_pick = h.anims.iter().map(|a| if a.fx.is_empty() { 0 } else { ((self.rng >> 8) % a.fx.len() as u32) as usize }).collect();
            self.origin = front;
        }
        if !moving {
            self.origin = None;
            self.swipe_dir = 0.0;
        } else if let Some(o) = self.origin {
            let od = d_of(o);
            if od > 8.0 {
                self.swipe_dir = 1.0;
            } else if od < -8.0 {
                self.swipe_dir = -1.0;
            }
        }
        // one animation per swipe: the page you swipe to's, for both pages
        let mut swipe_anim: Option<&Anim> = None;
        if moving && self.swipe_dir != 0.0 {
            for k in 0..pages {
                let d = d_of(k);
                if Some(k) != self.origin && d.abs() < PAGE_H - REST_EPSILON && d * self.swipe_dir < 0.0 {
                    swipe_anim = h.for_page(k + 1);
                    break;
                }
            }
        }

        self.place.resize(icons.len(), None);
        let mut out_pages = Vec::with_capacity(pages);
        for k in 0..pages {
            let d = d_of(k);
            let on_screen = d.abs() > REST_EPSILON && d.abs() < PAGE_H - REST_EPSILON;
            let a = if moving && on_screen { swipe_anim } else { None };
            let fx: Vec<usize> = match a {
                Some(a) if a.random && !a.fx.is_empty() => {
                    let i = h.anims.iter().position(|x| std::ptr::eq(x, a)).unwrap_or(0);
                    vec![a.fx[self.random_pick.get(i).copied().unwrap_or(0) % a.fx.len()]]
                }
                Some(a) => a.fx.clone(),
                None => Vec::new(),
            };
            let fading = a.is_some_and(|a| a.fade_out != 0) && Some(k) == self.origin;
            let arriving = a.is_some_and(|a| a.fade_in != 0) && self.origin.is_some() && Some(k) != self.origin;
            let page_mode = a.is_some() && (fading || arriving || fx.iter().any(|f| page_follows(*f) || *f == FX_SCATTER));
            let card = match a {
                Some(a) if page_mode => page_xform(a, &fx, fading, arriving, d),
                _ => Xform::IDENTITY,
            };
            out_pages.push(PageOut { d, card });
        }

        let mut out_icons = Vec::with_capacity(icons.len());
        for (i, &(k, slot)) in icons.iter().enumerate() {
            let [bx, by] = HOME_SLOTS[slot.min(9)];
            let rest = IconOut { x: bx, y: by, sx: 1.0, sy: 1.0, rx: 0.0, ry: 0.0, rz: 0.0, alpha: 1.0 };
            if k >= pages {
                self.place[i] = None;
                out_icons.push(rest);
                continue;
            }
            let d = d_of(k);
            let on_screen = d.abs() > REST_EPSILON && d.abs() < PAGE_H - REST_EPSILON;
            let near = d.abs() < PAGE_H - REST_EPSILON;
            let a = if moving && on_screen { swipe_anim } else { None };
            let fx: Vec<usize> = match a {
                Some(a) if a.random && !a.fx.is_empty() => {
                    let j = h.anims.iter().position(|x| std::ptr::eq(x, a)).unwrap_or(0);
                    vec![a.fx[self.random_pick.get(j).copied().unwrap_or(0) % a.fx.len()]]
                }
                Some(a) => a.fx.clone(),
                None => Vec::new(),
            };
            let ifx: Vec<usize> = fx.iter().copied().filter(|f| !page_follows(*f)).collect();
            let scrolling = a.is_some() && !ifx.is_empty();
            let tilting = depth_moving && near;
            let placing = place_run && near;
            if !(scrolling || tilting || placing) {
                self.place[i] = None;
                out_icons.push(rest);
                continue;
            }
            let instant = d.abs() > REST_EPSILON;
            let a_used = if scrolling { a } else { None };
            let plain = Anim::default();
            let an = a_used.unwrap_or(&plain);
            let c = IconCtx {
                bx,
                by,
                d,
                p: ease_p(d / PAGE_H, an.ease),
                span: PAGE_H,
                across: PAGE_W,
                eye: an.eye,
                spread: an.spread,
                seed: ((bx as i32).wrapping_mul(7919).wrapping_add((by as i32).wrapping_mul(104_729))) as u32,
                tilt: an.tilt,
                dir: self.swipe_dir,
                incoming: self.swipe_dir != 0.0 && d * self.swipe_dir < 0.0,
            };
            let mut c = c;
            let mut kk = 0.0;
            let mut pl = Placement { x: bx, y: by, s: 1.0, rx: 0.0, ry: 0.0 };
            if placing {
                let p = match self.place[i] {
                    None => {
                        if instant {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    Some(p) => (p + PLACE_STEP * frames).min(1.0),
                };
                self.place[i] = Some(p);
                if let Some(x) = place_icon(Grid::Home, self.view_layout, self.view_strength, bx, by) {
                    pl = x;
                    kk = smooth(p) * smooth(self.master);
                }
            } else {
                self.place[i] = Some(0.0);
            }
            c.bx += (pl.x - c.bx) * kk;
            c.by += (pl.y - c.by) * kk;
            let place_scale = 1.0 + (pl.s - 1.0) * kk;
            let mut x = xform_identity(&c);
            let nfx = if scrolling { ifx.len() } else { 0 };
            for f in ifx.iter().take(nfx) {
                effect_apply(*f, &mut x, &c);
            }
            effect_intensity(&mut x, &c, an.intensity);
            if a_used.is_some_and(|a| a.overlap_fade) && nfx > 0 {
                x.alpha *= overlap_alpha(x.y - d, d);
            }
            if tilting {
                depth_apply(&mut x, h.depth_style, h.depth_strength, shown.0, shown.1);
            }
            out_icons.push(IconOut {
                x: x.x,
                y: x.y - d,
                sx: x.sx * place_scale,
                sy: x.sy * place_scale,
                rx: x.rx + pl.rx * kk,
                ry: x.ry + pl.ry * kk,
                rz: x.rz,
                alpha: x.alpha,
            });
        }
        (out_pages, out_icons)
    }
}

// ------------------------------------------------------------------ an open folder

/// An open folder's icons: once it has opened (SceShell no longer moving them) they take the
/// folders' layout, eased in as a whole and icon by icon; they rest upright at full size.
#[derive(Default)]
pub struct FolderView {
    layout: u8,
    strength: u8,
    master: f32,
    place: Vec<Option<f32>>,
}

impl FolderView {
    /// `settled`: the folder is fully open; `n` icons on FOLDER_SLOTS. Each icon's widget.
    pub fn frame(&mut self, h: &HomeAnims, n: usize, settled: bool, dt: f32) -> Vec<IconOut> {
        let frames = (dt * 60.0).clamp(0.0, 4.0);
        let want = h.folder_layout != 0;
        if self.master <= 0.0 && want && (self.layout != h.folder_layout || self.strength != h.folder_strength) {
            self.layout = h.folder_layout;
            self.strength = h.folder_strength;
        }
        let target = if want && self.layout == h.folder_layout && self.strength == h.folder_strength { 1.0 } else { 0.0 };
        if self.master < target {
            self.master = (self.master + PLACE_STEP * frames).min(target);
        } else if self.master > target {
            self.master = (self.master - PLACE_STEP * frames).max(target);
        }
        let run = (want || self.master > 0.0) && settled;
        self.place.resize(n, None);
        (0..n)
            .map(|i| {
                let [bx, by] = FOLDER_SLOTS[i.min(9)];
                let rest = IconOut { x: bx, y: by, sx: 1.0, sy: 1.0, rx: 0.0, ry: 0.0, rz: 0.0, alpha: 1.0 };
                if !run {
                    self.place[i] = None;
                    return rest;
                }
                let p = match self.place[i] {
                    None => 0.0,
                    Some(p) => (p + PLACE_STEP * frames).min(1.0),
                };
                self.place[i] = Some(p);
                let Some(pl) = place_icon(Grid::Folder, self.layout, self.strength, bx, by) else { return rest };
                let k = smooth(p) * smooth(self.master);
                let s = 1.0 + (pl.s - 1.0) * k;
                IconOut { x: bx + (pl.x - bx) * k, y: by + (pl.y - by) * k, sx: s, sy: s, rx: pl.rx * k, ry: pl.ry * k, rz: 0.0, alpha: 1.0 }
            })
            .collect()
    }
}

// ------------------------------------------------------------------ App Page Animation

pub const APP_PAGE_STEP: f32 = 960.0;

/// A LiveArea strip page this frame, on the screen: its centre's offset (Paf x right, y up),
/// scale, turn and alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripPage {
    pub x: f32,
    pub y: f32,
    pub sx: f32,
    pub sy: f32,
    pub rx: f32,
    pub ry: f32,
    pub rz: f32,
    pub alpha: f32,
}

/// The home screen and the opened apps' LiveArea pages: one strip sliding sideways; while it
/// moves each page turns, moves and fades as one card by the theme's AppPageAnimation.
#[derive(Default)]
pub struct AppStrip {
    was_moving: bool,
    origin: Option<usize>,
    dir: i32,
    random_effect: Option<usize>,
    rng: u32,
}

fn key_eval(tr: &[PageKey], s: f32) -> PageKey {
    let n = tr.len();
    if s <= tr[0].at || n == 1 {
        return tr[0];
    }
    if s >= tr[n - 1].at {
        return tr[n - 1];
    }
    let mut i = 0;
    while i < n - 2 && s >= tr[i + 1].at {
        i += 1;
    }
    let (a, b) = (tr[i], tr[i + 1]);
    let span = b.at - a.at;
    let u = if span > 0.0001 { (s - a.at) / span } else { 1.0 };
    let u = if b.ease == 5 {
        if u < 1.0 {
            0.0
        } else {
            1.0
        }
    } else {
        ease_p(u, b.ease)
    };
    let l = |x: f32, y: f32| x + (y - x) * u;
    PageKey {
        x: l(a.x, b.x),
        y: l(a.y, b.y),
        scale: l(a.scale, b.scale),
        rx: l(a.rx, b.rx),
        ry: l(a.ry, b.ry),
        rz: l(a.rz, b.rz),
        alpha: l(a.alpha, b.alpha),
        slide: l(a.slide, b.slide),
        ..b
    }
}

impl AppStrip {
    /// `d`: each strip page's offset from the front (0 in front, APP_PAGE_STEP to the right),
    /// in strip order. The pages as drawn this frame.
    pub fn frame(&mut self, h: &HomeAnims, d: &[f32]) -> Vec<StripPage> {
        let rest = |d: f32| StripPage { x: d, y: 0.0, sx: 1.0, sy: 1.0, rx: 0.0, ry: 0.0, rz: 0.0, alpha: 1.0 };
        let moving = d.iter().all(|v| (v - (v / APP_PAGE_STEP).round() * APP_PAGE_STEP).abs() > REST_EPSILON) && !d.is_empty();
        let started = moving && !self.was_moving;
        self.was_moving = moving;
        let keys = h.app_keys.as_ref();
        let a = if keys.is_some() { None } else { h.app.as_ref() };
        let active = (a.is_some() || keys.is_some()) && moving;
        if !moving {
            self.origin = None;
            self.dir = 0;
        } else if started {
            self.dir = 0;
            self.origin = (0..d.len()).min_by(|x, y| d[*x].abs().total_cmp(&d[*y].abs()));
        }
        if moving && self.dir == 0 {
            if let Some(o) = self.origin {
                self.dir = if d[o] < -8.0 {
                    1
                } else if d[o] > 8.0 {
                    -1
                } else {
                    0
                };
            }
        }
        let mut effect = None;
        if let (true, Some(a)) = (active, a) {
            if !a.fx.is_empty() {
                effect = Some(if !a.random {
                    a.fx[0]
                } else {
                    if started || self.random_effect.is_none() {
                        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        self.random_effect = Some(a.fx[((self.rng >> 8) % a.fx.len() as u32) as usize]);
                    }
                    self.random_effect.unwrap_or(a.fx[0])
                });
            }
        }
        d.iter()
            .enumerate()
            .map(|(i, &d)| {
                let on_screen = d.abs() > REST_EPSILON && d.abs() < APP_PAGE_STEP - REST_EPSILON;
                if !active || !on_screen {
                    return rest(d);
                }
                if let Some(keys) = keys {
                    let leaving = Some(i) == self.origin;
                    if self.dir == 0 {
                        return rest(d);
                    }
                    let tr = &keys[if self.dir > 0 { 0 } else { 2 } + if leaving { 0 } else { 1 }];
                    if tr.is_empty() {
                        return rest(d);
                    }
                    let gone = d.abs() / APP_PAGE_STEP;
                    let v = key_eval(tr, (if leaving { gone } else { 1.0 - gone }).clamp(0.0, 1.0));
                    return StripPage { x: v.slide * d + v.x, y: v.y, sx: v.scale, sy: v.scale, rx: v.rx, ry: v.ry, rz: v.rz, alpha: v.alpha };
                }
                let Some(a) = a else { return rest(d) };
                let fade = if a.fade_out != 0 && Some(i) == self.origin {
                    Some(fade_out_alpha(d.abs() / APP_PAGE_STEP, a.fade_out))
                } else if a.fade_in != 0 && Some(i) != self.origin {
                    Some(fade_in_alpha(d.abs() / APP_PAGE_STEP, a.fade_in))
                } else {
                    None
                };
                if effect.is_none() && fade.is_none() {
                    return rest(d);
                }
                // in the effects' own terms the page scrolls up and down: run them so, then turn it sideways
                let c = IconCtx {
                    bx: 0.0,
                    by: 0.0,
                    d,
                    p: ease_p(d / APP_PAGE_STEP, a.ease),
                    span: APP_PAGE_STEP,
                    across: PAGE_H,
                    eye: PERSPECTIVE,
                    spread: 0.5,
                    dir: 0.0,
                    incoming: false,
                    seed: i as u32,
                    tilt: true,
                };
                let mut x = xform_identity(&c);
                if let Some(e) = effect {
                    effect_apply(e, &mut x, &c);
                }
                effect_intensity(&mut x, &c, a.intensity);
                x.alpha *= fade.unwrap_or(1.0);
                StripPage { x: x.y, y: x.x, sx: x.sy, sy: x.sx, rx: 0.0, ry: -x.rx, rz: -x.rz, alpha: x.alpha }
            })
            .collect()
    }
}

fn page_xform(a: &Anim, fx: &[usize], fading: bool, arriving: bool, d: f32) -> Xform {
    let c = IconCtx {
        bx: 0.0,
        by: 0.0,
        d,
        p: ease_p(d / PAGE_H, a.ease),
        span: PAGE_H,
        across: PAGE_W,
        eye: a.eye,
        spread: a.spread,
        dir: 0.0,
        incoming: false,
        seed: 0,
        tilt: a.tilt,
    };
    let mut x = xform_identity(&c);
    for f in fx {
        if page_follows(*f) {
            effect_apply(*f, &mut x, &c);
        } else if *f == FX_SCATTER {
            x.alpha *= 1.0 - c.p.abs();
        }
    }
    effect_intensity(&mut x, &c, a.intensity);
    if fading {
        x.alpha *= fade_out_alpha((d / PAGE_H).abs(), a.fade_out);
    }
    if arriving {
        x.alpha *= fade_in_alpha((d / PAGE_H).abs(), a.fade_in);
    }
    // the card is placed at (x, y - d) in its page
    Xform { y: x.y - d, ..x }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anims(effects: &str) -> HomeAnims {
        HomeAnims {
            anims: vec![Anim { id: 1, fx: effects.split_whitespace().map(|e| ps::SCROLL_EFFECTS.iter().position(|x| *x == e).unwrap()).collect(), ..Anim::default() }],
            default: 1,
            pages: vec![None; 10],
            ..HomeAnims::default()
        }
    }

    #[test]
    fn at_rest_the_icons_sit_on_the_grid() {
        let mut home = Home::new();
        let (pages, icons) = home.frame(&anims("cube_in"), 0.0, 2, &[(0, 0), (1, 5)], (0.0, 0.0), 1.0 / 60.0);
        assert_eq!(pages[0].card, Xform::IDENTITY);
        assert_eq!((icons[0].x, icons[0].y, icons[0].alpha), (-229.0, 158.0, 1.0));
        assert_eq!((icons[1].x, icons[1].y), (112.0, 4.0));
    }

    #[test]
    fn a_cube_turns_both_pages_as_cards() {
        let mut home = Home::new();
        let h = anims("cube_in");
        home.frame(&h, 0.0, 2, &[], (0.0, 0.0), 1.0 / 60.0);
        let (pages, _) = home.frame(&h, 128.0, 2, &[], (0.0, 0.0), 1.0 / 60.0);
        // a quarter of the way: the leaving page turned by p * pi/2, the arriving one the other way
        assert!((pages[0].card.rx - 0.25 * HALF_PI).abs() < 1e-5, "{:?}", pages[0].card);
        assert!((pages[1].card.rx + 0.75 * HALF_PI).abs() < 1e-5, "{:?}", pages[1].card);
    }

    #[test]
    fn stairs_move_icons_one_by_one() {
        let mut home = Home::new();
        let h = anims("stairs");
        home.frame(&h, 0.0, 2, &[(0, 3), (0, 6)], (0.0, 0.0), 1.0 / 60.0);
        let (_, icons) = home.frame(&h, 200.0, 2, &[(0, 3), (0, 6)], (0.0, 0.0), 1.0 / 60.0);
        // the left icon leaves before the right one
        assert!(icons[0].y > icons[1].y, "{icons:?}");
    }

    #[test]
    fn an_open_folder_takes_its_layout_once_open() {
        let h = HomeAnims { folder_layout: 1, folder_strength: 1, ..HomeAnims::default() };
        let mut f = FolderView::default();
        // still opening: on the grid
        assert_eq!(f.frame(&h, 3, false, 1.0 / 60.0)[0].x, FOLDER_SLOTS[0][0]);
        let mut last = Vec::new();
        for _ in 0..40 {
            last = f.frame(&h, 3, true, 1.0 / 60.0);
        }
        let pl = place_icon(Grid::Folder, 1, 1, FOLDER_SLOTS[0][0], FOLDER_SLOTS[0][1]).unwrap();
        assert!((last[0].x - pl.x).abs() < 1e-3 && last[0].ry != 0.0, "{:?}", last[0]);
    }

    #[test]
    fn app_pages_turn_while_the_strip_moves() {
        let h = HomeAnims { app: Some(Anim { fx: vec![FX_CUBE_IN], ..Anim::default() }), ..HomeAnims::default() };
        let mut s = AppStrip::default();
        assert_eq!(s.frame(&h, &[0.0, 960.0])[1].x, 960.0);
        let pages = s.frame(&h, &[-240.0, 720.0]);
        // the home screen leaving to the left turns about the vertical axis, the app arriving too
        assert!(pages[0].ry.abs() > 0.1 && pages[1].ry.abs() > 0.1, "{pages:?}");
        assert!(pages[0].x < 0.0 && pages[1].x > 0.0);
    }

    #[test]
    fn a_hand_made_swipe_follows_its_keys() {
        use crate::theme::XmlNode;
        let el = |name: &str, attrs: &[(&str, &str)], children: Vec<XmlNode>| XmlNode::Element {
            name: name.into(),
            attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            text: String::new(),
            children,
        };
        let n = el(
            "AppPageAnimation",
            &[],
            vec![el("Forward", &[], vec![el("Leaving", &[], vec![el("Key", &[("at", "0")], vec![]), el("Key", &[("at", "1"), ("scale", "0.5"), ("alpha", "0")], vec![])])])],
        );
        let t = app_tracks(&n).unwrap();
        assert_eq!(t[0].len(), 2);
        assert_eq!(key_eval(&t[0], 0.5).scale, 0.75);
        // Back mirrored from Forward
        assert_eq!(t[2].len(), 2);
    }

    #[test]
    fn a_sphere_layout_eases_in() {
        let mut home = Home::new();
        let h = HomeAnims { layout: 2, layout_strength: 1, pages: vec![None; 10], ..HomeAnims::default() };
        let mut last = HOME_SLOTS[0][0];
        for _ in 0..40 {
            let (_, icons) = home.frame(&h, 0.0, 1, &[(0, 0)], (0.0, 0.0), 1.0 / 60.0);
            last = icons[0].x;
        }
        let pl = place_icon(Grid::Home, 2, 1, HOME_SLOTS[0][0], HOME_SLOTS[0][1]).unwrap();
        assert!((last - pl.x).abs() < 1e-3);
    }
}
