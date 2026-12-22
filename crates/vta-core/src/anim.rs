//! Animations: an `<Effect>` that moves pictures along `<Track>`s (a picture on a path, a tiling
//! backdrop, a frame animation or a video) or shows the music as `<Bars>`, read and written as the
//! plugin parses them (vtatheme `xml.c` parse_effect / parse_track) and evaluated with its maths
//! (`fx.c` track_at / frame_at / draw_tiled / draw_bars), so the preview matches the Vita.
//!
//! Timing (`clock="song" from to`): such an effect follows the theme music. Its timeline is the
//! song's position (in the loop: after the loop end the music goes back to the loop start, and so
//! does the effect) minus `from`, and it only shows while the song is between `from` and `to`.
//! The loop points are the BGM file's own (its RIFF `smpl` chunk; the whole song without one).
//! Without music playing it runs on its own clock.

use crate::effects::{band_attr, floats, fmt_list, fmt_num, read_float, Attach};
use crate::theme::XmlNode;
use crate::xml_util::{attr, child, element, is, set};

/// Tracks per effect (`FX_TRACKS`).
pub const TRACKS: usize = 4;
/// A video's song sections (`FX_SECTIONS`).
pub const SECTIONS: usize = 8;

/// `<Section song="from to" clip="from to"/>`: while the (song-timed) video's music is between
/// `song`, the video loops its piece `clip` (seconds into the video).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Section {
    pub song: [f32; 2],
    pub clip: [f32; 2],
}
/// Keys per track (`FX_TRACK_KEYS`).
pub const KEYS: usize = 12;
/// Copies of one track (`FX_TRACK_COPY`).
pub const COPIES: u32 = 8;
/// Frames of an animated picture held in memory (`FX_FRAMES`).
pub const FRAMES: u32 = 24;
/// Frames of a streamed picture folder (`VID_MAX_FRAMES`).
pub const STREAM_FRAMES: u32 = 9000;
/// Sprites per effect (`FX_MAX_SPRITES`).
pub const SPRITES: u32 = 32;
/// A song-timed effect fades in and out over this at its `from` / `to`.
pub const SONG_FADE: f32 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ease {
    #[default]
    Linear,
    In,
    Out,
    InOut,
    /// Holds this key's values until the next one.
    Step,
}

pub const EASES: [(Ease, &str); 5] =
    [(Ease::Linear, "linear"), (Ease::In, "in"), (Ease::Out, "out"), (Ease::InOut, "inOut"), (Ease::Step, "step")];

impl Ease {
    fn word(self) -> &'static str {
        EASES.iter().find(|e| e.0 == self).map(|e| e.1).unwrap_or("linear")
    }

    pub fn index(self) -> usize {
        EASES.iter().position(|e| e.0 == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> Ease {
        EASES.get(i).map(|e| e.0).unwrap_or_default()
    }

    /// `f` (0..1 through the span) eased.
    pub fn apply(self, f: f32) -> f32 {
        match self {
            Ease::In => f * f,
            Ease::Out => f * (2.0 - f),
            Ease::InOut => f * f * (3.0 - 2.0 * f),
            Ease::Step => 0.0,
            Ease::Linear => f,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Loop {
    /// Back to the first key after the last.
    #[default]
    Repeat,
    /// Back and forth.
    PingPong,
    /// Plays once and stays on the last key.
    Once,
}

/// One key on a track: where the picture is at `t` seconds. A key only sets what it lists; the
/// rest carries over from the key before (here every value is stored, as carried over).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub t: f32,
    /// Its centre on the 960x544 screen.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Degrees, clockwise.
    pub rot: f32,
    pub alpha: f32,
    pub color: [f32; 3],
    /// How it moves from this key to the next.
    pub ease: Ease,
}

/// What the first key starts from (the plugin's `cur`): the centre, 32 px, opaque, white.
pub const FIRST_KEY: Key =
    Key { t: 0.0, x: 480.0, y: 272.0, w: 32.0, h: 32.0, rot: 0.0, alpha: 1.0, color: [1.0; 3], ease: Ease::Linear };

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub looping: Loop,
    /// The same path this many times, each `offset` seconds after the one before.
    pub copies: u32,
    pub offset: f32,
    /// Depth (for pictures turned in 3D: leave 0).
    pub z: f32,
    pub keys: Vec<Key>,
}

impl Default for Track {
    fn default() -> Self {
        Track { looping: Loop::Repeat, copies: 1, offset: 0.0, z: 0.0, keys: vec![FIRST_KEY] }
    }
}

/// What an effect's time follows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Timing {
    /// `clock="song"`: the music's position, not the effect's own clock.
    pub song: bool,
    /// Song time (seconds) it starts at; its timeline's 0.
    pub from: f32,
    /// Song time it ends at (None: not before the song does).
    pub to: Option<f32>,
}

impl Timing {
    pub fn read(attrs: &[(String, String)]) -> Timing {
        let mut t = Timing { song: word(attrs, "clock", "song"), ..Timing::default() };
        read_float(attrs, "from", &mut t.from, 0.0, 3600.0);
        let mut to = -1.0;
        read_float(attrs, "to", &mut to, 0.0, 3600.0);
        t.to = (to >= 0.0).then_some(to);
        t
    }

    pub fn write(&self, attrs: &mut Vec<(String, String)>) {
        set(attrs, "clock", self.song.then(|| "song".into()));
        set(attrs, "from", (self.song && self.from > 0.0).then(|| fmt_num(self.from)));
        set(attrs, "to", self.to.filter(|_| self.song).map(fmt_num));
    }

    /// The effect's time and how much of it shows (0..1) at song position `song` (seconds, in
    /// the loop; None: no music playing, so `own` is used and it shows).
    pub fn at(&self, own: f32, song: Option<f32>) -> (f32, f32) {
        match song.filter(|_| self.song) {
            None => (own, 1.0),
            Some(p) => {
                let mut k = ((p - self.from) / SONG_FADE).clamp(0.0, 1.0);
                if let Some(to) = self.to {
                    k = k.min(((to - p) / SONG_FADE).clamp(0.0, 1.0));
                }
                (p - self.from, k)
            }
        }
    }
}

/// The BGM's loop, in seconds of output (the music plays to `end`, then from `start`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SongLoop {
    pub start: f64,
    pub end: f64,
}

