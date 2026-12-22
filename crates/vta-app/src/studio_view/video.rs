//! The Studio's video window: a clip made into a video the Vita plays behind the page, or taken
//! apart into a still background, its pan and the parts that move (added as pictures on paths).
//! The work runs in the background with its progress shown; Stop ends it.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::*;
use vta_core::anim::{self, Anim, Ease, Key, Loop, Track};
use vta_core::video_import::{self as vi, Rebuilt, VideoOptions};

struct Job {
    path: PathBuf,
    /// The video effect it replaces (Change video), else a new one.
    replace: Option<i32>,
    cancel: Arc<AtomicBool>,
    /// (rebuild) what the clip came apart into
    rebuilt: Option<Arc<Rebuilt>>,
    /// Its first frame (320 x 184), for the picture in the window.
    first: Option<image::RgbaImage>,
    /// Editing an existing video's timing (the clip is the video: its frames stay).
    retime: bool,
}

thread_local! {
    static JOB: RefCell<Option<Job>> = const { RefCell::new(None) };
    /// What happens once the H.264 decoder is downloaded.
    static AFTER_DECODER: RefCell<Option<Box<dyn FnOnce(&AppWindow)>>> = const { RefCell::new(None) };
}

/// The sizes offered: bigger than 640 x 368 doesn't fit the plugin's video memory (three frame
/// pictures and the read buffer in its 1.75 MB).
const SIZES: [(u32, u32); 3] = [(320, 184), (480, 272), (640, 368)];
/// The most a video may take on the memory card (it's read as it plays).
const MAX_BYTES: u64 = 24 * 1024 * 1024;
/// The longest a video lasts when the theme has no music.
const MAX_SECONDS: f32 = 60.0;

/// The longest the video may last: the theme music's length, else MAX_SECONDS.
pub(super) fn max_length() -> f32 {
    creator::theme_song_loop().map_or(MAX_SECONDS, |l| (l.end as f32).min(MAX_SECONDS * 5.0)).max(0.5)
}

/// Its size on the card, roughly (packed frames: about a third of their pixels, from the test
/// videos).
fn estimate_bytes(o: &VideoOptions) -> u64 {
    let n = o.frame_count() as f64;
    (n * o.w as f64 * o.h as f64 * 0.35 + 1024.0 * n) as u64
}

/// (`ours`: the plugin's own videos can be picked too, to take apart into layers)
fn pick_clip(ours: bool) -> Option<PathBuf> {
    if let Some(v) = dev_picked() {
        return v.into_iter().next();
    }
    let mut kinds: Vec<&str> = vi::EXTENSIONS.to_vec();
    if ours {
        kinds.push("vtv");
    }
    rfd::FileDialog::new()
        .set_title("Choose a video clip")
        .add_filter("Video clips", &crate::platform::any_case(&kinds))
        .pick_file()
}

/// Opens the window for a video (`replace`: the video effect it changes).
pub(super) fn import(app: &AppWindow, replace: Option<i32>) {
    open(app, 1, replace);
}

/// Opens the timeline on video effect `id`'s own frames, to change only its timing on the
/// music (the theme's music changed, or it should play differently).
pub(super) fn retime(app: &AppWindow, id: i32) {
    let Some(a) = creator::plugin(|p| effects::effect(p, id).and_then(Anim::read)) else { return };
    let Some(path) = creator::plugin_file(&a.image).filter(|_| a.is_video()) else { return };
    // (on the music, unless it's timed on its own time or the theme has no music)
    let own = match vta_core::vtv::Reader::open(&path).and_then(|r| r.timing) {
        Some(t) => t.own,
        None => !a.timing.song || creator::theme_song_loop().is_none(),
    };
    if !own && creator::theme_song_loop().is_none() {
        return crate::show_toast(app, "Pick the theme's music in the creator first: the timing is set on it.", false);
    }
    if !load(app, &path, Some(id)) {
        return;
    }
    JOB.with(|j| {
        if let Some(j) = j.borrow_mut().as_mut() {
            j.retime = true;
        }
    });
    let s = app.global::<Studio>();
    s.set_video_retime(true);
    s.set_video_fit(!own);
    s.set_video_window(1);
    changed(app);
}

/// The timing an existing video has, as timeline clips (None: it has none).
fn clips_of(path: &Path) -> Option<Vec<timeline::Clip>> {
    let r = vta_core::vtv::Reader::open(path)?;
    let fps = r.info.fps.max(0.001);
    let t = r.timing?;
    let clips: Vec<timeline::Clip> =
        t.sections.iter().filter(|s| !s.is_empty()).map(|s| timeline::Clip { song: s.song, src: [s.frames[0] as f32 / fps, s.frames[1] as f32 / fps] }).collect();
    (!clips.is_empty()).then_some(clips)
}

/// Opens the window to rebuild a video from layers.
pub(super) fn rebuild(app: &AppWindow) {
    open(app, 2, None);
}

/// Opens the window to take video effect `id` (a video made for the plugin) apart into layers.
pub(super) fn rebuild_video(app: &AppWindow, id: i32) {
    let Some(a) = creator::plugin(|p| effects::effect(p, id).and_then(Anim::read)) else { return };
    let Some(path) = creator::plugin_file(&a.image).filter(|_| a.is_video()) else { return };
    if load(app, &path, None) {
        app.global::<Studio>().set_video_window(2);
        changed(app);
    }
}

fn open(app: &AppWindow, window: i32, replace: Option<i32>) {
    let Some(path) = pick_clip(window == 2) else { return };
    let clip = path.clone();
    with_decoder(app, &clip, move |app| {
        if load(app, &path, replace) {
            app.global::<Studio>().set_video_window(window);
        }
    });
}

