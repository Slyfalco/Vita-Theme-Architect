//! Draws the plugin's effects for the app's previews (the Home Screen Studio canvas and the
//! creator's simulator). The particles move by vta-core's copy of the plugin's maths; this
//! only paints them, at the Vita's 960x544, into three see-through layers:
//! behind the page picture, behind the icons, and in front of the icons.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use vta_core::effects::{Attach, Emitter, EmitterSim};
use vta_core::waverender::{self, Sky, WaveFx, WaveSim};

/// An effect as the previews show it.
pub enum StageFx {
    /// Particles, with their picture's file.
    Particles(Emitter, PathBuf),
    /// The plugin's own drawn wave (it takes the stock wave's place), with its sky and the sky's area.
    Wave { id: i32, fx: WaveFx, sky: Option<(Sky, [f32; 4])> },
}

impl StageFx {
    fn id(&self) -> i32 {
        match self {
            StageFx::Particles(e, _) => e.id,
            StageFx::Wave { id, .. } => *id,
        }
    }
}

const W: u32 = 960;
const H: u32 = 544;

type Px = Rgba8Pixel;

/// x / 255, rounded, for x up to 255 * 255 * 2.
#[inline]
fn div255(x: u32) -> u32 {
    (x + 128 + ((x + 128) >> 8)) >> 8
}

/// Puts premultiplied `s` (0..255 each) over `d`.
#[inline]
fn over(d: &mut Px, s: [u32; 4]) {
    if s[3] == 0 && s[0] | s[1] | s[2] == 0 {
        return;
    }
    let keep = 255 - s[3].min(255);
    d.r = (s[0] + div255(d.r as u32 * keep)).min(255) as u8;
    d.g = (s[1] + div255(d.g as u32 * keep)).min(255) as u8;
    d.b = (s[2] + div255(d.b as u32 * keep)).min(255) as u8;
    d.a = (s[3] + div255(d.a as u32 * keep)).min(255) as u8;
}

/// A picture, premultiplied RGBA.
struct Tex {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

impl Tex {
    fn load(path: &Path) -> Option<Tex> {
        let img = image::open(path).ok()?.to_rgba8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        Some(Tex::from_straight(img.as_raw(), w, h))
    }

    fn from_straight(raw: &[u8], w: usize, h: usize) -> Tex {
        let px = raw
            .chunks_exact(4)
            .map(|p| {
                let a = p[3] as u32;
                [div255(p[0] as u32 * a) as u8, div255(p[1] as u32 * a) as u8, div255(p[2] as u32 * a) as u8, p[3]]
            })
            .collect();
        Tex { w, h, px }
    }

    /// Bilinear sample at (u, v) in 0..1, premultiplied 0..255.
    #[inline]
    fn sample(&self, u: f32, v: f32) -> [u32; 4] {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let fx = ((x - x0 as f32) * 256.0) as u32;
        let fy = ((y - y0 as f32) * 256.0) as u32;
        let (a, b) = (self.px[y0 * self.w + x0], self.px[y0 * self.w + x1]);
        let (c, d) = (self.px[y1 * self.w + x0], self.px[y1 * self.w + x1]);
        let mut out = [0; 4];
        for i in 0..4 {
            let top = a[i] as u32 * (256 - fx) + b[i] as u32 * fx;
            let bot = c[i] as u32 * (256 - fx) + d[i] as u32 * fx;
            out[i] = (top * (256 - fy) + bot * fy + (1 << 15)) >> 16;
        }
        out
    }
}

enum Layer {
    /// Particles, and the file of their picture (loaded in the background, as on the Vita).
    Particles { emitter: Emitter, sim: EmitterSim, path: PathBuf },
    /// A drawn wave, and its sky and wave composited for the plugin frame it was last drawn at
    /// (the plugin draws 30 frames a second; the preview shows each until the next). `sky_from`:
    /// the sky it blends from (as last shown) and when that began, after a page switch handed
    /// another page's drawn wave over to it.
    Wave { id: i32, sim: WaveSim, sky: Option<(Sky, [f32; 4])>, sky_from: Option<(Sky, f32)>, cache: Option<(i32, Vec<Px>)> },
}

impl Layer {
    fn id(&self) -> i32 {
        match self {
            Layer::Particles { emitter, .. } => emitter.id,
            Layer::Wave { id, .. } => *id,
        }
    }

