//! The studio inspector's plugin settings other than effects: the page's own (picture hidden,
//! scroll animation, custom wave), the theme-wide ones (default scroll animation, app pages,
//! motion depth, icon layout, music, screen shake) and the system icons. Rows are built here;
//! changes come back through `set` with the row's key (a colour as its parts, see
//! `colour_parts`).

use std::cell::Cell;

use slint::{Color, ModelRc, SharedString, VecModel};
use vta_core::custom_waves;
use vta_core::plugin_settings::{self as ps, WaveField, APP_PAGE_EFFECTS, SCROLL_EFFECTS, SYSTEM_ICONS, WAVE_FIELDS};
use vta_core::theme::PluginData;
use vta_core::vita_wave::WaveValues;

use crate::creator_view as creator;
use crate::{AppWindow, StudioField};

const SCROLL_NAMES: [&str; 15] = [
    "Stay put", "Stairs", "Cascade", "Wave", "Chomp", "Vortex", "Scatter", "Cube out", "Cube in", "Hinge", "Card", "Blinds", "Spin",
    "Shrink", "Fade",
];
const STRENGTHS: [&str; 4] = ["Subtle", "Normal", "Strong", "Max"];
const STRENGTH_KEYS: [&str; 4] = ["subtle", "normal", "strong", "max"];
const DEPTH: [&str; 4] = ["Off", "Float", "Turn", "Both"];
const DEPTH_KEYS: [&str; 4] = ["off", "float", "turn", "both"];
const LAYOUTS: [&str; 4] = ["Grid (stock)", "Book", "Sphere", "Inside a sphere"];
const LAYOUT_KEYS: [&str; 4] = ["grid", "book", "sphere", "sphereInside"];
const BAND_NAMES: [&str; 7] = ["Off", "Whole music", "Bass", "Mids", "Treble", "Beat", "Peaks"];
/// (attribute, label, amount range, has a colour): the plugin's `MusicUI` settings.
const MUSIC_UI: [(&str, &str, (f32, f32, f32), bool); 3] = [
    ("iconPulse", "Icons pulse", (-0.3, 0.3, 0.01), false),
    ("iconTint", "Icons tint", (0.0, 1.0, 0.01), true),
    ("statusTint", "Status bar tint", (0.0, 1.0, 0.01), true),
];

/// A `MusicUI` setting as (band, amount, r, g, b) with the plugin's defaults filled in.
fn music_value(p: &PluginData, key: &str) -> Option<(String, [f32; 4])> {
    let (band, nums) = ps::music_ui(p, key)?;
    let mut v = [0.0, 1.0, 1.0, 1.0];
    for (d, n) in v.iter_mut().zip(nums) {
        *d = n;
    }
    Some((band, v))
}

/// (label, slider range, step, unit) of each studio wave value (`WAVE_FIELDS` order).
const WAVE_LABELS: [(&str, f32, f32, f32, &str); 19] = [
    ("Wave colour", 0.0, 1.0, 0.01, ""),
    ("Glow facing you", 0.0, 1.0, 0.01, ""),
    ("Edge glow", 0.0, 1.0, 0.01, ""),
    ("Far away (fog)", 0.0, 1.0, 0.01, ""),
    ("Light in the fog", 0.0, 1.0, 0.01, ""),
    ("Sky top", 0.0, 1.0, 0.01, ""),
    ("Sky at the horizon", 0.0, 1.0, 0.01, ""),
    ("Ambient light", 0.0, 1.0, 0.01, ""),
    ("Light colour", 0.0, 1.0, 0.01, ""),
    ("Speed", 0.0, 0.1, 0.0005, ""), // the firmware's own limit
    ("Wave height", 0.0, 1.5, 0.01, ""),
    ("Ripple size", 0.05, 2.0, 0.01, ""),
    ("Ripple direction", 0.0, 360.0, 1.0, "°"),
    ("Height on screen", -1.0, 1.0, 0.01, ""),
    ("Size", 1.0, 8.0, 0.01, ""),
    ("Facing glow spread", 0.0, 2.0, 0.005, ""),
    ("Edge glow spread", 0.0, 10.0, 0.01, ""),
    ("Fog starts at", -2.0, 20.0, 0.05, ""),
    ("Fog depth", 0.1, 50.0, 0.1, ""),
];