/// Runs `then` once the clip can be read: an MP4 needs Cisco's H.264 decoder, which is
/// downloaded from Cisco (once, after asking) so Cisco's patent licence covers it.
fn with_decoder(app: &AppWindow, path: &Path, then: impl FnOnce(&AppWindow) + 'static) {
    if !vi::is_h264_clip(path) || vi::h264_ready() {
        return then(app);
    }
    if !vi::h264_available() {
        return crate::show_toast(app, "MP4 clips can't be read on this computer: use a GIF, APNG or WebP clip.", true);
    }
    let text = format!(
        "MP4 clips are read with Cisco's free H.264 decoder (about 0.5 MB). It's downloaded once, straight from Cisco, and kept for next time.\n\n{}",
        vi::H264_NOTICE
    );
    AFTER_DECODER.with(|a| *a.borrow_mut() = Some(Box::new(then)));
    crate::dialogs::confirm(app, crate::DialogIcon::Info, "Download the H.264 decoder?", &text, "Download", false, move |app| {
        crate::dialogs::run_with_progress(
            app,
            "Downloading Cisco's H.264 decoder…",
            false,
            |weak, _| {
                vi::download_h264(&|done, total| {
                    if total > 0 {
                        crate::dialogs::progress_update(&weak, done as f32 / total as f32, format!("{} of {} KB", done / 1024, total / 1024));
                    }
                })
            },
            |app, r| {
                let then = AFTER_DECODER.with(|a| a.borrow_mut().take());
                match r {
                    Ok(()) => {
                        if let Some(then) = then {
                            then(app);
                        }
                    }
                    Err(e) => crate::show_toast(app, &e, true),
                }
            },
        );
    });
}

/// Reads the clip and fills the window. False when it can't be read (said in a toast).
fn load(app: &AppWindow, path: &Path, replace: Option<i32>) -> bool {
    let info = match vi::probe(path) {
        Ok(i) => i,
        Err(e) => {
            crate::show_toast(app, &e, true);
            return false;
        }
    };
    let s = app.global::<Studio>();
    s.set_video_name(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into());
    s.set_video_about(format!("{} x {}, {:.1} s, {} frames at {:.0} a second.", info.w, info.h, info.seconds, info.frames, info.fps).into());
    let first = first_frame(path);
    s.set_video_clip(info.seconds);
    s.set_video_start(0.0);
    s.set_video_size(s.get_video_size().clamp(0, SIZES.len() as i32 - 1));
    s.set_video_fps(info.fps.round().clamp(1.0, 30.0)); // (the clip's own rate: fewer frames look jumpy on the Vita)
    // (to start with: as much of the clip as fits the limits)
    let (w, h) = SIZES[s.get_video_size() as usize];
    let per_second = s.get_video_fps() as f64 * (w as f64 * h as f64 * 0.35 + 1024.0);
    let fits = (MAX_BYTES as f64 / per_second) as f32 * 0.95;
    s.set_video_end(info.seconds.min(max_length()).min(fits).max(0.1));
    let music = creator::theme_song_loop();
    s.set_video_music(music.map(|l| format!("it plays to {:.1} s, then goes back to {:.1} s", l.end, l.start)).unwrap_or_default().into());
    s.set_video_fit(false);
    s.set_video_retime(false);
    // (a video changed keeps its music reaction)
    let had = replace.and_then(|id| creator::plugin(|p| effects::effect(p, id).and_then(Anim::read))).and_then(|a| a.pulse);
    set_reaction(&s, had);
    timeline::close();
    let used = page_effect_count();
    let free = effects::PER_PAGE.saturating_sub(used + 1) as i32;
    s.set_video_max_parts(free.max(0));
    s.set_video_parts(free.clamp(0, 3));
    s.set_video_busy(false);
    s.set_video_progress(0.0);
    s.set_video_status("".into());
    s.set_video_ready(false);
    JOB.with(|j| *j.borrow_mut() = Some(Job { path: path.to_path_buf(), first, retime: false, replace, cancel: Arc::new(AtomicBool::new(false)), rebuilt: None }));
    changed(app);
    true
}

fn page_effect_count() -> usize {
    let page = page_no(ST.with(|s| s.borrow().page));
    creator::plugin(|p| effects::page_effects(p, page).len())
}

fn first_frame(path: &Path) -> Option<image::RgbaImage> {
    let mut out = None;
    let _ = vi::frames(path, &mut |_, img| {
        out = Some(vi::cover(img, 320, 184));
        false
    });
    out
}

/// The see-through colour picked in the window (None: none).
fn chroma_key(app: &AppWindow, first: Option<&image::RgbaImage>) -> Option<vi::ChromaKey> {
    let s = app.global::<Studio>();
    let rgb = match s.get_video_key() {
        1 => vi::edge_colour(first?),
        2 => [0, 177, 64],
        3 => [0, 71, 187],
        4 => [0, 0, 0],
        5 => parse_hex(&s.get_video_key_hex())?,
        _ => return None,
    };
    Some(vi::ChromaKey { rgb, tolerance: s.get_video_key_tol(), softness: s.get_video_key_soft(), strength: s.get_video_key_strength() })
}

