//! The video window's timeline: the theme's music and the video's clips on one line of song
//! time, like a video editor. Each clip on the video track is a stretch of song playing a piece
//! of the source clip (round and round when the stretch is longer); each becomes a song section
//! kept in the video file itself (`vtv::SongTiming`), the pieces are stored once and the video
//! goes back with the music at its loop point by itself. Tracks are drawn into one picture here; the window adds
//! the time labels and takes the mouse.

use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use image::RgbaImage;
use slint::{ComponentHandle, Model, Rgba8Pixel, SharedPixelBuffer, VecModel};
use vta_core::anim::SongLoop;
use vta_core::video_import as vi;

use crate::{AppWindow, Studio, StudioTlLabel};

/// A clip on the video track: song time `song` (seconds) plays the source clip's piece `src`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Clip {
    pub song: [f32; 2],
    pub src: [f32; 2],
}

impl Clip {
    fn piece(&self) -> f32 {
        (self.src[1] - self.src[0]).max(0.05)
    }
    /// The source time showing at song time `t`.
    fn src_at(&self, t: f32) -> f32 {
        self.src[0] + (t - self.song[0]).max(0.0).rem_euclid(self.piece())
    }
    /// The part of its piece that's ever seen (a stretch shorter than its piece never gets to
    /// the rest, so the rest isn't stored).
    pub(super) fn used(&self) -> [f32; 2] {
        [self.src[0], self.src[0] + self.piece().min(self.song[1] - self.song[0])]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Head,
    Move,
    Left,
    Right,
}

struct Drag {
    grab: Grab,
    clip: usize,
    x0: f32,
    orig: Clip,
    /// Dragged further than a click.
    moved: bool,
}

/// The source clip read small, for the tracks and the window's picture.
#[derive(Default)]
struct Frames {
    list: Vec<(f32, RgbaImage)>,
    done: bool,
}

struct Tl {
    clips: Vec<Clip>,
    sel: Option<usize>,
    /// Pixels a second, and the song time at the left edge.
    pps: f32,
    left: f32,
    head: f32,
    song_len: f32,
    song: Option<SongLoop>,
    wave: Vec<f32>,
    /// The music's bands, 50 a second (`music::envelope`): what a music reaction follows.
    env: Vec<[f32; 6]>,
    src_len: f32,
    frames: Arc<Mutex<Frames>>,
    cancel: Arc<AtomicBool>,
    drag: Option<Drag>,
    player: Option<crate::audio::Player>,
    /// The track area's width (logical px) and the screen's scale.
    width: f32,
    scale: f32,
    snap: bool,
    /// Not timed to the music: on the video's own time, going round where the last clip ends
    /// (no music track; Play runs the playhead by itself).
    own: bool,
    own_playing: bool,
    /// The clips as first made (not changed yet): switching between the music and its own time
    /// makes them again for that.
    untouched: bool,
    /// How much of the clip the first clip plays.
    piece: f32,
    /// A clip copied (Ctrl+C), to paste again.
    copied: Option<Clip>,
}

thread_local! {
    static TL: RefCell<Option<Tl>> = const { RefCell::new(None) };
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

// Where things are (logical px)
const MUSIC_Y: f32 = 20.0;
const MUSIC_H: f32 = 50.0;
const VIDEO_Y: f32 = 76.0;
const VIDEO_H: f32 = 58.0;
pub(super) const HEIGHT: f32 = 140.0;
/// How near (px) an edge must be to grab it, or to snap.
const NEAR: f32 = 7.0;
/// The source clip is read at this size (the window's picture) and at most this many frames.
const FW: u32 = 240;
const FH: u32 = 136;
const MAX_FRAMES: usize = 480;

/// Starts the timeline for the clip at `path` (`src_len` seconds long), one clip filling the
/// song to start with.
/// `piece`: how much of the clip the first clip plays (what fits the size limit), unless
/// `clips` are given.
/// `own`: not timed to the music (its own time).
pub(super) fn open(app: &AppWindow, path: &Path, src_len: f32, piece: f32, clips: Option<Vec<Clip>>, own: bool) {
    close();
    let song = crate::creator_view::theme_song_loop().filter(|_| !own);
    let piece = piece.min(src_len).max(0.1);
    let song_len = if own { piece } else { song.map_or(super::video::max_length(), |l| l.end as f32).max(1.0) };
    let frames = Arc::new(Mutex::new(Frames::default()));
    let cancel = Arc::new(AtomicBool::new(false));
    // the clip, small, on a thread
    {
        let (frames, cancel, path) = (frames.clone(), cancel.clone(), path.to_path_buf());
        // (as many as 30 a second, so a short clip plays smoothly in the window)
        let every = (src_len / MAX_FRAMES as f32).max(1.0 / 30.0);
        std::thread::spawn(move || {
            let mut next = 0.0f32;
            let _ = vi::frames(&path, &mut |t, img| {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                if t + 1e-4 >= next {
                    let small = vi::cover(img, FW, FH);
                    frames.lock().unwrap().list.push((t, small));
                    next = t + every;
                }
                t < 600.0
            });
            frames.lock().unwrap().done = true;
        });
    }
    let untouched = clips.is_none();
    let clips = clips.unwrap_or_else(|| vec![Clip { song: [0.0, song_len], src: [0.0, piece.min(song_len)] }]);
    let song_len = if own { own_view(&clips) } else { song_len };
    TL.with(|t| {
        *t.borrow_mut() = Some(Tl {
            clips,
            sel: None,
            pps: 1.0,
            left: 0.0,
            head: 0.0,
            song_len,
            song,
            wave: Vec::new(),
            env: Vec::new(),
            src_len,
            frames,
            cancel,
            drag: None,
            player: None,
            width: 600.0,
            scale: app.window().scale_factor(),
            snap: true,
            own,
            own_playing: false,
            untouched,
            piece,
            copied: None,
        })
    });
    if !own {
        load_wave(app);
    }
    fit(app);
    start_timer(app);
    app.global::<Studio>().set_tl_playing(false);
    app.global::<Studio>().set_tl_own(own);
    app.global::<Studio>().set_tl_has_copy(false);
}

/// Where its own time goes round: where the last clip ends.
fn own_end(clips: &[Clip]) -> f32 {
    clips.iter().map(|c| c.song[1]).fold(0.1, f32::max)
}

/// How much its own time the timeline shows: the clips and room after them.
fn own_view(clips: &[Clip]) -> f32 {
    (own_end(clips) * 1.4).max(4.0)
}

/// Music band `band` (0..1, as what grows with it follows it) at the playhead's moment of the
/// song; None before the music is analysed or on the video's own time.
pub(super) fn band_at_head(band: usize) -> Option<f32> {
    TL.with(|t| {
        let t = t.borrow();
        let t = t.as_ref().filter(|t| !t.own)?;
        t.env.get((t.head * 50.0) as usize).map(|e| e[band])
    })
}

pub(super) fn is_own() -> bool {
    TL.with(|t| t.borrow().as_ref().is_some_and(|t| t.own))
}

/// Timed to the music (false) or on its own time (true): the clips stay.
pub(super) fn set_own(app: &AppWindow, own: bool) {
    TL.with(|t| {
        if let Some(t) = t.borrow_mut().as_mut() {
            t.own = own;
            t.own_playing = false;
            if let Some(p) = t.player.take() {
                p.pause();
            }
            t.song = crate::creator_view::theme_song_loop().filter(|_| !own);
            let full = if own { t.piece } else { t.song.map_or(super::video::max_length(), |l| l.end as f32).max(1.0) };
            if t.untouched {
                // (as first made: one clip filling the song, or the piece once on its own time)
                t.clips = vec![Clip { song: [0.0, full], src: [0.0, t.piece.min(full)] }];
                t.sel = Some(0);
            }
            t.song_len = if own { own_view(&t.clips) } else { full };
            t.head = t.head.min(t.song_len);
        }
    });
    if !own {
        load_wave(app);
    }
    let s = app.global::<Studio>();
    s.set_tl_playing(false);
    s.set_tl_own(own);
    fit(app);
}

/// The music's waveform (about 50 points a second), on a thread.
fn load_wave(app: &AppWindow) {
    if TL.with(|t| t.borrow().as_ref().is_none_or(|t| !t.wave.is_empty())) {
        return;
    }
    if let Some(bgm) = crate::creator_view::theme_bgm_at9() {
        let weak = app.as_weak();
        std::thread::spawn(move || {
            let Ok(track) = crate::audio::decode_file(&bgm) else { return };
            let res = (track.duration_secs() * 50.0).clamp(64.0, 60_000.0) as usize;
            let wave = track.waveform(res);
            let w2 = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                TL.with(|t| {
                    if let Some(t) = t.borrow_mut().as_mut() {
                        t.wave = wave;
                    }
                });
                if let Some(app) = w2.upgrade() {
                    redraw(&app);
                }
            });
            // then how the music's bands move through it
            let env = track.envelope();
            let _ = slint::invoke_from_event_loop(move || {
                TL.with(|t| {
                    if let Some(t) = t.borrow_mut().as_mut() {
                        t.env = env;
                    }
                });
                if let Some(app) = weak.upgrade() {
                    redraw(&app);
                }
            });
        });
    }
}

