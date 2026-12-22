//! Draws the plugin's effects for the app's previews (the Home Screen Studio canvas and the
//! creator's simulator). The particles move by vta-core's copy of the plugin's maths; this
//! only paints them, at the Vita's 960x544, into three see-through layers:
//! behind the page picture, behind the icons, and in front of the icons.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use vta_core::anim::{self, Anim, Bars};
use vta_core::effects::{Attach, Emitter, EmitterSim, EDGE_FADE, PAGE_BOTTOM, PAGE_TOP};
use vta_core::waverender::{self, Sky, WaveFx, WaveSim};

/// An effect as the previews show it.
pub enum StageFx {
    /// Particles, with their picture's file.
    Particles(Emitter, PathBuf),
    /// The plugin's own drawn wave (it takes the stock wave's place), with its sky and the sky's area.
    Wave { id: i32, fx: WaveFx, sky: Option<(Sky, [f32; 4])> },
    /// Pictures moving along tracks (tiles, frames, a video), with the file of its picture (for
    /// frames: frame 0; the others are beside it).
    Anim(Anim, PathBuf),
    /// Music bars, with their picture's file.
    Bars(Bars, PathBuf),
}

impl StageFx {
    fn id(&self) -> i32 {
        match self {
            StageFx::Particles(e, _) => e.id,
            StageFx::Wave { id, .. } => *id,
            StageFx::Anim(a, _) => a.id,
            StageFx::Bars(b, _) => b.id,
        }
    }
}

/// Frame `k`'s file of an animation whose frame 0 is `first`.
fn frame_path(first: &Path, k: u32) -> PathBuf {
    if k == 0 {
        return first.to_path_buf();
    }
    let name = first.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    first.with_file_name(anim::frame_name(&name, k))
}

/// The frames an animation keeps loaded (a streamed folder loads as it plays instead).
fn held_frames(a: &Anim) -> u32 {
    if a.stream || a.is_video() { 0 } else { a.frames.max(1) }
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
    /// Pictures on tracks: `tt` is its time on its timeline (the plugin's `s->tt`); a streamed
    /// folder or video brings its frames in as it plays (`frames`).
    Anim { anim: Anim, path: PathBuf, tt: f32, frames: Option<Frames> },
    Bars { bars: Bars, path: PathBuf },
}

/// The frames of a streamed folder or a video, read as they're shown.
enum Frames {
    Folder(HashMap<u32, TexSlot>),
    Video { reader: Option<vta_core::vtv::Reader>, at: Option<(u32, Rc<Tex>)> },
}

impl Frames {
    fn new(a: &Anim, path: &Path) -> Option<Frames> {
        if a.is_video() {
            Some(Frames::Video { reader: vta_core::vtv::Reader::open(path), at: None })
        } else if a.stream {
            Some(Frames::Folder(HashMap::new()))
        } else {
            None
        }
    }

    /// How many frames it has (a video's own count, else the effect's).
    fn count(&self, a: &Anim) -> u32 {
        match self {
            Frames::Video { reader: Some(r), .. } => r.info.count,
            Frames::Video { .. } => 1,
            Frames::Folder(_) => a.frames,
        }
    }

    /// Frame `f`'s picture, when it's ready (a folder loads it and the next few in the
    /// background, and lets go of the rest; a video reads it now). Until then the last shown.
    fn get(&mut self, path: &Path, f: u32, count: u32) -> Option<Rc<Tex>> {
        match self {
            Frames::Video { reader, at } => {
                if at.as_ref().map(|a| a.0) != Some(f) {
                    if let Some(px) = reader.as_mut().and_then(|r| r.frame(f)) {
                        let i = reader.as_ref().unwrap().info;
                        *at = Some((f, Rc::new(Tex::from_straight(&px, i.w as usize, i.h as usize))));
                    }
                }
                at.as_ref().map(|a| a.1.clone())
            }
            Frames::Folder(slots) => {
                for k in 0..4 {
                    let n = (f + k) % count.max(1);
                    slots.entry(n).or_insert_with(|| load_in_background(frame_path(path, n)));
                }
                slots.retain(|n, _| (n + count - f) % count.max(1) < 8);
                for slot in slots.values_mut() {
                    poll(slot);
                }
                // the newest frame up to f that has loaded
                (0..8).find_map(|back| match slots.get(&((f + count - back) % count.max(1))) {
                    Some(TexSlot::Done(Some(t))) => Some(t.clone()),
                    _ => None,
                })
            }
        }
    }
}

