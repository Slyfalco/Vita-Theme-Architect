//! The studio inspector's plugin settings other than effects: the page's own (picture hidden,
//! scroll animation, custom wave), the theme-wide ones (default scroll animation, app pages,
//! motion depth, icon layout) and the system icons. Rows are built here; changes come back
//! through `set` with the row's key.

use slint::{Color, ModelRc, SharedString, VecModel};
use vta_core::custom_waves;
use vta_core::plugin_settings::{self as ps, WaveField, APP_PAGE_EFFECTS, SCROLL_EFFECTS, SYSTEM_ICONS, WAVE_FIELDS};
use vta_core::theme::{PluginData, XmlNode};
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
const BAND_NAMES: [&str; 6] = ["Off", "Whole music", "Bass", "Mids", "Treble", "Beat"];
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
    ("Glow along the edges", 0.0, 1.0, 0.01, ""),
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

const PAGE: &str = "THIS PAGE WITH THE PLUGIN";
const THEME: &str = "THE WHOLE THEME";
const MUSIC: &str = "HOME SCREEN FOLLOWS THE MUSIC";
const ICONS: &str = "SYSTEM ICONS (STOCK APPS A THEME CAN'T CHANGE)";
const PICK: &str = "WAVE ON THIS PAGE";
const COLOURS: &str = "COLOURS";
const MOTION: &str = "MOTION AND SHAPE";

#[derive(Default)]
struct Rows {
    out: Vec<StudioField>,
    group: String,
}