impl SongLoop {
    /// Where the song is after `played` seconds of output.
    pub fn position(&self, played: f64) -> f64 {
        let len = self.end - self.start;
        if played < self.end || len <= 0.0 {
            return played;
        }
        self.start + (played - self.start) % len
    }

    pub fn length(&self) -> f64 {
        self.end - self.start
    }
}

/// The loop an AT9 (RIFF/WAVE) file plays: its `smpl` loop, else the whole song, in output
/// samples (the encoder delay from `fact` taken off), as seconds. None when not readable.
pub fn song_loop(header: &[u8]) -> Option<SongLoop> {
    if header.len() < 12 || &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return None;
    }
    let u32_at = |b: &[u8], i: usize| b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let (mut rate, mut total, mut delay, mut lp) = (None, None, 0u32, None);
    let mut i = 12;
    while i + 8 <= header.len() {
        let id = &header[i..i + 4];
        let n = u32_at(header, i + 4)? as usize;
        let body = &header[i + 8..(i + 8 + n).min(header.len())];
        match id {
            b"fmt " => rate = u32_at(body, 4),
            b"fact" => {
                total = u32_at(body, 0);
                delay = u32_at(body, 4).unwrap_or(0);
            }
            b"smpl" => {
                if u32_at(body, 28).unwrap_or(0) >= 1 {
                    lp = u32_at(body, 36 + 8).zip(u32_at(body, 36 + 12));
                }
            }
            b"data" => break,
            _ => {}
        }
        i += 8 + n + (n & 1);
    }
    let rate = rate.filter(|r| *r > 0)? as f64;
    let total = total? as f64;
    let (start, end) = match lp {
        Some((s, e)) if e > s => ((s.saturating_sub(delay)) as f64, ((e + 1).saturating_sub(delay) as f64).min(total)),
        _ => (0.0, total),
    };
    Some(SongLoop { start: start / rate, end: end / rate })
}

/// A moving / animated picture `<Effect>` (one with `<Track>`s).
#[derive(Debug, Clone, PartialEq)]
pub struct Anim {
    pub id: i32,
    /// The picture; for frames, frame 0 (the number before its extension counts up); a `.vtv` is
    /// a video.
    pub image: String,
    pub attach: Attach,
    pub front: bool,
    pub hide_wave: bool,
    pub frames: u32,
    pub fps: f32,
    /// Frames go back and forth (`frameLoop="pingpong"`).
    pub frame_pingpong: bool,
    /// `stream="1"`: a folder of numbered 8-bit PNG frames played like a video.
    pub stream: bool,
    pub start_after_fade: bool,
    pub prewarm: bool,
    /// `tile="1"`: the first track's key is one tile; the picture repeats over the screen.
    pub tile: bool,
    /// Tiles move this many px a second.
    pub scroll: [f32; 2],
    pub tracks: Vec<Track>,
    pub timing: Timing,
    /// A song-timed video's song sections (see `Section`).
    pub sections: Vec<Section>,
    /// (band, size, alpha), kept as written.
    pub pulse: Option<(usize, f32, f32)>,
}

/// A music visualizer `<Effect>` (`<Bars>`).
#[derive(Debug, Clone, PartialEq)]
pub struct Bars {
    pub id: i32,
    pub image: String,
    pub attach: Attach,
    pub front: bool,
    pub hide_wave: bool,
    pub count: u32,
    /// x y w h: the bars stand on the bottom edge (mirrored: centred on the middle).
    pub area: [f32; 4],
    pub gap: f32,
    pub mirror: bool,
    pub alpha: f32,
    pub color: [f32; 3],
    pub timing: Timing,
    pub pulse: Option<(usize, f32, f32)>,
}

