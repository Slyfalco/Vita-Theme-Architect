//! The Studio's animations (pictures on paths, scrolling tiles, frame animations, videos) and
//! music bars: their inspector rows and edits, the handles on the preview, timing them to the
//! music, and adding them. Part of the Studio view (it uses its inspector machinery).

use std::cell::Cell;
use std::path::{Path, PathBuf};

use super::*;
use vta_core::anim::{self, Anim, Bars, Ease, Key, Loop};
use vta_core::motions;

thread_local! {
    /// The point being changed: (effect id, path, point).
    static SEL: Cell<(i32, usize, usize)> = const { Cell::new((0, 0, 0)) };
}

const fn button(key: &'static str, label: &'static str, group: &'static str) -> Def {
    Def { key, label, group, kind: 4, range: (0.0, 1.0, 1.0), unit: "", options: &[], hint: "" }
}

const FRAMES_G: &str = "FRAMES";
const POINT: &str = "THIS POINT";
const PATH_G: &str = "ITS PATH";
const TILES: &str = "TILES";
const SHOWS: &str = "WHERE IT SHOWS";
const TIME: &str = "TIMING";
const BARS_G: &str = "MUSIC BARS";
const BARS_AT: &str = "WHERE THEY ARE";

const EASE_NAMES: &[&str] = &["Steadily", "Speeding up", "Slowing down", "Smoothly", "Jumps there"];

const FRAME_DEFS: &[Def] = &[
    num("an.fps", "Frames a second", FRAMES_G, 0.1, 60.0, 0.1, ""),
    switch("an.pingpong", "Plays back and forth", FRAMES_G),
];

const POINT_DEFS: &[Def] = &[
    choice("an.key", "Point", POINT, &[]).tip("A path goes from point to point. Its box on the preview moves this one."),
    button("an.addkey", "Add a point after this one", POINT),
    button("an.delkey", "Remove this point", POINT),
    num("an.k.t", "Reached at", POINT, 0.0, 3600.0, 0.05, "s").tip("Seconds from the start of the path."),
    num("an.k.x", "Across", POINT, -500.0, 1460.0, 1.0, "px").tip("Its middle, on the 960 x 544 screen."),
    num("an.k.y", "Down", POINT, -500.0, 1044.0, 1.0, "px"),
    num("an.k.w", "Width", POINT, 0.0, 2048.0, 1.0, "px"),
    num("an.k.h", "Height", POINT, 0.0, 2048.0, 1.0, "px"),
    num("an.k.rot", "Turned", POINT, -3600.0, 3600.0, 1.0, "°").tip("Clockwise. Two points 360 apart spin it once."),
    num("an.k.alpha", "Opacity", POINT, 0.0, 1.0, 0.01, ""),
    swatch("an.k.color", "Tint", POINT),
    choice("an.k.ease", "On to the next point", POINT, EASE_NAMES),
];

const PATH_DEFS: &[Def] = &[
    button("an.motion", "Give it a ready-made motion", PATH_G).tip("Rising, passing by, floating, falling, spinning... in place of its paths."),
    choice("an.track", "Path", PATH_G, &[]),
    choice("an.loop", "At the end", PATH_G, &["Starts again", "Goes back", "Stays there"]),
    num("an.copies", "Copies", PATH_G, 1.0, 8.0, 1.0, "").tip("The same path more than once, each copy a little later."),
    num("an.offset", "Each copy later by", PATH_G, 0.0, 600.0, 0.05, "s"),
    button("an.addtrack", "Add another path", PATH_G),
    button("an.deltrack", "Remove this path", PATH_G),
];

const TILE_DEFS: &[Def] = &[
    switch("an.tile", "Repeats over the screen", TILES).tip("The picture is a tile: the first point gives its size."),
    num("an.scroll.0", "Moves across", TILES, -2000.0, 2000.0, 1.0, "px/s"),
    num("an.scroll.1", "Moves down", TILES, -2000.0, 2000.0, 1.0, "px/s"),
];

const SHOW_DEFS: &[Def] = &[
    choice("an.attach", "Drawn on", SHOWS, &["Page", "Wave layer", "Behind"])
        .tip("Page: moves with the page. Wave layer: stays still behind the page, like the wave. Behind: behind the page picture too."),
    switch("an.front", "In front of the icons", SHOWS),
    switch("an.hide_wave", "Replaces the wave", SHOWS),
    switch("an.prewarm", "Already running when the page shows", SHOWS),
    switch("an.after_fade", "Waits for the page to fade in", SHOWS),
];

const MUSIC_G: &str = "WITH THE MUSIC";
/// The bands a music reaction can follow, as the choice lists them (the bands' numbers).
const REACT_BANDS: [Option<usize>; 6] = [None, Some(1), Some(4), Some(2), Some(3), Some(0)];
const REACT_DEFS: &[Def] = &[
    choice("an.react", "Reacts to", MUSIC_G, &["Nothing", "Bass", "Beat", "Mids", "Treble", "Loudness"]),
    num("an.react.size", "Grows with it", MUSIC_G, 0.0, 2.0, 0.01, "").tip("How much bigger it gets when the music is strong: 0.3 is up to 30% bigger."),
    num("an.react.alpha", "Fades with it", MUSIC_G, 0.0, 1.0, 0.01, "").tip("0: always fully shown; 1: shows only as strongly as the music."),
];

const TIME_DEFS: &[Def] = &[
    switch("t.song", "Follows the music", TIME).tip("Its time is the theme music's: it stays with the song every time the song loops."),
    num("t.from", "Starts at", TIME, 0.0, 3600.0, 0.05, "s").tip("The song's time it comes in (its path starts here)."),
    switch("t.ends", "Ends before the song does", TIME),
    num("t.to", "Ends at", TIME, 0.0, 3600.0, 0.05, "s"),
    button("t.now", "Start where the music is now", TIME),
    button("t.loopstart", "Start where the music loops", TIME),
    button("t.fit", "Fit it to the music's loop", TIME),
    button("t.retime", "Edit its timing on the music", TIME),
    button("t.layers", "Take it apart into layers", TIME),
];

const BAR_DEFS: &[Def] = &[
    swatch("ba.color", "Colour", BARS_G),
    num("ba.count", "Bars", BARS_G, 1.0, 32.0, 1.0, "").tip("The music's 16 bands spread over them."),
    num("ba.gap", "Gap between", BARS_G, 0.0, 0.9, 0.01, ""),
    num("ba.alpha", "Opacity", BARS_G, 0.0, 1.0, 0.01, ""),
    switch("ba.mirror", "Grow both ways from the middle", BARS_G),
    num("ba.area.0", "Left", BARS_AT, -500.0, 1460.0, 1.0, "px").tip("Or drag the box on the preview."),
    num("ba.area.1", "Top", BARS_AT, -500.0, 1044.0, 1.0, "px"),
    num("ba.area.2", "Width", BARS_AT, 1.0, 4000.0, 1.0, "px"),
    num("ba.area.3", "Height", BARS_AT, 1.0, 2000.0, 1.0, "px"),
    choice("ba.attach", "Drawn on", SHOWS, &["Page", "Wave layer", "Behind"]),
    switch("ba.front", "In front of the icons", SHOWS),
    switch("ba.hide_wave", "Replaces the wave", SHOWS),
];

// ------------------------------------------------------------------ reading what's picked

pub(super) fn selected_anim(app: &AppWindow) -> Option<Anim> {
    let id = selected_effect_id(app)?;
    creator::plugin(|p| effects::effect(p, id).and_then(Anim::read))
}