/// `#rrggbb` / `rrggbb` / `#rgb` as a colour.
fn parse_hex(t: &str) -> Option<[u8; 3]> {
    let t = t.trim().trim_start_matches('#');
    let t: String = if t.len() == 3 { t.chars().flat_map(|c| [c, c]).collect() } else { t.into() };
    if t.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(&t, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// The picture clicked at (x, y) of its w x h box: that colour (a 5 x 5 average, so noise in the
/// clip doesn't matter) becomes the see-through colour.
fn key_at(app: &AppWindow, x: f32, y: f32, w: f32, h: f32) {
    let Some(img) = JOB.with(|j| j.borrow().as_ref().and_then(|j| j.first.clone())) else { return };
    // (the picture fits its box, centred)
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let k = (w / iw).min(h / ih);
    let (px, py) = ((x - (w - iw * k) / 2.0) / k, (y - (h - ih * k) / 2.0) / k);
    if px < 0.0 || py < 0.0 || px >= iw || py >= ih {
        return;
    }
    let (mut sum, mut n) = ([0u32; 3], 0u32);
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let (qx, qy) = (px as i32 + dx, py as i32 + dy);
            if qx >= 0 && qy >= 0 && (qx as u32) < img.width() && (qy as u32) < img.height() {
                let p = img.get_pixel(qx as u32, qy as u32);
                for c in 0..3 {
                    sum[c] += p[c] as u32;
                }
                n += 1;
            }
        }
    }
    let c = sum.map(|v| (v / n.max(1)) as u8);
    let s = app.global::<Studio>();
    s.set_video_key(5);
    s.set_video_key_hex(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]).into());
    changed(app);
}

/// The window's picture: the first frame (with the timeline: the frame at its playhead), with
/// its see-through part on a checkerboard.
pub(super) fn show_thumb(app: &AppWindow) {
    let s = app.global::<Studio>();
    let first = JOB.with(|j| j.borrow().as_ref().and_then(|j| j.first.clone()));
    let pic = match timeline::frame_at_head() {
        Some(Some(f)) => Some(f),
        // (no clip at the playhead: nothing shows there)
        Some(None) => first.as_ref().map(|f| image::RgbaImage::from_pixel(f.width(), f.height(), image::Rgba([0, 0, 0, 0]))),
        None => first.clone(),
    };
    let Some(mut img) = pic else {
        s.set_video_thumb(Image::default());
        return;
    };
    if let Some(k) = chroma_key(app, first.as_ref().or(Some(&img))) {
        s.set_video_key_color(Color::from_rgb_u8(k.rgb[0], k.rgb[1], k.rgb[2]));
        vi::chroma_key(&mut img, &k);
    }
    // its music reaction at the playhead's moment of the song
    if let Some((band, size, alpha)) = reaction(&s) {
        if let Some(v) = timeline::band_at_head(band) {
            img = react(&img, 1.0 + size * v, 1.0 - alpha + alpha * v);
        }
    }
    if img.pixels().any(|p| p[3] < 255) {
        checker(&mut img);
    }
    s.set_video_thumb(Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height())));
}

/// Shows `pulse` (band, grows by, fades by) as the window's music reaction (None: off).
fn set_reaction(s: &Studio, pulse: Option<(usize, f32, f32)>) {
    let pick = pulse.and_then(|p| [1usize, 4, 2, 3, 0].iter().position(|b| *b == p.0)).map_or(0, |i| i as i32 + 1);
    s.set_video_react(pick);
    s.set_video_react_size(pulse.filter(|_| pick > 0).map_or(0.3, |p| p.1));
    s.set_video_react_alpha(pulse.filter(|_| pick > 0).map_or(0.0, |p| p.2));
}

/// The music reaction picked: (band, grows by, fades by), as the effect's `pulse`.
pub(super) fn reaction(s: &Studio) -> Option<(usize, f32, f32)> {
    // Off, bass, beat, mids, treble, loudness (the bands' numbers: level bass mid treble beat)
    let band = [None, Some(1), Some(4), Some(2), Some(3), Some(0)].get(s.get_video_react().max(0) as usize).copied().flatten()?;
    Some((band, s.get_video_react_size().clamp(0.0, 2.0), s.get_video_react_alpha().clamp(0.0, 1.0)))
}

