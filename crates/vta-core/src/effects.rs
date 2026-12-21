//! The plugin's effects, as the app edits and previews them: an `<Effect>` from
//! `m_vtaExtensions/m_effects` read into a model, written back, and simulated with the
//! plugin's own maths (vtatheme `fx.c` / `xml.c`), so the preview moves the way the Vita does.
//!
//! Screen units are pixels on the Vita's 960x544 screen, origin top-left, y down; angles in
//! degrees, 0 = right, 90 = up; ranges are "min max" (one number = both).

use crate::theme::{PluginData, XmlNode};

/// Particles alive at once, per effect (the plugin's `FX_MAX_SPRITES`).
pub const MAX_SPRITES: usize = 32;
/// Seconds simulated when a page comes into view (`FX_PREWARM_MAX`).
pub const PREWARM_MAX: f32 = 8.0;
/// The page band below the 32 px status bar; particles fade out near its edges.
pub const PAGE_TOP: f32 = 32.0;
pub const PAGE_BOTTOM: f32 = 544.0;
pub const EDGE_FADE: f32 = 24.0;
pub const SCREEN_W: f32 = 960.0;
pub const SCREEN_H: f32 = 544.0;

/// Where an effect is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attach {
    /// Scrolls with its page.
    Page,
    /// Stays like the wave, in front of the page image.
    Background,
    /// Stays like the wave, behind the page image.
    BehindImage,
}

/// A particle `<Effect>` with its `<Emitter>`: every value the plugin reads, with its defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Emitter {
    pub id: i32,
    pub image: String,
    pub attach: Attach,
    /// In front of the icons (`depth="front"`).
    pub front: bool,
    pub hide_wave: bool,
    /// `start="afterFade"`: held still while the page fades in.
    pub start_after_fade: bool,
    /// A page appears mid-flight (`prewarm="0"`: starts empty).
    pub prewarm: bool,
    pub max: u32,
    pub rate: f32,
    pub life: [f32; 2],
    /// Spawn rectangle: x y w h.
    pub area: [f32; 4],
    pub speed: [f32; 2],
    pub angle: [f32; 2],
    pub gravity: [f32; 2],
    pub size: [f32; 2],
    pub grow: f32,
    pub spin: [f32; 2],
    /// Opacity at birth and at death.
    pub alpha: [f32; 2],
    pub fade_in: f32,
    pub color: [f32; 3],
    /// `pulse="band size alpha"` on the Effect (read only; written as it was): (band, size, alpha).
    pub pulse: Option<(usize, f32, f32)>,
    /// `musicRate="band amount"` on the Effect (read only): (band, amount).
    pub music_rate: Option<(usize, f32)>,
}

/// A music setting `"band n..."` as the plugin reads it: the band (`MB_*`: level bass mid treble
/// beat peak, then bar0..bar15) and `n` numbers (missing ones 0), clamped to -1..10. None: off.
pub fn band_attr(attrs: &[(String, String)], name: &str, n: usize) -> Option<(usize, Vec<f32>)> {
    let v = attr(attrs, name)?.trim();
    let (w, rest) = v.split_once(char::is_whitespace).unwrap_or((v, ""));
    let band = match crate::plugin_settings::MUSIC_BANDS.iter().position(|b| *b == w) {
        Some(i) => i,
        None => {
            let k = w.strip_prefix("bar").filter(|k| (1..=2).contains(&k.len()) && k.bytes().all(|c| c.is_ascii_digit()))?;
            let k: usize = k.parse().ok()?;
            if k >= 16 {
                return None;
            }
            crate::plugin_settings::MUSIC_BANDS.len() + k
        }
    };
    let mut nums = floats(rest);
    nums.resize(n, 0.0);
    Some((band, nums.into_iter().map(|x| x.clamp(-1.0, 10.0)).collect()))
}

impl Default for Emitter {
    /// The plugin's defaults: a gentle drift up from the bottom edge.
    fn default() -> Self {
        Emitter {
            id: 1,
            image: String::new(),
            attach: Attach::Page,
            front: false,
            hide_wave: false,
            start_after_fade: false,
            prewarm: true,
            max: 16,
            rate: 4.0,
            life: [3.0, 5.0],
            area: [0.0, 544.0, 960.0, 0.0],
            speed: [30.0, 60.0],
            angle: [80.0, 100.0],
            gravity: [0.0, 0.0],
            size: [16.0, 24.0],
            grow: 1.0,
            spin: [0.0, 0.0],
            alpha: [1.0, 0.0],
            fade_in: 0.3,
            color: [1.0, 1.0, 1.0],
            pulse: None,
            music_rate: None,
        }
    }
}