impl Default for Bars {
    fn default() -> Self {
        Bars {
            id: 1,
            image: String::new(),
            attach: Attach::Page,
            front: false,
            hide_wave: false,
            count: 16,
            area: [80.0, 300.0, 800.0, 200.0],
            gap: 0.25,
            mirror: false,
            alpha: 1.0,
            color: [1.0; 3],
            timing: Timing::default(),
            pulse: None,
        }
    }
}

fn word(attrs: &[(String, String)], name: &str, w: &str) -> bool {
    attr(attrs, name).is_some_and(|v| v.trim() == w)
}

/// The Effect's id and picture as the plugin takes them (a file in the theme folder).
fn id_image(attrs: &[(String, String)]) -> Option<(i32, String)> {
    let id = attr(attrs, "id")?.trim().parse::<i32>().ok().filter(|&i| i > 0)?;
    let image = attr(attrs, "image")?.to_string();
    if image.is_empty() || image.contains("..") || image.starts_with('/') || image.contains(':') {
        return None;
    }
    Some((id, image))
}

/// attach / depth / hideWave as the plugin reads them.
fn placement(attrs: &[(String, String)]) -> (Attach, bool, bool) {
    let hide = word(attrs, "hideWave", "1");
    let bg = if attr(attrs, "attach").is_some() { word(attrs, "attach", "background") } else { hide };
    let attach = match (bg, word(attrs, "depth", "behindImage")) {
        (false, _) => Attach::Page,
        (true, false) => Attach::Background,
        (true, true) => Attach::BehindImage,
    };
    (attach, word(attrs, "depth", "front"), hide)
}

fn write_placement(attrs: &mut Vec<(String, String)>, attach: Attach, front: bool, hide: bool) {
    set(attrs, "hideWave", hide.then(|| "1".into()));
    let bg = attach != Attach::Page;
    set(attrs, "attach", (bg != hide).then(|| if bg { "background" } else { "page" }.into()));
    let depth = match (attach, front) {
        (Attach::BehindImage, _) => Some("behindImage".into()),
        (_, true) => Some("front".into()),
        _ => attr(attrs, "depth").filter(|d| d.trim() == "behind").map(str::to_string),
    };
    set(attrs, "depth", depth);
}

fn clamp_key(k: &mut Key) {
    k.x = k.x.clamp(-2000.0, 3000.0);
    k.y = k.y.clamp(-2000.0, 3000.0);
    k.w = k.w.clamp(0.0, 2048.0);
    k.h = k.h.clamp(0.0, 2048.0);
    k.rot = k.rot.clamp(-36000.0, 36000.0);
    k.alpha = k.alpha.clamp(0.0, 1.0);
    for c in &mut k.color {
        *c = c.clamp(0.0, 1.0);
    }
}

/// `<Track>`: None without a usable key (the plugin drops it).
fn read_track(n: &XmlNode) -> Option<Track> {
    let XmlNode::Element { attrs, children, .. } = n else { return None };
    let mut tr = Track { keys: Vec::new(), ..Track::default() };
    tr.looping = if word(attrs, "loop", "pingpong") {
        Loop::PingPong
    } else if word(attrs, "loop", "once") {
        Loop::Once
    } else {
        Loop::Repeat
    };
    let mut c = 1.0;
    read_float(attrs, "copies", &mut c, 1.0, COPIES as f32);
    tr.copies = c as u32;
    read_float(attrs, "offset", &mut tr.offset, 0.0, 600.0);
    read_float(attrs, "z", &mut tr.z, -100000.0, 100000.0);
    let mut cur = FIRST_KEY;
    for k in children.iter().filter(|c| is(c, "Key")) {
        if tr.keys.len() >= KEYS {
            break;
        }
        let XmlNode::Element { attrs: a, .. } = k else { continue };
        let Some(&t) = attr(a, "t").map(floats).as_ref().and_then(|v| v.first()) else { continue };
        if !(0.0..=3600.0).contains(&t) || tr.keys.last().is_some_and(|l| t < l.t) {
            continue;
        }
        cur.t = t;
        let one = |n: &str| attr(a, n).map(floats).and_then(|v| v.first().copied());
        if let Some(v) = one("x") {
            cur.x = v;
        }
        if let Some(v) = one("y") {
            cur.y = v;
        }
        if let Some(v) = attr(a, "size").map(floats) {
            match v.len() {
                1 => (cur.w, cur.h) = (v[0], v[0]),
                2.. => (cur.w, cur.h) = (v[0], v[1]),
                _ => {}
            }
        }
        if let Some(v) = one("rot") {
            cur.rot = v;
        }
        if let Some(v) = one("alpha") {
            cur.alpha = v;
        }
        if let Some(v) = attr(a, "color").map(floats).filter(|v| v.len() >= 3) {
            cur.color = [v[0], v[1], v[2]];
        }
        if let Some(e) = attr(a, "ease") {
            cur.ease = EASES.iter().find(|w| w.1 == e.trim()).map(|w| w.0).unwrap_or(Ease::Linear);
        }
        clamp_key(&mut cur);
        tr.keys.push(cur);
    }
    (!tr.keys.is_empty()).then_some(tr)
}