/// Redraws while the clip is read and while it plays.
fn start_timer(app: &AppWindow) {
    let weak = app.as_weak();
    let timer = slint::Timer::default();
    let mut seen = 0usize;
    let mut last = std::time::Instant::now();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(33), move || {
        let Some(app) = weak.upgrade() else { return };
        let (n, playing) = TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return (0, false) };
            let now = std::time::Instant::now();
            let dt = (now - last).as_secs_f32().min(0.1);
            last = now;
            let playing = t.own_playing || t.player.as_ref().is_some_and(|p| p.is_playing());
            if playing {
                t.head = if t.own {
                    // (its own time goes round where the last clip ends)
                    let end = own_end(&t.clips);
                    (t.head + dt) % end
                } else {
                    t.player.as_ref().unwrap().song_secs() as f32
                };
                // (keep the playhead in sight)
                let span = t.width / t.pps;
                if t.head < t.left || t.head > t.left + span * 0.9 {
                    t.left = (t.head - span * 0.1).clamp(0.0, (extent(t) - span).max(0.0));
                }
            }
            let n = t.frames.lock().unwrap().list.len();
            (n, playing)
        });
        if n != seen || playing {
            seen = n;
            redraw(&app);
            super::video::show_thumb(&app);
        }
    });
    TIMER.with(|t| *t.borrow_mut() = Some(timer));
}

/// Ends it (the window closed): its reading and music stop.
pub(super) fn close() {
    TL.with(|t| {
        if let Some(t) = t.borrow_mut().take() {
            t.cancel.store(true, Ordering::Relaxed);
            if let Some(p) = &t.player {
                p.pause();
            }
        }
    });
    TIMER.with(|t| *t.borrow_mut() = None);
}

pub(super) fn is_open() -> bool {
    TL.with(|t| t.borrow().is_some())
}

/// The clips, for making the video: on the music, the ones set aside past its end are left out
/// (and a clip running past the end stops there).
pub(super) fn clips() -> Vec<Clip> {
    TL.with(|t| {
        let t = t.borrow();
        let Some(t) = t.as_ref() else { return Vec::new() };
        if t.own {
            return t.clips.clone();
        }
        t.clips
            .iter()
            .filter(|c| c.song[0] < t.song_len - 0.01)
            .map(|c| Clip { song: [c.song[0], c.song[1].min(t.song_len)], src: c.src })
            .collect()
    })
}

/// What the clips make: the source's pieces to store (in order), and the song timing kept in
/// the video (each clip a song section into the video made from the pieces).
pub(super) fn plan(clips: &[Clip]) -> (Vec<[f32; 2]>, vi::SongPlan) {
    let used: Vec<[f32; 2]> = clips.iter().map(Clip::used).collect();
    let (pieces, parts) = vi::plan_pieces(&used);
    // (on its own time: it goes round where the last clip ends)
    let own = is_own();
    let bgm = if own {
        let end = own_end(clips);
        [end, 0.0, end]
    } else {
        crate::creator_view::theme_song_loop().map_or([0.0; 3], |l| [l.end as f32, l.start as f32, l.end as f32])
    };
    let gaps = gaps(clips, bgm[2]);
    (pieces, vi::SongPlan { bgm, sections: clips.iter().zip(parts).map(|(c, p)| (c.song, p)).collect(), gaps, own })
}