fn floats(s: &str) -> Vec<f32> {
    s.split_whitespace().map_while(|w| w.parse::<f32>().ok()).filter(|v| v.is_finite()).collect()
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn word(attrs: &[(String, String)], name: &str, w: &str) -> bool {
    attr(attrs, name).is_some_and(|v| v.trim() == w)
}

fn read_range(attrs: &[(String, String)], name: &str, r: &mut [f32; 2]) {
    if let Some(v) = attr(attrs, name).map(floats) {
        match v.len() {
            0 => {}
            1 => *r = [v[0], v[0]],
            _ => *r = [v[0], v[1]],
        }
    }
}

fn read_float(attrs: &[(String, String)], name: &str, v: &mut f32, lo: f32, hi: f32) {
    if let Some(&x) = attr(attrs, name).map(floats).as_ref().and_then(|f| f.first()) {
        if x >= lo && x <= hi {
            *v = x;
        }
    }
}

/// A number as the app writes it: no trailing zeros, no "-0".
pub fn fmt_num(v: f32) -> String {
    let v = if v.abs() < 0.00005 { 0.0 } else { v };
    let s = format!("{:.4}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

fn fmt_range(r: [f32; 2]) -> String {
    if r[0] == r[1] { fmt_num(r[0]) } else { format!("{} {}", fmt_num(r[0]), fmt_num(r[1])) }
}

fn fmt_list(v: &[f32]) -> String {
    v.iter().map(|x| fmt_num(*x)).collect::<Vec<_>>().join(" ")
}

fn child<'a>(children: &'a [XmlNode], name: &str) -> Option<&'a XmlNode> {
    children.iter().find(|c| matches!(c, XmlNode::Element { name: n, .. } if n == name))
}

impl Emitter {
    /// Reads an `<Effect>` that is a particle emitter (has an `<Emitter>`, no `<WaveRender>`,
    /// `<Tracks>` or `<Bars>`). `None` for other effects, or one the plugin would skip.
    pub fn read(effect: &XmlNode) -> Option<Emitter> {
        let XmlNode::Element { name, attrs, children, .. } = effect else { return None };
        if name != "Effect" {
            return None;
        }
        let XmlNode::Element { attrs: em, .. } = child(children, "Emitter")? else { return None };
        let id = attr(attrs, "id")?.trim().parse::<i32>().ok().filter(|&i| i > 0)?;
        let image = attr(attrs, "image")?.to_string();
        if image.is_empty() || image.contains("..") || image.starts_with('/') || image.contains(':') {
            return None;
        }
        let mut e = Emitter { id, image, ..Emitter::default() };
        e.front = word(attrs, "depth", "front");
        e.hide_wave = word(attrs, "hideWave", "1");
        let background =
            if attr(attrs, "attach").is_some() { word(attrs, "attach", "background") } else { e.hide_wave };
        e.attach = match (background, word(attrs, "depth", "behindImage")) {
            (false, _) => Attach::Page,
            (true, false) => Attach::Background,
            (true, true) => Attach::BehindImage,
        };
        e.start_after_fade = word(attrs, "start", "afterFade");
        e.prewarm = !word(attrs, "prewarm", "0");
        let mut mx = e.max as f32;
        read_float(em, "max", &mut mx, 1.0, MAX_SPRITES as f32);
        e.max = mx as u32;
        read_float(em, "rate", &mut e.rate, 0.0, 200.0);
        read_range(em, "life", &mut e.life);
        if let Some(v) = attr(em, "area").map(floats) {
            if v.len() >= 4 {
                e.area = [v[0], v[1], v[2], v[3]];
            }
        }
        read_range(em, "speed", &mut e.speed);
        read_range(em, "angle", &mut e.angle);
        if let Some(v) = attr(em, "gravity").map(floats) {
            if v.len() >= 2 {
                e.gravity = [v[0], v[1]];
            }
        }
        read_range(em, "size", &mut e.size);
        read_float(em, "grow", &mut e.grow, 0.0, 20.0);
        read_range(em, "spin", &mut e.spin);
        read_range(em, "alpha", &mut e.alpha);
        read_float(em, "fadeIn", &mut e.fade_in, 0.0, 10.0);
        if let Some(v) = attr(em, "color").map(floats) {
            if v.len() >= 3 {
                e.color = [v[0].clamp(0.0, 1.0), v[1].clamp(0.0, 1.0), v[2].clamp(0.0, 1.0)];
            }
        }
        e.pulse = band_attr(attrs, "pulse", 2).map(|(b, v)| (b, v[0], v[1].min(1.0)));
        e.music_rate = band_attr(attrs, "musicRate", 1).map(|(b, v)| (b, v[0]));
        Some(e)
    }

    /// Writes the model into an `<Effect>` node, keeping everything it doesn't model (music
    /// attributes, comments, other children) as it was. A fresh node is made from `Effect`.
    pub fn write(&self, effect: &mut XmlNode) {
        if !matches!(effect, XmlNode::Element { name, .. } if name == "Effect") {
            *effect = XmlNode::Element {
                name: "Effect".into(),
                attrs: Vec::new(),
                text: String::new(),
                children: Vec::new(),
            };
        }
        let XmlNode::Element { attrs, children, .. } = effect else { unreachable!() };
        set(attrs, "id", Some(self.id.to_string()));
        set(attrs, "image", Some(self.image.clone()));
        set(attrs, "hideWave", self.hide_wave.then(|| "1".into()));
        // attach defaults to the wave layer for hideWave effects: write it whenever it differs.
        let bg = self.attach != Attach::Page;
        set(attrs, "attach", (bg != self.hide_wave).then(|| if bg { "background" } else { "page" }.into()));
        let depth = match (self.attach, self.front) {
            (Attach::BehindImage, _) => Some("behindImage".into()),
            (_, true) => Some("front".into()),
            // "behind" is the default: an existing depth="behind" stays as written
            _ => attr(attrs, "depth").filter(|d| d.trim() == "behind").map(str::to_string),
        };
        set(attrs, "depth", depth);
        set(attrs, "start", self.start_after_fade.then(|| "afterFade".into()));
        set(attrs, "prewarm", (!self.prewarm).then(|| "0".into()));
        let d = Emitter::default();
        let em = match children
            .iter_mut()
            .position(|c| matches!(c, XmlNode::Element { name, .. } if name == "Emitter"))
        {
            Some(i) => &mut children[i],
            None => {
                children.push(XmlNode::Element {
                    name: "Emitter".into(),
                    attrs: Vec::new(),
                    text: String::new(),
                    children: Vec::new(),
                });
                children.last_mut().unwrap()
            }
        };
        let XmlNode::Element { attrs: a, .. } = em else { unreachable!() };
        let r = |v: [f32; 2], dv: [f32; 2]| (v != dv).then(|| fmt_range(v));
        set(a, "max", (self.max != d.max).then(|| self.max.to_string()));
        set(a, "rate", (self.rate != d.rate).then(|| fmt_num(self.rate)));
        set(a, "life", r(self.life, d.life));
        set(a, "area", (self.area != d.area).then(|| fmt_list(&self.area)));
        set(a, "speed", r(self.speed, d.speed));
        set(a, "angle", r(self.angle, d.angle));
        set(a, "gravity", (self.gravity != d.gravity).then(|| fmt_list(&self.gravity)));
        set(a, "size", r(self.size, d.size));
        set(a, "grow", (self.grow != d.grow).then(|| fmt_num(self.grow)));
        set(a, "spin", r(self.spin, d.spin));
        set(a, "alpha", r(self.alpha, d.alpha));
        set(a, "fadeIn", (self.fade_in != d.fade_in).then(|| fmt_num(self.fade_in)));
        set(a, "color", (self.color != d.color).then(|| fmt_list(&self.color)));
    }
}

/// Sets (or with `None` removes) an attribute, keeping the others' order.
fn set(attrs: &mut Vec<(String, String)>, name: &str, value: Option<String>) {
    let at = attrs.iter().position(|(k, _)| k == name);
    match (at, value) {
        (Some(i), Some(v)) => attrs[i].1 = v,
        (None, Some(v)) => attrs.push((name.to_string(), v)),
        (Some(i), None) => {
            attrs.remove(i);
        }
        (None, None) => {}
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: f32,
    life: f32,
    size: f32,
    rot: f32,
    spin: f32,
    alive: bool,
}

/// One particle as drawn this frame: a square picture of `size` px centred on (x, y), turned
/// by `rot` radians, tinted by the effect's colour, at opacity `alpha`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub rot: f32,
    pub alpha: f32,
}

/// A running emitter, stepped exactly like the plugin's `step()` / `spawn()`.
#[derive(Debug, Clone)]
pub struct EmitterSim {
    p: [Particle; MAX_SPRITES],
    carry: f32,
    rng: u32,
}

impl EmitterSim {
    /// A page coming into view: pre-warmed like the plugin's `assign()` (unless `prewarm="0"`).
    pub fn new(e: &Emitter) -> EmitterSim {
        let mut s = EmitterSim { p: [Particle::default(); MAX_SPRITES], carry: 0.0, rng: 0x9E37_79B9 };
        let warm = e.life[1].min(PREWARM_MAX);
        let mut t = 0.0;
        while t < warm {
            s.step(e, 0.05);
            t += 0.05;
        }
        if !e.prewarm {
            s.p = [Particle::default(); MAX_SPRITES];
            s.carry = 1.0; // the first particle comes at once
        }
        s
    }

    fn frand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / 16_777_216.0
    }

    fn in_range(&mut self, r: [f32; 2]) -> f32 {
        r[0] + (r[1] - r[0]) * self.frand()
    }

    fn spawn(&mut self, e: &Emitter, k: usize) {
        let x = e.area[0] + e.area[2] * self.frand();
        let y = e.area[1] + e.area[3] * self.frand();
        let a = self.in_range(e.angle).to_radians();
        let s = self.in_range(e.speed);
        let life = self.in_range(e.life);
        let size = self.in_range(e.size);
        let rot = (self.frand() * 360.0).to_radians();
        let spin = self.in_range(e.spin).to_radians();
        self.p[k] = Particle {
            x,
            y,
            vx: a.cos() * s,
            vy: -a.sin() * s, // screen y points down, 90 degrees = up
            age: 0.0,
            life,
            size,
            rot,
            spin,
            alive: true,
        };
    }

    /// Moves the particles on by `dt` seconds. `rate_boost` is the music's spawn multiplier
    /// (1 without music).
    pub fn step_with(&mut self, e: &Emitter, dt: f32, rate_boost: f32) {
        let max = (e.max as usize).min(MAX_SPRITES);
        for q in self.p[..max].iter_mut().filter(|q| q.alive) {
            q.vx += e.gravity[0] * dt;
            q.vy += e.gravity[1] * dt;
            q.x += q.vx * dt;
            q.y += q.vy * dt;
            q.rot += q.spin * dt;
            q.age += dt;
            let m = q.size * 2.0 + 64.0; // well off the screen: free the sprite early
            if q.age >= q.life
                || q.y > SCREEN_H + m
                || q.y < -m - 256.0
                || q.x < -m - 256.0
                || q.x > SCREEN_W + m + 256.0
            {
                q.alive = false;
            }
        }
        self.carry += e.rate * rate_boost * dt;
        let mut k = 0;
        while k < max && self.carry >= 1.0 {
            if !self.p[k].alive {
                self.spawn(e, k);
                self.carry -= 1.0;
            }
            k += 1;
        }
        if self.carry > 1.0 {
            self.carry = 1.0; // all particles alive: don't bank spawns
        }
    }

    pub fn step(&mut self, e: &Emitter, dt: f32) {
        self.step_with(e, dt, 1.0);
    }

    /// The particles as the plugin draws them (fx.c's draw loop), `fade` being the page's fade
    /// (1 when fully shown).
    pub fn sprites(&self, e: &Emitter, fade: f32) -> Vec<Sprite> {
        let max = (e.max as usize).min(MAX_SPRITES);
        self.p[..max]
            .iter()
            .filter(|q| q.alive)
            .map(|q| {
                let f = q.age / q.life;
                let mut a = e.alpha[0] + (e.alpha[1] - e.alpha[0]) * f;
                if e.fade_in > 0.0 && q.age < e.fade_in {
                    a *= q.age / e.fade_in;
                }
                // fade out near all four edges of the page, so nothing pokes outside it
                let edge = ((q.y - PAGE_TOP) / EDGE_FADE)
                    .min((PAGE_BOTTOM - q.y) / EDGE_FADE)
                    .min(q.x / EDGE_FADE)
                    .min((SCREEN_W - q.x) / EDGE_FADE);
                a *= edge.clamp(0.0, 1.0) * fade;
                let size = q.size * (1.0 + (e.grow - 1.0) * f);
                Sprite { x: q.x, y: q.y, size, rot: q.rot, alpha: a }
            })
            .filter(|s| s.alpha > 0.0)
            .collect()
    }
}