fn load_in_background(p: PathBuf) -> TexSlot {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(Tex::load(&p));
    });
    TexSlot::Loading(rx)
}

fn poll(slot: &mut TexSlot) {
    if let TexSlot::Loading(rx) = slot {
        match rx.try_recv() {
            Ok(t) => *slot = TexSlot::Done(t.map(Rc::new)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => *slot = TexSlot::Done(None),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }
}

impl Layer {
    fn id(&self) -> i32 {
        match self {
            Layer::Particles { emitter, .. } => emitter.id,
            Layer::Wave { id, .. } => *id,
            Layer::Anim { anim, .. } => anim.id,
            Layer::Bars { bars, .. } => bars.id,
        }
    }

    /// On the wave layer (stays put like the wave), not on the page.
    fn on_wave_layer(&self) -> bool {
        match self {
            Layer::Particles { emitter, .. } => emitter.attach != Attach::Page,
            Layer::Wave { .. } => true,
            Layer::Anim { anim, .. } => anim.attach != Attach::Page,
            Layer::Bars { bars, .. } => bars.attach != Attach::Page,
        }
    }

    /// Which of the three pictures it's drawn into (behind the page picture, behind the icons,
    /// in front of them).
    fn buffer(&self) -> usize {
        let (attach, front) = match self {
            Layer::Particles { emitter, .. } => (emitter.attach, emitter.front),
            Layer::Wave { .. } => return 0,
            Layer::Anim { anim, .. } => (anim.attach, anim.front),
            Layer::Bars { bars, .. } => (bars.attach, bars.front),
        };
        match (attach, front) {
            (Attach::BehindImage, _) => 0,
            (_, false) => 1,
            (_, true) => 2,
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
    /// Where the sim's BGM is (seconds, in its loop), while it plays: song-timed effects follow it.
    song: Option<f32>,
    /// The music smoothed, for what changes size with it (as the plugin).
    smooth: crate::music::Smooth,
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
            match fx {
                StageFx::Particles(_, path) | StageFx::Bars(_, path) => self.request(path),
                StageFx::Anim(a, path) => {
                    for k in 0..held_frames(a) {
                        self.request(&frame_path(path, k));
                    }
                }
                StageFx::Wave { .. } => {}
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
                (StageFx::Anim(a, path), kept) => {
                    // (it keeps its place on its timeline; a new picture or kind of frames starts
                    // its frames afresh)
                    let (tt, frames) = match kept {
                        Some(Layer::Anim { tt, frames, anim: old, path: p }) => {
                            let same = p == path && old.stream == a.stream && old.is_video() == a.is_video();
                            (tt, if same { frames } else { Frames::new(&a, &path) })
                        }
                        _ => (if a.prewarm { clock } else { 0.0 }, Frames::new(&a, &path)),
                    };
                    Layer::Anim { anim: a, path, tt, frames }
                }
                (StageFx::Bars(b, path), _) => Layer::Bars { bars: b, path },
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
        self.textures.insert(path.to_path_buf(), load_in_background(path.to_path_buf()));
    }

    /// Takes in pictures that have finished loading.
    fn poll_textures(&mut self) {
        for slot in self.textures.values_mut() {
            poll(slot);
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
            .flat_map(|l| match l {
                Layer::Particles { path, .. } | Layer::Bars { path, .. } => vec![path.clone()],
                Layer::Anim { anim, path, .. } => (0..held_frames(anim)).map(|k| frame_path(path, k)).collect(),
                Layer::Wave { .. } => Vec::new(),
            })
            .collect();
        for g in &mut self.groups {
            for l in &mut g.layers {
                if let Layer::Anim { anim, path, frames, .. } = l {
                    *frames = Frames::new(anim, path);
                }
            }
        }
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
                Layer::Anim { anim, .. } => anim.hide_wave,
                Layer::Bars { bars, .. } => bars.hide_wave,
            })
        })
    }

    pub fn step(&mut self, dt: f32) {
        self.poll_textures();
        let b = crate::music::bands();
        self.bands = b.playing.then_some(b);
        self.smooth.update(self.bands.as_ref(), dt);
        self.song = crate::creator_view::sim_song_secs();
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
                    Layer::Particles { path, .. } | Layer::Bars { path, .. } => self.loaded(path),
                    Layer::Anim { anim, path, .. } => (0..held_frames(anim)).all(|k| self.loaded(&frame_path(path, k))),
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
                let clock = self.clock;
                for l in &mut g.layers {
                    match l {
                        Layer::Particles { emitter, sim, .. } => *sim = EmitterSim::new(emitter),
                        // (a track starts from its first key, unless it's already running)
                        Layer::Anim { anim, tt, .. } => *tt = if anim.prewarm { clock } else { 0.0 },
                        _ => {}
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
            let song = self.song;
            for l in &mut g.layers {
                let fading_in = if l.on_wave_layer() { fading.1 } else { fading.0 };
                match l {
                    Layer::Particles { emitter, sim, .. } => {
                        // (start="afterFade": held still while its page fades in)
                        if fading_in && emitter.start_after_fade && !full.contains(&emitter.id) {
                            continue;
                        }
                        let boost = emitter.music_rate.map(|(b, k)| 1.0 + k * m(b)).unwrap_or(1.0);
                        // (a song-timed one only starts new ones while the song is in its time)
                        let on = emitter.timing.at(0.0, song).1 > 0.0;
                        sim.step_with(emitter, dt, if on { boost } else { 0.0 })
                    }
                    Layer::Anim { anim, tt, .. } => {
                        if !(fading_in && anim.start_after_fade && !full.contains(&anim.id)) {
                            *tt += dt;
                        }
                    }
                    Layer::Bars { .. } => {}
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
        // (sizes follow the music smoothed, as the plugin: no jitter)
        let smooth = self.smooth;
        let ms = |band: usize| if bands.is_some() { smooth.band(band) } else { 0.0 };
        let clock = self.clock;
        let song = self.song;
        let textures = &self.textures;
        let tex_at = |textures: &HashMap<PathBuf, TexSlot>, p: &Path| match textures.get(p) {
            Some(TexSlot::Done(Some(t))) => Some(t.clone()),
            _ => None,
        };
        // bottom to top, as the pages were put on
        for g in &mut self.groups {
            let alphas: Vec<f32> = g.layers.iter().map(|l| g.alpha(l)).collect();
            for (l, alpha) in g.layers.iter_mut().zip(alphas) {
                if alpha <= 0.0 {
                    continue;
                }
                let k = l.buffer();
                match l {
                    Layer::Anim { anim, path, tt, frames } => {
                        let (t, shows) = anim.timing.at(*tt, song);
                        let alpha = alpha * shows;
                        if alpha <= 0.0 {
                            continue;
                        }
                        let tex = match frames {
                            Some(f) => {
                                let count = f.count(anim);
                                let n = if anim.is_video() {
                                    let (fps, ls, timing) = match f {
                                        Frames::Video { reader: Some(r), .. } => (r.info.fps, r.info.loop_start, r.timing.as_ref()),
                                        _ => (anim.fps, 0, None),
                                    };
                                    match timing {
                                        // the video's own song sections: the one playing loops its frames
                                        // (none playing: nothing shows between them)
                                        Some(tm) if !tm.sections.is_empty() => {
                                            // (on its own time: round its length)
                                            let at = if tm.own { Some(t.max(0.0) % tm.bgm[0].max(0.05)) } else { song };
                                            match tm.section_at(at) {
                                                Some(sec) if !sec.is_empty() => vta_core::vtv::SongTiming::frame_in(sec, fps, at.map_or(clock, |p| p - sec.song[0])),
                                                _ => continue,
                                            }
                                        }
                                        _ => anim::video_frame(count, fps, ls, t),
                                    }
                                } else {
                                    anim::frame_at(count, anim.fps, anim.frame_pingpong, t)
                                };
                                f.get(path, n, count)
                            }
                            None => {
                                let n = anim::frame_at(anim.frames, anim.fps, anim.frame_pingpong, t);
                                tex_at(textures, &frame_path(path, n)).or_else(|| tex_at(textures, path))
                            }
                        };
                        let Some(tex) = tex else { continue };
                        let (ps, pa) = match anim.pulse {
                            Some((b, size, a)) => (1.0 + size * ms(b), (1.0 - a + a * m(b)).max(0.0)),
                            None => (1.0, 1.0),
                        };
                        let buf = bufs[k].get_or_insert_with(|| SharedPixelBuffer::new(W, H)).make_mut_slice();
                        draw_anim(buf, &tex, anim, t, alpha, ps, pa);
                    }
                    Layer::Bars { bars, path } => {
                        let alpha = alpha * bars.timing.at(0.0, song).1;
                        let Some(tex) = tex_at(textures, path) else { continue };
                        if alpha <= 0.0 {
                            continue;
                        }
                        let pa = match bars.pulse {
                            Some((b, _, a)) => (1.0 - a + a * m(b)).max(0.0),
                            None => 1.0,
                        };
                        let v = bands.map(|b| b.bars).unwrap_or([0.0; 16]);
                        let buf = bufs[k].get_or_insert_with(|| SharedPixelBuffer::new(W, H)).make_mut_slice();
                        for r in bars.rects(&v) {
                            draw_quad(buf, &tex, r[0], r[1], r[2], r[3], 0.0, bars.color, bars.alpha * alpha * pa);
                        }
                    }
                    Layer::Particles { emitter, sim, path } => {
                        let Some(TexSlot::Done(Some(tex))) = textures.get(path.as_path()) else { continue };
                        let buf = bufs[k].get_or_insert_with(|| SharedPixelBuffer::new(W, H)).make_mut_slice();
                        // pulse="band size alpha": size x (1 + size x value), alpha x (1 - alpha + alpha x value)
                        let (ps, pa) = match emitter.pulse {
                            Some((b, size, alpha)) => (1.0 + size * ms(b), (1.0 - alpha + alpha * m(b)).max(0.0)),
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
    draw_quad(buf, tex, cx, cy, size, size, rot, tint, alpha);
}

/// An animation's pictures at time `t` on its timeline (the plugin's draw_tracks / draw_tiled):
/// `fade` its page's fade and song timing, `ps` / `pa` its music pulse (size, opacity).
fn draw_anim(buf: &mut [Px], tex: &Tex, a: &Anim, t: f32, fade: f32, ps: f32, pa: f32) {
    if a.tile {
        let Some(v) = a.tracks.first().and_then(|tr| anim::track_at(tr, t, a.prewarm)) else { return };
        let alpha = v.alpha * fade * pa;
        if alpha <= 0.003 {
            return;
        }
        for r in anim::tiles(&v, a.scroll, t) {
            draw_quad(buf, tex, r[0], r[1], r[2], r[3], -v.rot.to_radians(), v.color, alpha);
        }
        return;
    }
    let mut n = 0;
    for tr in &a.tracks {
        for c in 0..tr.copies {
            if n >= anim::SPRITES {
                return;
            }
            n += 1;
            let Some(v) = anim::track_at(tr, t - c as f32 * tr.offset, a.prewarm) else { continue };
            let mut alpha = v.alpha * fade;
            if a.attach == Attach::Page {
                // page effects fade near the page's edges, as particles do
                let edge = ((v.y - PAGE_TOP) / EDGE_FADE).min((PAGE_BOTTOM - v.y) / EDGE_FADE).min(v.x / EDGE_FADE).min((960.0 - v.x) / EDGE_FADE);
                alpha *= edge.clamp(0.0, 1.0);
            }
            if alpha <= 0.003 || v.w <= 0.0 || v.h <= 0.0 {
                continue;
            }
            draw_quad(buf, tex, v.x, v.y, v.w * ps, v.h * ps, -v.rot.to_radians(), v.color, alpha * pa);
        }
    }
}

/// A picture stretched to `w` x `h`, centred on (cx, cy), turned by `rot` radians, tinted.
#[allow(clippy::too_many_arguments)]
fn draw_quad(buf: &mut [Px], tex: &Tex, cx: f32, cy: f32, w: f32, h: f32, rot: f32, tint: [f32; 3], alpha: f32) {
    if w < 0.5 || h < 0.5 || alpha <= 0.0 {
        return;
    }
    let t = |v: f32| (v.clamp(0.0, 1.0) * alpha.clamp(0.0, 1.0) * 256.0) as u32;
    let (tr, tg, tb, ta) = (t(tint[0]), t(tint[1]), t(tint[2]), t(1.0));
    let (sin, cos) = rot.sin_cos();
    let hx = 0.5 * (w * cos.abs() + h * sin.abs());
    let hy = 0.5 * (w * sin.abs() + h * cos.abs());
    if cx + hx < 0.0 || cy + hy < 0.0 || cx - hx > W as f32 || cy - hy > H as f32 {
        return;
    }
    let x0 = (cx - hx).floor().max(0.0) as i32;
    let x1 = (cx + hx).ceil().min(W as f32 - 1.0) as i32;
    let y0 = (cy - hy).floor().max(0.0) as i32;
    let y1 = (cy + hy).ceil().min(H as f32 - 1.0) as i32;
    let (iw, ih) = (1.0 / w, 1.0 / h);
    let flat = rot == 0.0;
    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - cy;
        let row = (y as u32 * W) as usize;
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - cx;
            // into the picture's own (unturned) rectangle
            let (u, v) = if flat {
                (dx * iw + 0.5, dy * ih + 0.5)
            } else {
                ((dx * cos + dy * sin) * iw + 0.5, (-dx * sin + dy * cos) * ih + 0.5)
            };
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let p = tex.sample(u, v);
            over(&mut buf[row + x as usize], [p[0] * tr >> 8, p[1] * tg >> 8, p[2] * tb >> 8, p[3] * ta >> 8]);
        }
    }
}

#[cfg(test)]
mod anim_tests {
    use super::*;

    /// Renders page `VTA_FX_PAGE` of the theme folder `VTA_FX_THEME` at a few times to PNGs in
    /// `VTA_FX_OUT` (a look at the animation drawing, not a check).
    #[test]
    #[ignore]
    fn render_a_theme_page() {
        let (Ok(dir), Ok(out)) = (std::env::var("VTA_FX_THEME"), std::env::var("VTA_FX_OUT")) else { return };
        let page: u32 = std::env::var("VTA_FX_PAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
        let dir = std::path::PathBuf::from(dir);
        let theme = vta_core::theme::parse_theme_xml(&dir.join("theme.xml"));
        let p = &theme.plugin;
        let fx: Vec<StageFx> = vta_core::effects::page_effects(p, page)
            .into_iter()
            .filter_map(|id| {
                let n = vta_core::effects::effect(p, id)?;
                if let Some(a) = Anim::read(n) {
                    return Some(StageFx::Anim(a.clone(), dir.join(&a.image)));
                }
                if let Some(b) = Bars::read(n) {
                    return Some(StageFx::Bars(b.clone(), dir.join(&b.image)));
                }
                Emitter::read(n).map(|e| StageFx::Particles(e.clone(), dir.join(&e.image)))
            })
            .collect();
        let mut st = FxStage::default();
        st.set(page as i32, fx, false, false);
        for _ in 0..200 {
            if st.pictures_ready() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for (k, secs) in [0.1f32, 2.0, 4.0, 8.0].iter().enumerate() {
            let mut t = 0.0;
            while t < *secs {
                st.step(0.05);
                t += 0.05;
            }
            let f = st.render(1.0);
            let mut img = image::RgbaImage::from_pixel(W, H, image::Rgba([0, 0, 0, 255]));
            for layer in [&f.behind_picture, &f.behind_icons, &f.front] {
                let Some(buf) = layer.to_rgba8_premultiplied() else { continue };
                for (d, s) in img.pixels_mut().zip(buf.as_slice()) {
                    let a = s.a as u32;
                    for (i, c) in [s.r, s.g, s.b].iter().enumerate() {
                        d.0[i] = (*c as u32 + d.0[i] as u32 * (255 - a) / 255).min(255) as u8;
                    }
                }
            }
            img.save(format!("{out}/page{page}_{k}.png")).unwrap();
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