    /// On the wave layer (stays put like the wave), not on the page.
    fn on_wave_layer(&self) -> bool {
        match self {
            Layer::Particles { emitter, .. } => emitter.attach != Attach::Page,
            Layer::Wave { .. } => true,
        }
    }
}

/// The three see-through layers of one frame.
#[derive(Default, Clone)]
pub struct Frame {
    pub behind_picture: Image,
    pub behind_icons: Image,
    pub front: Image,
}

/// One page's running effects (the plugin's slots: its page effects and its wave-layer ones).
struct Group {
    page: i32,
    layers: Vec<Layer>,
    /// how far its page effects and its wave-layer effects have faded in (0..1)
    page_fade: f32,
    wave_fade: f32,
    /// its wave-layer effects stay under the page coming in, going as that comes in (1 - f^2)
    held: bool,
    /// how long it has waited for its pictures before fading in (at most LOAD_WAIT)
    wait: f32,
    /// effects shown at full strength through the switch (a drawn wave handed over to it)
    full: Vec<i32>,
    /// still waiting for memory: the page it left didn't fit with it (see `MEM_WAIT`)
    mem_wait: f32,
}

impl Group {
    fn new(page: i32, faded_in: bool) -> Group {
        let f = if faded_in { 1.0 } else { 0.0 };
        Group { page, layers: Vec::new(), page_fade: f, wave_fade: f, held: false, wait: 0.0, full: Vec::new(), mem_wait: 0.0 }
    }