// ------------------------------------------------------------- the theme's effects

/// Effects one background can show at once (`FX_PER_ENTRY`).
pub const PER_PAGE: usize = 4;
/// Effect definitions in a theme (`MAX_EFFECTS`).
pub const MAX_EFFECTS: usize = 32;

fn element(name: &str, attrs: Vec<(String, String)>, text: &str) -> XmlNode {
    XmlNode::Element { name: name.into(), attrs, text: text.into(), children: Vec::new() }
}

fn is(n: &XmlNode, want: &str) -> bool {
    matches!(n, XmlNode::Element { name, .. } if name == want)
}

/// An element's first child element of that name.
pub fn child_element<'a>(n: &'a XmlNode, name: &str) -> Option<&'a XmlNode> {
    let XmlNode::Element { children, .. } = n else { return None };
    child(children, name)
}

/// The same, to change.
pub fn child_element_mut<'a>(n: &'a mut XmlNode, name: &str) -> Option<&'a mut XmlNode> {
    let XmlNode::Element { children, .. } = n else { return None };
    children.iter_mut().find(|c| is(c, name))
}

fn children_mut(n: &mut XmlNode) -> &mut Vec<XmlNode> {
    match n {
        XmlNode::Element { children, .. } => children,
        XmlNode::Comment(_) => unreachable!("a comment has no children"),
    }
}