pub(super) fn selected_bars(app: &AppWindow) -> Option<Bars> {
    let id = selected_effect_id(app)?;
    creator::plugin(|p| effects::effect(p, id).and_then(Bars::read))
}

/// The point being changed in `a`: (path, point), kept inside what it has.
fn sel(a: &Anim) -> (usize, usize) {
    let (id, t, k) = SEL.with(|s| s.get());
    if id != a.id {
        SEL.with(|s| s.set((a.id, 0, 0)));
        return (0, 0);
    }
    let t = t.min(a.tracks.len().saturating_sub(1));
    let k = k.min(a.tracks[t].keys.len().saturating_sub(1));
    (t, k)
}

fn set_sel(id: i32, t: usize, k: usize) {
    SEL.with(|s| s.set((id, t, k)));
}

/// What kind of animation it is, for its title.
pub(super) fn anim_title(a: &Anim) -> &'static str {
    if a.is_video() || a.stream {
        "Video"
    } else if a.tile {
        "Scrolling tiles"
    } else if a.frames > 1 {
        "Frame animation"
    } else if a.attach == Attach::BehindImage && a.tracks.len() == 1 && a.tracks[0].keys.iter().all(|k| k.w >= 900.0 && k.h >= 500.0) {
        "Full-screen picture"
    } else {
        "Moving picture"
    }
}

// ------------------------------------------------------------------ inspector rows

fn timing_rows(t: &vta_core::anim::Timing, anim: bool, video: bool) -> Vec<StudioField> {
    let looped = creator::theme_song_loop();
    TIME_DEFS
        .iter()
        .filter(|d| match d.key {
            "t.from" | "t.ends" | "t.now" | "t.loopstart" => t.song,
            "t.to" => t.song && t.to.is_some(),
            "t.fit" => anim && !video,
            "t.retime" | "t.layers" => video,
            _ => true,
        })
        .map(|d| {
            let v = match d.key {
                "t.song" => b(t.song),
                "t.from" => t.from,
                "t.ends" => b(t.to.is_some()),
                "t.to" => t.to.unwrap_or(0.0),
                _ => 0.0,
            };
            let mut r = row(d, v, Color::default(), false, Vec::new());
            if d.key == "t.song" {
                r.hint = match looped {
                    Some(l) => format!(
                        "Its time is the theme music's: it stays with the song every time the song loops. The music plays to {}, then loops from {}.",
                        clock(l.end),
                        clock(l.start)
                    ),
                    None => "Its time is the theme music's: it stays with the song every time the song loops. (Pick the theme's music in the creator to see its loop here.)".into(),
                }
                .into();
            }
            if d.key == "t.fit" {
                r.hint = "Changes its speed a little so it loops exactly with the music.".into();
            }
            if d.key == "t.retime" {
                r.hint = "Opens the timeline on this video: move, cut and repeat its parts on the music. Its frames stay as they are.".into();
            }
            if d.key == "t.layers" {
                r.hint = "Makes it into pictures instead: a still background, its pan and the parts that move. Lighter on the memory card and sharp; the video stays until you remove it.".into();
            }
            r
        })
        .collect()
}

/// Seconds as "1:05.2".
fn clock(s: f64) -> String {
    let m = (s / 60.0).floor();
    format!("{}:{:04.1}", m as u32, s - m * 60.0)
}

pub(super) fn emitter_timing_rows(e: &Emitter) -> Vec<StudioField> {
    timing_rows(&e.timing, false, false)
}

fn anim_rows(a: &Anim) -> Vec<StudioField> {
    let (ti, ki) = sel(a);
    let tr = &a.tracks[ti];
    let k = tr.keys[ki];
    let mut out = Vec::new();
    if (a.frames > 1 || a.stream) && !a.is_video() {
        out.extend(FRAME_DEFS.iter().filter(|d| !(a.stream && d.key == "an.pingpong")).map(|d| {
            let v = if d.key == "an.fps" { a.fps } else { b(a.frame_pingpong) };
            row(d, v, Color::default(), false, Vec::new())
        }));
    }
    for d in POINT_DEFS {
        let opts: Vec<SharedString> = match d.key {
            "an.key" => tr.keys.iter().enumerate().map(|(i, k)| format!("{} · at {} s", i + 1, effects::fmt_num(k.t)).into()).collect(),
            _ => Vec::new(),
        };
        let shown = match d.key {
            "an.key" => tr.keys.len() > 1,
            "an.addkey" => tr.keys.len() < anim::KEYS && !a.tile,
            "an.delkey" => tr.keys.len() > 1,
            "an.k.t" => ki > 0,
            _ => true,
        };
        if !shown {
            continue;
        }
        let v = match d.key {
            "an.key" => ki as f32,
            "an.k.t" => k.t,
            "an.k.x" => k.x,
            "an.k.y" => k.y,
            "an.k.w" => k.w,
            "an.k.h" => k.h,
            "an.k.rot" => k.rot,
            "an.k.alpha" => k.alpha,
            "an.k.ease" => k.ease.index() as f32,
            _ => 0.0,
        };
        let sw = if d.key == "an.k.color" { swatch_of(k.color) } else { Color::default() };
        let mut r = row(d, v, sw, false, opts);
        if a.tile {
            r.label = match d.key {
                "an.k.x" => "Tiles shifted across",
                "an.k.y" => "Tiles shifted down",
                "an.k.w" => "Tile width",
                "an.k.h" => "Tile height",
                _ => d.label,
            }
            .into();
            if d.key == "an.k.w" {
                r.hint = "Small tiles take many pictures: at most 32 fit the screen.".into();
            }
        }
        out.push(r);
    }
    if !a.tile {
        for d in PATH_DEFS {
            let shown = match d.key {
                "an.track" => a.tracks.len() > 1,
                "an.offset" => tr.copies > 1,
                "an.addtrack" => a.tracks.len() < anim::TRACKS && a.sprites() < anim::SPRITES,
                "an.motion" => !a.is_video() && !a.stream,
                "an.deltrack" => a.tracks.len() > 1,
                _ => true,
            };
            if !shown {
                continue;
            }
            let opts: Vec<SharedString> = if d.key == "an.track" { (1..=a.tracks.len()).map(|i| format!("Path {i}").into()).collect() } else { Vec::new() };
            let v = match d.key {
                "an.track" => ti as f32,
                "an.loop" => match tr.looping {
                    Loop::Repeat => 0.0,
                    Loop::PingPong => 1.0,
                    Loop::Once => 2.0,
                },
                "an.copies" => tr.copies as f32,
                "an.offset" => tr.offset,
                _ => 0.0,
            };
            out.push(row(d, v, Color::default(), false, opts));
        }
    }
    for d in TILE_DEFS.iter().filter(|d| a.tile || d.key == "an.tile") {
        let v = match d.key {
            "an.tile" => b(a.tile),
            "an.scroll.0" => a.scroll[0],
            _ => a.scroll[1],
        };
        out.push(row(d, v, Color::default(), false, Vec::new()));
    }
    for d in SHOW_DEFS {
        // (in front of the icons: only for what moves with the page)
        if (d.key == "an.after_fade" && a.timing.song) || (d.key == "an.front" && a.attach != Attach::Page) {
            continue;
        }
        let v = match d.key {
            "an.attach" => attach_index(a.attach),
            "an.front" => b(a.front),
            "an.hide_wave" => b(a.hide_wave),
            "an.prewarm" => b(a.prewarm),
            _ => b(a.start_after_fade),
        };
        out.push(row(d, v, Color::default(), false, Vec::new()));
    }
    let pick = a.pulse.and_then(|p| REACT_BANDS.iter().position(|b| *b == Some(p.0))).unwrap_or(0);
    for d in REACT_DEFS {
        let v = match d.key {
            "an.react" => pick as f32,
            "an.react.size" => a.pulse.map_or(0.0, |p| p.1),
            _ => a.pulse.map_or(0.0, |p| p.2),
        };
        if d.key != "an.react" && pick == 0 {
            continue;
        }
        out.push(row(d, v, Color::default(), false, Vec::new()));
    }
    out.extend(timing_rows(&a.timing, true, a.is_video()));
    out
}