const PAGE: &str = "PICTURE AND SCROLL";
const THEME: &str = "ANIMATION AND LAYOUT";
const MUSIC: &str = "MUSIC";
const SHAKE: &str = "SCREEN SHAKE";
/// A new screen shake: on the music's peaks, half sensitivity (the plugin's default amount).
const SHAKE_DEFAULT: f32 = 0.5;
const ICONS: &str = "SYSTEM ICONS";
const RESET: &str = "START AGAIN";
const PRESETS: &str = "PAGE PRESETS";
const PICK: &str = "WAVE";
const COLOURS: &str = "COLOURS";
const MOTION: &str = "MOTION";

/// The rows of one inspector (`hint` after a row puts a line under it saying what it does).
#[derive(Default)]
struct Rows {
    out: Vec<StudioField>,
    group: String,
}

impl Rows {
    /// A line under the row just added, saying what it does.
    fn hint(&mut self, text: &str) {
        if let Some(f) = self.out.last_mut() {
            f.hint = text.into();
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, key: String, label: &str, group: &str, kind: i32, value: f32, range: (f32, f32, f32), unit: &str, options: &[&str], swatch: Color) {
        let first = self.group != group;
        self.group = group.to_string();
        self.out.push(StudioField {
            key: key.into(),
            label: label.into(),
            group: group.into(),
            first,
            last: false,
            kind,
            value,
            minimum: range.0,
            maximum: range.1,
            step: range.2,
            unit: unit.into(),
            options: ModelRc::new(VecModel::from(options.iter().map(|o| SharedString::from(*o)).collect::<Vec<_>>())),
            swatch,
            thumb: Default::default(),
            hint: Default::default(),
            changed: false,
            folds: false,
            open: true,
        });
    }
    fn switch(&mut self, key: &str, label: &str, group: &str, on: bool) {
        self.push(key.into(), label, group, 1, if on { 1.0 } else { 0.0 }, (0.0, 1.0, 1.0), "", &[], Color::default());
    }
    fn choice(&mut self, key: &str, label: &str, group: &str, options: &[&str], at: usize) {
        self.push(key.into(), label, group, 2, at as f32, (0.0, 1.0, 1.0), "", options, Color::default());
    }
    fn button(&mut self, key: &str, label: &str, group: &str) {
        self.push(key.into(), label, group, 4, 0.0, (0.0, 1.0, 1.0), "", &[], Color::default());
    }
    /// An icon card (as the creator's System Icons tab shows them): `tag` names the icon.
    fn icon_card(&mut self, tag: &str, label: &str, group: &str, custom: bool, thumb: slint::Image) {
        self.push(tag.into(), label, group, 5, if custom { 1.0 } else { 0.0 }, (0.0, 1.0, 1.0), "128×128 PNG", &[], Color::default());
        if let Some(f) = self.out.last_mut() {
            f.thumb = thumb;
        }
    }
}

/// The system apps whose icons the plugin can change, as icon cards: each with its picture
/// (the theme's own, else the console's where the simulator has one).
fn system_icon_cards(r: &mut Rows, p: &PluginData) {
    for (tag, name) in SYSTEM_ICONS {
        let own = ps::system_icon(p, tag);
        let thumb = own
            .as_deref()
            .and_then(creator::plugin_file)
            .and_then(|f| image::open(f).ok())
            .map(|img| {
                let img = img.thumbnail(128, 128).to_rgba8();
                slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height()))
            })
            .or_else(|| creator::stock_system_icon(tag))
            .unwrap_or_default();
        r.icon_card(tag, name, ICONS, own.is_some(), thumb);
    }
}

/// The icons layer's inspector: the system icons the plugin can change.
pub fn icons_rows() -> Vec<StudioField> {
    creator::plugin(|p| icons_rows_in(p))
}