    fn alpha(&self, l: &Layer) -> f32 {
        if self.full.contains(&l.id()) {
            1.0
        } else if l.on_wave_layer() {
            self.wave_fade
        } else {
            self.page_fade
        }
    }
}

/// A page coming in waits this long at most for its pictures (the plugin's 0.6 s).
const LOAD_WAIT: f32 = 0.6;

/// A page that doesn't fit in memory with the one it replaces: the plugin's loads are refused,
/// the old page's pictures are freed (0.1 s after, its effects gone at once, not faded) and the
/// load is tried again every 0.2 s, so the new page's effects come in about this much later.
const MEM_WAIT: f32 = 0.3;

/// A picture loading in the background, or loaded (None: it couldn't be read).
enum TexSlot {
    Loading(std::sync::mpsc::Receiver<Option<Tex>>),
    Done(Option<Rc<Tex>>),
}

/// The effects of the page shown, and while the Vita switches pages, those of the page it
/// leaves, as the plugin runs them (fx.c): the new page's effects fade in over the switch
/// (once their pictures are loaded, waiting up to 0.6 s), on top; the old page's wave-layer
/// effects stay under them, going as they come in (1 - f^2), and its page effects fade out. A
/// drawn wave on both pages (the same picture size and area) isn't faded: the old one becomes
/// the new one by the plugin's morph, its sky blending into the new sky. Back to the page that
/// is leaving mid-switch, the switch turns round from where it has got to (and a drawn wave
/// handed over is handed back).
#[derive(Default)]
pub struct FxStage {
    groups: Vec<Group>,
    /// the page shown (an index into groups)
    cur: usize,
    clock: f32,
    textures: HashMap<PathBuf, TexSlot>,
    /// The music this frame (the sim's BGM, measured as the plugin does), while it plays.
    bands: Option<crate::music::Bands>,
}

fn same_area(a: &[f32; 4], b: &[f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 0.5)
}

/// A sky part way to another (eased both ends, as the plugin's sky_params).
fn sky_mix(a: &Sky, b: &Sky, u: f32) -> Sky {
    let u = u.clamp(0.0, 1.0);
    let u = u * u * (3.0 - 2.0 * u);
    let m3 = |x: [f32; 3], y: [f32; 3]| std::array::from_fn(|n| x[n] + (y[n] - x[n]) * u);
    Sky { top: m3(a.top, b.top), horizon: m3(a.horizon, b.horizon), bottom: m3(a.bottom, b.bottom), at: a.at + (b.at - a.at) * u, ..*b }
}

impl FxStage {
    /// Shows page `page`'s effects (each with its picture's file). An effect already running
    /// keeps its particles and just takes the new settings, so edits show live; `switch`: the
    /// Vita moved to this page, so it comes in as on the console (see the struct). `short`: the
    /// two pages don't fit in the Vita's memory together (see `MEM_WAIT`).
    pub fn set(&mut self, page: i32, effects: Vec<StageFx>, switch: bool, short: bool) {
        for fx in &effects {
            if let StageFx::Particles(_, path) = fx {
                self.request(path);
            }
        }
        let new_page = !self.groups.is_empty() && self.groups[self.cur].page != page;
        if switch && short && new_page {
            // the old page is freed to make room: its effects go at once, nothing is handed over
            self.groups.clear();
            let mut g = Group::new(page, false);
            g.mem_wait = MEM_WAIT;
            self.groups.push(g);
            self.cur = 0;
        }
        if self.groups.is_empty() {
            self.groups.push(Group::new(page, !switch));
            self.cur = 0;
        } else if switch && self.groups[self.cur].page != page {
            if let Some(back) = self.groups.iter().position(|g| g.page == page) {
                // back to the page that was leaving: it comes in again from where it is, the
                // other goes (no longer held)
                self.cur = back;
                for g in &mut self.groups {
                    g.held = false;
                }
            } else {
                // a new page: it takes the place of the one faded out the most and goes on top;
                // the one left stays under it
                if self.groups.len() >= 2 {
                    let low = (0..self.groups.len()).min_by(|&a, &b| self.groups[a].wave_fade.total_cmp(&self.groups[b].wave_fade)).unwrap_or(0);
                    self.groups.remove(low);
                }
                for g in &mut self.groups {
                    g.held = true;
                }
                self.groups.push(Group::new(page, false));
                self.cur = self.groups.len() - 1;
            }
        } else {
            self.groups[self.cur].page = page;
        }
        let cur = self.cur;
        // the other page's drawn wave becomes this page's (the plugin's handover, both ways)
        let mut handed: Option<(i32, WaveSim, Option<Sky>)> = None;
        // (a new page has nothing yet; a page whose drawn wave was handed on lacks it)
        let lacks = !self.groups[cur].layers.iter().any(|l| matches!(l, Layer::Wave { .. }));
        if switch && lacks {
            if let Some(StageFx::Wave { id, fx, .. }) = effects.iter().find(|f| matches!(f, StageFx::Wave { .. })) {
                let clock = self.clock;
                for k in (0..self.groups.len()).filter(|&k| k != cur) {
                    let g = &mut self.groups[k];
                    let Some(i) = g.layers.iter().position(|l| matches!(l, Layer::Wave { sim, .. } if same_area(&sim.fx().area, &fx.area))) else { continue };
                    let Layer::Wave { id: old_id, sim, sky, sky_from, cache } = g.layers.remove(i) else { continue };
                    let shown = sky.map(|(y, _)| match sky_from {
                        Some((from, t0)) => sky_mix(&from, &y, (clock - t0) / crate::wave::SWITCH_SECS),
                        None => y,
                    });
                    let mut sim = sim;
                    if sim.morph(fx, crate::wave::SWITCH_SECS) {
                        g.full.retain(|f| *f != old_id);
                        handed = Some((*id, sim, shown));
                    } else {
                        // (another picture size: it stays and they blend as usual)
                        g.layers.insert(i, Layer::Wave { id: old_id, sim, sky, sky_from, cache });
                    }
                    break;
                }
            }
        }
        let clock = self.clock;
        let g = &mut self.groups[cur];
        let mut old: Vec<Layer> = std::mem::take(&mut g.layers);
        for fx in effects {
            let keep = old.iter().position(|l| l.id() == fx.id());
            let kept = keep.map(|i| old.swap_remove(i));
            let layer = match (fx, kept) {
                (StageFx::Particles(e, path), kept) => {
                    // (a moved start area starts it again, pre-warmed there: the particles
                    // already out would otherwise hide the move until they die)
                    let sim = match kept {
                        Some(Layer::Particles { sim, emitter, .. }) if emitter.area == e.area => sim,
                        _ => EmitterSim::new(&e),
                    };
                    Layer::Particles { emitter: e, sim, path }
                }
                (StageFx::Wave { id, fx, sky }, Some(Layer::Wave { mut sim, sky_from, .. })) => {
                    sim.set(&fx);
                    Layer::Wave { id, sim, sky, sky_from, cache: None }
                }
                (StageFx::Wave { id, fx, sky }, _) => match handed.take() {
                    Some((_, sim, shown)) => {
                        if !g.full.contains(&id) {
                            g.full.push(id);
                        }
                        let sky_from = shown.map(|y| (y, clock));
                        Layer::Wave { id, sim, sky, sky_from, cache: None }
                    }
                    None => match WaveSim::new(&fx) {
                        Some(sim) => Layer::Wave { id, sim, sky, sky_from: None, cache: None },
                        None => continue,
                    },
                },
            };
            g.layers.push(layer);
        }
    }