/// `<Track>` with each key listing only what changed from the one before (the plugin carries
/// the rest over, so it reads back the same).
fn read_section(n: &XmlNode) -> Option<Section> {
    let XmlNode::Element { attrs, .. } = n else { return None };
    let song = attr(attrs, "song").map(floats)?;
    let clip = attr(attrs, "clip").map(floats)?;
    let ok = |v: &[f32]| v.len() >= 2 && v[0] >= 0.0 && v[1] > v[0] && v[1] <= 3600.0;
    (ok(&song) && ok(&clip)).then(|| Section { song: [song[0], song[1]], clip: [clip[0], clip[1]] })
}

fn write_section(s: &Section) -> XmlNode {
    element("Section", vec![("song".into(), fmt_list(&s.song)), ("clip".into(), fmt_list(&s.clip))], "")
}

fn write_track(tr: &Track) -> XmlNode {
    let mut a = Vec::new();
    match tr.looping {
        Loop::PingPong => a.push(("loop".into(), "pingpong".into())),
        Loop::Once => a.push(("loop".into(), "once".into())),
        Loop::Repeat => {}
    }
    if tr.copies > 1 {
        a.push(("copies".into(), tr.copies.to_string()));
    }
    if tr.offset != 0.0 {
        a.push(("offset".into(), fmt_num(tr.offset)));
    }
    if tr.z != 0.0 {
        a.push(("z".into(), fmt_num(tr.z)));
    }
    let mut n = element("Track", a, "");
    let XmlNode::Element { children, .. } = &mut n else { unreachable!() };
    let mut prev = FIRST_KEY;
    for k in &tr.keys {
        let mut a: Vec<(String, String)> = vec![("t".into(), fmt_num(k.t))];
        if k.x != prev.x {
            a.push(("x".into(), fmt_num(k.x)));
        }
        if k.y != prev.y {
            a.push(("y".into(), fmt_num(k.y)));
        }
        if (k.w, k.h) != (prev.w, prev.h) {
            a.push(("size".into(), if k.w == k.h { fmt_num(k.w) } else { fmt_list(&[k.w, k.h]) }));
        }
        if k.rot != prev.rot {
            a.push(("rot".into(), fmt_num(k.rot)));
        }
        if k.alpha != prev.alpha {
            a.push(("alpha".into(), fmt_num(k.alpha)));
        }
        if k.color != prev.color {
            a.push(("color".into(), fmt_list(&k.color)));
        }
        if k.ease != prev.ease {
            a.push(("ease".into(), k.ease.word().into()));
        }
        children.push(element("Key", a, ""));
        prev = *k;
    }
    n
}

fn has(children: &[XmlNode], name: &str) -> bool {
    children.iter().any(|c| is(c, name))
}

/// Puts `new` in place of every `name` child (where the first was; at the end when none).
fn replace_children(children: &mut Vec<XmlNode>, name: &str, new: Vec<XmlNode>) {
    let at = children.iter().position(|c| is(c, name)).unwrap_or(children.len());
    children.retain(|c| !is(c, name));
    let at = at.min(children.len());
    for (k, n) in new.into_iter().enumerate() {
        children.insert(at + k, n);
    }
}

fn fresh_effect(effect: &mut XmlNode) {
    if !matches!(effect, XmlNode::Element { name, .. } if name == "Effect") {
        *effect = element("Effect", Vec::new(), "");
    }
}

impl Anim {
    /// An Effect with Tracks (and no Emitter, Bars or WaveRender), as the plugin reads it.
    pub fn read(effect: &XmlNode) -> Option<Anim> {
        let XmlNode::Element { name, attrs, children, .. } = effect else { return None };
        if name != "Effect" || has(children, "Emitter") || has(children, "Bars") || has(children, "WaveRender") {
            return None;
        }
        let (id, image) = id_image(attrs)?;
        let tracks: Vec<Track> = children.iter().filter(|c| is(c, "Track")).filter_map(read_track).take(TRACKS).collect();
        if tracks.is_empty() {
            return None;
        }
        let (attach, front, hide_wave) = placement(attrs);
        let stream = word(attrs, "stream", "1");
        let mut frames = 1u32;
        if let Some(v) = attr(attrs, "frames").and_then(|v| v.trim().parse::<i64>().ok()) {
            frames = v.clamp(1, if stream { STREAM_FRAMES } else { FRAMES } as i64) as u32;
        }
        let mut fps = 10.0;
        read_float(attrs, "fps", &mut fps, 0.1, 60.0);
        let mut scroll = [0.0; 2];
        if let Some(v) = attr(attrs, "scroll").map(floats).filter(|v| v.len() >= 2) {
            if v[..2].iter().all(|x| (-2000.0..=2000.0).contains(x)) {
                scroll = [v[0], v[1]];
            }
        }
        Some(Anim {
            id,
            image,
            attach,
            front,
            hide_wave,
            frames,
            fps,
            frame_pingpong: word(attrs, "frameLoop", "pingpong"),
            stream,
            start_after_fade: word(attrs, "start", "afterFade"),
            prewarm: !word(attrs, "prewarm", "0"),
            tile: word(attrs, "tile", "1"),
            scroll,
            tracks,
            timing: Timing::read(attrs),
            sections: children.iter().filter(|c| is(c, "Section")).filter_map(read_section).take(SECTIONS).collect(),
            pulse: band_attr(attrs, "pulse", 2).map(|(b, v)| (b, v[0], v[1].min(1.0))),
        })
    }