/// `icons_rows` as it reads in `p` (for the values as they were).
pub fn icons_rows_in(p: &PluginData) -> Vec<StudioField> {
        let mut r = Rows::default();
        system_icon_cards(&mut r, p);
        r.out
}

fn swatch_of(v: &[f32]) -> Color {
    let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_rgb_u8(c(v[0]), c(v[1]), c(v[2]))
}

fn pos<T: PartialEq>(list: &[T], v: &T) -> usize {
    list.iter().position(|x| x == v).unwrap_or(0)
}

/// The page inspector: this page's own settings.
pub fn page_rows(page: u32) -> Vec<StudioField> {
    creator::plugin(|p| page_rows_in(p, page))
}

/// `page_rows` as it reads in `p` (for the values as they were).
pub fn page_rows_in(p: &PluginData, page: u32) -> Vec<StudioField> {
        let mut r = Rows::default();
        r.switch("pg.hide", "Hide page picture", PAGE, ps::hides_image(p, page));
        r.hint("Shows what's behind it instead, such as the wave.");
        let mut scroll = vec!["Theme default", "Stock"];
        scroll.extend(SCROLL_NAMES);
        let at = match ps::page_scroll(p, page) {
            None => 0,
            Some(0) => 1,
            Some(id) => ps::scroll_effect(p, id).map(|e| 2 + pos(&SCROLL_EFFECTS, &e.as_str())).unwrap_or(0),
        };
        r.choice("pg.scroll", "Scroll", PAGE, &scroll, at);
        r.hint("How the icons move as you swipe to and from this page.");
        r.button("preset.save", "Save this page as a preset…", PRESETS);
        r.hint("Keeps what's set on this page, to put on other pages or in other themes.");
        r.button("preset.apply", "Apply a page preset…", PRESETS);
        r.hint("Puts one of your page presets on this page or on every page.");
        r.button("reset.page", &format!("Reset page {page} to stock"), RESET);
        r.out
}

/// The whole theme's inspector: the theme-wide settings, music, screen shake, the system icons.
pub fn theme_rows() -> Vec<StudioField> {
    creator::plugin(|p| theme_rows_in(p))
}