    /// The page shown starts again as if it had just come into view (its effects fade in anew).
    pub fn replay(&mut self) {
        self.groups.clear();
        self.cur = 0;
    }

    /// Starts loading a picture in the background (once).
    fn request(&mut self, path: &Path) {
        if self.textures.contains_key(path) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.to_path_buf();
        std::thread::spawn(move || {
            let _ = tx.send(Tex::load(&p));
        });
        self.textures.insert(path.to_path_buf(), TexSlot::Loading(rx));
    }

    /// Takes in pictures that have finished loading.
    fn poll_textures(&mut self) {
        for slot in self.textures.values_mut() {
            if let TexSlot::Loading(rx) = slot {
                match rx.try_recv() {
                    Ok(t) => *slot = TexSlot::Done(t.map(Rc::new)),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => *slot = TexSlot::Done(None),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
            }
        }
    }

    fn loaded(&self, path: &Path) -> bool {
        !matches!(self.textures.get(path), Some(TexSlot::Loading(_)))
    }

    /// Straight to the page shown, no transition (the preview was away or locked).
    pub fn settle(&mut self) {
        if self.groups.is_empty() {
            return;
        }
        let mut g = self.groups.swap_remove(self.cur);
        g.page_fade = 1.0;
        g.wave_fade = 1.0;
        g.held = false;
        g.full.clear();
        self.groups = vec![g];
        self.cur = 0;
    }

    /// Forgets loaded pictures (one was replaced on disk).
    pub fn forget_pictures(&mut self) {
        self.textures.clear();
        let paths: Vec<PathBuf> = self
            .groups
            .iter()
            .flat_map(|g| g.layers.iter())
            .filter_map(|l| match l {
                Layer::Particles { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect();
        for p in paths {
            self.request(&p);
        }
    }

    /// Every effect's picture has loaded (or failed to): what's drawn now is complete.
    pub fn pictures_ready(&mut self) -> bool {
        self.poll_textures();
        self.textures.values().all(|t| !matches!(t, TexSlot::Loading(_)))
    }

    /// Nothing to show (no page has effects).
    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(|g| g.layers.is_empty())
    }

    /// The page shown replaces the stock wave (a drawn wave, or hideWave): the plugin switches
    /// the Vita to the black wave and then turns it off.
    pub fn hides_wave(&self) -> bool {
        self.groups.get(self.cur).is_some_and(|g| {
            g.layers.iter().any(|l| match l {
                Layer::Particles { emitter, .. } => emitter.hide_wave,
                Layer::Wave { .. } => true,
            })
        })
    }

    pub fn step(&mut self, dt: f32) {
        self.poll_textures();
        let b = crate::music::bands();
        self.bands = b.playing.then_some(b);
        self.clock += dt;
        let d = dt / crate::wave::SWITCH_SECS;
        let cur = self.cur;
        // (the page coming in first: one held under it goes as it comes in)
        let mut order: Vec<usize> = (0..self.groups.len()).collect();
        order.sort_by_key(|&k| k != cur);
        for k in order {
            let cur_wave = self.groups[cur].wave_fade;
            let target = if k == cur { 1.0 } else { 0.0 };
            // coming in short of memory: nothing loads until the old page is freed
            if k == cur && self.groups[k].mem_wait > 0.0 {
                self.groups[k].mem_wait -= dt;
                continue;
            }
            // coming in: wait (up to 0.6 s) until its pictures are loaded
            let g = &self.groups[k];
            if k == cur && g.wave_fade <= 0.0 && g.page_fade <= 0.0 && g.wait < LOAD_WAIT {
                let ready = g.layers.iter().all(|l| match l {
                    Layer::Particles { path, .. } => self.loaded(path),
                    Layer::Wave { .. } => true,
                });
                if !ready {
                    self.groups[k].wait += dt;
                    continue;
                }
            }
            let g = &mut self.groups[k];
            if target > 0.0 && g.page_fade <= 0.0 && g.wave_fade <= 0.0 {
                // coming back from fully faded out: it starts again, like a newly shown page
                for l in &mut g.layers {
                    if let Layer::Particles { emitter, sim, .. } = l {
                        *sim = EmitterSim::new(emitter);
                    }
                }
            }
            let mv = |f: f32| if f < target { (f + d).min(target) } else { (f - d).max(target) };
            let fading = (target > g.page_fade, target > g.wave_fade);
            g.page_fade = mv(g.page_fade);
            g.wave_fade = if g.held && k != cur { 1.0 - cur_wave * cur_wave } else { mv(g.wave_fade) };
            if g.wave_fade > 0.0 || g.page_fade > 0.0 {
                g.wait = 0.0;
            }
            let bands = self.bands;
            let m = |band: usize| bands.map(|b| b.band(band)).unwrap_or(0.0);
            let full = &g.full;
            for l in &mut g.layers {
                let fading_in = if l.on_wave_layer() { fading.1 } else { fading.0 };
                match l {
                    Layer::Particles { emitter, sim, .. } => {
                        // (start="afterFade": held still while its page fades in)
                        if fading_in && emitter.start_after_fade && !full.contains(&emitter.id) {
                            continue;
                        }
                        let boost = emitter.music_rate.map(|(b, k)| 1.0 + k * m(b)).unwrap_or(1.0);
                        sim.step_with(emitter, dt, boost)
                    }
                    Layer::Wave { sim, sky_from, cache, .. } => {
                        sim.step(dt);
                        if let Some((_, t0)) = sky_from {
                            // (new sky colours every frame while it blends)
                            *cache = None;
                            if self.clock - *t0 >= crate::wave::SWITCH_SECS {
                                *sky_from = None;
                            }
                        }
                    }
                }
            }
        }
        // a page that has gone (faded right out, not shown) is dropped
        let mut k = 0;
        while k < self.groups.len() {
            let g = &self.groups[k];
            if k != self.cur && g.page_fade <= 0.0 && g.wave_fade <= 0.0 {
                self.groups.remove(k);
                if self.cur > k {
                    self.cur -= 1;
                }
            } else {
                k += 1;
            }
        }
    }

    /// The frame; `gate`: how much of a drawn wave shows (none while the stock wave is on).
    pub fn render(&mut self, gate: f32) -> Frame {
        let mut bufs: [Option<SharedPixelBuffer<Px>>; 3] = [None, None, None];
        let bands = self.bands;
        let m = |band: usize| bands.map(|b| b.band(band)).unwrap_or(0.0);
        let clock = self.clock;
        let textures = &self.textures;
        // bottom to top, as the pages were put on
        for g in &mut self.groups {
            let alphas: Vec<f32> = g.layers.iter().map(|l| g.alpha(l)).collect();
            for (l, alpha) in g.layers.iter_mut().zip(alphas) {
                if alpha <= 0.0 {
                    continue;
                }
                match l {
                    Layer::Particles { emitter, sim, path } => {
                        let Some(TexSlot::Done(Some(tex))) = textures.get(path.as_path()) else { continue };
                        let k = match (emitter.attach, emitter.front) {
                            (Attach::BehindImage, _) => 0,
                            (_, false) => 1,
                            (_, true) => 2,
                        };
                        let buf = bufs[k].get_or_insert_with(|| SharedPixelBuffer::new(W, H)).make_mut_slice();
                        // pulse="band size alpha": size x (1 + size x value), alpha x (1 - alpha + alpha x value)
                        let (ps, pa) = match emitter.pulse {
                            Some((b, size, alpha)) => (1.0 + size * m(b), (1.0 - alpha + alpha * m(b)).max(0.0)),
                            None => (1.0, 1.0),
                        };
                        for s in sim.sprites(emitter, alpha) {
                            draw_sprite(buf, tex, s.x, s.y, s.size * ps, s.rot, emitter.color, s.alpha * pa);
                        }
                    }
                    // the wave layer, behind the page picture, where the stock wave is (never
                    // together with the stock wave: shown as the gate lets it)
                    Layer::Wave { sim, sky, sky_from, cache, .. } => {
                        let a = alpha * gate;
                        if a <= 0.0 {
                            continue;
                        }
                        let frame = sim.frame();
                        if cache.as_ref().map(|c| c.0) != Some(frame) {
                            match bands {
                                Some(b) => waverender::set_music_bands(b.level, b.bass, b.mid, b.treble, b.beat, b.peak, &b.bars),
                                None => waverender::set_music(None),
                            }
                            let mut px = vec![Px::default(); (W * H) as usize];
                            if let Some((y, area)) = sky {
                                let y = match sky_from {
                                    Some((from, t0)) => sky_mix(from, y, (clock - *t0) / crate::wave::SWITCH_SECS),
                                    None => *y,
                                };
                                draw_sky(&mut px, &y, *area);
                            }
                            let area = sim.fx().area;
                            let (w, h, raw) = sim.draw();
                            draw_picture(&mut px, &raw, w as usize, h as usize, area);
                            // its sharp specks: sprites at the screen's resolution, as on the Vita
                            waverender::for_each_star_pixel(sim.fx(), 1.0, |x, y, col, a| {
                                let d = &mut px[y * W as usize + x];
                                let (sa, inv) = ((a * 255.0) as u32, 255 - (a * 255.0) as u32);
                                let mix = |o: u8, c: f32| ((o as u32 * inv + (c * 255.0) as u32 * sa) / 255) as u8;
                                (d.r, d.g, d.b) = (mix(d.r, col[0]), mix(d.g, col[1]), mix(d.b, col[2]));
                                d.a = (d.a as u32 + ((255 - d.a as u32) * sa) / 255) as u8;
                            });
                            *cache = Some((frame, px));
                        }
                        let src = &cache.as_ref().unwrap().1;
                        let k = (a.clamp(0.0, 1.0) * 256.0) as u32;
                        let b = bufs[0].get_or_insert_with(|| SharedPixelBuffer::new(W, H));
                        for (d, s) in b.make_mut_slice().iter_mut().zip(src) {
                            let p = [s.r as u32, s.g as u32, s.b as u32, s.a as u32];
                            over(d, if k >= 256 { p } else { p.map(|v| (v * k) >> 8) });
                        }
                    }
                }
            }
        }
        let [a, b, c] = bufs.map(|b| b.map(Image::from_rgba8_premultiplied).unwrap_or_default());
        Frame { behind_picture: a, behind_icons: b, front: c }
    }
}

/// A WaveRender's sky: its gradient over its area (solid).
fn draw_sky(buf: &mut [Px], y: &Sky, area: [f32; 4]) {
    let (x0, y0) = (area[0].max(0.0) as usize, area[1].max(0.0) as u32);
    let x1 = ((area[0] + area[2]).max(0.0) as usize).min(W as usize);
    let y1 = ((area[1] + area[3]).max(0.0) as u32).min(H);
    if x0 >= x1 {
        return;
    }
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let glow = waverender::sky_has_glow(y);
    for py in y0..y1 {
        let f = ((py as f32 + 0.5 - area[1]) / area[3].max(1.0)).clamp(0.0, 1.0);
        let row = py as usize * W as usize;
        if !glow {
            let c = waverender::sky_at(y, 0.5, f);
            buf[row + x0..row + x1].fill(Px { r: q(c[0]), g: q(c[1]), b: q(c[2]), a: 255 });
            continue;
        }
        for px in x0..x1 {
            let fx = ((px as f32 + 0.5 - area[0]) / area[2].max(1.0)).clamp(0.0, 1.0);
            let c = waverender::sky_at(y, fx, f);
            buf[row + px] = Px { r: q(c[0]), g: q(c[1]), b: q(c[2]), a: 255 };
        }
    }
}

/// A straight-RGBA picture stretched (bilinear) over `area`, blended over what's there.
fn draw_picture(buf: &mut [Px], raw: &[u8], w: usize, h: usize, area: [f32; 4]) {
    if w == 0 || h == 0 || area[2] <= 0.0 || area[3] <= 0.0 {
        return;
    }
    let tex = Tex::from_straight(raw, w, h);
    let (x0, y0) = (area[0].max(0.0) as u32, area[1].max(0.0) as u32);
    let x1 = ((area[0] + area[2]).ceil().max(0.0) as u32).min(W);
    let y1 = ((area[1] + area[3]).ceil().max(0.0) as u32).min(H);
    for py in y0..y1 {
        let v = (py as f32 + 0.5 - area[1]) / area[3];
        let row = (py * W) as usize;
        for qx in x0..x1 {
            let u = (qx as f32 + 0.5 - area[0]) / area[2];
            over(&mut buf[row + qx as usize], tex.sample(u, v));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_sprite(buf: &mut [Px], tex: &Tex, cx: f32, cy: f32, size: f32, rot: f32, tint: [f32; 3], alpha: f32) {
    if size < 0.5 || alpha <= 0.0 {
        return;
    }
    let t = |v: f32| (v.clamp(0.0, 1.0) * alpha.clamp(0.0, 1.0) * 256.0) as u32;
    let (tr, tg, tb, ta) = (t(tint[0]), t(tint[1]), t(tint[2]), t(1.0));
    let (sin, cos) = rot.sin_cos();
    let half = size * 0.5 * (sin.abs() + cos.abs());
    let x0 = (cx - half).floor().max(0.0) as i32;
    let x1 = (cx + half).ceil().min(W as f32 - 1.0) as i32;
    let y0 = (cy - half).floor().max(0.0) as i32;
    let y1 = (cy + half).ceil().min(H as f32 - 1.0) as i32;
    let inv = 1.0 / size;
    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - cy;
        let row = (y as u32 * W) as usize;
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - cx;
            // into the picture's own (unturned) square
            let u = (dx * cos + dy * sin) * inv + 0.5;
            let v = (-dx * sin + dy * cos) * inv + 0.5;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let p = tex.sample(u, v);
            over(&mut buf[row + x as usize], [p[0] * tr >> 8, p[1] * tg >> 8, p[2] * tb >> 8, p[3] * ta >> 8]);
        }
    }
}

#[cfg(test)]
mod switch_tests {
    use super::*;
    use vta_core::theme::XmlNode;

    fn wave(i: usize, id: i32) -> StageFx {
        let XmlNode::Element { children, .. } = waverender::PRESETS[i].effect() else { unreachable!() };
        let wr = &children[0];
        StageFx::Wave { id, fx: waverender::read(wr).unwrap(), sky: waverender::read_sky(wr) }
    }

    #[test]
    fn a_drawn_wave_on_both_pages_morphs_instead_of_fading() {
        let mut st = FxStage::default();
        st.set(1, vec![wave(0, 1)], false, false);
        // presets 0 and 1 share their area: handed over, shown at full, nothing left on page 1
        st.set(2, vec![wave(1, 2)], true, false);
        assert_eq!(st.groups.len(), 2);
        assert!(st.groups[0].layers.is_empty());
        assert_eq!(st.groups[1].full, vec![2]);
        st.step(0.5);
        let _ = st.render(1.0);
        // back to page 1 half-way: handed back
        st.set(1, vec![wave(0, 1)], true, false);
        assert_eq!(st.cur, 0);
        assert_eq!(st.groups[0].full, vec![1]);
        assert!(st.groups[1].layers.is_empty());
    }

    #[test]
    fn otherwise_the_new_page_fades_in_over_the_old() {
        let mut st = FxStage::default();
        st.set(1, vec![wave(0, 1)], false, false);
        st.set(2, vec![], true, false);
        assert!(!st.hides_wave());
        st.step(0.55);
        // the old page's wave layer under the new one: 1 - f^2
        let f = st.groups[1].wave_fade;
        assert!((st.groups[0].wave_fade - (1.0 - f * f)).abs() < 1e-5);
        st.step(crate::wave::SWITCH_SECS);
        assert!(st.is_empty());
        assert_eq!(st.groups.len(), 1);
    }

    #[test]
    fn back_mid_switch_turns_round_from_where_it_is() {
        let mut st = FxStage::default();
        st.set(1, vec![wave(0, 1)], false, false);
        st.set(2, vec![wave(4, 2)], true, false);
        st.step(0.44);
        let (old, new) = (st.groups[0].wave_fade, st.groups[1].wave_fade);
        st.set(1, vec![wave(0, 1)], true, false);
        st.step(0.11);
        // page 1 comes up from where it was held, page 2 goes down from where it got to
        assert!(st.groups[0].wave_fade > old && st.groups[1].wave_fade < new, "{:?}", (old, new, st.groups[0].wave_fade, st.groups[1].wave_fade));
        assert!(!st.groups[0].held && !st.groups[1].held);
    }

    #[test]
    fn short_of_memory_the_old_page_goes_and_the_new_comes_late() {
        let mut st = FxStage::default();
        st.set(1, vec![wave(0, 1)], false, false);
        st.set(2, vec![wave(1, 2)], true, true);
        // the old page is freed at once (no handover), the new one waits for memory
        assert_eq!(st.groups.len(), 1);
        assert!(st.groups[0].full.is_empty());
        st.step(MEM_WAIT * 0.5);
        assert_eq!(st.groups[0].wave_fade, 0.0);
        st.step(MEM_WAIT);
        st.step(0.1);
        assert!(st.groups[0].wave_fade > 0.0);
    }
}