    /// Writes it into `effect`, keeping what it doesn't model (music settings, comments).
    pub fn write(&self, effect: &mut XmlNode) {
        fresh_effect(effect);
        let XmlNode::Element { attrs, children, .. } = effect else { unreachable!() };
        set(attrs, "id", Some(self.id.to_string()));
        set(attrs, "image", Some(self.image.clone()));
        write_placement(attrs, self.attach, self.front, self.hide_wave);
        let animated = self.frames > 1 || self.stream;
        set(attrs, "frames", animated.then(|| self.frames.to_string()));
        set(attrs, "fps", (animated && self.fps != 10.0).then(|| fmt_num(self.fps)));
        set(attrs, "frameLoop", (animated && self.frame_pingpong).then(|| "pingpong".into()));
        set(attrs, "stream", self.stream.then(|| "1".into()));
        set(attrs, "start", self.start_after_fade.then(|| "afterFade".into()));
        set(attrs, "prewarm", (!self.prewarm).then(|| "0".into()));
        set(attrs, "tile", self.tile.then(|| "1".into()));
        set(attrs, "scroll", (self.tile && self.scroll != [0.0; 2]).then(|| fmt_list(&self.scroll)));
        self.timing.write(attrs);
        replace_children(children, "Track", self.tracks.iter().take(TRACKS).map(write_track).collect());
        let sections = if self.timing.song { self.sections.iter().take(SECTIONS).map(write_section).collect() } else { Vec::new() };
        replace_children(children, "Section", sections);
    }

    /// The song section playing at song position `song` (None: no music, so the first), as the
    /// plugin's `song_section`.
    pub fn section_at(&self, song: Option<f32>) -> Option<&Section> {
        if !self.timing.song {
            return None;
        }
        match song {
            None => self.sections.first(),
            Some(p) => self.sections.iter().rev().find(|s| p >= s.song[0] && p < s.song[1]),
        }
    }

    pub fn is_video(&self) -> bool {
        self.image.to_ascii_lowercase().ends_with(".vtv")
    }

    /// Sprites it uses (`x->max`): one per copy, or a tiling's grid.
    pub fn sprites(&self) -> u32 {
        if self.tile {
            let Some(tr) = self.tracks.first() else { return 0 };
            let grid = tr
                .keys
                .iter()
                .filter(|k| k.w >= 8.0 && k.h >= 8.0)
                .map(|k| ((960.0 / k.w) as u32 + 2) * ((544.0 / k.h) as u32 + 2))
                .max()
                .unwrap_or(0);
            return grid.min(SPRITES);
        }
        self.tracks.iter().map(|t| t.copies).sum::<u32>().min(SPRITES)
    }


    /// One cycle of its longest track (seconds; pingpong counts there and back; 0 when it stands).
    pub fn cycle(&self) -> f32 {
        self.tracks
            .iter()
            .map(|t| {
                let end = t.keys.last().map(|k| k.t).unwrap_or(0.0);
                if t.looping == Loop::PingPong { 2.0 * end } else { end }
            })
            .fold(0.0, f32::max)
    }

    /// One cycle of its frames (seconds; 0 for a still picture).
    pub fn frame_cycle(&self) -> f32 {
        if self.frames <= 1 || self.fps <= 0.0 {
            return 0.0;
        }
        let n = if self.frame_pingpong { 2 * self.frames - 2 } else { self.frames };
        n as f32 / self.fps
    }
}