/// `theme_rows` as it reads in `p` (for the values as they were).
pub fn theme_rows_in(p: &PluginData) -> Vec<StudioField> {
        let mut r = Rows::default();
        let mut def = vec!["Stock"];
        def.extend(SCROLL_NAMES);
        let d = ps::default_scroll(p);
        let at = if d == 0 { 0 } else { ps::scroll_effect(p, d).map(|e| 1 + pos(&SCROLL_EFFECTS, &e.as_str())).unwrap_or(0) };
        r.choice("th.scroll", "Default scroll", THEME, &def, at);
        r.hint("How the icons move as you swipe between pages.");
        let app = ps::setting(p, "AppPageAnimation", "effects").unwrap_or_default();
        let at = APP_PAGE_EFFECTS.iter().position(|e| *e == app).map(|i| i + 1).unwrap_or(0);
        r.choice("th.app", "LiveArea swipe", THEME, &["Stock", "Cube in", "Shrink"], at);
        r.hint("How opened apps' pages slide in.");
        let depth = ps::setting(p, "MotionDepth", "style");
        // (the element without a style is Float, as the plugin reads it)
        let present = ps::setting(p, "MotionDepth", "strength").is_some();
        r.choice("th.depth", "Tilt motion", THEME, &DEPTH, depth.map(|s| pos(&DEPTH_KEYS, &s.as_str())).unwrap_or(if present { 1 } else { 0 }));
        r.hint("The icons lean as you tilt the Vita.");
        let st = ps::setting(p, "MotionDepth", "strength").map(|s| pos(&STRENGTH_KEYS, &s.as_str())).unwrap_or(1);
        r.choice("th.depth_strength", "Tilt strength", THEME, &STRENGTHS, st);
        let lay = ps::setting(p, "IconLayout", "layout").map(|s| pos(&LAYOUT_KEYS, &s.as_str())).unwrap_or(0);
        r.choice("th.layout", "Icon layout", THEME, &LAYOUTS, lay);
        r.hint("Arranges the icons on a curved page.");
        let st = ps::setting(p, "IconLayout", "strength").map(|s| pos(&STRENGTH_KEYS, &s.as_str())).unwrap_or(1);
        r.choice("th.layout_strength", "Layout strength", THEME, &STRENGTHS, st);
        let fl = ps::setting(p, "IconLayout", "folders").map(|s| pos(&LAYOUT_KEYS, &s.as_str())).unwrap_or(0);
        r.choice("th.folders", "Folder layout", THEME, &LAYOUTS, fl);

        for (key, label, range, color) in MUSIC_UI {
            let cur = music_value(p, key);
            let at = cur.as_ref().map(|(b, _)| ps::MUSIC_BANDS.iter().position(|n| n == b).map(|i| i + 1).unwrap_or(1)).unwrap_or(0);
            r.choice(&format!("mu.{key}.band"), label, MUSIC, &BAND_NAMES, at);
            let Some((_, v)) = cur else { continue };
            r.push(format!("mu.{key}.0"), &format!("{label} amount"), MUSIC, 0, v[0], range, "", &[], Color::default());
            if color {
                r.push(format!("mu.{key}.c"), &format!("{label} colour"), MUSIC, 3, 0.0, (0.0, 1.0, 1.0), "", &[], swatch_of(&v[1..]));
            }
        }

        // Screen shake: its own switch, then what it follows and how hard
        let shake = ps::music_ui(p, "screenShake");
        r.switch("sh.on", "Screen shake", SHAKE, shake.is_some());
        r.hint("The icons shake together with the music.");
        if let Some((band, nums)) = &shake {
            let at = ps::MUSIC_BANDS.iter().position(|n| n == band).unwrap_or(0);
            r.choice("sh.band", "Follows", SHAKE, &BAND_NAMES[1..], at);
            let sens = nums.first().copied().unwrap_or(SHAKE_DEFAULT).clamp(0.0, 1.0);
            r.push("sh.sens".into(), "Sensitivity", SHAKE, 0, sens, (0.0, 1.0, 0.01), "", &[], Color::default());
        }

        system_icon_cards(&mut r, p);
        r.button("reset.theme", "Reset the whole theme (no plugin)", RESET);
        r.out
}

/// The keys a colour row's red, green and blue are set through (`mu.<attr>.c` keeps them at
/// 1..3, the rest at `<key>.0..2`).
pub fn colour_parts(key: &str) -> [String; 3] {
    match key.strip_prefix("mu.").and_then(|k| k.strip_suffix(".c")) {
        Some(attr) => [1, 2, 3].map(|k| format!("mu.{attr}.{k}")),
        None => [0, 1, 2].map(|k| format!("{key}.{k}")),
    }
}

/// The picture layer's inspector.
pub fn picture_rows(page: u32) -> Vec<StudioField> {
    creator::plugin(|p| picture_rows_in(p, page))
}

/// `picture_rows` as it reads in `p` (for the values as they were).
pub fn picture_rows_in(p: &PluginData, page: u32) -> Vec<StudioField> {
    let mut r = Rows::default();
    r.switch("pg.hide", "Hide with the plugin", "WITH THE PLUGIN", ps::hides_image(p, page));
    r.out
}

/// The page's custom wave's inspector: its preset and values.
pub fn wave_rows(page: u32) -> Vec<StudioField> {
    creator::plugin(|p| wave_rows_in(p, page))
}