/// `img` grown `scale` times about its middle (kept its size) and its opacity times `alpha`.
fn react(img: &image::RgbaImage, scale: f32, alpha: f32) -> image::RgbaImage {
    let (w, h) = img.dimensions();
    let (sw, sh) = (((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1));
    let big = image::imageops::resize(img, sw, sh, image::imageops::FilterType::Triangle);
    let mut out = image::RgbaImage::new(w, h);
    image::imageops::overlay(&mut out, &big, (w as i64 - sw as i64) / 2, (h as i64 - sh as i64) / 2);
    for p in out.pixels_mut() {
        p[3] = (p[3] as f32 * alpha.clamp(0.0, 1.0)) as u8;
    }
    out
}

/// See-through parts shown on a checkerboard.
fn checker(img: &mut image::RgbaImage) {
    for (x, y, p) in img.enumerate_pixels_mut() {
        let bg: u32 = if (x / 10 + y / 10) % 2 == 0 { 70 } else { 110 };
        let a = p[3] as u32;
        for c in 0..3 {
            p[c] = ((p[c] as u32 * a + bg * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
}

/// The timeline is in use: a video (not a rebuild), on the theme's music or its own time.
fn on_timeline(app: &AppWindow) -> bool {
    let s = app.global::<Studio>();
    s.get_video_window() == 1 && (!s.get_video_fit() || creator::theme_song_loop().is_some())
}

/// The options as the window shows them.
fn options(app: &AppWindow) -> Option<VideoOptions> {
    let s = app.global::<Studio>();
    let (w, h) = SIZES[(s.get_video_size().clamp(0, SIZES.len() as i32 - 1)) as usize];
    if on_timeline(app) && timeline::is_open() {
        // the clips' pieces, one after another
        let (pieces, song) = timeline::plan(&timeline::clips());
        let (first, last) = (pieces.first()?[0], pieces.last()?[1]);
        let length: f32 = pieces.iter().map(|p| p[1] - p[0]).sum();
        let key = JOB.with(|j| chroma_key(app, j.borrow().as_ref().and_then(|j| j.first.as_ref())));
        return Some(VideoOptions { w, h, fps: s.get_video_fps().clamp(1.0, 30.0), start: first, end: last, length, loop_at: 0.0, key, pieces, song: Some(song) });
    }
    let start = s.get_video_start().max(0.0);
    let end = s.get_video_end().min(s.get_video_clip());
    if end - start < 0.05 {
        return None;
    }
    let span = end - start;
    // following the music: it starts with the song, and goes back where the song goes back to
    // (its loop point), so frame N always shows at song time N / fps
    let loop_at = match creator::theme_song_loop().filter(|_| s.get_video_fit()) {
        Some(l) if (l.start as f32) < span => l.start as f32,
        _ => 0.0,
    };
    let key = JOB.with(|j| chroma_key(app, j.borrow().as_ref().and_then(|j| j.first.as_ref())));
    Some(VideoOptions { w, h, fps: s.get_video_fps().clamp(1.0, 30.0), start, end, length: span, loop_at, key, pieces: Vec::new(), song: None })
}

/// A setting changed: what it will make.
pub(super) fn changed(app: &AppWindow) {
    let s = app.global::<Studio>();
    // the timeline comes with following the music
    let want = on_timeline(app);
    s.set_video_timeline(want);
    let own = !s.get_video_fit();
    if want && !timeline::is_open() {
        let (path, len) = (JOB.with(|j| j.borrow().as_ref().map(|j| (j.path.clone(), j.retime))), s.get_video_clip());
        if let Some((path, retime)) = path {
            timeline::open(app, &path, len, s.get_video_end(), if retime { clips_of(&path) } else { None }, own);
        }
    } else if want && timeline::is_own() != own {
        timeline::set_own(app, own);
    } else if !want && timeline::is_open() {
        timeline::close();
    }
    if timeline::is_open() {
        timeline::redraw(app); // (its music reaction's band)
    }
    show_thumb(app);
    s.set_video_ok(true);
    if JOB.with(|j| j.borrow().as_ref().is_some_and(|j| j.retime)) {
        // (only its timing changes: nothing to size up)
        let clips = timeline::clips().len();
        s.set_video_ok(clips > 0);
        s.set_video_estimate(
            format!(
                "{clips} clip{} on the music. Only the video's timing changes: its frames stay as they are.",
                if clips == 1 { "" } else { "s" }
            )
            .into(),
        );
        return;
    }
    let Some(o) = options(app) else {
        s.set_video_ok(false);
        s.set_video_estimate("Pick where it starts and ends.".into());
        return;
    };
    let longest = max_length();
    if o.length > longest + 0.01 && !want {
        s.set_video_ok(false);
        s.set_video_estimate(
            match creator::theme_song_loop() {
                Some(_) => format!("It lasts {:.1} s: no longer than the theme's music ({longest:.1} s). Pick a shorter part.", o.length),
                None => format!("It lasts {:.1} s: at most {longest:.0} s. Pick a shorter part.", o.length),
            }
            .into(),
        );
        return;
    }
    if s.get_video_window() == 2 {
        s.set_video_estimate(
            format!(
                "Takes {:.1} s of the clip apart: a still background (scrolling if the clip pans) and up to {} moving part{}.",
                o.end - o.start,
                s.get_video_parts(),
                if s.get_video_parts() == 1 { "" } else { "s" }
            )
            .into(),
        );
        return;
    }
    let n = o.frame_count();
    let bytes = estimate_bytes(&o);
    let mb = bytes as f64 / 1_048_576.0;
    if bytes > MAX_BYTES {
        s.set_video_ok(false);
        s.set_video_estimate(
            format!(
                "{n} frames, about {mb:.0} MB: more than the {} MB a video may take. Pick a smaller size, fewer frames a second or a shorter part.",
                MAX_BYTES / 1_048_576
            )
            .into(),
        );
        return;
    }
    let mut text = format!("{n} frames, {:.1} s, about {:.1} MB on the memory card.", o.length, mb);
    if want && own {
        let clips = timeline::clips();
        let end = clips.iter().map(|c| c.song[1]).fold(0.0, f32::max);
        text = format!(
            "{} clip{}, going round every {end:.1} s on its own time: {:.1} s of the clip is stored ({n} frames, about {mb:.1} MB on the memory card; a picture used again is stored once).",
            clips.len(),
            if clips.len() == 1 { "" } else { "s" },
            o.length
        );
    } else if want {
        let clips = timeline::clips().len();
        text = format!(
            "{clips} clip{} on the music: {:.1} s of the clip is stored ({n} frames, about {mb:.1} MB on the memory card; a picture used again is stored once).",
            if clips == 1 { "" } else { "s" },
            o.length
        );
        if let Some(l) = creator::theme_song_loop() {
            text += &format!(" When the music goes back to {:.1} s, so does the video.", l.start);
        }
    } else if let Some(l) = creator::theme_song_loop().filter(|_| s.get_video_fit()) {
        text += &if o.length + 0.05 >= l.end as f32 {
            format!(" It starts with the music, and when the music goes back to {:.1} s, so does the video.", l.start)
        } else if (l.start as f32) < o.length {
            format!(
                " It starts with the music and goes back with it to {:.1} s; it ends before the music does ({:.1} s), so it repeats from there until the music comes round.",
                l.start, l.end
            )
        } else {
            format!(" It starts with the music, and repeats until the music goes back to {:.1} s.", l.start)
        };
    }
    if o.w >= 640 {
        text += " The biggest size: other big pictures on the page may not fit beside it.";
    } else if o.w <= 320 {
        text += " Small: light, a little soft when stretched over the screen.";
    }
    let keyed = s.get_video_key() > 0;
    text += match (s.get_video_moves(), s.get_video_layer(), keyed) {
        (false, 0, false) => " It takes the wave's place on this page.",
        (false, 0, true) => " The page's wave (stock, custom or a wave render) shows through its see-through parts.",
        (false, _, true) => " It stays still over the page's picture; the picture shows through its see-through parts.",
        (false, _, false) => " It stays still over the page's picture (and covers it).",
        (true, 0, _) => " It moves with the page, behind the icons.",
        (true, _, _) => " It moves with the page, in front of the icons.",
    };
    s.set_video_estimate(text.into());
}

fn go(app: &AppWindow) {
    if JOB.with(|j| j.borrow().as_ref().is_some_and(|j| j.retime)) {
        return save_timing(app);
    }
    let Some(o) = options(app) else { return };
    let s = app.global::<Studio>();
    if s.get_video_window() == 1 && ((o.length > max_length() + 0.01 && !on_timeline(app)) || estimate_bytes(&o) > MAX_BYTES) {
        return;
    }
    let Some((path, cancel)) = JOB.with(|j| {
        let j = j.borrow();
        let j = j.as_ref()?;
        j.cancel.store(false, Ordering::Relaxed);
        Some((j.path.clone(), j.cancel.clone()))
    }) else {
        return;
    };
    let s = app.global::<Studio>();
    s.set_video_busy(true);
    s.set_video_progress(0.0);
    let rebuild = s.get_video_window() == 2;
    s.set_video_status(if rebuild { "Taking it apart..." } else { "Making the video..." }.into());
    let parts = s.get_video_parts().max(0) as usize;
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let progress = {
            let weak = weak.clone();
            let last = std::sync::Mutex::new(-1i32);
            move |p: f32| {
                let pc = (p * 100.0) as i32;
                let mut l = last.lock().unwrap();
                if *l == pc {
                    return;
                }
                *l = pc;
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        app.global::<Studio>().set_video_progress(p);
                    }
                });
            }
        };
        let stop = || cancel.load(Ordering::Relaxed);
        if rebuild {
            let r = vi::rebuild(&path, o.start, o.end, parts, &progress, &stop);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(app) = weak.upgrade() else { return };
                let s = app.global::<Studio>();
                s.set_video_busy(false);
                match r {
                    Ok(r) => {
                        s.set_video_status(
                            format!(
                                "Came apart into a background{} and {} moving part{}. It loops every {:.1} s.",
                                if r.scroll != [0.0; 2] { " that scrolls" } else { "" },
                                r.parts.len(),
                                if r.parts.len() == 1 { "" } else { "s" },
                                r.cycle
                            )
                            .into(),
                        );
                        let (w, h) = r.plate.dimensions();
                        let thumb = vi::cover(&r.plate, 320, 184.min(h * 320 / w.max(1)).max(1));
                        s.set_video_thumb(Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(thumb.as_raw(), thumb.width(), thumb.height())));
                        JOB.with(|j| {
                            if let Some(j) = j.borrow_mut().as_mut() {
                                j.rebuilt = Some(Arc::new(r));
                            }
                        });
                        s.set_video_ready(true);
                    }
                    Err(e) => s.set_video_status(e.into()),
                }
            });
            return;
        }
        let dir = std::env::temp_dir().join("vta_studio");
        let _ = std::fs::create_dir_all(&dir);
        let stem = clip_stem(&path);
        let out = dir.join(format!("{stem}_{}.vtv", std::process::id() ^ (o.w * 7 + o.frame_count())));
        let r = vi::convert(&path, &out, &o, &progress, &stop);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            let s = app.global::<Studio>();
            s.set_video_busy(false);
            let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            let r = match r {
                Ok(_) if size > MAX_BYTES => {
                    let _ = std::fs::remove_file(&out);
                    Err(format!(
                        "It came out at {:.0} MB, more than the {} MB a video may take: pick a smaller size, fewer frames a second or a shorter part.",
                        size as f64 / 1_048_576.0,
                        MAX_BYTES / 1_048_576
                    ))
                }
                r => r.map(|_| ()),
            };
            match r {
                Ok(()) => {
                    s.set_video_window(0);
                    let fit = s.get_video_fit();
                    let keyed = s.get_video_key() > 0;
                    add_video(&app, &out, &stem, fit, keyed, s.get_video_moves(), s.get_video_layer());
                }
                Err(e) => s.set_video_status(e.into()),
            }
        });
    });
}