impl Bars {
    pub fn read(effect: &XmlNode) -> Option<Bars> {
        let XmlNode::Element { name, attrs, children, .. } = effect else { return None };
        if name != "Effect" || has(children, "Emitter") || has(children, "WaveRender") {
            return None;
        }
        let XmlNode::Element { attrs: a, .. } = child(children, "Bars")? else { return None };
        let (id, image) = id_image(attrs)?;
        let (attach, front, hide_wave) = placement(attrs);
        let mut b = Bars { id, image, attach, front, hide_wave, ..Bars::default() };
        let mut cnt = 16.0;
        read_float(a, "count", &mut cnt, 1.0, SPRITES as f32);
        b.count = cnt as u32;
        if let Some(v) = attr(a, "area").map(floats).filter(|v| v.len() >= 4) {
            if v[2] > 0.0 && v[3] > 0.0 && v[2] <= 4000.0 && v[3] <= 2000.0 {
                b.area = [v[0], v[1], v[2], v[3]];
            }
        }
        read_float(a, "gap", &mut b.gap, 0.0, 0.9);
        b.mirror = word(a, "mirror", "1");
        read_float(a, "alpha", &mut b.alpha, 0.0, 1.0);
        if let Some(v) = attr(a, "color").map(floats).filter(|v| v.len() >= 3) {
            b.color = [v[0].clamp(0.0, 1.0), v[1].clamp(0.0, 1.0), v[2].clamp(0.0, 1.0)];
        }
        b.timing = Timing::read(attrs);
        b.pulse = band_attr(attrs, "pulse", 2).map(|(bd, v)| (bd, v[0], v[1].min(1.0)));
        Some(b)
    }

    pub fn write(&self, effect: &mut XmlNode) {
        fresh_effect(effect);
        let XmlNode::Element { attrs, children, .. } = effect else { unreachable!() };
        set(attrs, "id", Some(self.id.to_string()));
        set(attrs, "image", Some(self.image.clone()));
        write_placement(attrs, self.attach, self.front, self.hide_wave);
        self.timing.write(attrs);
        let d = Bars::default();
        if !has(children, "Bars") {
            children.push(element("Bars", Vec::new(), ""));
        }
        let Some(XmlNode::Element { attrs: a, .. }) = children.iter_mut().find(|c| is(c, "Bars")) else { unreachable!() };
        set(a, "count", (self.count != d.count).then(|| self.count.to_string()));
        set(a, "area", (self.area != d.area).then(|| fmt_list(&self.area)));
        set(a, "gap", (self.gap != d.gap).then(|| fmt_num(self.gap)));
        set(a, "mirror", self.mirror.then(|| "1".into()));
        set(a, "alpha", (self.alpha != d.alpha).then(|| fmt_num(self.alpha)));
        set(a, "color", (self.color != d.color).then(|| fmt_list(&self.color)));
    }

    /// Each bar's rectangle (centre x, centre y, w, h) for band values `v` (16, 0..1).
    pub fn rects(&self, v: &[f32; 16]) -> Vec<[f32; 4]> {
        let n = self.count.max(1) as usize;
        let bw = self.area[2] / n as f32;
        let ww = bw * (1.0 - self.gap);
        let big_h = self.area[3];
        (0..n)
            .map(|k| {
                let pos = ((k as f32 + 0.5) * 16.0 / n as f32 - 0.5).max(0.0);
                let b0 = (pos as usize).min(15);
                let b1 = (b0 + 1).min(15);
                let f = (pos - b0 as f32).clamp(0.0, 1.0);
                let h = (big_h * (v[b0] + (v[b1] - v[b0]) * f)).max(2.0);
                let x = self.area[0] + (k as f32 + 0.5) * bw;
                let y = if self.mirror { self.area[1] + big_h * 0.5 } else { self.area[1] + big_h - h * 0.5 };
                [x, y, ww, h]
            })
            .collect()
    }
}

fn wrap(v: f32, period: f32) -> f32 {
    if period <= 0.0 {
        return 0.0;
    }
    let v = v - (v / period).trunc() * period;
    if v < 0.0 { v + period } else { v }
}

/// The track at `t` seconds since its start (None: nothing shows, a later copy not started yet).
pub fn track_at(tr: &Track, t: f32, prewarm: bool) -> Option<Key> {
    let ks = &tr.keys;
    let n = ks.len();
    let last = ks.last()?;
    let end = last.t;
    if t < 0.0 && (tr.looping == Loop::Once || !prewarm) {
        return None;
    }
    let u = if n == 1 || end <= 0.0 {
        0.0
    } else {
        match tr.looping {
            Loop::Once => t.min(end),
            Loop::PingPong => {
                let u = wrap(t, 2.0 * end);
                if u > end { 2.0 * end - u } else { u }
            }
            Loop::Repeat => wrap(t, end),
        }
    };
    let mut i = 0;
    while i + 1 < n && ks[i + 1].t <= u {
        i += 1;
    }
    if i + 1 >= n {
        return Some(ks[i]);
    }
    let (a, b) = (&ks[i], &ks[i + 1]);
    let span = b.t - a.t;
    let f = if span > 0.0 { a.ease.apply((u - a.t) / span) } else { 1.0 };
    let l = |x: f32, y: f32| x + (y - x) * f;
    Some(Key {
        t: u,
        x: l(a.x, b.x),
        y: l(a.y, b.y),
        w: l(a.w, b.w),
        h: l(a.h, b.h),
        rot: l(a.rot, b.rot),
        alpha: l(a.alpha, b.alpha),
        color: [l(a.color[0], b.color[0]), l(a.color[1], b.color[1]), l(a.color[2], b.color[2])],
        ease: a.ease,
    })
}