/// `wave_rows` as it reads in `p` (for the values as they were).
pub fn wave_rows_in(p: &PluginData, page: u32) -> Vec<StudioField> {
        let mut r = Rows::default();
        let waves = custom_waves::all(p);
        let current = custom_waves::page_wave(p, page);
        let Some((id, _, node)) = current.and_then(|id| waves.iter().find(|w| w.0 == id)) else { return r.out };
        let presets: Vec<String> = (0..=30).map(|n| format!("Stock {n}")).collect();
        let names: Vec<&str> = presets.iter().map(String::as_str).collect();
        // (loading one replaces every value)
        r.choice("cw.base", "Preset", PICK, &names, custom_waves::based_on(node));
        r.hint("Starts from one of the Vita's own waves (replaces every value).");
        let v = custom_waves::values(node);

        for (i, f) in WAVE_FIELDS.iter().enumerate() {
            let (label, lo, hi, step, unit) = WAVE_LABELS[i];
            let at = |k: usize| v.0[f.offset / 4 + k];
            if f.color {
                let rgb = [at(0), at(1), at(2)];
                r.push(format!("cw.{i}"), label, COLOURS, 3, 0.0, (0.0, 1.0, 1.0), "", &[], swatch_of(&rgb));
            } else {
                // (the position: only its height is offered)
                let k = if f.field == "translation" { 1 } else { 0 };
                r.push(format!("cw.{i}.{k}"), label, MOTION, 0, at(k), (lo, hi, step), unit, &[], Color::default());
            }
        }
        let _ = id;
        let all = SHOW_ALL.with(Cell::get);
        r.switch("cw.all", "Show every value", MOTION, all);
        if all {
            all_value_rows(&mut r, &v);
        }
        r.out
}

thread_local! {
    /// "Show every value" in the wave editor (the studio's own view setting, not the theme's).
    static SHOW_ALL: Cell<bool> = const { Cell::new(false) };
}

/// A slider range for value `word`: what the stock waves use, with room either side.
fn stock_range(word: usize, colour: bool) -> (f32, f32, f32) {
    let vals: Vec<f32> = (0..=30).map(|n| WaveValues::stock(n).0[word]).collect();
    let lo = vals.iter().cloned().fold(f32::INFINITY, f32::min);
    let hi = vals.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    if colour {
        return (0.0, hi.max(1.0), 0.01);
    }
    let pad = ((hi - lo) * 0.5).max(lo.abs().max(hi.abs()) * 0.5).max(0.1);
    let (lo, hi) = (lo - pad, hi + pad);
    // (a step that gives a few hundred positions, rounded to 1/2/5 x 10^n)
    let raw = (hi - lo) / 400.0;
    let mag = 10f32.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(raw);
    (lo, hi, step)
}

/// Every number of the wave, section by section (keys `cwa.<word>`).
fn all_value_rows(r: &mut Rows, v: &WaveValues) {
    for f in custom_waves::fields() {
        let group = if f.second_fog { "ALL VALUES · FOG 2".to_string() } else { format!("ALL VALUES · {}", f.section.to_uppercase()) };
        let colour = f.name.contains("color");
        let comps: &[&str] = if f.count == 1 {
            &[""]
        } else if f.name == "attn" || f.name == "density" {
            &[" a", " b", " c", " d"]
        } else if colour {
            &[" r", " g", " b", " a"]
        } else {
            &[" x", " y", " z", " w"]
        };
        for (k, c) in comps.iter().take(f.count).enumerate() {
            let word = f.offset / 4 + k;
            let label = format!("{}{c}", f.name);
            r.push(format!("cwa.{word}"), &label, &group, 0, v.0[word], stock_range(word, colour), "", &[], Color::default());
        }
    }
}

/// The custom wave page `page` shows (its id).
fn page_custom(p: &PluginData, page: u32) -> Option<i32> {
    custom_waves::page_wave(p, page).filter(|id| custom_waves::find(p, *id).is_some())
}

/// A picture for a system icon, made the way the Vita takes it (128 x 128, 8-bit indexed PNG).
fn system_icon_file(app: &AppWindow, tag: &str) -> Option<String> {
    let src = creator::pick_image("Choose the icon picture")?;
    system_icon_from(app, tag, &src)
}