/// The timeline's clips as the video's new timing: a copy of the video with it takes its place
/// (so undo brings the old one back).
fn save_timing(app: &AppWindow) {
    let Some((path, Some(id))) = JOB.with(|j| j.borrow().as_ref().map(|j| (j.path.clone(), j.replace))) else { return };
    let Some(mut a) = creator::plugin(|p| effects::effect(p, id).and_then(Anim::read)) else { return };
    let Some(r) = vta_core::vtv::Reader::open(&path) else {
        return crate::show_toast(app, "The video can't be read.", true);
    };
    let (fps, count) = (r.info.fps, r.info.count);
    let (_, plan) = timeline::plan(&timeline::clips());
    let (bgm, own) = (plan.bgm, plan.own);
    let clips = timeline::clips();
    let mut sections: Vec<vta_core::vtv::VSection> = clips
        .iter()
        .map(|c| {
            let u = c.used();
            let first = ((u[0] * fps).round() as u32).min(count.saturating_sub(1));
            let end = ((u[1] * fps).round() as u32).clamp(first + 1, count.max(first + 1));
            vta_core::vtv::VSection { song: c.song, frames: [first, end] }
        })
        .collect();
    // (the song between them: empty sections)
    sections.extend(plan.gaps.into_iter().map(|g| vta_core::vtv::VSection { song: g, frames: [0, 0] }));
    sections.sort_by(|a, b| a.song[0].total_cmp(&b.song[0]));
    let dir = std::env::temp_dir().join("vta_studio");
    let _ = std::fs::create_dir_all(&dir);
    let stem = a.image.rsplit_once('.').map_or(a.image.as_str(), |(s, _)| s).to_string();
    let out = dir.join(format!("{stem}_timed_{}.vtv", std::process::id()));
    let done = std::fs::copy(&path, &out)
        .map_err(|e| e.to_string())
        .and_then(|_| vta_core::vtv::set_timing(&out, Some(&vta_core::vtv::SongTiming { bgm, sections, own })));
    if let Err(e) = done {
        return crate::show_toast(app, &format!("The timing couldn't be saved: {e}"), true);
    }
    let name = theme_picture_name(&format!("{stem}.vtv"), &out);
    let file = out.to_string_lossy().into_owned();
    recorded(app, "Change the video's timing".into(), None, || {
        a.image = name.clone();
        a.timing.song = !own;
        let id = own_effect(app, a.id);
        a.id = id;
        creator::edit_plugin(app, |p, files| {
            files.insert(name.clone(), file.clone());
            if let Some(n) = effects::effect_mut(p, id) {
                a.write(n);
            }
        });
    });
    let s = app.global::<Studio>();
    s.set_video_window(0);
    timeline::close();
    JOB.with(|j| *j.borrow_mut() = None);
    refresh_all(app);
    crate::show_toast(app, "The video's timing is saved.", false);
}