/// The song with no clip (before, between and after them, to the music's loop end `end`).
pub(super) fn gaps(clips: &[Clip], end: f32) -> Vec<[f32; 2]> {
    let end = if end > 0.0 { end } else { clips.iter().map(|c| c.song[1]).fold(0.0, f32::max) };
    let mut song: Vec<[f32; 2]> = clips.iter().map(|c| c.song).collect();
    song.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut gaps = Vec::new();
    let mut at = 0.0f32;
    for c in &song {
        if c[0] > at + 0.01 {
            gaps.push([at, c[0]]);
        }
        at = at.max(c[1]);
    }
    if end > at + 0.01 {
        gaps.push([at, end]);
    }
    gaps
}

/// The source frame at the playhead (None: no clip there, or not read yet).
pub(super) fn frame_at_head() -> Option<Option<RgbaImage>> {
    TL.with(|t| {
        let t = t.borrow();
        let t = t.as_ref()?;
        let Some(c) = t.clips.iter().find(|c| t.head >= c.song[0] && t.head < c.song[1]) else { return Some(None) };
        let at = c.src_at(t.head);
        let frames = t.frames.lock().unwrap();
        let f = nearest(&frames.list, at).cloned();
        Some(f)
    })
}

fn nearest(list: &[(f32, RgbaImage)], at: f32) -> Option<&RgbaImage> {
    if list.is_empty() {
        return None;
    }
    let i = list.partition_point(|(t, _)| *t <= at).saturating_sub(1);
    Some(&list[i].1)
}

fn x_of(t: &Tl, s: f32) -> f32 {
    (s - t.left) * t.pps
}
fn time_of(t: &Tl, x: f32) -> f32 {
    t.left + x / t.pps
}

/// The track area is `w` px wide now (0: not known): the same stretch of time stays in view
/// (the whole song the first time). True when it changed.
fn set_width(t: &mut Tl, w: f32, scale: f32) -> bool {
    t.scale = scale;
    if w < 1.0 || (t.width - w).abs() < 0.5 {
        return false;
    }
    let w = w.max(100.0);
    let first = (t.width - 600.0).abs() < 0.01;
    t.pps = if first { (w / extent(t)).max(0.5) } else { t.pps * w / t.width };
    t.width = w;
    true
}

/// The clip a press at `x` on the video track takes, and how: its edges trim it, the rest
/// moves it. (The clip under the mouse first, else one whose edge is near; a narrow clip's
/// edges take only its outer quarters, so it can always be moved.)
fn hit(t: &Tl, x: f32) -> Option<(usize, Grab)> {
    let inside = t.clips.iter().position(|c| x >= x_of(t, c.song[0]) && x <= x_of(t, c.song[1]));
    let i = inside.or_else(|| t.clips.iter().position(|c| x >= x_of(t, c.song[0]) - NEAR && x <= x_of(t, c.song[1]) + NEAR))?;
    let c = t.clips[i];
    let (l, r) = (x_of(t, c.song[0]), x_of(t, c.song[1]));
    let edge = if inside.is_some() { NEAR.min((r - l) / 4.0) } else { NEAR };
    let grab = if (x - r).abs() < edge { Grab::Right } else if (x - l).abs() < edge { Grab::Left } else { Grab::Move };
    Some((i, grab))
}

/// The whole song in view.
pub(super) fn fit(app: &AppWindow) {
    TL.with(|t| {
        if let Some(t) = t.borrow_mut().as_mut() {
            t.pps = (t.width / extent(t)).max(0.5);
            t.left = 0.0;
        }
    });
    redraw(app);
}

/// Zoom by `k` around the point `x` (px) across.
fn zoom_at(t: &mut Tl, k: f32, x: f32) {
    let at = time_of(t, x);
    t.pps = (t.pps * k).clamp((t.width / extent(t)).max(0.5) * 0.5, 600.0);
    t.left = (at - x / t.pps).clamp(0.0, (extent(t) - t.width / t.pps).max(0.0));
}

/// How far clips can go: on the music, past its end too (clips put there are set aside, not in
/// the video), up to about another song's length.
fn limit(t: &Tl) -> f32 {
    if t.own {
        600.0
    } else {
        t.song_len * 2.0 + 10.0
    }
}

/// How much time the timeline shows: the song and, on the music, room after its end to set
/// clips aside (and the clips already there).
fn extent(t: &Tl) -> f32 {
    if t.own {
        return t.song_len;
    }
    let end = t.clips.iter().map(|c| c.song[1]).fold(t.song_len, f32::max);
    (end + (t.song_len * 0.25).max(5.0)).min(limit(t))
}

/// Where clip `c`'s piece starts again (the yellow marks).
fn repeats(c: &Clip) -> Vec<f32> {
    let mut out = Vec::new();
    let mut r = c.song[0] + c.piece();
    while r < c.song[1] - 1e-3 && out.len() < 400 {
        out.push(r);
        r += c.piece();
    }
    out
}

/// The times things snap to: the song's start, end and loop points, the clips' edges and where
/// their pieces start again (all but clip `skip`), and the playhead (`head`).
fn marks(t: &Tl, skip: usize, head: bool) -> Vec<f32> {
    let mut marks = vec![0.0, t.song_len];
    if head {
        marks.push(t.head);
    }
    if let Some(l) = t.song {
        marks.extend([l.start as f32, l.end as f32]);
    }
    for (i, c) in t.clips.iter().enumerate() {
        if i != skip {
            marks.extend(c.song);
            marks.extend(repeats(c));
        }
    }
    marks
}

fn nearest_mark(t: &Tl, s: f32, marks: impl IntoIterator<Item = f32>) -> f32 {
    if !t.snap {
        return s;
    }
    marks
        .into_iter()
        .filter(|m| ((m - s) * t.pps).abs() < NEAR)
        .min_by(|a, b| (a - s).abs().total_cmp(&(b - s).abs()))
        .unwrap_or(s)
}