fn bars_rows(bars: &Bars) -> Vec<StudioField> {
    let mut out: Vec<StudioField> = BAR_DEFS
        .iter()
        .map(|d| {
            let (name, i) = split_key(d.key);
            let v = match d.key {
                "ba.count" => bars.count as f32,
                "ba.gap" => bars.gap,
                "ba.alpha" => bars.alpha,
                "ba.mirror" => b(bars.mirror),
                "ba.attach" => attach_index(bars.attach),
                "ba.front" => b(bars.front),
                "ba.hide_wave" => b(bars.hide_wave),
                _ if name == "ba.area" => bars.area[i.min(3)],
                _ => 0.0,
            };
            let sw = if d.key == "ba.color" { swatch_of(bars.color) } else { Color::default() };
            row(d, v, sw, false, Vec::new())
        })
        .filter(|r| r.key != "ba.front" || bars.attach == Attach::Page)
        .collect();
    out.extend(timing_rows(&bars.timing, false, false));
    out
}

fn attach_index(a: Attach) -> f32 {
    match a {
        Attach::Page => 0.0,
        Attach::Background => 1.0,
        Attach::BehindImage => 2.0,
    }
}

fn attach_of(v: f32) -> Attach {
    match v.round() as i32 {
        1 => Attach::Background,
        2 => Attach::BehindImage,
        _ => Attach::Page,
    }
}

/// Shows an animation or music bars in the inspector when one is picked. True when it did.
pub(super) fn inspect(app: &AppWindow) -> bool {
    let s = app.global::<Studio>();
    if let Some(a) = selected_anim(app) {
        let (ti, ki) = sel(&a);
        let was = baseline(a.id).as_ref().and_then(Anim::read);
        // (the same point of the same path: the rows stay; another point: they're rebuilt)
        let base = was.filter(|w| w.tracks.get(ti).is_some_and(|t| t.keys.len() > ki)).map(|w| {
            let keep = SEL.with(|s| s.get());
            let rows = anim_rows(&w);
            SEL.with(|s| s.set(keep));
            rows
        });
        let key = format!("anim:{}:{ti}:{ki}:{}:{}:{}:{}:{}:{}", a.id, a.tracks.len(), a.tracks[ti].keys.len(), a.tile, a.timing.song, a.timing.to.is_some(), a.tracks[ti].copies > 1);
        let key = format!("{key}:{}", a.pulse.is_some());
        show_rows(app, key, anim_rows(&a), base);
        s.set_inspector_title(anim_title(&a).into());
        let what = if a.is_video() {
            let info = creator::plugin_file(&a.image).and_then(|f| vta_core::vtv::Reader::open(&f)).map(|r| r.info);
            match info {
                Some(i) => format!("Video: {} ({}x{}, {} frames at {} a second, {:.1} s).", a.image, i.w, i.h, i.count, effects::fmt_num(i.fps), i.seconds()),
                None => format!("Video: {}.", a.image),
            }
        } else if a.stream {
            format!("Video frames: {} and the {} after it.", a.image, a.frames.saturating_sub(1))
        } else if a.frames > 1 {
            format!("Frames: {} and the {} after it.", a.image, a.frames - 1)
        } else {
            format!("Picture: {}.", a.image)
        };
        s.set_inspector_note(format!("{what}{}", memory_note(a.id)).into());
        let k = a.tracks[ti].keys[ki];
        show_box(app, [k.x - k.w * 0.5, k.y - k.h * 0.5, k.w, k.h]);
        s.set_area_hint(
            if a.tile {
                "Drag the round handle to shift the tiles, the square one to change their size."
            } else {
                "The box is the point picked on the right: drag the round handle to move it, the square one to resize it."
            }
            .into(),
        );
        s.set_picture_label(if a.is_video() || a.stream { "Change video" } else if a.frames > 1 { "Change frames" } else { "Change picture" }.into());
        return true;
    }
    if let Some(bars) = selected_bars(app) {
        let base = baseline(bars.id).as_ref().and_then(Bars::read).map(|w| bars_rows(&w));
        show_rows(app, format!("bars:{}:{}:{}", bars.id, bars.timing.song, bars.timing.to.is_some()), bars_rows(&bars), base);
        s.set_inspector_title("Music bars".into());
        s.set_inspector_note(format!("Each bar is the picture {}, stretched to the music.{}", bars.image, memory_note(bars.id)).into());
        show_box(app, bars.area);
        s.set_area_hint("Drag the round handle to move the bars, the square one to resize them.".into());
        s.set_picture_label("Change picture".into());
        return true;
    }
    false
}

fn show_box(app: &AppWindow, r: [f32; 4]) {
    let s = app.global::<Studio>();
    s.set_show_area(true);
    s.set_area_x(r[0]);
    s.set_area_y(r[1]);
    s.set_area_w(r[2]);
    s.set_area_h(r[3]);
}

// ------------------------------------------------------------------ changing them

fn edit_anim(app: &AppWindow, a: &Anim) {
    let mut a = a.clone();
    let old = a.id;
    a.id = own_effect(app, a.id);
    if a.id != old {
        let (_, t, k) = SEL.with(|s| s.get());
        set_sel(a.id, t, k);
    }
    creator::edit_plugin(app, |p, _| {
        if let Some(n) = effects::effect_mut(p, a.id) {
            a.write(n);
        }
    });
}

fn edit_bars(app: &AppWindow, bars: &Bars) {
    let mut bars = bars.clone();
    bars.id = own_effect(app, bars.id);
    creator::edit_plugin(app, |p, _| {
        if let Some(n) = effects::effect_mut(p, bars.id) {
            bars.write(n);
        }
    });
}