/// Gives a system app `src` (made 128x128 like the theme's other icons) as its icon.
pub fn system_icon_from(app: &AppWindow, tag: &str, src: &str) -> Option<String> {
    let dir = std::env::temp_dir().join("vta_studio");
    let name = format!("sysicon_{}.png", tag.trim_start_matches("m_"));
    let out = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|_| vta_core::build::convert_image(std::path::Path::new(src), &dir.join(&name), (128, 128)).map(|_| dir.join(&name)));
    match out {
        Ok(path) => {
            creator::edit_plugin(app, |p, files| {
                files.insert(name.clone(), path.to_string_lossy().into_owned());
                ps::set_system_icon(p, tag, Some(&name));
            });
            Some(name)
        }
        Err(e) => {
            crate::dialogs::message(app, crate::DialogIcon::Error, "System icon", &e);
            None
        }
    }
}

/// Handles a settings row's change; false when the key isn't one of these.
pub fn set(app: &AppWindow, page: u32, key: &str, v: f32) -> bool {
    let i = v.round().max(0.0) as usize;
    let edit = |f: &dyn Fn(&mut PluginData)| creator::edit_plugin(app, |p, _| f(p));
    match key {
        "pg.hide" => edit(&|p| ps::set_hides_image(p, page, v > 0.5)),
        "pg.scroll" => edit(&|p| {
            let anim = match i {
                0 => None,
                1 => Some(0),
                n => Some(ps::scroll_animation_for(p, SCROLL_EFFECTS[(n - 2).min(SCROLL_EFFECTS.len() - 1)])),
            };
            ps::set_page_scroll(p, page, anim);
        }),
        "th.scroll" => edit(&|p| {
            let id = if i == 0 { 0 } else { ps::scroll_animation_for(p, SCROLL_EFFECTS[(i - 1).min(SCROLL_EFFECTS.len() - 1)]) };
            ps::set_default_scroll(p, id);
        }),
        "th.app" => edit(&|p| ps::set_setting(p, "AppPageAnimation", "effects", i.checked_sub(1).map(|k| APP_PAGE_EFFECTS[k.min(1)]))),
        "th.depth" => edit(&|p| {
            // Off says so while the element stays for its strength (without a style the plugin
            // reads it as Float); with nothing else set the element goes
            let keep = ps::setting(p, "MotionDepth", "strength").is_some();
            let style = if i > 0 { Some(DEPTH_KEYS[i.min(3)]) } else if keep { Some("off") } else { None };
            ps::set_setting(p, "MotionDepth", "style", style)
        }),
        "th.depth_strength" => edit(&|p| {
            ps::set_setting(p, "MotionDepth", "strength", (i != 1).then(|| STRENGTH_KEYS[i.min(3)]));
            // (an element left with only style="off" does nothing: it goes)
            if ps::setting(p, "MotionDepth", "strength").is_none() && ps::setting(p, "MotionDepth", "style").as_deref() == Some("off") {
                ps::set_setting(p, "MotionDepth", "style", None);
            }
        }),
        "th.layout" => edit(&|p| ps::set_setting(p, "IconLayout", "layout", (i > 0).then(|| LAYOUT_KEYS[i.min(3)]))),
        "th.layout_strength" => edit(&|p| ps::set_setting(p, "IconLayout", "strength", (i != 1).then(|| STRENGTH_KEYS[i.min(3)]))),
        "th.folders" => edit(&|p| ps::set_setting(p, "IconLayout", "folders", (i > 0).then(|| LAYOUT_KEYS[i.min(3)]))),
        "cw.base" => edit(&|p| {
            if let Some(id) = page_custom(p, page) {
                ps::load_preset(p, id, i.min(30));
            }
        }),
        "cw.all" => SHOW_ALL.with(|c| c.set(v > 0.5)),
        "sh.on" => edit(&|p| ps::set_music_ui(p, "screenShake", (v > 0.5).then_some(("peak", &[SHAKE_DEFAULT][..])))),
        "sh.band" => edit(&|p| {
            let sens = ps::music_ui(p, "screenShake").and_then(|(_, n)| n.first().copied()).unwrap_or(SHAKE_DEFAULT);
            let band = ps::MUSIC_BANDS[i.min(ps::MUSIC_BANDS.len() - 1)];
            ps::set_music_ui(p, "screenShake", Some((band, &[sens][..])));
        }),
        "sh.sens" => edit(&|p| {
            let band = ps::music_ui(p, "screenShake").map(|(b, _)| b).unwrap_or_else(|| "peak".into());
            ps::set_music_ui(p, "screenShake", Some((&band, &[v.clamp(0.0, 1.0)][..])));
        }),

        _ => {
            if let Some(rest) = key.strip_prefix("mu.") {
                let Some((attr, part)) = rest.split_once('.') else { return true };
                let Some(&(_, _, range, color)) = MUSIC_UI.iter().find(|m| m.0 == attr) else { return true };
                edit(&|p| {
                    let cur = music_value(p, attr);
                    if part == "band" {
                        let band = i.checked_sub(1).map(|k| ps::MUSIC_BANDS[k.min(ps::MUSIC_BANDS.len() - 1)]);
                        let nums = cur.as_ref().map(|c| c.1).unwrap_or([if color { 0.5 } else { 0.1 }, 1.0, 1.0, 1.0]);
                        let n = if color { 4 } else { 1 };
                        ps::set_music_ui(p, attr, band.map(|b| (b, &nums[..n])));
                    } else if let (Some((band, mut nums)), Ok(k)) = (cur, part.parse::<usize>()) {
                        let (lo, hi) = if k == 0 { (range.0, range.1) } else { (0.0, 1.0) };
                        nums[k.min(3)] = v.clamp(lo, hi);
                        let n = if color { 4 } else { 1 };
                        ps::set_music_ui(p, attr, Some((&band, &nums[..n])));
                    }
                });
            } else if key == "reset.page" {
                let text = format!(
                    "Page {page} loses everything the plugin adds to it: its effects, wave render, custom wave, hidden picture and scroll animation. The theme-wide settings stay."
                );
                crate::dialogs::confirm(app, crate::DialogIcon::Question, "Reset this page?", &text, "Reset page", true, move |app| {
                    creator::edit_plugin(app, |p, _| ps::reset_page(p, page));
                    crate::studio_view::reset_done(app);
                });
            } else if key == "reset.theme" {
                let text = "Everything the plugin adds to this theme is removed: every page's effects and waves, the animations, tilt, icon layouts, music settings and system icons. The theme becomes a plain theme that doesn't need the plugin.";
                crate::dialogs::confirm(app, crate::DialogIcon::Question, "Reset the whole theme?", text, "Reset everything", true, |app| {
                    creator::edit_plugin(app, |p, _| *p = PluginData::default());
                    crate::studio_view::reset_done(app);
                });
            } else if let Some(tag) = key.strip_prefix("sysoff.") {
                edit(&|p| ps::set_system_icon(p, tag, None));
            } else if let Some(tag) = key.strip_prefix("sys.") {
                system_icon_file(app, tag);
            } else if let Some(word) = key.strip_prefix("cwa.").and_then(|w| w.parse::<usize>().ok()) {
                edit(&|p| {
                    if let Some(id) = page_custom(p, page) {
                        ps::set_wave_word(p, id, word, v);
                    }
                });
            } else if let Some(rest) = key.strip_prefix("cw.") {
                let mut parts = rest.split('.').map(|s| s.parse::<usize>().ok());
                let (Some(Some(fi)), Some(Some(k))) = (parts.next(), parts.next()) else { return true };
                let Some(f): Option<&WaveField> = WAVE_FIELDS.get(fi) else { return true };
                let (_, lo, hi, _, _) = WAVE_LABELS[fi];
                let mut v = v.clamp(lo.min(-100.0), hi.max(100.0));
                if f.color {
                    v = v.clamp(0.0, 1.0);
                }
                edit(&|p| {
                    if let Some(id) = page_custom(p, page) {
                        ps::set_wave_value(p, id, f, k, v);
                    }
                });
            } else {
                return false;
            }
        }
    }
    true
}

/// The values a page's wave has with the plugin (its custom wave, else its stock wave).
pub fn page_wave_values(page: u32, stock: i32) -> WaveValues {
    creator::plugin(|p| custom_waves::page_values(p, page)).unwrap_or_else(|| crate::wave::stock(stock))
}