/// An edge of clip `skip` near `s` snaps to what's near it.
fn snap(t: &Tl, s: f32, skip: usize) -> f32 {
    nearest_mark(t, s, marks(t, skip, true))
}

/// The playhead near `s` snaps to the clips' edges and yellow marks (to split there).
fn snap_head(t: &Tl, s: f32) -> f32 {
    nearest_mark(t, s, marks(t, usize::MAX, false))
}

/// Where the clips next to clip `i` leave it room (song time).
fn room(t: &Tl, i: usize) -> (f32, f32) {
    let c = t.clips[i];
    let before = t.clips.iter().enumerate().filter(|(k, o)| *k != i && o.song[1] <= c.song[0] + 1e-4).map(|(_, o)| o.song[1]).fold(0.0, f32::max);
    let after = t.clips.iter().enumerate().filter(|(k, o)| *k != i && o.song[0] >= c.song[1] - 1e-4).map(|(_, o)| o.song[0]).fold(limit(t), f32::min);
    (before, after)
}

/// Where clip `i` (`len` long) can start without covering another clip: the free spot nearest
/// `want` (so a dragged clip can pass the others, and go past the music's end to be set aside).
fn free_spot(t: &Tl, i: usize, len: f32, want: f32) -> f32 {
    let mut others: Vec<[f32; 2]> = t.clips.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, c)| c.song).collect();
    others.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut best: Option<f32> = None;
    let mut at = 0.0f32;
    for gap_end in others.iter().map(|c| c[0]).chain([limit(t)]) {
        if gap_end - at >= len - 1e-4 {
            let s0 = want.clamp(at, gap_end - len);
            if best.is_none_or(|b| (s0 - want).abs() < (b - want).abs()) {
                best = Some(s0);
            }
        }
        if let Some(c) = others.iter().find(|c| c[0] == gap_end) {
            at = at.max(c[1]);
        }
    }
    best.unwrap_or(t.clips[i].song[0])
}

/// Song time `s` free of clips (a clip can go there).
fn free_at(t: &Tl, s: f32) -> bool {
    !t.clips.iter().any(|c| s >= c.song[0] - 1e-4 && s < c.song[1] - 1e-4)
}

/// Puts a clip playing `src` for `len` seconds at the playhead if that's free, else after the
/// last clip (past the music's end it's set aside). False: no room.
fn place(t: &mut Tl, src: [f32; 2], len: f32) -> bool {
    let start = if free_at(t, t.head) { t.head } else { t.clips.iter().map(|c| c.song[1]).fold(0.0, f32::max) };
    let next = t.clips.iter().map(|c| c.song[0]).filter(|&s| s > start + 1e-4).fold(limit(t), f32::min);
    let end = (start + len).min(next);
    if end - start < 0.1 {
        return false;
    }
    t.clips.push(Clip { song: [start, end], src });
    t.sel = Some(t.clips.len() - 1);
    sort(t);
    true
}

fn sort(t: &mut Tl) {
    let sel = t.sel.map(|i| t.clips[i]);
    t.clips.sort_by(|a, b| a.song[0].total_cmp(&b.song[0]));
    t.sel = sel.and_then(|c| t.clips.iter().position(|o| *o == c));
}