fn effect_list(p: &PluginData) -> &[XmlNode] {
    let Some(XmlNode::Element { children, .. }) = &p.extensions else { return &[] };
    match child(children, "m_effects") {
        Some(XmlNode::Element { children, .. }) => children,
        _ => &[],
    }
}

/// The `m_vtaExtensions/m_effects` children, made when missing (the plugin is used from now on).
fn effect_list_mut(p: &mut PluginData) -> &mut Vec<XmlNode> {
    let ext = p.extensions.get_or_insert_with(|| {
        element(crate::theme::PLUGIN_HOME_TAG, vec![("version".into(), "1".into())], "")
    });
    let kids = children_mut(ext);
    let i = match kids.iter().position(|c| is(c, "m_effects")) {
        Some(i) => i,
        None => {
            kids.push(element("m_effects", Vec::new(), ""));
            kids.len() - 1
        }
    };
    children_mut(&mut kids[i])
}

fn effect_id(n: &XmlNode) -> Option<i32> {
    let XmlNode::Element { name, attrs, .. } = n else { return None };
    if name != "Effect" {
        return None;
    }
    attr(attrs, "id")?.trim().parse().ok()
}

/// Every `<Effect>` the theme defines.
pub fn all_effects(p: &PluginData) -> Vec<&XmlNode> {
    effect_list(p).iter().filter(|n| is(n, "Effect")).collect()
}