/// The frame shown at `t` seconds (`frame_at`).
pub fn frame_at(frames: u32, fps: f32, pingpong: bool, t: f32) -> u32 {
    if frames <= 1 {
        return 0;
    }
    let f = ((t * fps) as i64).max(0) as u64;
    if pingpong {
        let period = 2 * frames as u64 - 2;
        let f = f % period;
        return if f < frames as u64 { f as u32 } else { (period - f) as u32 };
    }
    (f % frames as u64) as u32
}

/// A `.vtv` video frame at `t` seconds: straight through, then from its loop frame.
pub fn video_frame(count: u32, fps: f32, loop_start: u32, t: f32) -> u32 {
    if count <= 1 {
        return 0;
    }
    let f = ((t.max(0.0) * fps) as u64).min(u32::MAX as u64) as u32;
    if f < count {
        return f;
    }
    let ls = if loop_start < count { loop_start } else { 0 };
    ls + (f - ls) % (count - ls)
}

/// The frame `t` seconds into a song section looping the video's piece `from`..`to` (seconds),
/// as the plugin's `vta_video_frame_in`.
pub fn video_frame_in(count: u32, fps: f32, t: f32, from: f32, to: f32) -> u32 {
    let count = count.max(1) as i64;
    let a = ((from * fps + 0.5) as i64).clamp(0, count - 1);
    let b = ((to * fps + 0.5) as i64).min(count).max(a + 1);
    let k = ((t * fps) as i64).max(0);
    (a + k % (b - a)) as u32
}

/// One tile of a tiling, as drawn: its centre and size.
pub fn tiles(key: &Key, scroll: [f32; 2], t: f32) -> Vec<[f32; 4]> {
    if key.w < 8.0 || key.h < 8.0 {
        return Vec::new();
    }
    let cols = (960.0 / key.w) as i32 + 2;
    let rows = (544.0 / key.h) as i32 + 2;
    if (cols * rows) as u32 > SPRITES {
        return Vec::new();
    }
    let left = wrap(key.x - key.w * 0.5 + scroll[0] * t, key.w) - key.w;
    let top = wrap(key.y - key.h * 0.5 + scroll[1] * t, key.h) - key.h;
    let mut out = Vec::with_capacity((cols * rows) as usize);
    for r in 0..rows {
        for c in 0..cols {
            out.push([left + c as f32 * key.w + key.w * 0.5, top + r as f32 * key.h + key.h * 0.5, key.w + 0.5, key.h + 0.5]);
        }
    }
    out
}

/// The file name of frame `k` (the number before the extension counts up, keeping its width).
pub fn frame_name(first: &str, k: u32) -> String {
    let (stem, ext) = first.rsplit_once('.').unwrap_or((first, ""));
    let digits = stem.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return first.to_string();
    }
    let (head, num) = stem.split_at(stem.len() - digits);
    let n: u64 = num.parse().unwrap_or(0) + k as u64;
    let dot = if ext.is_empty() { "" } else { "." };
    format!("{head}{n:0width$}{dot}{ext}", width = digits)
}

/// A tile `w` x `h` is big enough: the screen's grid of them fits the plugin's pictures.
pub fn tile_fits(w: f32, h: f32) -> bool {
    w >= 8.0 && h >= 8.0 && ((960.0 / w) as u32 + 2) * ((544.0 / h) as u32 + 2) <= SPRITES
}

/// A new animation effect: `image` on one track standing at (x, y), `size` px.
pub fn new_anim(image: &str, x: f32, y: f32, w: f32, h: f32) -> Anim {
    Anim {
        id: 1,
        image: image.into(),
        attach: Attach::Page,
        front: false,
        hide_wave: false,
        frames: 1,
        fps: 10.0,
        frame_pingpong: false,
        stream: false,
        start_after_fade: false,
        prewarm: true,
        tile: false,
        scroll: [0.0; 2],
        tracks: vec![Track { keys: vec![Key { x, y, w, h, ..FIRST_KEY }], ..Track::default() }],
        timing: Timing::default(),
        sections: Vec::new(),
        pulse: None,
    }
}

/// The node for a new animation.
pub fn anim_node(a: &Anim) -> XmlNode {
    let mut n = element("Effect", Vec::new(), "");
    a.write(&mut n);
    n
}