pub(super) fn wire(app: &AppWindow) {
    let s = app.global::<Studio>();
    let a = app.as_weak();
    s.on_tl_size(move |w| {
        let Some(app) = a.upgrade() else { return };
        let changed = TL.with(|t| t.borrow_mut().as_mut().is_some_and(|t| set_width(t, w, app.window().scale_factor())));
        if changed {
            redraw(&app);
        }
    });
    let a = app.as_weak();
    s.on_tl_down(move |x, y, w| {
        let Some(app) = a.upgrade() else { return };
        TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return };
            set_width(t, w, app.window().scale_factor());
            let at = time_of(t, x);
            t.drag = None;
            if y >= VIDEO_Y - 2.0 {
                // a clip (its edges trim it, the rest moves it)
                if let Some((i, grab)) = hit(t, x) {
                    let c = t.clips[i];
                    t.sel = Some(i);
                    t.drag = Some(Drag { grab, clip: i, x0: x, orig: c, moved: false });
                    return;
                }
                t.sel = None;
            }
            // the ruler or the music: the playhead goes there (to a clip's edge or yellow mark
            // when near one, to split there)
            t.head = snap_head(t, at).clamp(0.0, t.song_len);
            t.drag = Some(Drag { grab: Grab::Head, clip: 0, x0: x, orig: Clip { song: [0.0; 2], src: [0.0; 2] }, moved: true });
            if let Some(p) = &t.player {
                if p.is_playing() {
                    p.seek(t.head / p.song_loop().end.max(0.001) as f32);
                }
            }
        });
        selection(&app);
        redraw(&app);
        super::video::show_thumb(&app);
    });
    // (the mouse over the timeline, not pressed: the cursor shows what a press would do)
    let a = app.as_weak();
    s.on_tl_hover(move |x, y, w| {
        let Some(app) = a.upgrade() else { return };
        let cursor = TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return 0 };
            set_width(t, w, app.window().scale_factor());
            match (y >= VIDEO_Y - 2.0).then(|| hit(t, x)).flatten() {
                Some((_, Grab::Left | Grab::Right)) => 1,
                Some(_) => 2,
                None => 0,
            }
        });
        if app.global::<crate::Studio>().get_tl_cursor() != cursor {
            app.global::<crate::Studio>().set_tl_cursor(cursor);
        }
    });
    let a = app.as_weak();
    s.on_tl_move(move |x, _y, _w| {
        let Some(app) = a.upgrade() else { return };
        let moved_clip = TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return false };
            let Some(d) = t.drag.as_mut() else { return false };
            if (x - d.x0).abs() < 3.0 && !d.moved {
                return false; // (a click so far: the clip stays put)
            }
            d.moved = true;
            let (grab, i, x0, o) = (d.grab, d.clip, d.x0, d.orig);
            if grab == Grab::Head {
                t.head = snap_head(t, time_of(t, x)).clamp(0.0, t.song_len);
                return false;
            }
            let dt = (x - x0) / t.pps;
            let (lo, hi) = room(t, i);
            let len = o.song[1] - o.song[0];
            let c = &mut t.clips[i].clone();
            match grab {
                Grab::Move => {
                    // (to the free spot nearest where it's dragged: past other clips too)
                    let mut s0 = (o.song[0] + dt).clamp(0.0, limit(t) - len);
                    let snapped = snap(t, s0, i);
                    let snapped_end = snap(t, s0 + len, i);
                    if snapped != s0 {
                        s0 = snapped;
                    } else if snapped_end != s0 + len {
                        s0 = snapped_end - len;
                    }
                    let s0 = free_spot(t, i, len, s0);
                    c.song = [s0, s0 + len];
                }
                Grab::Left => {
                    // (trimming the start trims the piece's start with it)
                    let s0 = snap(t, (o.song[0] + dt).clamp(lo, o.song[1] - 0.1), i);
                    let cut = (s0 - o.song[0]).max(-o.src[0]);
                    let s0 = o.song[0] + cut;
                    c.song[0] = s0;
                    c.src[0] = (o.src[0] + cut).min(o.src[1] - 0.05);
                }
                Grab::Right => {
                    // (longer than its piece: the piece goes round; the end snaps to where the
                    // piece ends too, so whole repeats are easy)
                    let s1 = (o.song[1] + dt).clamp(o.song[0] + 0.1, hi);
                    let own: Vec<f32> = (1..400).map(|k| o.song[0] + k as f32 * o.piece()).take_while(|&r| r <= hi + 1e-3).collect();
                    let s1 = nearest_mark(t, s1, marks(t, i, true).into_iter().chain(own));
                    c.song[1] = s1.clamp(o.song[0] + 0.1, hi);
                }
                Grab::Head => {}
            }
            t.clips[i] = *c;
            true
        });
        if moved_clip {
            selection(&app);
            super::video::changed(&app);
        }
        redraw(&app);
        super::video::show_thumb(&app);
    });
    let a = app.as_weak();
    s.on_tl_up(move || {
        let Some(app) = a.upgrade() else { return };
        TL.with(|t| {
            if let Some(t) = t.borrow_mut().as_mut() {
                if t.drag.as_ref().is_some_and(|d| d.moved && d.grab != Grab::Head) {
                    t.untouched = false;
                }
                // (a click on a clip only selects it: the playhead stays where it is)
                t.drag = None;
                sort(t);
                if t.own {
                    t.song_len = own_view(&t.clips);
                }
            }
        });
        selection(&app);
        redraw(&app);
        super::video::show_thumb(&app);
    });
    let a = app.as_weak();
    s.on_tl_wheel(move |x, dy, scroll, w| {
        let Some(app) = a.upgrade() else { return };
        TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return };
            set_width(t, w, app.window().scale_factor());
            if scroll {
                let span = t.width / t.pps;
                t.left = (t.left - dy / t.pps).clamp(0.0, (extent(t) - span).max(0.0));
            } else {
                zoom_at(t, if dy > 0.0 { 1.25 } else { 0.8 }, x);
            }
        });
        redraw(&app);
    });
    let a = app.as_weak();
    s.on_tl_zoom(move |k| {
        let Some(app) = a.upgrade() else { return };
        TL.with(|t| {
            if let Some(t) = t.borrow_mut().as_mut() {
                let x = x_of(t, t.head).clamp(0.0, t.width);
                zoom_at(t, k, x);
            }
        });
        redraw(&app);
    });
    let a = app.as_weak();
    s.on_tl_scroll_to(move |f| {
        let Some(app) = a.upgrade() else { return };
        TL.with(|t| {
            if let Some(t) = t.borrow_mut().as_mut() {
                let span = t.width / t.pps;
                t.left = f.clamp(0.0, 1.0) * (extent(t) - span).max(0.0);
            }
        });
        redraw(&app);
    });
    let a = app.as_weak();
    s.on_tl_fit(move || {
        if let Some(app) = a.upgrade() {
            fit(&app);
        }
    });
    let a = app.as_weak();
    s.on_tl_snap(move |on| {
        TL.with(|t| {
            if let Some(t) = t.borrow_mut().as_mut() {
                t.snap = on;
            }
        });
        let _ = a;
    });
    let a = app.as_weak();
    s.on_tl_play(move || {
        let Some(app) = a.upgrade() else { return };
        let playing = TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return false };
            if t.own {
                // (no music: the playhead runs by itself)
                t.own_playing = !t.own_playing;
                return t.own_playing;
            }
            if let Some(p) = &t.player {
                if p.is_playing() {
                    p.pause();
                    return false;
                }
            }
            if t.player.is_none() {
                let Some(bgm) = crate::creator_view::theme_bgm_at9() else { return false };
                let Ok(track) = crate::audio::decode_file(&bgm) else { return false };
                let Ok(p) = crate::audio::Player::new(Arc::new(track), true) else { return false };
                t.player = Some(p);
            }
            let p = t.player.as_ref().unwrap();
            p.seek(t.head / p.song_loop().end.max(0.001) as f32);
            p.play();
            true
        });
        // (the Studio's own music stops while the timeline plays)
        if playing {
            app.global::<Studio>().set_music(false);
        }
        app.global::<Studio>().set_tl_playing(playing);
    });
    let a = app.as_weak();
    s.on_tl_add(move || {
        let Some(app) = a.upgrade() else { return };
        let added = TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return false };
            // at the playhead if that's free, else after the last clip
            let free = |t: &Tl, s: f32| !t.clips.iter().any(|c| s >= c.song[0] - 1e-4 && s < c.song[1]);
            let start = if free(t, t.head) { t.head } else { t.clips.iter().map(|c| c.song[1]).fold(0.0, f32::max) };
            let limit = if t.own { 600.0 } else { t.song_len };
            if start >= limit - 0.1 {
                return false;
            }
            let next = t.clips.iter().map(|c| c.song[0]).filter(|&s| s > start + 1e-4).fold(limit, f32::min);
            // its piece: on from where the clip before it got to, else the start
            let from = t.clips.iter().filter(|c| c.song[1] <= start + 1e-4).max_by(|a, b| a.song[1].total_cmp(&b.song[1])).map_or(0.0, |c| c.src[1]);
            let from = if from >= t.src_len - 0.1 { 0.0 } else { from };
            let len = (next - start).min(t.src_len - from).min(if t.own { 10.0 } else { 600.0 }).max(0.1);
            t.clips.push(Clip { song: [start, (start + len).min(next)], src: [from, from + len] });
            t.sel = Some(t.clips.len() - 1);
            sort(t);
            true
        });
        if !added {
            crate::show_toast(&app, "There's no room left on the video track: shorten a clip first.", false);
        }
        after_edit(&app);
    });
    let a = app.as_weak();
    s.on_tl_cut(move || {
        let Some(app) = a.upgrade() else { return };
        let cut = TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return false };
            let h = t.head;
            let Some(i) = t.clips.iter().position(|c| h > c.song[0] + 0.05 && h < c.song[1] - 0.05) else { return false };
            let c = t.clips[i];
            let at = c.src_at(h);
            // the part after the cut goes on from where the piece was
            let second = Clip { song: [h, c.song[1]], src: [if at < c.src[1] - 0.05 { at } else { c.src[0] }, c.src[1]] };
            t.clips[i].song[1] = h;
            t.clips.insert(i + 1, second);
            t.sel = Some(i + 1);
            true
        });
        if !cut {
            crate::show_toast(&app, "Put the playhead inside a clip to cut it there.", false);
        }
        after_edit(&app);
    });
    let a = app.as_weak();
    s.on_tl_delete(move || {
        let Some(app) = a.upgrade() else { return };
        TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return };
            if let Some(i) = t.sel.take() {
                if t.clips.len() > 1 {
                    t.clips.remove(i);
                }
            }
        });
        after_edit(&app);
    });
    let a = app.as_weak();
    s.on_tl_split_repeats(move || {
        if let Some(app) = a.upgrade() {
            split_repeats(&app);
        }
    });
    let a = app.as_weak();
    s.on_tl_copy(move || {
        if let Some(app) = a.upgrade() {
            copy(&app);
        }
    });
    let a = app.as_weak();
    s.on_tl_paste(move || {
        if let Some(app) = a.upgrade() {
            paste(&app);
        }
    });
    let a = app.as_weak();
    s.on_tl_key(move |text, ctrl| {
        let Some(app) = a.upgrade() else { return false };
        let s = app.global::<Studio>();
        match (text.as_str(), ctrl) {
            ("c" | "C", true) => copy(&app),
            ("v" | "V", true) => paste(&app),
            ("x" | "X", true) => {
                copy(&app);
                s.invoke_tl_delete();
            }
            ("\u{7f}" | "\u{8}", false) => s.invoke_tl_delete(),
            (" ", false) => s.invoke_tl_play(),
            _ => return false,
        }
        true
    });
    let a = app.as_weak();
    s.on_tl_sel_edit(move || {
        let Some(app) = a.upgrade() else { return };
        let s = app.global::<Studio>();
        TL.with(|t| {
            let mut t = t.borrow_mut();
            let Some(t) = t.as_mut() else { return };
            let Some(i) = t.sel else { return };
            let (lo, hi) = room(t, i);
            let c = &mut t.clips[i];
            let s0 = s.get_tl_song_from().clamp(lo, hi - 0.1);
            c.song = [s0, s.get_tl_song_to().clamp(s0 + 0.1, hi)];
            let a = s.get_tl_src_from().clamp(0.0, t.src_len - 0.05);
            c.src = [a, s.get_tl_src_to().clamp(a + 0.05, t.src_len)];
        });
        after_edit(&app);
    });
}