/// One inspector value changed for an animation, music bars or a timing (`an.` / `ba.` / `t.`).
/// True when it was one of theirs.
pub(super) fn set_field(app: &AppWindow, key: &str, v: f32) -> bool {
    if key == "t.retime" {
        if let Some(a) = selected_anim(app) {
            super::video::retime(app, a.id);
        }
        return true;
    }
    if key == "t.layers" {
        if let Some(a) = selected_anim(app) {
            super::video::rebuild_video(app, a.id);
        }
        return true;
    }
    if key == "an.motion" {
        set_motion_of(app);
        open_add(app);
        pick_kind(app, "anim-motion");
        return true;
    }
    if key.starts_with("t.") {
        set_timing(app, key, v);
        refresh_layers(app);
        return true;
    }
    if key.starts_with("ba.") {
        let Some(mut bars) = selected_bars(app) else { return true };
        let (name, i) = split_key(key);
        let on = v > 0.5;
        match key {
            "ba.count" => bars.count = v.round().clamp(1.0, anim::SPRITES as f32) as u32,
            "ba.gap" => bars.gap = v.clamp(0.0, 0.9),
            "ba.alpha" => bars.alpha = v.clamp(0.0, 1.0),
            "ba.mirror" => bars.mirror = on,
            "ba.attach" => bars.attach = attach_of(v),
            "ba.front" => bars.front = on,
            "ba.hide_wave" => bars.hide_wave = on,
            _ if name == "ba.color" => bars.color[i.min(2)] = v.clamp(0.0, 1.0),
            _ if name == "ba.area" => {
                bars.area[i.min(3)] = v;
                bars.area[2] = bars.area[2].clamp(1.0, 4000.0);
                bars.area[3] = bars.area[3].clamp(1.0, 2000.0);
            }
            _ => return true,
        }
        edit_bars(app, &bars);
        refresh_layers(app);
        return true;
    }
    if !key.starts_with("an.") {
        return false;
    }
    let Some(mut a) = selected_anim(app) else { return true };
    let (ti, ki) = sel(&a);
    let on = v > 0.5;
    let (name, i) = split_key(key);
    match key {
        "an.key" => {
            set_sel(a.id, ti, (v.round().max(0.0) as usize).min(a.tracks[ti].keys.len() - 1));
            refresh_inspector(app);
            return true;
        }
        "an.track" => {
            set_sel(a.id, (v.round().max(0.0) as usize).min(a.tracks.len() - 1), 0);
            refresh_inspector(app);
            return true;
        }
        "an.addkey" => {
            let tr = &mut a.tracks[ti];
            let k = tr.keys[ki];
            let next = tr.keys.get(ki + 1).copied();
            // halfway to the next point, or 2 s on from the last
            let new = match next {
                Some(n) => Key { t: (k.t + n.t) * 0.5, x: (k.x + n.x) * 0.5, y: (k.y + n.y) * 0.5, ..k },
                None => Key { t: k.t + 2.0, x: (k.x + 120.0).min(900.0), ..k },
            };
            tr.keys.insert(ki + 1, new);
            set_sel(a.id, ti, ki + 1);
        }
        "an.delkey" => {
            let tr = &mut a.tracks[ti];
            if tr.keys.len() > 1 {
                tr.keys.remove(ki);
                if ki == 0 {
                    tr.keys[0].t = 0.0;
                }
                set_sel(a.id, ti, ki.saturating_sub(1));
            }
        }
        "an.addtrack" => {
            if a.tracks.len() < anim::TRACKS {
                let mut t = a.tracks[ti].clone();
                for k in &mut t.keys {
                    k.y = (k.y + 60.0).min(520.0);
                }
                a.tracks.push(t);
                set_sel(a.id, a.tracks.len() - 1, 0);
            }
        }
        "an.deltrack" => {
            if a.tracks.len() > 1 {
                a.tracks.remove(ti);
                set_sel(a.id, ti.saturating_sub(1), 0);
            }
        }
        "an.k.t" => {
            let tr = &mut a.tracks[ti];
            let lo = if ki > 0 { tr.keys[ki - 1].t } else { 0.0 };
            let hi = tr.keys.get(ki + 1).map_or(3600.0, |n| n.t);
            tr.keys[ki].t = v.clamp(lo, hi);
        }
        "an.k.x" => a.tracks[ti].keys[ki].x = v,
        "an.k.y" => a.tracks[ti].keys[ki].y = v,
        "an.k.w" => a.tracks[ti].keys[ki].w = v.clamp(0.0, 2048.0),
        "an.k.h" => a.tracks[ti].keys[ki].h = v.clamp(0.0, 2048.0),
        "an.k.rot" => a.tracks[ti].keys[ki].rot = v,
        "an.k.alpha" => a.tracks[ti].keys[ki].alpha = v.clamp(0.0, 1.0),
        "an.k.ease" => a.tracks[ti].keys[ki].ease = Ease::from_index(v.round().max(0.0) as usize),
        _ if name == "an.k.color" => a.tracks[ti].keys[ki].color[i.min(2)] = v.clamp(0.0, 1.0),
        "an.loop" => {
            a.tracks[ti].looping = match v.round() as i32 {
                1 => Loop::PingPong,
                2 => Loop::Once,
                _ => Loop::Repeat,
            }
        }
        "an.copies" => {
            let others: u32 = a.tracks.iter().enumerate().filter(|(j, _)| *j != ti).map(|(_, t)| t.copies).sum();
            a.tracks[ti].copies = (v.round() as u32).clamp(1, anim::COPIES.min(anim::SPRITES.saturating_sub(others)).max(1));
            if a.tracks[ti].copies > 1 && a.tracks[ti].offset == 0.0 {
                a.tracks[ti].offset = (a.cycle() / a.tracks[ti].copies as f32).max(0.5);
            }
        }
        "an.offset" => a.tracks[ti].offset = v.clamp(0.0, 600.0),
        "an.tile" => {
            a.tile = on;
            if on {
                // one path, one point: a tile big enough for the 32 pictures
                a.tracks.truncate(1);
                let k = &mut a.tracks[0].keys[0];
                while !anim::tile_fits(k.w, k.h) {
                    k.w = (k.w * 1.25).max(8.0);
                    k.h = (k.h * 1.25).max(8.0);
                }
                set_sel(a.id, 0, 0);
            }
        }
        _ if name == "an.scroll" => a.scroll[i.min(1)] = v.clamp(-2000.0, 2000.0),
        "an.fps" => a.fps = v.clamp(0.1, 60.0),
        "an.pingpong" => a.frame_pingpong = on,
        "an.attach" => a.attach = attach_of(v),
        "an.front" => a.front = on,
        "an.hide_wave" => a.hide_wave = on,
        "an.prewarm" => a.prewarm = on,
        "an.after_fade" => a.start_after_fade = on,
        "an.react" => {
            let (size, alpha) = a.pulse.map_or((0.3, 0.0), |p| (p.1, p.2));
            a.pulse = REACT_BANDS.get(v.round().max(0.0) as usize).copied().flatten().map(|b| (b, size, alpha));
        }
        "an.react.size" => a.pulse = a.pulse.map(|p| (p.0, v.clamp(0.0, 2.0), p.2)),
        "an.react.alpha" => a.pulse = a.pulse.map(|p| (p.0, p.1, v.clamp(0.0, 1.0))),
        _ => return true,
    }
    if a.tile {
        // (a tile too small for the screen's pictures isn't drawn by the plugin)
        let k = &mut a.tracks[0].keys[0];
        if !anim::tile_fits(k.w, k.h) && matches!(key, "an.k.w" | "an.k.h") {
            let (w, h) = (k.w, k.h);
            while !anim::tile_fits(k.w, k.h) {
                if key == "an.k.w" { k.h = (k.h * 1.1).max(8.0) } else { k.w = (k.w * 1.1).max(8.0) }
                if k.w > 2048.0 || k.h > 2048.0 {
                    (k.w, k.h) = (w.max(200.0), h.max(200.0));
                    break;
                }
            }
        }
    }
    edit_anim(app, &a);
    refresh_layers(app);
    true
}