thread_local! {
    /// Music changes already asked about (the theme's music then), so it asks once.
    static ASKED: RefCell<Option<[f32; 3]>> = const { RefCell::new(None) };
}

/// The music `bgm` (length, loop start, loop end) as the theme's now.
fn theme_bgm() -> Option<[f32; 3]> {
    creator::theme_song_loop().map(|l| [l.end as f32, l.start as f32, l.end as f32])
}

/// Song time `t` on music `old` moved to music `new`: before the loop scales with the intro, in
/// the loop with the loop, so each part keeps its place in the song.
fn move_time(t: f32, old: [f32; 3], new: [f32; 3]) -> f32 {
    let (ls, le, nls, nle) = (old[1], old[2].max(old[1] + 0.01), new[1], new[2].max(new[1] + 0.01));
    let v = if t <= ls { if ls > 0.0 { t / ls * nls } else { 0.0 } } else { nls + (t - ls) / (le - ls) * (nle - nls) };
    (v.clamp(0.0, new[0].max(nle)) * 1000.0).round() / 1000.0
}

/// The theme's videos timed to other music than the theme's now: offers to fit them to it
/// (the Studio opening; asked once per music).
pub(super) fn check_music(app: &AppWindow) {
    let Some(now) = theme_bgm() else { return };
    if ASKED.with(|a| *a.borrow() == Some(now)) {
        return;
    }
    let off = |a: [f32; 3]| a.iter().zip(now).any(|(x, y)| (x - y).abs() > 0.05);
    let stale: Vec<(i32, PathBuf, vta_core::vtv::SongTiming)> = creator::plugin(|p| {
        effects::all_effects(p)
            .into_iter()
            .filter_map(Anim::read)
            .filter(|a| a.is_video())
            .filter_map(|a| {
                let path = creator::plugin_file(&a.image)?;
                let t = vta_core::vtv::Reader::open(&path)?.timing?;
                (!t.own && t.bgm[0] > 0.0 && !t.sections.is_empty() && off(t.bgm)).then_some((a.id, path, t))
            })
            .collect()
    });
    if stale.is_empty() {
        return;
    }
    ASKED.with(|a| *a.borrow_mut() = Some(now));
    let old = stale[0].2.bgm;
    let n = stale.len();
    let text = format!(
        "{} timed to music that played to {:.1} s and looped from {:.1} s. The theme's music now plays to {:.1} s and loops from {:.1} s.\n\nFit {} to the new music? Each part keeps its place in the song (the part before the loop with the new intro, the rest with the new loop). To set them by hand instead, pick a video and use \"Edit its timing on the music\".",
        if n == 1 { "A video was".to_string() } else { format!("{n} videos were") },
        old[2],
        old[1],
        now[2],
        now[1],
        if n == 1 { "it" } else { "them" }
    );
    crate::dialogs::confirm(app, crate::DialogIcon::Info, "The theme's music changed", &text, "Fit to the new music", false, move |app| {
        fit_videos(app, stale, now);
    });
}

/// Gives each video its timing moved onto music `now` (copies take their places: one undo step).
fn fit_videos(app: &AppWindow, list: Vec<(i32, PathBuf, vta_core::vtv::SongTiming)>, now: [f32; 3]) {
    let dir = std::env::temp_dir().join("vta_studio");
    let _ = std::fs::create_dir_all(&dir);
    let mut made: Vec<(i32, String, String)> = Vec::new();
    for (id, path, t) in list {
        let sections = t
            .sections
            .iter()
            .map(|s| vta_core::vtv::VSection { song: [move_time(s.song[0], t.bgm, now), move_time(s.song[1], t.bgm, now)], frames: s.frames })
            .filter(|s| s.song[1] > s.song[0])
            .collect();
        let Some(a) = creator::plugin(|p| effects::effect(p, id).and_then(Anim::read)) else { continue };
        let stem = a.image.rsplit_once('.').map_or(a.image.as_str(), |(s, _)| s).to_string();
        let out = dir.join(format!("{stem}_refit_{}_{id}.vtv", std::process::id()));
        let ok = std::fs::copy(&path, &out).is_ok() && vta_core::vtv::set_timing(&out, Some(&vta_core::vtv::SongTiming { bgm: now, sections, own: false })).is_ok();
        if ok {
            made.push((id, theme_picture_name(&format!("{stem}.vtv"), &out), out.to_string_lossy().into_owned()));
        }
    }
    if made.is_empty() {
        return crate::show_toast(app, "The videos couldn't be changed.", true);
    }
    let n = made.len();
    recorded(app, "Fit the videos to the new music".into(), None, || {
        creator::edit_plugin(app, |p, files| {
            for (id, name, file) in &made {
                files.insert(name.clone(), file.clone());
                if let Some(node) = effects::effect_mut(p, *id) {
                    if let Some(mut a) = Anim::read(node) {
                        a.image = name.clone();
                        a.write(node);
                    }
                }
            }
        });
    });
    refresh_all(app);
    crate::show_toast(app, &format!("{n} video{} fitted to the new music.", if n == 1 { "" } else { "s" }), false);
}