/// The selected clip cut at every yellow mark: one clip per time its piece plays.
fn split_repeats(app: &AppWindow) {
    let done = TL.with(|t| {
        let mut t = t.borrow_mut();
        let Some(t) = t.as_mut() else { return false };
        let Some(i) = t.sel else { return false };
        let c = t.clips[i];
        let cuts = repeats(&c);
        if cuts.is_empty() {
            return false;
        }
        let mut at = c.song[0];
        let mut parts = Vec::new();
        for r in cuts.into_iter().chain([c.song[1]]) {
            if r - at >= 0.05 {
                parts.push(Clip { song: [at, r], src: c.src });
            }
            at = r;
        }
        t.clips.splice(i..=i, parts);
        t.sel = Some(i);
        true
    });
    if !done {
        crate::show_toast(app, "Select a clip whose piece plays more than once (it has yellow marks) to split it there.", false);
    }
    after_edit(app);
}

/// The selected clip copied, to paste again.
fn copy(app: &AppWindow) {
    let has = TL.with(|t| {
        let mut t = t.borrow_mut();
        let Some(t) = t.as_mut() else { return false };
        if let Some(c) = t.sel.and_then(|i| t.clips.get(i)).copied() {
            t.copied = Some(c);
        }
        t.copied.is_some()
    });
    app.global::<Studio>().set_tl_has_copy(has);
}

/// The copied clip in again: at the playhead if that's free, else after the last clip.
fn paste(app: &AppWindow) {
    let pasted = TL.with(|t| {
        let mut t = t.borrow_mut();
        let Some(t) = t.as_mut() else { return None };
        let c = t.copied?;
        Some(place(t, c.src, c.song[1] - c.song[0]))
    });
    match pasted {
        None => crate::show_toast(app, "Copy a clip first (select it, then Copy or Ctrl+C).", false),
        Some(false) => crate::show_toast(app, "There's no room there: move the playhead to a free spot on the video track.", false),
        Some(true) => {}
    }
    after_edit(app);
}

fn after_edit(app: &AppWindow) {
    TL.with(|t| {
        if let Some(t) = t.borrow_mut().as_mut() {
            t.untouched = false;
            if t.own {
                t.song_len = own_view(&t.clips);
            }
        }
    });
    selection(app);
    redraw(app);
    super::video::changed(app);
    super::video::show_thumb(app);
}