impl Rows {
    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, key: String, label: &str, group: &str, kind: i32, value: f32, range: (f32, f32, f32), unit: &str, options: &[&str], swatch: Color) {
        let first = self.group != group;
        self.group = group.to_string();
        self.out.push(StudioField {
            key: key.into(),
            label: label.into(),
            group: group.into(),
            first,
            kind,
            value,
            minimum: range.0,
            maximum: range.1,
            step: range.2,
            unit: unit.into(),
            options: ModelRc::new(VecModel::from(options.iter().map(|o| SharedString::from(*o)).collect::<Vec<_>>())),
            swatch,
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
}

fn swatch_of(v: &[f32]) -> Color {
    let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_rgb_u8(c(v[0]), c(v[1]), c(v[2]))
}

fn pos<T: PartialEq>(list: &[T], v: &T) -> usize {
    list.iter().position(|x| x == v).unwrap_or(0)
}

/// The page inspector: this page's settings, the theme's, and the system icons.
pub fn page_rows(page: u32) -> Vec<StudioField> {
    creator::plugin(|p| {
        let mut r = Rows::default();
        r.switch("pg.hide", "Hide the page picture (the wave, sky and effects show instead)", PAGE, ps::hides_image(p, page));
        let mut scroll = vec!["The theme's default", "Stock (none)"];
        scroll.extend(SCROLL_NAMES);
        let at = match ps::page_scroll(p, page) {
            None => 0,
            Some(0) => 1,
            Some(id) => ps::scroll_effect(p, id).map(|e| 2 + pos(&SCROLL_EFFECTS, &e.as_str())).unwrap_or(0),
        };
        r.choice("pg.scroll", "Scroll animation", PAGE, &scroll, at);

        let mut def = vec!["Stock (none)"];
        def.extend(SCROLL_NAMES);
        let d = ps::default_scroll(p);
        let at = if d == 0 { 0 } else { ps::scroll_effect(p, d).map(|e| 1 + pos(&SCROLL_EFFECTS, &e.as_str())).unwrap_or(0) };
        r.choice("th.scroll", "Default scroll animation", THEME, &def, at);
        let app = ps::setting(p, "AppPageAnimation", "effects").unwrap_or_default();
        let at = APP_PAGE_EFFECTS.iter().position(|e| *e == app).map(|i| i + 1).unwrap_or(0);
        r.choice("th.app", "Opening an app", THEME, &["Stock", "Cube in", "Shrink"], at);
        let depth = ps::setting(p, "MotionDepth", "style");
        r.choice("th.depth", "Icons move with the Vita's tilt", THEME, &DEPTH, depth.map(|s| pos(&DEPTH_KEYS, &s.as_str())).unwrap_or(0));
        let st = ps::setting(p, "MotionDepth", "strength").map(|s| pos(&STRENGTH_KEYS, &s.as_str())).unwrap_or(1);
        r.choice("th.depth_strength", "Tilt strength", THEME, &STRENGTHS, st);
        let lay = ps::setting(p, "IconLayout", "layout").map(|s| pos(&LAYOUT_KEYS, &s.as_str())).unwrap_or(0);
        r.choice("th.layout", "Icon layout", THEME, &LAYOUTS, lay);
        let st = ps::setting(p, "IconLayout", "strength").map(|s| pos(&STRENGTH_KEYS, &s.as_str())).unwrap_or(1);
        r.choice("th.layout_strength", "Layout strength", THEME, &STRENGTHS, st);
        let fl = ps::setting(p, "IconLayout", "folders").map(|s| pos(&LAYOUT_KEYS, &s.as_str())).unwrap_or(0);
        r.choice("th.folders", "Folder layout", THEME, &LAYOUTS, fl);

        for (key, label, range, color) in MUSIC_UI {
            let cur = music_value(p, key);
            let at = cur.as_ref().map(|(b, _)| ps::MUSIC_BANDS.iter().position(|n| n == b).map(|i| i + 1).unwrap_or(1)).unwrap_or(0);
            r.choice(&format!("mu.{key}.band"), label, MUSIC, &BAND_NAMES, at);
            let Some((_, v)) = cur else { continue };
            r.push(format!("mu.{key}.0"), &format!("{label}: how much"), MUSIC, 0, v[0], range, "", &[], Color::default());
            if color {
                r.push(format!("mu.{key}.c"), &format!("{label}: colour"), MUSIC, 3, 0.0, (0.0, 1.0, 1.0), "", &[], swatch_of(&v[1..]));
                for (k, c) in ["red", "green", "blue"].iter().enumerate() {
                    r.push(format!("mu.{key}.{}", k + 1), &format!("{label} {c}"), MUSIC, 0, v[k + 1], (0.0, 1.0, 0.01), "", &[], Color::default());
                }
            }
        }

        for (tag, name) in SYSTEM_ICONS {
            match ps::system_icon(p, tag) {
                Some(_) => {
                    r.button(&format!("sys.{tag}"), &format!("{name}: new picture"), ICONS);
                    r.button(&format!("sysoff.{tag}"), &format!("{name}: stock icon"), ICONS);
                }
                None => r.button(&format!("sys.{tag}"), &format!("{name}: choose picture"), ICONS),
            }
        }
        r.out
    })
}

/// The picture layer's inspector.
pub fn picture_rows(page: u32) -> Vec<StudioField> {
    let mut r = Rows::default();
    r.switch("pg.hide", "Hide it (the wave, sky and effects show instead)", PAGE, creator::plugin(|p| ps::hides_image(p, page)));
    r.out
}

fn wave_name(node: &XmlNode, id: i32) -> String {
    let name = match node {
        XmlNode::Element { attrs, .. } => attrs.iter().find(|(k, _)| k == "name").map(|(_, v)| v.trim().to_string()),
        XmlNode::Comment(_) => None,
    };
    name.filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Wave {id}"))
}

/// The wave layer's inspector: stock or one of the theme's custom waves, and the custom wave's values.
pub fn wave_rows(page: u32, stock: i32) -> Vec<StudioField> {
    creator::plugin(|p| {
        let mut r = Rows::default();
        let waves = custom_waves::all(p);
        let stock_label = format!("Stock wave {stock}");
        let mut options: Vec<String> = vec![stock_label];
        options.extend(waves.iter().map(|(id, _, n)| wave_name(n, *id)));
        let current = custom_waves::page_wave(p, page);
        let at = current.and_then(|id| waves.iter().position(|w| w.0 == id)).map(|i| i + 1).unwrap_or(0);
        let opts: Vec<&str> = options.iter().map(String::as_str).collect();
        r.choice("pg.wave", "Wave", PICK, &opts, at);
        r.button("cw.new", &format!("New custom wave from stock wave {stock}"), PICK);
        let Some((id, _, node)) = current.and_then(|id| waves.iter().find(|w| w.0 == id)) else { return r.out };
        let numbers: Vec<String> = (0..=30).map(|n| n.to_string()).collect();
        let nums: Vec<&str> = numbers.iter().map(String::as_str).collect();
        r.choice("cw.base", "Starts from stock wave", PICK, &nums, custom_waves::based_on(node));
        let v = custom_waves::values(node);
        for (i, f) in WAVE_FIELDS.iter().enumerate() {
            let (label, lo, hi, step, unit) = WAVE_LABELS[i];
            let at = |k: usize| v.0[f.offset / 4 + k];
            if f.color {
                let rgb = [at(0), at(1), at(2)];
                r.push(format!("cw.{i}"), label, COLOURS, 3, 0.0, (0.0, 1.0, 1.0), "", &[], swatch_of(&rgb));
                for (k, c) in ["red", "green", "blue"].iter().enumerate() {
                    r.push(format!("cw.{i}.{k}"), &format!("{label} {c}"), COLOURS, 0, rgb[k], (lo, hi, step), unit, &[], Color::default());
                }
            } else {
                // (the position: only its height is offered)
                let k = if f.field == "translation" { 1 } else { 0 };
                r.push(format!("cw.{i}.{k}"), label, MOTION, 0, at(k), (lo, hi, step), unit, &[], Color::default());
            }
        }
        let _ = id;
        r.out
    })
}

/// The custom wave page `page` shows (its id).
fn page_custom(p: &PluginData, page: u32) -> Option<i32> {
    custom_waves::page_wave(p, page).filter(|id| custom_waves::find(p, *id).is_some())
}

/// A picture for a system icon, made the way the Vita takes it (128 x 128, 8-bit indexed PNG).
fn system_icon_file(app: &AppWindow, tag: &str) -> Option<String> {
    let src = creator::pick_image("Choose the icon picture")?;
    let dir = std::env::temp_dir().join("vta_studio");
    let name = format!("sysicon_{}.png", tag.trim_start_matches("m_"));
    let out = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|_| vta_core::build::convert_image(std::path::Path::new(&src), &dir.join(&name), (128, 128)).map(|_| dir.join(&name)));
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
pub fn set(app: &AppWindow, page: u32, stock: i32, key: &str, v: f32) -> bool {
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
        "th.depth" => edit(&|p| ps::set_setting(p, "MotionDepth", "style", (i > 0).then(|| DEPTH_KEYS[i.min(3)]))),
        "th.depth_strength" => edit(&|p| ps::set_setting(p, "MotionDepth", "strength", (i != 1).then(|| STRENGTH_KEYS[i.min(3)]))),
        "th.layout" => edit(&|p| ps::set_setting(p, "IconLayout", "layout", (i > 0).then(|| LAYOUT_KEYS[i.min(3)]))),
        "th.layout_strength" => edit(&|p| ps::set_setting(p, "IconLayout", "strength", (i != 1).then(|| STRENGTH_KEYS[i.min(3)]))),
        "th.folders" => edit(&|p| ps::set_setting(p, "IconLayout", "folders", (i > 0).then(|| LAYOUT_KEYS[i.min(3)]))),
        "pg.wave" => edit(&|p| {
            let id = i.checked_sub(1).and_then(|k| custom_waves::all(p).get(k).map(|w| w.0));
            ps::set_page_wave(p, page, id);
        }),
        "cw.new" => edit(&|p| {
            let id = ps::new_custom_wave(p, stock.clamp(0, 30) as usize);
            ps::set_page_wave(p, page, Some(id));
        }),
        "cw.base" => edit(&|p| {
            if let Some(id) = page_custom(p, page) {
                ps::set_based_on(p, id, i.min(30));
            }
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
            } else if let Some(tag) = key.strip_prefix("sysoff.") {
                edit(&|p| ps::set_system_icon(p, tag, None));
            } else if let Some(tag) = key.strip_prefix("sys.") {
                system_icon_file(app, tag);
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