/// A timing value for whatever is picked (particles, an animation, music bars).
fn set_timing(app: &AppWindow, key: &str, v: f32) {
    let looped = creator::theme_song_loop();
    let change = |t: &mut vta_core::anim::Timing, cycle: Option<&mut dyn FnMut(f32)>| match key {
        "t.song" => t.song = v > 0.5,
        "t.from" => t.from = v.clamp(0.0, 3600.0),
        "t.ends" => t.to = (v > 0.5).then(|| (t.from + 10.0).min(3600.0)),
        "t.to" => t.to = Some(v.clamp(t.from, 3600.0)),
        "t.now" => {
            if let Some(p) = creator::sim_song_secs() {
                t.from = (p * 20.0).round() / 20.0;
            } else {
                crate::show_toast(app, "Play the music in the preview first (the Music button), then press this where it should start.", false);
            }
        }
        "t.loopstart" => match looped {
            Some(l) => t.from = l.start as f32,
            None => crate::show_toast(app, "The theme has no music to loop yet.", false),
        },
        "t.fit" => {
            if let (Some(l), Some(f)) = (looped, cycle) {
                // (it stays in step with the music only on the music's clock)
                t.song = true;
                f(l.length() as f32);
            } else if looped.is_none() {
                crate::show_toast(app, "The theme has no music to fit it to yet.", false);
            }
        }
        _ => {}
    };
    if let Some(mut e) = selected_emitter(app) {
        change(&mut e.timing, None);
        edit_emitter(app, &e);
    } else if let Some(mut a) = selected_anim(app) {
        let mut fit = a.clone();
        let mut fitted = false;
        {
            let mut f = |len: f32| {
                fit_to(&mut fit, len, app);
                fitted = true;
            };
            change(&mut a.timing, Some(&mut f));
        }
        if fitted {
            fit.timing = a.timing;
            a = fit;
        }
        edit_anim(app, &a);
    } else if let Some(mut bars) = selected_bars(app) {
        change(&mut bars.timing, None);
        edit_bars(app, &bars);
    }
}

/// Speeds `a` up or slows it down so a whole number of its cycles last `len` seconds (the
/// music's loop): its paths' times, and its frames' speed.
fn fit_to(a: &mut Anim, len: f32, app: &AppWindow) {
    if len <= 0.0 {
        return;
    }
    if a.is_video() {
        crate::show_toast(app, "A video follows the music when it's made with Follow the music on: import it again with that on.", false);
        return;
    }
    let path = a.cycle();
    if path > 0.0 {
        let n = (len / path).round().max(1.0);
        let s = len / n / path;
        for t in &mut a.tracks {
            for k in &mut t.keys {
                k.t = (k.t * s * 1000.0).round() / 1000.0;
            }
            t.offset *= s;
        }
        // a tiling's scroll: a whole number of tiles in the loop
        if a.tile {
            fit_scroll(a, len);
        }
    } else if a.tile {
        fit_scroll(a, len);
    }
    let frames = a.frame_cycle();
    if frames > 0.0 {
        let n = (len / frames).round().max(1.0);
        a.fps = (a.fps * frames * n / len).clamp(0.1, 60.0);
    }
}

pub(super) fn fit_scroll(a: &mut Anim, len: f32) {
    let Some(k) = a.tracks.first().and_then(|t| t.keys.first()).copied() else { return };
    for (i, size) in [(0, k.w), (1, k.h)] {
        let sp = a.scroll[i];
        if sp.abs() < 0.01 || size < 8.0 {
            continue;
        }
        let tiles = (sp.abs() * len / size).round().max(1.0);
        a.scroll[i] = sp.signum() * tiles * size / len;
    }
}

/// The handles on the preview: the picked point (or the bars) moved by (dx, dy). True when an
/// animation or bars are picked.
pub(super) fn move_box(app: &AppWindow, dx: f32, dy: f32) -> bool {
    if let Some(mut a) = selected_anim(app) {
        let (ti, ki) = sel(&a);
        let k = &mut a.tracks[ti].keys[ki];
        k.x = (k.x + dx).round();
        k.y = (k.y + dy).round();
        edit_anim(app, &a);
        refresh_inspector(app);
        return true;
    }
    if let Some(mut bars) = selected_bars(app) {
        bars.area[0] = (bars.area[0] + dx).round();
        bars.area[1] = (bars.area[1] + dy).round();
        edit_bars(app, &bars);
        refresh_inspector(app);
        return true;
    }
    false
}

/// The square handle: the picked point's size (its top-left stays), or the bars' area.
pub(super) fn resize_box(app: &AppWindow, dw: f32, dh: f32) -> bool {
    if let Some(mut a) = selected_anim(app) {
        let (ti, ki) = sel(&a);
        let tile = a.tile;
        let k = &mut a.tracks[ti].keys[ki];
        let (w, h) = ((k.w + dw).round().max(1.0), (k.h + dh).round().max(1.0));
        if tile && !anim::tile_fits(w, h) {
            return true;
        }
        k.x += (w - k.w) * 0.5;
        k.y += (h - k.h) * 0.5;
        (k.w, k.h) = (w.min(2048.0), h.min(2048.0));
        edit_anim(app, &a);
        refresh_inspector(app);
        return true;
    }
    if let Some(mut bars) = selected_bars(app) {
        bars.area[2] = (bars.area[2] + dw).round().clamp(1.0, 4000.0);
        bars.area[3] = (bars.area[3] + dh).round().clamp(1.0, 2000.0);
        edit_bars(app, &bars);
        refresh_inspector(app);
        return true;
    }
    false
}

// ------------------------------------------------------------------ pictures

/// A file name made from `src`'s name: lower case, letters and digits, at most 20 long.
fn stem_of(src: &Path, fallback: &str) -> String {
    let stem: String = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(20)
        .collect();
    if stem.trim_matches('_').is_empty() { fallback.to_string() } else { stem }
}

/// A picture ready for the plugin: made to fit `max_w` x `max_h` (never enlarged), saved as the
/// plugin loads it best (over 96 x 96: an 8-bit PNG, width a multiple of 16; smaller: as it is,
/// under 64 KB). Returns the file made (in the Studio's own folder) and its size.
pub(super) fn plugin_picture(img: image::DynamicImage, max_w: u32, max_h: u32, file: &str) -> Result<(PathBuf, u32, u32), String> {
    let img = if img.width() > max_w || img.height() > max_h { img.resize(max_w, max_h, image::imageops::FilterType::Lanczos3) } else { img };
    let dir = std::env::temp_dir().join("vta_studio");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join(file);
    let (w, h) = (img.width().max(1), img.height().max(1));
    if w * h > 96 * 96 {
        let w16 = (w / 16 * 16).max(16);
        let rgba = image::imageops::resize(&img.to_rgba8(), w16, h, image::imageops::FilterType::Lanczos3);
        let f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        vta_core::build::write_palette_png(std::io::BufWriter::new(f), &rgba)?;
        Ok((out, w16, h))
    } else {
        img.to_rgba8().save(&out).map_err(|e| e.to_string())?;
        Ok((out, w, h))
    }
}

/// Puts a made picture in the theme under `want` (or a free name like it): its name there.
fn add_file(app: &AppWindow, want: &str, made: &Path) -> String {
    let name = theme_picture_name(want, made);
    if creator::plugin_file(&name).is_none() {
        creator::edit_plugin(app, |_, files| {
            files.insert(name.clone(), made.to_string_lossy().into_owned());
        });
    }
    name
}