/// The selected clip's numbers into the window.
fn selection(app: &AppWindow) {
    let s = app.global::<Studio>();
    TL.with(|t| {
        let t = t.borrow();
        let Some(t) = t.as_ref() else { return };
        s.set_tl_src_len(t.src_len);
        s.set_tl_song_len(t.song_len);
        match t.sel.and_then(|i| t.clips.get(i)) {
            Some(c) => {
                s.set_tl_has_sel(true);
                s.set_tl_song_from(c.song[0]);
                s.set_tl_song_to(c.song[1]);
                s.set_tl_src_from(c.src[0]);
                s.set_tl_src_to(c.src[1]);
                let plays = (c.song[1] - c.song[0]) / c.piece();
                let about = if plays > 1.05 {
                    format!("Its piece ({:.2} s) plays {:.1} times.", c.piece(), plays)
                } else if plays < 0.95 {
                    format!("Plays {:.2} s of its piece.", c.song[1] - c.song[0])
                } else {
                    "Plays its piece once.".to_string()
                };
                let about = if t.own {
                    about
                } else if c.song[0] >= t.song_len - 0.01 {
                    "Set aside after the music's end: it isn't in the video.".to_string()
                } else if c.song[1] > t.song_len + 0.01 {
                    format!("{about} The part after the music's end isn't in the video.")
                } else {
                    about
                };
                s.set_tl_sel_about(about.into());
            }
            None => s.set_tl_has_sel(false),
        }
    });
}

fn label(secs: f32, step: f32) -> String {
    let m = (secs / 60.0) as u32;
    let s = secs - m as f32 * 60.0;
    if step < 1.0 {
        format!("{m}:{s:05.2}")
    } else {
        format!("{m}:{:02}", s.round() as u32)
    }
}

/// Draws the tracks.
pub(super) fn redraw(app: &AppWindow) {
    let s = app.global::<Studio>();
    let Some((img, labels, head_text, scroll, span)) = TL.with(|t| {
        let t = t.borrow();
        let t = t.as_ref()?;
        let k = t.scale.max(1.0);
        let (w, h) = ((t.width * k).round().max(1.0) as u32, (HEIGHT * k).round() as u32);
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
        let px = buf.make_mut_bytes();
        let mut c = Canvas { px, w, h, k };
        c.rect(0.0, 0.0, t.width, HEIGHT, [18, 22, 31], 1.0);
        // the music's loop: what plays again shaded
        if let Some(l) = t.song {
            let (a, b) = (x_of(t, l.start as f32), x_of(t, l.end as f32));
            c.rect(a, MUSIC_Y, b - a, VIDEO_Y + VIDEO_H - MUSIC_Y, [40, 60, 92], 0.35);
        }
        // the ruler's ticks
        let steps = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0];
        let step = steps.into_iter().find(|s| s * t.pps >= 70.0).unwrap_or(60.0);
        let mut labels = Vec::new();
        let mut v = (t.left / step).floor() * step;
        while x_of(t, v) < t.width {
            let x = x_of(t, v);
            if x >= 0.0 && v <= t.song_len + 1e-3 {
                c.rect(x, 10.0, 1.0, 8.0, [90, 100, 120], 1.0);
                labels.push(StudioTlLabel { x, y: 0.0, text: label(v, step).into() });
                let half = x_of(t, v + step / 2.0);
                c.rect(half, 14.0, 1.0, 4.0, [70, 78, 96], 1.0);
            }
            v += step;
        }
        // the music
        if !t.own {
            c.rect(0.0, MUSIC_Y, x_of(t, t.song_len).min(t.width), MUSIC_H, [26, 32, 46], 1.0);
        }
        if !t.own && !t.wave.is_empty() {
            let mid = MUSIC_Y + MUSIC_H / 2.0;
            let n = t.wave.len() as f32;
            let mut x = 0.0;
            while x < t.width {
                let (a, b) = (time_of(t, x), time_of(t, x + 1.0));
                if a >= t.song_len {
                    break;
                }
                let (i, j) = (((a / t.song_len) * n) as usize, ((((b / t.song_len) * n) as usize).max(((a / t.song_len) * n) as usize + 1)).min(t.wave.len()));
                let peak = t.wave.get(i..j).map(|w| w.iter().cloned().fold(0.0f32, f32::max)).unwrap_or(0.0);
                let hh = peak * (MUSIC_H / 2.0 - 3.0);
                c.rect(x, mid - hh, 1.0, hh * 2.0 + 1.0, [78, 161, 255], 0.9);
                x += 1.0;
            }
        }
        // what the music reaction follows: its band over the song, from the bottom of the music
        if let Some(band) = super::video::reaction(&s).map(|r| r.0).filter(|_| !t.own && !t.env.is_empty()) {
            let bottom = MUSIC_Y + MUSIC_H - 1.0;
            let mut x = 0.0;
            while x < t.width {
                let (a, b) = (time_of(t, x), time_of(t, x + 1.0));
                if a >= t.song_len {
                    break;
                }
                let (i, j) = ((a * 50.0) as usize, ((b * 50.0) as usize).max((a * 50.0) as usize + 1));
                let v = t.env.get(i..j.min(t.env.len())).map(|w| w.iter().map(|e| e[band]).fold(0.0f32, f32::max)).unwrap_or(0.0);
                let hh = v.clamp(0.0, 1.0) * (MUSIC_H - 4.0);
                c.rect(x, bottom - hh, 1.0, hh, [255, 196, 90], 0.75);
                x += 1.0;
            }
        }
        if let Some(l) = t.song {
            for (v, col) in [(l.start as f32, [120, 220, 140]), (l.end as f32, [255, 170, 80])] {
                let x = x_of(t, v);
                c.rect(x - 1.0, MUSIC_Y, 2.0, VIDEO_Y + VIDEO_H - MUSIC_Y, col, 0.9);
            }
        }
        // the video track (on the music: after its end, room to set clips aside)
        c.rect(0.0, VIDEO_Y, x_of(t, extent(t)).min(t.width), VIDEO_H, [24, 28, 38], 1.0);
        let frames = t.frames.lock().unwrap();
        let tile = VIDEO_H * FW as f32 / FH as f32;
        for (i, clip) in t.clips.iter().enumerate() {
            let (a, b) = (x_of(t, clip.song[0]), x_of(t, clip.song[1]));
            if b < 0.0 || a > t.width {
                continue;
            }
            c.rect(a, VIDEO_Y, b - a, VIDEO_H, [45, 59, 85], 1.0);
            // its pictures along it
            let mut x = a.max(0.0) - ((a.max(0.0) - a) % tile);
            while x < b.min(t.width) {
                let at = time_of(t, x.max(a));
                if let Some(f) = nearest(&frames.list, clip.src_at(at)) {
                    c.picture(f, x, VIDEO_Y + 2.0, tile, VIDEO_H - 4.0, a, b);
                }
                x += tile;
            }
            // where its piece starts again
            let mut r = clip.song[0] + clip.piece();
            while r < clip.song[1] - 1e-3 {
                let x = x_of(t, r);
                c.rect(x - 1.0, VIDEO_Y, 2.0, VIDEO_H, [255, 214, 90], 0.9);
                r += clip.piece();
                if clip.piece() * t.pps < 2.0 {
                    break;
                }
            }
            let sel = t.sel == Some(i);
            let edge = if sel { [255, 255, 255] } else { [110, 130, 170] };
            c.frame(a, VIDEO_Y, b - a, VIDEO_H, edge, if sel { 2.0 } else { 1.0 });
            if sel {
                // the trim handles
                c.rect(a, VIDEO_Y + VIDEO_H / 2.0 - 9.0, 4.0, 18.0, [255, 255, 255], 1.0);
                c.rect(b - 4.0, VIDEO_Y + VIDEO_H / 2.0 - 9.0, 4.0, 18.0, [255, 255, 255], 1.0);
            }
        }
        drop(frames);
        if !t.own {
            // what's after the music's end isn't in the video: shaded
            let (a, b) = (x_of(t, t.song_len).max(0.0), x_of(t, extent(t)).min(t.width));
            if b > a {
                c.rect(a, MUSIC_Y, b - a, VIDEO_Y + VIDEO_H - MUSIC_Y, [8, 10, 14], 0.6);
                labels.push(StudioTlLabel { x: a + 4.0, y: MUSIC_Y + 4.0, text: "After the music: set aside, not in the video".into() });
            }
        }
        if t.own {
            // where its own time goes round
            let x = x_of(t, own_end(&t.clips));
            c.rect(x - 1.0, MUSIC_Y, 2.0, VIDEO_Y + VIDEO_H - MUSIC_Y, [255, 170, 80], 0.9);
        }
        // the playhead
        let x = x_of(t, t.head);
        c.rect(x - 1.0, 0.0, 2.0, HEIGHT, [255, 90, 90], 1.0);
        c.rect(x - 5.0, 0.0, 10.0, 6.0, [255, 90, 90], 1.0);
        let span = t.width / t.pps;
        let scroll = if t.song_len > span { t.left / (t.song_len - span) } else { 0.0 };
        Some((buf, labels, label(t.head, 0.1), scroll, (span / t.song_len).min(1.0)))
    }) else {
        return;
    };
    s.set_tl_image(slint::Image::from_rgba8(img));
    let model = s.get_tl_labels();
    match model.as_any().downcast_ref::<VecModel<StudioTlLabel>>() {
        Some(m) => m.set_vec(labels),
        None => s.set_tl_labels(std::rc::Rc::new(VecModel::from(labels)).into()),
    }
    s.set_tl_head_text(head_text.into());
    s.set_tl_scroll(scroll);
    s.set_tl_span(span);
}