fn clip_stem(path: &Path) -> String {
    let stem: String = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(16)
        .collect();
    if stem.trim_matches('_').is_empty() { "video".into() } else { stem }
}

/// The made video put on the page (or in place of the one being changed).
/// Where a video goes (`place`, the window's choice), and whether it takes the wave's place: only
/// behind the picture with nothing see-through; with a see-through colour the page's wave (stock,
/// custom or a wave render) shows through it.
fn placement(moves: bool, layer: i32, keyed: bool) -> (Attach, bool, bool) {
    match (moves, layer) {
        (true, 1) => (Attach::Page, true, false),
        (true, _) => (Attach::Page, false, false),
        (false, 1) => (Attach::Background, false, false),
        (false, _) => (Attach::BehindImage, false, !keyed),
    }
}

fn add_video(app: &AppWindow, made: &Path, stem: &str, fit: bool, keyed: bool, moves: bool, layer: i32) {
    let (attach, front, hide_wave) = placement(moves, layer, keyed);
    let replace = JOB.with(|j| j.borrow().as_ref().and_then(|j| j.replace));
    let name = theme_picture_name(&format!("vid_{stem}.vtv"), made);
    let file = made.to_string_lossy().into_owned();
    let timing = vta_core::anim::Timing { song: fit, from: 0.0, to: None };
    if let Some(id) = replace {
        let Some(mut a) = creator::plugin(|p| effects::effect(p, id).and_then(Anim::read)) else { return };
        recorded(app, "Change the video".into(), None, || {
            a.image = name.clone();
            (a.frames, a.stream) = (1, false);
            (a.attach, a.front, a.hide_wave) = (attach, front, hide_wave);
            if fit {
                a.timing = timing;
            }
            a.pulse = reaction(&app.global::<Studio>());
            let id = own_effect(app, a.id);
            a.id = id;
            creator::edit_plugin(app, |p, files| {
                files.insert(name.clone(), file.clone());
                if let Some(n) = effects::effect_mut(p, id) {
                    a.write(n);
                }
            });
        });
        refresh_all(app);
        return;
    }
    let page = page_no(ST.with(|s| s.borrow().page));
    let mut a = anim::new_anim(&name, 480.0, 272.0, 960.0, 544.0);
    (a.attach, a.front, a.hide_wave, a.timing) = (attach, front, hide_wave, timing);
    a.pulse = reaction(&app.global::<Studio>());
    recorded(app, "Add a video".into(), None, || {
        let added = creator::edit_plugin(app, |p, files| {
            let r = effects::add_effect(p, page, anim::anim_node(&a));
            if r.is_ok() {
                files.insert(name.clone(), file.clone());
            }
            r
        });
        after_add(app, added);
    });
}