/// Frames for an animation: `srcs` (at most 24) made the same size, under names that count up
/// (`<stem>_00.png`, `<stem>_01.png`...) the theme doesn't use yet. The first frame's name.
fn add_frames(app: &AppWindow, srcs: &[PathBuf], max: u32) -> Result<(String, u32, u32, u32), String> {
    let srcs = &srcs[..srcs.len().min(anim::FRAMES as usize)];
    let first = image::open(&srcs[0]).map_err(|e| e.to_string())?;
    let (w0, h0) = (first.width(), first.height());
    let base = stem_of(&srcs[0], "frame");
    let base = base.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_').to_string();
    let base = if base.is_empty() { "frame".to_string() } else { base };
    // a stem none of whose frames the theme has yet
    let stem = (1..)
        .map(|k| if k == 1 { format!("an_{base}") } else { format!("an_{base}{k}") })
        .find(|s| (0..srcs.len() as u32).all(|f| creator::plugin_file(&format!("{s}_{f:02}.png")).is_none()))
        .unwrap();
    let mut size = (0, 0);
    let mut files = Vec::new();
    for (f, src) in srcs.iter().enumerate() {
        let img = if f == 0 { first.clone() } else { image::open(src).map_err(|e| e.to_string())? };
        // (every frame the first one's size)
        let img = if (img.width(), img.height()) != (w0, h0) { img.resize_exact(w0, h0, image::imageops::FilterType::Lanczos3) } else { img };
        // (frames are always 8-bit pictures of their own)
        let img = if img.width() * img.height() <= 96 * 96 { img.resize(97, 97, image::imageops::FilterType::Lanczos3) } else { img };
        let name = format!("{stem}_{f:02}.png");
        let (out, w, h) = plugin_picture(img, max, max, &name)?;
        size = (w, h);
        files.push((name, out));
    }
    creator::edit_plugin(app, |_, map| {
        for (n, p) in &files {
            map.insert(n.clone(), p.to_string_lossy().into_owned());
        }
    });
    Ok((format!("{stem}_00.png"), files.len() as u32, size.0, size.1))
}

fn pick_images(title: &str) -> Vec<PathBuf> {
    if let Some(v) = dev_picked() {
        return v;
    }
    let mut v = rfd::FileDialog::new()
        .set_title(title)
        .add_filter("Images", &crate::platform::any_case(&["png", "jpg", "jpeg", "gif", "webp", "bmp"]))
        .pick_files()
        .unwrap_or_default();
    v.sort();
    v
}

fn pick_one(title: &str) -> Option<String> {
    match dev_picked() {
        Some(v) => v.first().map(|p| p.to_string_lossy().into_owned()),
        None => creator::pick_image(title),
    }
}

/// "Change picture" for an animation or music bars. True when one is picked.
pub(super) fn change_picture(app: &AppWindow) -> bool {
    if let Some(mut a) = selected_anim(app) {
        if a.is_video() || a.stream {
            super::video::import(app, Some(a.id));
            return true;
        }
        if a.frames > 1 {
            let srcs = pick_images("Choose the frames (in order)");
            if srcs.is_empty() {
                return true;
            }
            match add_frames(app, &srcs, 512) {
                Ok((first, n, ..)) => recorded(app, "Change the frames".into(), None, || {
                    a.image = first;
                    a.frames = n;
                    edit_anim(app, &a);
                }),
                Err(e) => crate::show_toast(app, &format!("Couldn't use those pictures: {e}"), true),
            }
            refresh_inspector(app);
            return true;
        }
        let Some(src) = pick_one("Choose the picture") else { return true };
        let max = if anim_title(&a) == "Full-screen picture" { (960, 544) } else { (512, 512) };
        let made = image::open(&src).map_err(|e| e.to_string()).and_then(|img| plugin_picture(img, max.0, max.1, &format!("an_{}.png", stem_of(Path::new(&src), "picture"))));
        match made {
            Ok((out, ..)) => recorded(app, "Change the picture".into(), None, || {
                a.image = add_file(app, &format!("an_{}.png", stem_of(Path::new(&src), "picture")), &out);
                edit_anim(app, &a);
            }),
            Err(e) => crate::show_toast(app, &format!("Couldn't use that picture: {e}"), true),
        }
        refresh_inspector(app);
        return true;
    }
    if let Some(mut bars) = selected_bars(app) {
        let Some(src) = pick_one("Choose the bars' picture") else { return true };
        let made = image::open(&src).map_err(|e| e.to_string()).and_then(|img| plugin_picture(img, 64, 64, &format!("vz_{}.png", stem_of(Path::new(&src), "bar"))));
        match made {
            Ok((out, ..)) => recorded(app, "Change the picture".into(), None, || {
                bars.image = add_file(app, &format!("vz_{}.png", stem_of(Path::new(&src), "bar")), &out);
                edit_bars(app, &bars);
            }),
            Err(e) => crate::show_toast(app, &format!("Couldn't use that picture: {e}"), true),
        }
        refresh_inspector(app);
        return true;
    }
    false
}

// ------------------------------------------------------------------ adding them

/// The Add picker's options for animations and music bars.
pub(super) fn add_options(kind: &str) -> Vec<StudioExample> {
    let o = |key: &str, name: &str, about: &str, look: Look| option(key.into(), name.into(), about.into(), thumb(look));
    match kind {
        "anim" => {
            let mut out = super::my_options("anim");
            out.extend(motion_options());
            out.extend([
            o("move", "Your own path", "A picture that moves along a path you set point by point: across, up and down, turning, fading.", Look::Move),
            o("tiles", "Scrolling tiles", "A picture repeated over the whole screen, drifting along.", Look::Tiles),
            o("frames", "Frame animation", "Pictures shown one after another, like a flip book (up to 24).", Look::Frames),
            o("backdrop", "Full-screen picture", "A picture behind the page picture, in the wave's place.", Look::Backdrop),
            o("video", "Video", "A video clip, turned into one the Vita can play behind the page.", Look::Video),
            o("rebuild", "Rebuild a video from layers", "Pulls a still background, moving parts and their paths out of a video, so it plays sharp and light.", Look::Layers),
            ]);
            out
        }
        "anim-pic" => {
            let mut out = vec![o("file", "Your own picture", "A picture from your computer (PNG with see-through parts works best).", Look::Move)];
            out.extend(motions::SAMPLES.iter().filter_map(|s| {
                let img = motions::sample_picture(s.key)?;
                Some(option(format!("sample:{}", s.key), s.name.into(), "A sample picture".into(), on_card(&img)))
            }));
            out
        }
        "anim-motion" => motion_options(),
        "bars" => vec![
            o("bars", "Standing bars", "Bars along the bottom, rising with the music.", Look::Bars(false)),
            o("mirror", "Mirrored bars", "Bars growing up and down from a line across the middle.", Look::Bars(true)),
            o("thin", "Thin bars at the top", "A light row of thin bars above the icons.", Look::Thin),
        ],
        _ => Vec::new(),
    }
}