pub fn bars_node(b: &Bars) -> XmlNode {
    let mut n = element("Effect", Vec::new(), "");
    b.write(&mut n);
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::XmlNode;

    fn parse(xml: &str) -> XmlNode {
        let doc = roxmltree::Document::parse(xml).expect("xml");
        crate::theme::node_from_xml(doc.root_element())
    }

    #[test]
    fn page_three_reads_and_writes_back_the_same() {
        let src = r#"<Effect id="12" image="rc_moon.png" attach="background" depth="behindImage" pulse="bass 0.35 0"><Track loop="pingpong"><Key t="0" x="300" y="150" size="96" ease="inOut"/><Key t="20" x="660" y="120"/></Track></Effect>"#;
        let n = parse(src);
        let a = Anim::read(&n).expect("anim");
        assert_eq!(a.tracks[0].looping, Loop::PingPong);
        assert_eq!(a.tracks[0].keys[1].w, 96.0, "size carries over");
        assert_eq!(a.tracks[0].keys[1].ease, Ease::InOut, "ease carries over");
        assert_eq!(a.attach, Attach::BehindImage);
        let mut m = n.clone();
        a.write(&mut m);
        assert_eq!(Anim::read(&m), Some(a.clone()));
        // the music setting it doesn't model stays
        let XmlNode::Element { attrs, .. } = &m else { unreachable!() };
        assert_eq!(attr(attrs, "pulse"), Some("bass 0.35 0"));
    }

    #[test]
    fn tiles_and_frames_read() {
        let n = parse(r#"<Effect id="11" image="rc_star_00.png" frames="6" fps="6" attach="background" depth="behindImage" tile="1" scroll="40 0"><Track><Key t="0" x="0" y="0" size="256"/></Track></Effect>"#);
        let a = Anim::read(&n).unwrap();
        assert!(a.tile && a.frames == 6 && a.fps == 6.0 && a.scroll == [40.0, 0.0]);
        assert_eq!(a.sprites(), 20);
        assert_eq!(frame_at(6, 6.0, false, 1.5), 3);
        assert_eq!(frame_at(6, 6.0, true, 7.0 / 6.0 + 0.01), 3);
        assert_eq!(frame_name("rc_star_00.png", 5), "rc_star_05.png");
    }

    #[test]
    fn tracks_move_like_the_plugin() {
        let tr = Track {
            looping: Loop::PingPong,
            keys: vec![Key { x: 0.0, ..FIRST_KEY }, Key { t: 10.0, x: 100.0, ..FIRST_KEY }],
            ..Track::default()
        };
        assert_eq!(track_at(&tr, 5.0, true).unwrap().x, 50.0);
        assert_eq!(track_at(&tr, 15.0, true).unwrap().x, 50.0);
        let once = Track { looping: Loop::Once, ..tr.clone() };
        assert_eq!(track_at(&once, 25.0, true).unwrap().x, 100.0);
        assert!(track_at(&once, -1.0, true).is_none());
    }

    #[test]
    fn the_song_loops_back_to_its_loop_start() {
        let l = SongLoop { start: 10.0, end: 30.0 };
        assert_eq!(l.position(5.0), 5.0);
        assert_eq!(l.position(35.0), 15.0);
        let t = Timing { song: true, from: 12.0, to: Some(20.0) };
        assert_eq!(t.at(99.0, Some(16.0)), (4.0, 1.0));
        assert_eq!(t.at(99.0, Some(11.0)).1, 0.0);
        assert_eq!(t.at(99.0, None), (99.0, 1.0));
    }

    #[test]
    fn an_at9_header_gives_its_loop() {
        let mut h = Vec::new();
        h.extend_from_slice(b"RIFF\0\0\0\0WAVE");
        h.extend_from_slice(b"fmt \x10\0\0\0");
        h.extend_from_slice(&[0xFE, 0xFF, 2, 0]);
        h.extend_from_slice(&48000u32.to_le_bytes());
        h.extend_from_slice(&[0; 8]);
        h.extend_from_slice(b"fact\x08\0\0\0");
        h.extend_from_slice(&480256u32.to_le_bytes());
        h.extend_from_slice(&256u32.to_le_bytes());
        h.extend_from_slice(b"smpl\x3C\0\0\0");
        let mut s = vec![0u8; 60];
        s[28..32].copy_from_slice(&1u32.to_le_bytes());
        s[44..48].copy_from_slice(&(48000u32 + 256).to_le_bytes());
        s[48..52].copy_from_slice(&(480000u32 + 255).to_le_bytes());
        h.extend_from_slice(&s);
        let l = song_loop(&h).unwrap();
        assert!((l.start - 1.0).abs() < 1e-9 && (l.end - 10.0).abs() < 1e-9, "{l:?}");
    }

    #[test]
    fn bars_round_trip() {
        let n = parse(r#"<Effect id="17" image="vz_bar.png" attach="page" depth="behind"><Bars count="24" area="100 330 760 190" gap="0.3" color="1 0.75 0.35" alpha="0.85"/></Effect>"#);
        let b = Bars::read(&n).unwrap();
        assert_eq!(b.count, 24);
        let mut m = n.clone();
        b.write(&mut m);
        assert_eq!(Bars::read(&m), Some(b));
    }
}