/// A picture being drawn (logical px in, scaled by `k`).
struct Canvas<'a> {
    px: &'a mut [u8],
    w: u32,
    h: u32,
    k: f32,
}

impl Canvas<'_> {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: [u8; 3], a: f32) {
        let k = self.k;
        let (x0, y0) = (((x * k).round().max(0.0)) as u32, ((y * k).round().max(0.0)) as u32);
        let x1 = ((((x + w) * k).round().max(0.0)) as u32).min(self.w);
        let y1 = ((((y + h) * k).round().max(0.0)) as u32).min(self.h);
        let a16 = (a.clamp(0.0, 1.0) * 256.0) as u32;
        for yy in y0..y1 {
            let row = (yy * self.w) as usize * 4;
            for xx in x0..x1 {
                let p = &mut self.px[row + xx as usize * 4..row + xx as usize * 4 + 4];
                for c in 0..3 {
                    p[c] = ((p[c] as u32 * (256 - a16) + rgb[c] as u32 * a16) >> 8) as u8;
                }
                p[3] = 255;
            }
        }
    }

    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: [u8; 3], t: f32) {
        self.rect(x, y, w, t, rgb, 1.0);
        self.rect(x, y + h - t, w, t, rgb, 1.0);
        self.rect(x, y, t, h, rgb, 1.0);
        self.rect(x + w - t, y, t, h, rgb, 1.0);
    }

    /// `img` into (x, y, w, h), only between `lo` and `hi` across.
    fn picture(&mut self, img: &RgbaImage, x: f32, y: f32, w: f32, h: f32, lo: f32, hi: f32) {
        let k = self.k;
        let (x0, x1) = (((x.max(lo)) * k).round().max(0.0) as u32, (((x + w).min(hi)) * k).round().max(0.0).min(self.w as f32) as u32);
        let (y0, y1) = ((y * k).round().max(0.0) as u32, (((y + h) * k).round().max(0.0) as u32).min(self.h));
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        for yy in y0..y1 {
            let sy = (((yy as f32 / k - y) / h * ih) as u32).min(img.height() - 1);
            let row = (yy * self.w) as usize * 4;
            for xx in x0..x1 {
                let sx = (((xx as f32 / k - x) / w * iw) as u32).min(img.width() - 1);
                let q = img.get_pixel(sx, sy);
                let p = &mut self.px[row + xx as usize * 4..row + xx as usize * 4 + 4];
                let a = q[3] as u32;
                for c in 0..3 {
                    p[c] = ((p[c] as u32 * (255 - a) + q[c] as u32 * a) / 255) as u8;
                }
            }
        }
    }
}