/// The music-bar option `key` as it would be added (its picture beside it).
pub(super) fn option_effect(kind: &str, key: &str) -> Option<(XmlNode, Option<PathBuf>)> {
    match kind {
        // a motion, shown with its sample picture
        "anim" => {
            let m = key.strip_prefix("motion:").and_then(motions::motion)?;
            let (file, w, h) = sample_file(m.sample)?;
            let (w, h) = motions::fit(m, w as f32, h as f32);
            return Some((anim::anim_node(&(m.build)(&format!("an_{}.png", m.sample), w, h)), Some(file)));
        }
        // the motion picked, with this sample picture
        "anim-pic" => {
            let m = MOTION.with(|c| c.get()).and_then(motions::motion)?;
            let s = key.strip_prefix("sample:")?;
            let (file, w, h) = sample_file(s)?;
            let (w, h) = motions::fit(m, w as f32, h as f32);
            return Some((anim::anim_node(&(m.build)(&format!("an_{s}.png"), w, h)), Some(file)));
        }
        // the picked animation with this motion
        "anim-motion" => {
            let m = key.strip_prefix("motion:").and_then(motions::motion)?;
            let a = MOTION_OF.with(|c| c.get()).and_then(|id| creator::plugin(|p| effects::effect(p, id).and_then(Anim::read)))?;
            let file = creator::plugin_file(&a.image)?;
            return Some((anim::anim_node(&motions::apply(m, &a)), Some(file)));
        }
        "bars" => {}
        _ => return None,
    }
    let pic = bar_picture().ok()?;
    let mut b = Bars { image: "vz_bar.png".into(), count: 24, area: [100.0, 330.0, 760.0, 190.0], gap: 0.3, alpha: 0.85, ..Bars::default() };
    match key {
        "mirror" => (b.count, b.area, b.gap, b.mirror, b.alpha) = (32, [60.0, 150.0, 840.0, 220.0], 0.45, true, 0.7),
        "thin" => (b.count, b.area, b.gap, b.alpha) = (32, [80.0, 40.0, 800.0, 90.0], 0.6, 0.6),
        _ => {}
    }
    let mut node = anim::bars_node(&b);
    if ST.with(|st| st.borrow().use_colours) {
        if let Some(c) = page_palette().into_iter().max_by(|x, y| chroma(*x).total_cmp(&chroma(*y))) {
            b.color = c;
            node = anim::bars_node(&b);
        }
    }
    Some((node, Some(pic)))
}