pub fn effect(p: &PluginData, id: i32) -> Option<&XmlNode> {
    effect_list(p).iter().find(|n| effect_id(n) == Some(id))
}

pub fn effect_mut(p: &mut PluginData, id: i32) -> Option<&mut XmlNode> {
    let Some(XmlNode::Element { children, .. }) = &mut p.extensions else { return None };
    let Some(XmlNode::Element { children, .. }) = children.iter_mut().find(|c| is(c, "m_effects")) else { return None };
    children.iter_mut().find(|n| effect_id(n) == Some(id))
}

/// The effect ids background `page` (1..=10) shows, in order (`m_effects`).
pub fn page_effects(p: &PluginData, page: u32) -> Vec<i32> {
    let Some(kids) = p.backgrounds.get(&page) else { return Vec::new() };
    match child(kids, "m_effects") {
        Some(XmlNode::Element { text, .. }) => floats(text)
            .into_iter()
            .take(PER_PAGE)
            .filter(|v| *v >= 1.0 && *v < 1000.0)
            .map(|v| v as i32)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn set_page_effects(p: &mut PluginData, page: u32, ids: &[i32]) {
    let kids = p.backgrounds.entry(page).or_default();
    kids.retain(|c| !is(c, "m_effects"));
    if !ids.is_empty() {
        let text = ids.iter().map(i32::to_string).collect::<Vec<_>>().join(" ");
        kids.push(element("m_effects", Vec::new(), &text));
    }
}

/// Adds an `<Effect>` (its id is replaced by a free one) and shows it on `page`.
pub fn add_effect(p: &mut PluginData, page: u32, mut node: XmlNode) -> Result<i32, String> {
    let mut ids = page_effects(p, page);
    if ids.len() >= PER_PAGE {
        return Err(format!("A page can show at most {PER_PAGE} effects."));
    }
    if all_effects(p).len() >= MAX_EFFECTS {
        return Err(format!("A theme can have at most {MAX_EFFECTS} effects."));
    }
    let id = (1..1000).find(|i| effect(p, *i).is_none()).ok_or("No free effect id.")?;
    if let XmlNode::Element { attrs, .. } = &mut node {
        set(attrs, "id", Some(id.to_string()));
    }
    effect_list_mut(p).push(node);
    ids.push(id);
    set_page_effects(p, page, &ids);
    Ok(id)
}

/// An effect that takes the stock wave's place (a `<WaveRender>`, or one with `hideWave` drawn on
/// the background): the plugin never shows a custom wave on the same page.
pub fn replaces_wave(node: &XmlNode) -> bool {
    if child_element(node, "WaveRender").is_some() {
        return true;
    }
    let XmlNode::Element { attrs, .. } = node else { return false };
    let hide = word(attrs, "hideWave", "1");
    let background = if attr(attrs, "attach").is_some() { word(attrs, "attach", "background") } else { hide };
    hide && background
}

/// The effect on `page` that takes the wave's place, if any.
pub fn page_wave_replacement(p: &PluginData, page: u32) -> Option<i32> {
    page_effects(p, page).into_iter().find(|id| effect(p, *id).is_some_and(replaces_wave))
}

/// The page's `<WaveRender>` effect, if it has one.
pub fn page_wave_render(p: &PluginData, page: u32) -> Option<i32> {
    page_effects(p, page).into_iter().find(|id| effect(p, *id).and_then(|n| child_element(n, "WaveRender")).is_some())
}

/// A wave render with one layer and the plugin's defaults, to build up from nothing.
pub fn blank_wave_render() -> XmlNode {
    let wr = element("WaveRender", vec![("area".into(), "0 150 960 320".into())], "");
    let mut wr = wr;
    children_mut(&mut wr).push(element("Layer", Vec::new(), ""));
    let mut n = element("Effect", vec![("id".into(), "1".into())], "");
    children_mut(&mut n).push(wr);
    n
}

/// An effect's definition without its id (to compare two by what they are).
fn without_id(n: &XmlNode) -> XmlNode {
    let mut n = n.clone();
    if let XmlNode::Element { attrs, .. } = &mut n {
        attrs.retain(|(k, _)| k != "id");
    }
    n
}

/// Effects defined more than once with the same content become one id that every page lists
/// (a smaller theme.xml; the plugin loads the picture once). A page showing two identical
/// effects keeps both, since it draws both. Pages that don't change are left as they are.
pub fn dedupe(p: &mut PluginData) {
    let defs: Vec<(i32, XmlNode)> = effect_list(p).iter().filter_map(|n| Some((effect_id(n)?, without_id(n)))).collect();
    let pages: Vec<u32> = p.backgrounds.keys().copied().collect();
    let mut gone: Vec<i32> = Vec::new();
    for j in 1..defs.len() {
        for i in 0..j {
            let (keep, dup) = (defs[i].0, defs[j].0);
            if gone.contains(&keep) || defs[i].1 != defs[j].1 {
                continue;
            }
            if pages.iter().any(|pg| {
                let l = page_effects(p, *pg);
                l.contains(&keep) && l.contains(&dup)
            }) {
                continue;
            }
            for pg in &pages {
                let l = page_effects(p, *pg);
                if l.contains(&dup) {
                    let l: Vec<i32> = l.into_iter().map(|x| if x == dup { keep } else { x }).collect();
                    set_page_effects(p, *pg, &l);
                }
            }
            gone.push(dup);
            break;
        }
    }
    if !gone.is_empty() {
        effect_list_mut(p).retain(|n| !effect_id(n).is_some_and(|id| gone.contains(&id)));
    }
}

/// The id to change effect `id` through on `page` alone: when other pages show it too, `page`
/// gets its own copy (in the same place in its list). `id` itself when no other page shows it
/// (or the theme has no room for another effect).
pub fn own_copy(p: &mut PluginData, page: u32, id: i32) -> i32 {
    let shared = p.backgrounds.keys().any(|pg| *pg != page && page_effects(p, *pg).contains(&id));
    if !shared || all_effects(p).len() >= MAX_EFFECTS || !page_effects(p, page).contains(&id) {
        return id;
    }
    let (Some(mut node), Some(new)) = (effect(p, id).cloned(), (1..1000).find(|i| effect(p, *i).is_none())) else { return id };
    if let XmlNode::Element { attrs, .. } = &mut node {
        set(attrs, "id", Some(new.to_string()));
    }
    effect_list_mut(p).push(node);
    let l: Vec<i32> = page_effects(p, page).into_iter().map(|x| if x == id { new } else { x }).collect();
    set_page_effects(p, page, &l);
    new
}

/// Takes an effect off `page`; its definition goes too once no page shows it.
pub fn remove_effect(p: &mut PluginData, page: u32, id: i32) {
    let ids: Vec<i32> = page_effects(p, page).into_iter().filter(|i| *i != id).collect();
    set_page_effects(p, page, &ids);
    if !p.backgrounds.keys().any(|pg| page_effects(p, *pg).contains(&id)) {
        effect_list_mut(p).retain(|n| effect_id(n) != Some(id));
    }
    prune(p);
}

/// Drops empty plugin parts, so a theme whose last plugin feature was removed is a plain
/// theme again (the plugin is only used once something needs it).
pub fn prune(p: &mut PluginData) {
    p.backgrounds.retain(|_, kids| !kids.is_empty());
    if let Some(ext) = &mut p.extensions {
        let kids = children_mut(ext);
        kids.retain(|c| match c {
            XmlNode::Element { name, children, .. } if name == "m_effects" => children.iter().any(|n| is(n, "Effect")),
            _ => true,
        });
        // (the plugin-look preview pictures alone are no plugin feature)
        if !kids.iter().any(|c| matches!(c, XmlNode::Element { name, .. } if name != crate::plugin_settings::PREVIEWS_TAG)) {
            p.extensions = None;
        }
    }
}

// ------------------------------------------------------------- examples

/// A ready-made effect to start from: its settings and a picture made for it.
pub struct Example {
    pub key: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    /// The picture's file name in the theme.
    pub image: &'static str,
    pub emitter: fn() -> Emitter,
    sprite: Sprite32,
}

#[derive(Clone, Copy)]
enum Sprite32 {
    Petal,
    SoftDot,
    Glow,
    Star,
}

/// Particles with the plugin's defaults and a plain soft dot, to build up from nothing.
pub const BLANK: Example = Example {
    key: "blank",
    name: "Blank",
    about: "Plain dots drifting up, with the plugin's defaults.",
    image: "fx_dot.png",
    sprite: Sprite32::SoftDot,
    emitter: Emitter::default,
};

pub const EXAMPLES: &[Example] = &[
    Example {
        key: "petals",
        name: "Falling petals",
        about: "Petals drift down from the top and tumble.",
        image: "fx_petal.png",
        sprite: Sprite32::Petal,
        emitter: || Emitter {
            max: 24,
            rate: 2.0,
            life: [12.0, 16.0],
            area: [0.0, 24.0, 960.0, 0.0],
            speed: [30.0, 60.0],
            angle: [250.0, 290.0],
            gravity: [6.0, 4.0],
            size: [14.0, 22.0],
            spin: [-90.0, 90.0],
            alpha: [0.9, 0.5],
            fade_in: 0.4,
            color: [1.0, 0.85, 0.92],
            ..Emitter::default()
        },
    },
    Example {
        key: "snow",
        name: "Snow",
        about: "Soft flakes fall slowly and drift sideways.",
        image: "fx_snow.png",
        sprite: Sprite32::SoftDot,
        emitter: || Emitter {
            max: 32,
            rate: 4.0,
            life: [9.0, 13.0],
            area: [0.0, 24.0, 960.0, 0.0],
            speed: [25.0, 45.0],
            angle: [260.0, 280.0],
            gravity: [5.0, 0.0],
            size: [4.0, 10.0],
            alpha: [0.95, 0.6],
            fade_in: 0.5,
            ..Emitter::default()
        },
    },
    Example {
        key: "fireflies",
        name: "Fireflies",
        about: "Glowing points wander slowly and fade in and out.",
        image: "fx_glow.png",
        sprite: Sprite32::Glow,
        emitter: || Emitter {
            max: 18,
            rate: 3.0,
            life: [4.0, 7.0],
            area: [0.0, 80.0, 960.0, 440.0],
            speed: [5.0, 20.0],
            angle: [0.0, 360.0],
            size: [12.0, 20.0],
            alpha: [1.0, 0.0],
            fade_in: 1.5,
            color: [0.85, 1.0, 0.45],
            ..Emitter::default()
        },
    },
    Example {
        key: "orbs",
        name: "Rising orbs",
        about: "Big soft lights rise from the bottom and shrink away.",
        image: "fx_glow.png",
        sprite: Sprite32::Glow,
        emitter: || Emitter {
            max: 24,
            rate: 3.0,
            life: [6.0, 9.0],
            area: [0.0, 560.0, 960.0, 0.0],
            speed: [25.0, 55.0],
            angle: [80.0, 100.0],
            gravity: [0.0, -3.0],
            size: [26.0, 52.0],
            grow: 0.6,
            alpha: [1.0, 0.25],
            fade_in: 0.8,
            color: [1.0, 0.85, 0.4],
            ..Emitter::default()
        },
    },
    Example {
        key: "sparkles",
        name: "Sparkles",
        about: "Little stars twinkle on and off all over the page.",
        image: "fx_sparkle.png",
        sprite: Sprite32::Star,
        emitter: || Emitter {
            max: 16,
            rate: 6.0,
            life: [1.0, 2.0],
            area: [0.0, 40.0, 960.0, 480.0],
            speed: [0.0, 5.0],
            angle: [0.0, 360.0],
            size: [8.0, 20.0],
            spin: [-60.0, 60.0],
            alpha: [1.0, 0.0],
            fade_in: 0.3,
            ..Emitter::default()
        },
    },
];

impl Example {
    /// The example's `<Effect>` node, using `image` as its picture.
    pub fn node(&self, image: &str) -> XmlNode {
        let e = Emitter { image: image.to_string(), ..(self.emitter)() };
        let mut n = element("Effect", Vec::new(), "");
        e.write(&mut n);
        n
    }

    /// The example's picture: a 32x32 RGBA PNG, white so the effect's colour tints it.
    pub fn picture_png(&self) -> Vec<u8> {
        let mut img = image::RgbaImage::new(32, 32);
        for (x, y, px) in img.enumerate_pixels_mut() {
            let (u, v) = ((x as f32 + 0.5) / 16.0 - 1.0, (y as f32 + 0.5) / 16.0 - 1.0);
            let r = (u * u + v * v).sqrt();
            let smooth = |e0: f32, e1: f32, x: f32| {
                let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let (shade, a) = match self.sprite {
                Sprite32::SoftDot => (1.0, 1.0 - smooth(0.45, 0.95, r)),
                Sprite32::Glow => (1.0, ((1.0 - r).max(0.0)).powf(2.2) + (1.0 - smooth(0.0, 0.25, r)) * 0.4),
                Sprite32::Star => {
                    let ray = (-(u.abs() * 14.0)).exp() * (1.0 - v.abs()).max(0.0)
                        + (-(v.abs() * 14.0)).exp() * (1.0 - u.abs()).max(0.0);
                    (1.0, (ray + (1.0 - smooth(0.0, 0.35, r)) * 0.8).min(1.0))
                }
                Sprite32::Petal => {
                    // a teardrop leaning along the diagonal, darker at its base
                    let (pu, pv) = ((u + v) * 0.7071, (v - u) * 0.7071);
                    let w = 0.42 * (1.0 - (pu * 0.55).powi(2)) * (0.75 + 0.25 * pu);
                    let d = (pv.abs() - w.max(0.0)) * 12.0;
                    let inside = (1.0 - smooth(-0.5, 0.8, d)) * (1.0 - smooth(0.85, 1.0, pu.abs()));
                    (0.82 + 0.18 * (pu * 0.5 + 0.5), inside)
                }
            };
            let a = a.clamp(0.0, 1.0);
            let c = (255.0 * shade).round() as u8;
            *px = image::Rgba([c, c, c, (a * 255.0).round() as u8]);
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).expect("png in memory");
        out.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, attrs: &[(&str, &str)], children: Vec<XmlNode>) -> XmlNode {
        XmlNode::Element {
            name: name.into(),
            attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            text: String::new(),
            children,
        }
    }

    #[test]
    fn reads_like_the_plugin() {
        let n = el(
            "Effect",
            &[("id", "3"), ("image", "petal.png"), ("hideWave", "1"), ("pulse", "bass 0.3 0.5")],
            vec![el("Emitter", &[("max", "40"), ("speed", "20"), ("rate", "999"), ("color", "1 0.5 2")], vec![])],
        );
        let e = Emitter::read(&n).unwrap();
        assert_eq!(e.id, 3);
        assert_eq!(e.attach, Attach::Background); // hideWave effects default to the wave layer
        assert_eq!(e.max, 16); // over the limit: the default stays
        assert_eq!(e.rate, 4.0);
        assert_eq!(e.speed, [20.0, 20.0]);
        assert_eq!(e.color, [1.0, 0.5, 1.0]);
        assert!(Emitter::read(&el("Effect", &[("id", "1"), ("image", "../x.png")], vec![el("Emitter", &[], vec![])])).is_none());
    }

    #[test]
    fn write_keeps_what_it_does_not_model() {
        let mut n = el(
            "Effect",
            &[("id", "3"), ("image", "petal.png"), ("pulse", "bass 0.3 0.5")],
            vec![XmlNode::Comment(" petals ".into()), el("Emitter", &[("rate", "8")], vec![])],
        );
        let mut e = Emitter::read(&n).unwrap();
        e.size = [10.0, 30.0];
        e.write(&mut n);
        let back = Emitter::read(&n).unwrap();
        assert_eq!(back, e);
        let XmlNode::Element { attrs, children, .. } = &n else { panic!() };
        assert_eq!(attr(attrs, "pulse"), Some("bass 0.3 0.5"));
        assert!(matches!(children[0], XmlNode::Comment(_)));
        let XmlNode::Element { attrs: em, .. } = &children[1] else { panic!() };
        assert_eq!(attr(em, "size"), Some("10 30"));
        assert_eq!(attr(em, "rate"), Some("8"));
    }

    #[test]
    fn plugin_is_used_only_while_something_needs_it() {
        let mut p = PluginData::default();
        let ex = &EXAMPLES[0];
        let id = add_effect(&mut p, 3, ex.node(ex.image)).unwrap();
        assert!(!p.is_empty());
        assert_eq!(page_effects(&p, 3), vec![id]);
        let e = Emitter::read(effect(&p, id).unwrap()).unwrap();
        assert_eq!(e, Emitter { id, image: ex.image.into(), ..(ex.emitter)() });
        remove_effect(&mut p, 3, id);
        assert!(p.is_empty());
        for ex in EXAMPLES {
            assert!(image::load_from_memory(&ex.picture_png()).is_ok());
        }
    }

    #[test]
    fn prewarmed_page_is_mid_flight() {
        let e = Emitter { image: "p.png".into(), ..Emitter::default() };
        let s = EmitterSim::new(&e);
        assert!(s.sprites(&e, 1.0).len() >= 8);
        let cold = Emitter { prewarm: false, ..e.clone() };
        assert!(EmitterSim::new(&cold).sprites(&cold, 1.0).is_empty());
    }
}