/// The rebuilt layers put on the page: the background, then each moving part.
fn add_layers(app: &AppWindow) {
    let Some(r) = JOB.with(|j| j.borrow().as_ref().and_then(|j| j.rebuilt.clone())) else { return };
    let s = app.global::<Studio>();
    let fit = s.get_video_fit();
    let music = creator::theme_song_loop().filter(|_| fit);
    // (it plays at its own speed: following the music, its time is the song's)
    let k = 1.0f32;
    let timing = vta_core::anim::Timing { song: fit, from: 0.0, to: None };
    let stem = JOB.with(|j| j.borrow().as_ref().map(|j| clip_stem(&j.path))).unwrap_or_else(|| "video".into());
    let mut nodes = Vec::new();
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    // the background: full screen, or tiles that scroll when it pans
    let (pw, ph) = r.plate.dimensions();
    let plate = image::DynamicImage::ImageRgba8(r.plate.clone());
    let want = format!("rb_{stem}_bg.png");
    let Ok((made, w, h)) = super::anim::plugin_picture(plate, 1024, 1024, &want) else {
        return crate::show_toast(app, "Couldn't make the background picture.", true);
    };
    let bg_name = theme_picture_name(&want, &made);
    files.push((bg_name.clone(), made));
    // (it was taken apart at 480 x 272: twice that on the screen, whatever size it's saved at)
    let _ = (w, h);
    let (bw, bh) = (pw as f32 * 2.0, ph as f32 * 2.0);
    let mut bg = if r.scroll != [0.0; 2] {
        // (its left edge on the screen's at the start, as the clip's first frame shows it)
        let mut a = anim::new_anim(&bg_name, bw * 0.5, bh * 0.5, bw, bh);
        a.tile = true;
        a.scroll = r.scroll;
        // (the music going back to its loop point moves the tiles back by whole tiles: no jump)
        if let Some(l) = music {
            super::anim::fit_scroll(&mut a, l.length() as f32);
        }
        a
    } else if !r.path.is_empty() {
        // (the camera moves about: the background follows its path, then starts again)
        let mut a = anim::new_anim(&bg_name, r.path[0].1, r.path[0].2, bw, bh);
        let keys: Vec<Key> = r.path.iter().take(anim::KEYS).map(|p| Key { t: (p.0 * k * 1000.0).round() / 1000.0, x: p.1, y: p.2, w: bw, h: bh, alpha: 1.0, ease: Ease::Linear, ..anim::FIRST_KEY }).collect();
        let mut keys = keys;
        keys[0].t = 0.0;
        if keys.len() < anim::KEYS && keys.last().is_some_and(|l| l.t < r.cycle * k - 0.05) {
            keys.push(Key { t: r.cycle * k, ..*keys.last().unwrap() });
        }
        a.tracks = vec![Track { keys, looping: Loop::Repeat, ..Track::default() }];
        a
    } else {
        anim::new_anim(&bg_name, 480.0, 272.0, 960.0, 544.0)
    };
    (bg.attach, bg.hide_wave, bg.timing) = (Attach::BehindImage, true, timing);
    nodes.push(anim::anim_node(&bg));
    // the moving parts, each on its path over the clip's loop
    let cycle = r.cycle * k;
    for (i, part) in r.parts.iter().enumerate() {
        let want = format!("rb_{stem}_{}.png", i + 1);
        let pic = image::DynamicImage::ImageRgba8(part.picture.clone());
        let Ok((made, ..)) = super::anim::plugin_picture(pic, 256, 256, &want) else { continue };
        let name = theme_picture_name(&want, &made);
        files.push((name.clone(), made));
        let mut keys: Vec<Key> = Vec::new();
        let at = |t: f32, (x, y, w, h): (f32, f32, f32, f32), alpha: f32, ease: Ease| Key { t: (t * k * 1000.0).round() / 1000.0, x, y, w, h, alpha, ease, ..anim::FIRST_KEY };
        let first = part.keys[0];
        let last = *part.keys.last().unwrap();
        let place = |p: &(f32, f32, f32, f32, f32)| (p.1, p.2, p.3, p.4);
        if first.0 > 0.05 {
            keys.push(at(0.0, place(&first), 0.0, Ease::Step));
        }
        for p in part.keys.iter().take(anim::KEYS - 3) {
            keys.push(at(p.0, place(p), 1.0, Ease::Linear));
        }
        if last.0 * k < cycle - 0.1 && keys.len() + 2 <= anim::KEYS {
            keys.last_mut().unwrap().ease = Ease::Step;
            keys.push(at(last.0 + 0.05, place(&last), 0.0, Ease::Step));
            keys.push(Key { t: cycle, ..at(last.0, place(&last), 0.0, Ease::Step) });
        }
        keys[0].t = 0.0;
        let mut a = anim::new_anim(&name, 0.0, 0.0, 1.0, 1.0);
        a.tracks = vec![Track { keys, looping: Loop::Repeat, ..Track::default() }];
        (a.attach, a.timing) = (Attach::BehindImage, timing);
        nodes.push(anim::anim_node(&a));
    }
    // what stays put on the screen (a HUD), in front of the rest
    if let Some((pic, x, y)) = &r.fixed {
        let want = format!("rb_{stem}_still.png");
        if let Ok((made, ..)) = super::anim::plugin_picture(image::DynamicImage::ImageRgba8(pic.clone()), 512, 512, &want) {
            let name = theme_picture_name(&want, &made);
            files.push((name.clone(), made));
            let (w, h) = (pic.width() as f32 * 2.0, pic.height() as f32 * 2.0);
            let mut a = anim::new_anim(&name, *x as f32 * 2.0 + w * 0.5, *y as f32 * 2.0 + h * 0.5, w, h);
            (a.attach, a.timing) = (Attach::BehindImage, timing);
            nodes.push(anim::anim_node(&a));
        }
    }
    s.set_video_window(0);
    recorded(app, "Rebuild a video from layers".into(), None, || {
        creator::edit_plugin(app, |_, map| {
            for (n, p) in &files {
                map.insert(n.clone(), p.to_string_lossy().into_owned());
            }
        });
        super::anim::add_made(app, nodes);
    });
}

/// Hooks up the video window's buttons.
pub(super) fn wire(app: &AppWindow) {
    let s = app.global::<Studio>();
    let a = app.as_weak();
    s.on_video_changed(move || {
        if let Some(app) = a.upgrade() {
            changed(&app);
        }
    });
    let a = app.as_weak();
    s.on_video_key_at(move |x, y, w, h| {
        if let Some(app) = a.upgrade() {
            key_at(&app, x, y, w, h);
        }
    });
    let a = app.as_weak();
    s.on_video_pick(move || {
        if let Some(app) = a.upgrade() {
            let replace = JOB.with(|j| j.borrow().as_ref().and_then(|j| j.replace));
            if let Some(p) = pick_clip(app.global::<Studio>().get_video_window() == 2) {
                let q = p.clone();
                with_decoder(&app, &p, move |app| {
                    load(app, &q, replace);
                });
            }
        }
    });
    let a = app.as_weak();
    s.on_video_go(move || {
        if let Some(app) = a.upgrade() {
            go(&app);
        }
    });
    let a = app.as_weak();
    s.on_video_add(move || {
        if let Some(app) = a.upgrade() {
            add_layers(&app);
        }
    });
    s.on_video_stop(|| {
        JOB.with(|j| {
            if let Some(j) = j.borrow().as_ref() {
                j.cancel.store(true, Ordering::Relaxed);
            }
        });
    });
    let a = app.as_weak();
    s.on_video_close(move || {
        if let Some(app) = a.upgrade() {
            app.global::<Studio>().set_video_window(0);
            timeline::close();
            JOB.with(|j| *j.borrow_mut() = None);
        }
    });
}