/// The bars' picture: white, a little softer at its top.
fn bar_picture() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("vta_studio");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join("vz_bar.png");
    if !out.is_file() {
        let img = image::RgbaImage::from_fn(16, 64, |x, y| {
            let edge = (x.min(15 - x) as f32 / 2.0).min(1.0);
            let top = (y as f32 / 6.0).min(1.0);
            image::Rgba([255, 255, 255, (255.0 * edge * (0.55 + 0.45 * top)) as u8])
        });
        img.save(&out).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Adds the option picked in the Add picker (animations ask for their pictures first).
pub(super) fn add_option(app: &AppWindow, kind: &str, key: &str) {
    let page = page_no(ST.with(|s| s.borrow().page));
    if kind == "anim" {
        if let Some(m) = key.strip_prefix("motion:").and_then(motions::motion) {
            // then its picture
            MOTION.with(|c| c.set(Some(m.key)));
            app.global::<Studio>().set_adding(true);
            return pick_kind(app, "anim-pic");
        }
    }
    if kind == "anim-motion" {
        let (Some(m), Some(a)) = (key.strip_prefix("motion:").and_then(motions::motion), selected_anim(app)) else { return };
        return edit_anim(app, &motions::apply(m, &a));
    }
    if kind == "anim-pic" {
        let Some(m) = MOTION.with(|c| c.get()).and_then(motions::motion) else { return };
        let made = if let Some(s) = key.strip_prefix("sample:") {
            sample_file(s).map(|(f, w, h)| (f, format!("an_{s}.png"), w, h)).ok_or_else(|| "Couldn't make the sample picture.".to_string())
        } else {
            let Some(src) = pick_one("Choose the picture") else { return };
            let want = format!("an_{}.png", stem_of(Path::new(&src), "picture"));
            image::open(&src).map_err(|e| e.to_string()).and_then(|img| plugin_picture(img, 256, 256, &want)).map(|(f, w, h)| (f, want, w, h))
        };
        let (file, want, w, h) = match made {
            Ok(m) => m,
            Err(e) => return crate::show_toast(app, &format!("Couldn't use that picture: {e}"), true),
        };
        let name = add_file(app, &want, &file);
        let (w, h) = motions::fit(m, w as f32, h as f32);
        let a = (m.build)(&name, w, h);
        let added = creator::edit_plugin(app, |p, _| effects::add_effect(p, page, anim::anim_node(&a)));
        return after_add(app, added);
    }
    if kind == "bars" {
        let Some((node, Some(pic))) = option_effect("bars", key) else { return };
        let mut b = Bars::read(&node).unwrap_or_default();
        b.image = add_file(app, "vz_bar.png", &pic);
        let added = creator::edit_plugin(app, |p, _| effects::add_effect(p, page, anim::bars_node(&b)));
        return after_add(app, added);
    }
    let a = match key {
        "video" => return super::video::import(app, None),
        "rebuild" => return super::video::rebuild(app),
        "frames" => {
            let srcs = pick_images("Choose the frames (in order)");
            if srcs.is_empty() {
                return;
            }
            match add_frames(app, &srcs, 256) {
                Ok((first, n, w, h)) => {
                    let mut a = anim::new_anim(&first, 480.0, 300.0, w as f32, h as f32);
                    (a.frames, a.fps) = (n, 8.0);
                    a
                }
                Err(e) => return crate::show_toast(app, &format!("Couldn't use those pictures: {e}"), true),
            }
        }
        _ => {
            let Some(src) = pick_one(if key == "backdrop" { "Choose the full-screen picture" } else { "Choose the picture" }) else { return };
            let want = format!("an_{}.png", stem_of(Path::new(&src), "picture"));
            let max = match key {
                "backdrop" => (960, 544),
                "tiles" => (256, 256),
                _ => (256, 256),
            };
            let made = image::open(&src).map_err(|e| e.to_string()).and_then(|img| plugin_picture(img, max.0, max.1, &want));
            let (out, w, h) = match made {
                Ok(m) => m,
                Err(e) => return crate::show_toast(app, &format!("Couldn't use that picture: {e}"), true),
            };
            let name = add_file(app, &want, &out);
            let (w, h) = (w as f32, h as f32);
            match key {
                "backdrop" => {
                    let mut a = anim::new_anim(&name, 480.0, 272.0, 960.0, 544.0);
                    (a.attach, a.hide_wave) = (Attach::BehindImage, true);
                    a
                }
                "tiles" => {
                    let mut a = anim::new_anim(&name, 0.0, 0.0, w.max(96.0), h.max(96.0));
                    let k = &mut a.tracks[0].keys[0];
                    while !anim::tile_fits(k.w, k.h) {
                        k.w *= 1.2;
                        k.h *= 1.2;
                    }
                    (a.tile, a.scroll, a.attach) = (true, [30.0, 0.0], Attach::BehindImage);
                    a
                }
                _ => {
                    // across the page and back, gently
                    let (sw, sh) = if w.max(h) > 160.0 { (w * 160.0 / w.max(h), h * 160.0 / w.max(h)) } else { (w, h) };
                    let mut a = anim::new_anim(&name, 260.0, 280.0, sw, sh);
                    let k0 = a.tracks[0].keys[0];
                    a.tracks[0].keys[0].ease = Ease::InOut;
                    a.tracks[0].keys.push(Key { t: 6.0, x: 700.0, ..k0 });
                    a.tracks[0].looping = Loop::PingPong;
                    a
                }
            }
        }
    };
    let added = creator::edit_plugin(app, |p, _| effects::add_effect(p, page, anim::anim_node(&a)));
    after_add(app, added);
}

// ------------------------------------------------------------------ ready-made motions

thread_local! {
    /// The motion picked in Add, waiting for its picture.
    static MOTION: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// The animation "Give it a ready-made motion" is for.
    static MOTION_OF: Cell<Option<i32>> = const { Cell::new(None) };
}

/// The animation a ready-made motion is picked for (the one picked now).
pub(super) fn set_motion_of(app: &AppWindow) {
    MOTION_OF.with(|c| c.set(selected_anim(app).map(|a| a.id)));
}

/// The ready-made motions as Add options ("motion:<key>"), each drawn with its sample picture
/// along its path.
fn motion_options() -> Vec<StudioExample> {
    motions::MOTIONS
        .iter()
        .map(|m| option(format!("motion:{}", m.key), m.name.into(), m.about.into(), motion_thumb(m)))
        .collect()
}

/// Sample picture `key` made for the plugin (in the Studio's folder, made once): the file and its size.
fn sample_file(key: &str) -> Option<(PathBuf, u32, u32)> {
    let out = std::env::temp_dir().join("vta_studio").join(format!("an_{key}.png"));
    if let Ok((w, h)) = image::image_dimensions(&out) {
        return Some((out, w, h));
    }
    let img = motions::sample_picture(key)?;
    plugin_picture(image::DynamicImage::ImageRgba8(img), 256, 256, &format!("an_{key}.png")).ok()
}

/// A picture on a card: on the dark night blue, in the middle.
fn on_card(img: &image::RgbaImage) -> Image {
    let (w, h) = (192u32, 108u32);
    let mut card = card_back(w, h);
    let k = (92.0 / img.width().max(img.height()) as f32).min(1.0);
    let small = image::imageops::resize(img, (img.width() as f32 * k) as u32, (img.height() as f32 * k) as u32, image::imageops::FilterType::Triangle);
    image::imageops::overlay(&mut card, &small, ((w - small.width()) / 2) as i64, ((h - small.height()) / 2) as i64);
    super::rgba_image(&card)
}

fn card_back(w: u32, h: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(w, h, |_, y| {
        let f = y as f32 / h as f32;
        image::Rgba([(14.0 + 20.0 * f) as u8, (18.0 + 14.0 * f) as u8, (40.0 + 30.0 * f) as u8, 255])
    })
}

/// Motion `m`'s card: its sample picture at a few moments along its path, the latest brightest.
fn motion_thumb(m: &motions::Motion) -> Image {
    let (cw, ch) = (192u32, 108u32);
    let mut card = card_back(cw, ch);
    let Some(pic) = motions::sample_picture(m.sample) else { return super::rgba_image(&card) };
    let (pw, ph) = motions::fit(m, pic.width() as f32, pic.height() as f32);
    let a = (m.build)("x.png", pw, ph);
    let scale = cw as f32 / 960.0;
    let span = a.tracks.iter().flat_map(|t| t.keys.last()).map(|k| k.t).fold(0.0f32, f32::max).max(0.01);
    let n = if span > 0.05 && a.tracks.iter().any(|t| t.keys.iter().any(|k| (k.x, k.y) != (t.keys[0].x, t.keys[0].y))) { 5 } else { 1 };
    for tr in a.tracks.iter().take(1) {
        for i in 0..n {
            let t = if n == 1 { 0.0 } else { span * (0.1 + 0.8 * i as f32 / (n - 1) as f32) };
            let Some(k) = anim::track_at(tr, t, false) else { continue };
            let (w, h) = ((k.w * scale * 1.6).max(6.0) as u32, (k.h * scale * 1.6).max(6.0) as u32);
            let mut small = image::imageops::resize(&pic, w, h, image::imageops::FilterType::Triangle);
            let fade = if n == 1 { 1.0 } else { 0.25 + 0.75 * i as f32 / (n - 1) as f32 } * k.alpha.max(0.3);
            for p in small.pixels_mut() {
                p.0[3] = (p.0[3] as f32 * fade) as u8;
            }
            let (x, y) = (k.x * scale - w as f32 / 2.0, k.y * scale * 1.0 - h as f32 / 2.0);
            image::imageops::overlay(&mut card, &small, x as i64, y as i64);
        }
    }
    super::rgba_image(&card)
}

/// A new animation made elsewhere (a video, a rebuilt video's layers) put on the page.
pub(super) fn add_made(app: &AppWindow, list: Vec<XmlNode>) {
    let page = page_no(ST.with(|s| s.borrow().page));
    let mut last = Ok(0);
    for n in list {
        last = creator::edit_plugin(app, |p, _| effects::add_effect(p, page, n));
        if last.is_err() {
            break;
        }
    }
    after_add(app, last);
}

// ------------------------------------------------------------------ the picker's pictures

enum Look {
    Move,
    Tiles,
    Frames,
    Backdrop,
    Video,
    Layers,
    Bars(bool),
    Thin,
}

/// A small drawing for an Add option.
fn thumb(look: Look) -> Image {
    let (w, h) = (192u32, 108u32);
    let mut img = image::RgbaImage::from_fn(w, h, |_, y| {
        let f = y as f32 / h as f32;
        image::Rgba([(14.0 + 20.0 * f) as u8, (18.0 + 14.0 * f) as u8, (40.0 + 30.0 * f) as u8, 255])
    });
    let accent = image::Rgba([110, 180, 255, 255]);
    let soft = image::Rgba([110, 180, 255, 120]);
    let white = image::Rgba([235, 240, 255, 255]);
    let rect = |img: &mut image::RgbaImage, x: i32, y: i32, rw: i32, rh: i32, c: image::Rgba<u8>| {
        for yy in y.max(0)..(y + rh).min(h as i32) {
            for xx in x.max(0)..(x + rw).min(w as i32) {
                let d = img.get_pixel_mut(xx as u32, yy as u32);
                let a = c[3] as u32;
                for i in 0..3 {
                    d[i] = ((c[i] as u32 * a + d[i] as u32 * (255 - a)) / 255) as u8;
                }
            }
        }
    };
    match look {
        Look::Move => {
            for k in 0..8 {
                rect(&mut img, 34 + k * 15, 60 - (k as f32 * 0.7).sin().abs() as i32 * 20 - k * 2, 4, 4, soft);
            }
            rect(&mut img, 140, 30, 22, 22, accent);
        }
        Look::Tiles => {
            for r in 0..4 {
                for c in 0..7 {
                    if (r + c) % 2 == 0 {
                        rect(&mut img, c * 30 - 6, r * 30 - 4, 26, 26, soft);
                    }
                }
            }
        }
        Look::Frames => {
            for k in 0..4 {
                rect(&mut img, 22 + k * 40, 30, 34, 48, if k == 2 { accent } else { soft });
            }
        }
        Look::Backdrop => {
            rect(&mut img, 0, 60, w as i32, 48, image::Rgba([60, 40, 110, 255]));
            rect(&mut img, 130, 18, 24, 24, white);
        }
        Look::Video => {
            rect(&mut img, 40, 20, 112, 68, soft);
            // a play arrow pointing right, 28 x 32, its middle (a third of the way in) on the
            // screen's centre: each column shorter at both ends, coming to a point
            for k in 0..28 {
                let half = (16.0 * (1.0 - k as f32 / 28.0)).round() as i32;
                rect(&mut img, 87 + k, 54 - half, 1, 2 * half, white);
            }
        }
        Look::Layers => {
            for k in 0..3 {
                rect(&mut img, 40 + k * 18, 18 + k * 16, 90, 50, if k == 2 { accent } else { soft });
            }
        }
        Look::Bars(mirror) => {
            for k in 0..14 {
                let bh = 10 + ((k * 37) % 50) as i32;
                if mirror {
                    rect(&mut img, 16 + k as i32 * 12, 54 - bh / 2, 8, bh, accent);
                } else {
                    rect(&mut img, 16 + k as i32 * 12, 96 - bh, 8, bh, accent);
                }
            }
        }
        Look::Thin => {
            for k in 0..28 {
                let bh = 6 + ((k * 13) % 22) as i32;
                rect(&mut img, 12 + k as i32 * 6, 34 - bh, 3, bh, soft);
            }
        }
    }
    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(img.as_raw(), w, h))
}
