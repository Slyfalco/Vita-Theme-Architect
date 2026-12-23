//! The Home Screen Studio: the creator's screen for the theme's plugin parts. It works on the
//! creator's pages (set up on its Home Pages tab) and the theme's plugin data, which the
//! creator saves with the theme. A theme only uses the plugin once something here is added.
//! The preview is the creator's simulator (to look at only), with the plugin's own maths and
//! wave code drawing the effects.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::Instant;

use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use vta_core::plugin_memory;
use vta_core::effects::{self, Attach, Emitter, Example, BLANK, EXAMPLES};
use vta_core::theme::XmlNode;
use vta_core::waverender::{self, PRESETS, SHAPES, STYLES};

use crate::creator_view as creator;
use crate::fx_render::FxStage;
use crate::studio_settings;
use crate::{AppWindow, Creator, Shell, Studio, StudioAddKind, StudioExample, StudioField, StudioLayer, StudioPageItem};
use vta_core::custom_waves;
use vta_core::page_presets::{self, PagePreset};
use vta_core::plugin_settings as ps;
use vta_core::vita_wave::{VitaWave, WaveValues};

mod anim;
mod review;
mod timeline;
mod video;

/// Debug builds: files the next file picker returns instead of asking (VTA_DEV_PICK="a|b|...",
/// set by the demo script's "files" step).
fn dev_picked() -> Option<Vec<std::path::PathBuf>> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let v = std::env::var("VTA_DEV_PICK").ok().filter(|v| !v.is_empty())?;
    Some(v.split('|').map(std::path::PathBuf::from).collect())
}

/// Debug builds: the review of layers taken apart, opened on "<clip>|<from s>|<.vtl>".
#[cfg(debug_assertions)]
pub fn dev_review(app: &AppWindow, rest: &str) {
    let p: Vec<&str> = rest.split('|').collect();
    if p.len() == 3 {
        video::dev_taken(p[0].into(), p[1].parse().unwrap_or(0.0), p[2].into());
        app.global::<Studio>().invoke_review_start();
    }
}

struct State {
    page: usize,
    stage: FxStage,
    /// the stock wave across page switches (None: the next frame starts without one)
    switch: Option<crate::wave::Switch>,
    stage_key: (usize, u64, u64),
    /// Effects hidden in the preview (by id), and a count of visibility changes.
    hidden: BTreeSet<i32>,
    /// A wave render's parts hidden in the preview: (effect id, layer number; SKY_PART its sky).
    hidden_parts: BTreeSet<(i32, i32)>,
    /// Wave renders whose parts are folded away in the list.
    folded: BTreeSet<i32>,
    vis_gen: u64,
    /// What the inspector shows (its rows are rebuilt when this changes).
    inspector_key: String,
    fields: Rc<VecModel<StudioField>>,
    /// Each effect as it was when it was added or first shown since the Studio opened (by id).
    baseline: HashMap<i32, XmlNode>,
    /// The inspector's values as they were (by key), and every row it shows now (folded ones too).
    base_rows: HashMap<String, StudioField>,
    view_rows: Vec<StudioField>,
    /// Inspector groups opened or folded away against their default (the first open, the rest
    /// folded): (what's shown, e.g. "wavelayer", the group).
    flipped: BTreeSet<(String, String)>,
    /// Changes that can be taken back (the last at the end) and put back again.
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The last change's kind and time: more of the same straight after (a slider being dragged,
    /// a number being typed) joins it as one step.
    last_step: Option<(String, Instant)>,
    /// The picker's option being pointed at: shown on the page in the preview (the effect, and
    /// its picture for particles).
    trial: Option<(XmlNode, Option<std::path::PathBuf>)>,
    /// Page pictures' main colours (by picture), and whether new things take them.
    palettes: HashMap<String, Vec<[f32; 3]>>,
    use_colours: bool,
    /// The plugin's settings as they were when the Studio opened (the page's and the whole
    /// theme's values are reset to these).
    opened: Option<vta_core::theme::PluginData>,
    /// What the save-a-page-preset window lists (ticked or not), the page's picture then, and
    /// the pages the apply window puts a preset on.
    preset_parts: Vec<(page_presets::Part, bool)>,
    preset_shot: Option<image::RgbaImage>,
    preset_targets: Vec<bool>,
    /// The page's wave render's start-up (its kind, 0 none), and when the preview's clock
    /// started playing it.
    intro: i32,
    intro_at: Option<f32>,
    pictures: HashMap<String, Image>,
    last: Instant,
    /// The preview's clock (it stops while paused), and what a paused frame last showed.
    clock: f32,
    still: Option<(usize, u64, u64, bool)>,
    timer: Option<slint::Timer>,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State {
        page: 0,
        stage: FxStage::default(),
        switch: None,
        stage_key: (usize::MAX, 0, 0),
        hidden: BTreeSet::new(),
        hidden_parts: BTreeSet::new(),
        folded: BTreeSet::new(),
        vis_gen: 0,
        inspector_key: String::new(),
        fields: Rc::new(VecModel::default()),
        baseline: HashMap::new(),
        base_rows: HashMap::new(),
        view_rows: Vec::new(),
        flipped: BTreeSet::new(),
        undo: Vec::new(),
        redo: Vec::new(),
        last_step: None,
        trial: None,
        palettes: HashMap::new(),
        use_colours: false,
        opened: None,
        preset_parts: Vec::new(),
        preset_shot: None,
        preset_targets: Vec::new(),
        intro: 0,
        intro_at: None,
        pictures: HashMap::new(),
        last: Instant::now(),
        clock: 0.0,
        still: None,
        timer: None,
    });
}

// ------------------------------------------------------------------ the inspector's settings

/// kind: 0 number, 1 switch, 2 choice, 3 colour (clicked: the colour picker; set through its
/// `<key>.0..2` parts), 4 button.
/// `hint`: a line under it saying what it does.
struct Def {
    key: &'static str,
    label: &'static str,
    group: &'static str,
    kind: i32,
    range: (f32, f32, f32),
    unit: &'static str,
    options: &'static [&'static str],
    hint: &'static str,
}

impl Def {
    const fn tip(mut self, hint: &'static str) -> Self {
        self.hint = hint;
        self
    }
}

const fn num(key: &'static str, label: &'static str, group: &'static str, lo: f32, hi: f32, step: f32, unit: &'static str) -> Def {
    Def { key, label, group, kind: 0, range: (lo, hi, step), unit, options: &[], hint: "" }
}
const fn switch(key: &'static str, label: &'static str, group: &'static str) -> Def {
    Def { key, label, group, kind: 1, range: (0.0, 1.0, 1.0), unit: "", options: &[], hint: "" }
}
const fn swatch(key: &'static str, label: &'static str, group: &'static str) -> Def {
    Def { key, label, group, kind: 3, range: (0.0, 1.0, 1.0), unit: "", options: &[], hint: "" }
}
const fn choice(key: &'static str, label: &'static str, group: &'static str, options: &'static [&'static str]) -> Def {
    Def { key, label, group, kind: 2, range: (0.0, 1.0, 1.0), unit: "", options, hint: "" }
}

/// The big sliders that change many values at once (kind 7: the ends' words in `options`).
const QUICK: &str = "QUICK CHANGES";

const fn quick(key: &'static str, label: &'static str, ends: &'static [&'static str], max: f32) -> Def {
    Def { key, label, group: QUICK, kind: 7, range: (0.0, max, 0.01), unit: "", options: ends, hint: "" }
}

const EMITTER_QUICK: &[Def] = &[
    quick("m.amount", "Amount", &["Fewer", "More"], 3.0),
    quick("m.size", "Size", &["Smaller", "Bigger"], 3.0),
    quick("m.speed", "Speed", &["Slower", "Faster"], 3.0),
];

const WAVE_QUICK: &[Def] = &[
    quick("m.lively", "Movement", &["Calm", "Lively"], 3.0),
    quick("m.bright", "Brightness", &["Dimmer", "Brighter"], 3.0),
    swatch("m.color", "One colour", QUICK).tip("Gives every layer this colour, with lighter edges."),
];

const MAIN: &str = "PARTICLES";
const MOTION: &str = "MOVEMENT";
const WHERE: &str = "WHERE IT SHOWS";
const START: &str = "WHERE THEY START";
const LIFE: &str = "LIFETIME";
const AGE: &str = "AS THEY AGE";

/// Particles' settings, the most used first (the other groups start folded away).
const EMITTER_DEFS: &[Def] = &[
    swatch("color", "Tint", MAIN),
    num("max", "How many", MAIN, 1.0, 32.0, 1.0, "").tip("At most this many at once."),
    num("rate", "How often", MAIN, 0.0, 60.0, 0.1, "/s").tip("How many new ones start each second."),
    num("size.0", "Size from", MAIN, 1.0, 256.0, 1.0, "px"),
    num("size.1", "Size to", MAIN, 1.0, 256.0, 1.0, "px").tip("Each one gets a size between these."),
    num("speed.0", "Speed from", MOTION, 0.0, 500.0, 1.0, "px/s"),
    num("speed.1", "Speed to", MOTION, 0.0, 500.0, 1.0, "px/s"),
    num("angle.0", "Direction from", MOTION, -360.0, 360.0, 1.0, "°").tip("0 is right, 90 up, 180 left, 270 down."),
    num("angle.1", "Direction to", MOTION, -360.0, 360.0, 1.0, "°"),
    num("gravity.0", "Pull sideways (gravity)", MOTION, -300.0, 300.0, 1.0, "px/s²"),
    num("gravity.1", "Pull down (gravity)", MOTION, -300.0, 300.0, 1.0, "px/s²"),
    num("spin.0", "Spin from", MOTION, -720.0, 720.0, 1.0, "°/s"),
    num("spin.1", "Spin to", MOTION, -720.0, 720.0, 1.0, "°/s"),
    choice("attach", "Drawn on", WHERE, &["Page", "Wave layer", "Behind"])
        .tip("Page: moves with the page. Wave layer: stays still behind the page, like the wave."),
    switch("front", "In front of the icons", WHERE),
    switch("hide_wave", "Replaces the wave", WHERE),
    num("area.x", "Left", START, -300.0, 1260.0, 1.0, "px").tip("Or drag the box on the preview."),
    num("area.y", "Top", START, -300.0, 844.0, 1.0, "px"),
    num("area.w", "Width", START, 0.0, 1500.0, 1.0, "px"),
    num("area.h", "Height", START, 0.0, 1000.0, 1.0, "px"),
    num("life.0", "Lives at least", LIFE, 0.1, 30.0, 0.1, "s"),
    num("life.1", "Lives at most", LIFE, 0.1, 30.0, 0.1, "s"),
    num("fade_in", "Fades in over", LIFE, 0.0, 10.0, 0.05, "s"),
    switch("prewarm", "Already running when the page shows", LIFE),
    switch("after_fade", "Waits for the page to fade in", LIFE),
    num("grow", "Size at the end", AGE, 0.0, 5.0, 0.05, "×").tip("1 keeps its size; 2 doubles it as it ages."),
    num("alpha.0", "Opacity at birth", AGE, 0.0, 1.0, 0.01, ""),
    num("alpha.1", "Opacity at the end", AGE, 0.0, 1.0, 0.01, ""),
];

const PLACE: &str = "WHERE IT'S DRAWN";
const SKY: &str = "SKY BEHIND IT";
const LAYERS: &str = "THE WHOLE WAVE";
const LAYER: &str = "LOOK";
const LCOL: &str = "LIGHT AND GLOW";
const LSHAPE: &str = "SHAPE";
const LMOVE: &str = "MOVEMENT";

/// The styles and curves as the inspector names them (waverender's STYLES / SHAPES order).
const STYLE_NAMES: &[&str] = &["Ribbon", "Line", "Fill below", "Fill above", "Dots", "Bars", "Sheet", "Sparkle", "Surface (3D)", "Crest, light below", "Crest, light above"];
const SHAPE_NAMES: &[&str] = &["Sine", "Saw", "Square", "Triangle", "Noise", "Flat", "Spectrum", "Spectrum (middle)"];

/// The whole wave render (its layers are listed under it on the left, each with LAYER_DEFS).
const WAVE_DEFS: &[Def] = &[
    switch("sky.on", "A sky behind the wave", LAYERS).tip("A colour gradient behind it, listed as Sky under it on the left."),
    switch("wr.add", "Light adds up where layers cross", LAYERS).tip("Where layers overlap they get brighter, like light."),
    num("wr.area.0", "Left", PLACE, 0.0, 896.0, 1.0, "px").tip("The part of the screen it's drawn in."),
    num("wr.area.1", "Top", PLACE, 0.0, 512.0, 1.0, "px"),
    num("wr.area.2", "Width", PLACE, 64.0, 960.0, 1.0, "px"),
    num("wr.area.3", "Height", PLACE, 32.0, 544.0, 1.0, "px"),
];

/// A wave render's sky (its own row under it).
const SKY_DEFS: &[Def] = &[
    swatch("sky.top", "Top", SKY),
    swatch("sky.horizon", "Horizon", SKY),
    swatch("sky.bottom", "Bottom", SKY),
    num("sky.at", "Horizon height", SKY, 0.01, 0.99, 0.01, "").tip("Where the horizon colour is: 0 the top of the screen, 1 the bottom."),
];

/// One layer of a wave render (some only for some styles: see `layer_label`).
const LAYER_DEFS: &[Def] = &[
    choice("l.style", "Style", LAYER, STYLE_NAMES).tip("How this layer is drawn."),
    swatch("l.color", "Colour", LAYER),
    num("l.y", "Height", LAYER, 0.0, 1.0, 0.01, "").tip("Where it sits: 0 the top of its area, 1 the bottom."),
    num("l.height", "Swing", LAYER, 0.0, 0.5, 0.01, "").tip("How far it moves up and down."),
    num("l.speed", "Speed", LAYER, -10.0, 10.0, 0.05, "").tip("Below 0 it moves the other way."),
    swatch("l.edge", "Edge glow", LCOL),
    num("l.alpha", "Body opacity", LCOL, 0.0, 1.0, 0.01, ""),
    num("l.glow", "Glow opacity", LCOL, 0.0, 1.0, 0.01, ""),
    choice("l.shape", "Curve", LSHAPE, SHAPE_NAMES).tip("Spectrum follows the music."),
    num("l.waves", "Waves across", LSHAPE, 0.1, 8.0, 0.05, ""),
    num("l.thickness", "Thickness", LSHAPE, 0.01, 0.5, 0.005, ""),
    num("l.count", "Dots or bars across", LSHAPE, 2.0, 64.0, 1.0, ""),
    num("l.twist", "Folds", LSHAPE, 0.0, 8.0, 0.05, ""),
    num("l.strands", "Light strands", LSHAPE, 0.0, 32.0, 1.0, ""),
    switch("l.mirror", "Mirrored copy", LSHAPE),
    num("l.phase", "Phase", LMOVE, -10.0, 10.0, 0.05, "").tip("Shifts it along, so layers don't line up."),
    num("l.tilt", "Perspective", LMOVE, -1.0, 1.0, 0.01, ""),
    num("l.rise", "Slant", LMOVE, -1.0, 1.0, 0.01, ""),
];

/// What a layer setting is called for `style` (a STYLES word), or None when that style doesn't
/// use it (it isn't shown).
fn layer_label(d: &Def, style: &str) -> Option<&'static str> {
    Some(match (d.key, style) {
        ("l.count", "dots" | "bars") => d.label,
        ("l.count", "sparkle") => "Specks",
        ("l.count", "surface") => "Strips deep",
        ("l.count", _) => return None,
        ("l.twist" | "l.strands", "sheet") => d.label,
        ("l.twist" | "l.strands", _) => return None,
        ("l.thickness", "sparkle") => "Speck size",
        ("l.thickness", "surface") => "Fold softness",
        ("l.thickness", "crest" | "crestUp") => "Light depth",
        ("l.tilt", "surface") => "Rocking",
        _ => d.label,
    })
}

fn b(v: bool) -> f32 {
    if v {
        1.0
    } else {
        0.0
    }
}

fn split_key(key: &str) -> (&str, usize) {
    match key.rsplit_once('.') {
        Some((n, i)) if i.parse::<usize>().is_ok() => (n, i.parse().unwrap()),
        _ => (key, 0),
    }
}

fn emitter_get(e: &Emitter, key: &str) -> f32 {
    let (name, i) = split_key(key);
    let pick = |a: &[f32]| a.get(i).copied().unwrap_or(0.0);
    match key {
        "attach" => match e.attach {
            Attach::Page => 0.0,
            Attach::Background => 1.0,
            Attach::BehindImage => 2.0,
        },
        "front" => b(e.front),
        "hide_wave" => b(e.hide_wave),
        "prewarm" => b(e.prewarm),
        "after_fade" => b(e.start_after_fade),
        "max" => e.max as f32,
        "rate" => e.rate,
        "fade_in" => e.fade_in,
        "grow" => e.grow,
        "area.x" => e.area[0],
        "area.y" => e.area[1],
        "area.w" => e.area[2],
        "area.h" => e.area[3],
        _ => match name {
            "life" => pick(&e.life),
            "speed" => pick(&e.speed),
            "angle" => pick(&e.angle),
            "gravity" => pick(&e.gravity),
            "spin" => pick(&e.spin),
            "size" => pick(&e.size),
            "alpha" => pick(&e.alpha),
            "color" => pick(&e.color),
            _ => 0.0,
        },
    }
}

/// Sets one particle setting, kept inside what the plugin accepts.
fn emitter_put(e: &mut Emitter, key: &str, v: f32) {
    let on = v > 0.5;
    let (name, i) = split_key(key);
    match key {
        "attach" => {
            e.attach = match v.round() as i32 {
                1 => Attach::Background,
                2 => Attach::BehindImage,
                _ => Attach::Page,
            }
        }
        "front" => e.front = on,
        "hide_wave" => e.hide_wave = on,
        "prewarm" => e.prewarm = on,
        "after_fade" => e.start_after_fade = on,
        "max" => e.max = v.round().clamp(1.0, effects::MAX_SPRITES as f32) as u32,
        "rate" => e.rate = v.clamp(0.0, 200.0),
        "fade_in" => e.fade_in = v.clamp(0.0, 10.0),
        "grow" => e.grow = v.clamp(0.0, 20.0),
        "area.x" => e.area[0] = v,
        "area.y" => e.area[1] = v,
        "area.w" => e.area[2] = v.max(0.0),
        "area.h" => e.area[3] = v.max(0.0),
        _ => match name {
            "life" => e.life[i.min(1)] = v.max(0.05),
            "speed" => e.speed[i.min(1)] = v,
            "angle" => e.angle[i.min(1)] = v,
            "gravity" => e.gravity[i.min(1)] = v,
            "spin" => e.spin[i.min(1)] = v,
            "size" => e.size[i.min(1)] = v.clamp(1.0, 256.0),
            "alpha" => e.alpha[i.min(1)] = v.clamp(0.0, 1.0),
            "color" => e.color[i.min(2)] = v.clamp(0.0, 1.0),
            _ => {}
        },
    }
}

/// A drawn wave as the inspector sees it.
struct WaveView {
    fx: waverender::WaveFx,
    sky: Option<(waverender::Sky, [f32; 4])>,
}

fn wave_get(w: &WaveView, layer: usize, key: &str) -> f32 {
    let (name, i) = split_key(key);
    let l = &w.fx.layer[layer.min(waverender::LAYERS - 1)];
    let sky = w.sky.map(|s| s.0).unwrap_or_default();
    match key {
        "wr.add" => return b(w.fx.add != 0),
        "sky.on" => return b(w.sky.is_some()),
        "sky.at" => return sky.at,
        "l.style" => return l.style as f32,
        "l.shape" => return l.shape as f32,
        "l.mirror" => return b(l.mirror != 0),
        "l.count" => return l.count as f32,
        "l.twist" => return l.twist,
        "l.strands" => return l.strands as f32,
        "l.alpha" => return l.alpha,
        "l.glow" => return l.glow,
        "l.y" => return l.y,
        "l.height" => return l.height,
        "l.thickness" => return l.thick,
        "l.waves" => return l.freq,
        "l.speed" => return l.speed,
        "l.phase" => return l.phase,
        "l.tilt" => return l.tilt,
        "l.rise" => return l.rise,
        _ => {}
    }
    match name {
        "wr.area" => w.fx.area[i.min(3)],
        "sky.top" => sky.top[i.min(2)],
        "sky.horizon" => sky.horizon[i.min(2)],
        "sky.bottom" => sky.bottom[i.min(2)],
        "l.color" => l.color[i.min(2)],
        "l.edge" => l.edge[i.min(2)],
        _ => 0.0,
    }
}

fn swatch_of(rgb: [f32; 3]) -> Color {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_rgb_u8(c(rgb[0]), c(rgb[1]), c(rgb[2]))
}

fn row(d: &Def, value: f32, swatch: Color, first: bool, options: Vec<SharedString>) -> StudioField {
    StudioField {
        key: d.key.into(),
        label: d.label.into(),
        group: d.group.into(),
        first,
        last: false,
        kind: d.kind,
        value,
        minimum: d.range.0,
        maximum: d.range.1,
        step: d.range.2,
        unit: d.unit.into(),
        options: ModelRc::new(VecModel::from(if options.is_empty() {
            d.options.iter().map(|o| SharedString::from(*o)).collect()
        } else {
            options
        })),
        swatch,
        thumb: Default::default(),
        hint: d.hint.into(),
        changed: false,
        folds: false,
        open: true,
    }
}

/// Particles' rows.
fn emitter_rows(e: &Emitter) -> Vec<StudioField> {
    EMITTER_DEFS
        .iter()
        .map(|d| {
            let sw = if d.kind == 3 { swatch_of(e.color) } else { Color::default() };
            row(d, emitter_get(e, d.key), sw, false, Vec::new())
        })
        .collect()
}

/// A wave render's sky's rows.
fn sky_rows(w: &WaveView) -> Vec<StudioField> {
    let sky = w.sky.map(|s| s.0).unwrap_or_default();
    SKY_DEFS
        .iter()
        .map(|d| {
            let sw = match d.key {
                "sky.top" => swatch_of(sky.top),
                "sky.horizon" => swatch_of(sky.horizon),
                "sky.bottom" => swatch_of(sky.bottom),
                _ => Color::default(),
            };
            row(d, wave_get(w, 0, d.key), sw, false, Vec::new())
        })
        .collect()
}

/// The whole wave render's rows.
fn wave_rows(w: &WaveView) -> Vec<StudioField> {
    WAVE_DEFS.iter().map(|d| row(d, wave_get(w, 0, d.key), Color::default(), false, Vec::new())).collect()
}

/// One layer's rows: only what its style uses, named for that style.
fn layer_rows(w: &WaveView, layer: usize) -> Vec<StudioField> {
    let Some(l) = w.fx.layer.get(layer) else { return Vec::new() };
    let style = STYLES.get(l.style as usize).copied().unwrap_or("ribbon");
    LAYER_DEFS
        .iter()
        .filter_map(|d| {
            let label = layer_label(d, style)?;
            let sw = match d.key {
                "l.color" => swatch_of(l.color),
                "l.edge" => swatch_of(l.edge),
                _ => Color::default(),
            };
            let mut r = row(d, wave_get(w, layer, d.key), sw, false, Vec::new());
            r.label = label.into();
            Some(r)
        })
        .collect()
}

/// `now` over `was` (1 when there was nothing to compare with).
fn ratio(now: f32, was: f32) -> f32 {
    if was.abs() < 1e-4 { 1.0 } else { now / was }
}

/// Particles' quick sliders: how far each has been taken from how they were (`b`).
fn emitter_quick(e: &Emitter, b: &Emitter) -> Vec<StudioField> {
    EMITTER_QUICK
        .iter()
        .map(|d| {
            let v = match d.key {
                "m.amount" if b.rate > 0.0 => ratio(e.rate, b.rate),
                "m.amount" => ratio(e.max as f32, b.max as f32),
                "m.size" => ratio(e.size[0] + e.size[1], b.size[0] + b.size[1]),
                _ => ratio(e.speed[0] + e.speed[1], b.speed[0] + b.speed[1]),
            };
            row(d, v, Color::default(), false, Vec::new())
        })
        .collect()
}

/// A wave render's quick sliders, against how it was (`b`).
fn wave_quick(w: &WaveView, b: &WaveView) -> Vec<StudioField> {
    let n = (w.fx.layers.max(0) as usize).min(b.fx.layers.max(0) as usize);
    let sum = |v: &WaveView, f: &dyn Fn(&waverender::Layer) -> f32| v.fx.layer.iter().take(n).map(f).sum::<f32>();
    let front = w.fx.layer[(w.fx.layers.max(1) as usize - 1).min(w.fx.layer.len() - 1)].color;
    WAVE_QUICK
        .iter()
        .map(|d| match d.key {
            "m.lively" => {
                let (now, was) = (sum(w, &|l| l.speed.abs()), sum(b, &|l| l.speed.abs()));
                let v = if was > 1e-4 { now / was } else { ratio(sum(w, &|l| l.height), sum(b, &|l| l.height)) };
                row(d, v, Color::default(), false, Vec::new())
            }
            "m.bright" => row(d, ratio(sum(w, &|l| l.alpha + l.glow), sum(b, &|l| l.alpha + l.glow)), Color::default(), false, Vec::new()),
            _ => row(d, 0.0, swatch_of(front), false, Vec::new()),
        })
        .collect()
}

/// The quick rows as they were: every slider at 1, the colour as it was.
fn quick_base(rows: &[StudioField]) -> Vec<StudioField> {
    rows.iter()
        .cloned()
        .map(|mut r| {
            if r.kind == 7 {
                r.value = 1.0;
            }
            r
        })
        .collect()
}

/// A quick slider moved to `v` (or a channel of the shared colour): the values it covers become
/// how they were times `v`.
fn set_quick(app: &AppWindow, key: &str, v: f32) {
    let Some(id) = selected_effect_id(app) else { return };
    let Some(was) = baseline(id) else { return };
    if let Some(mut e) = selected_emitter(app) {
        let Some(b) = Emitter::read(&was) else { return };
        match key {
            "m.amount" => {
                e.max = (b.max as f32 * v).round().clamp(1.0, effects::MAX_SPRITES as f32) as u32;
                e.rate = (b.rate * v).clamp(0.0, 200.0);
            }
            "m.size" => e.size = b.size.map(|s| (s * v).clamp(1.0, 256.0)),
            "m.speed" => e.speed = b.speed.map(|s| s * v),
            _ => return,
        }
        edit_emitter(app, &e);
        return;
    }
    let (Some((_, w)), Some(b)) = (selected_wave(app), wave_view(&was)) else { return };
    use waverender::Edit;
    let num = |x: f32| effects::fmt_num(x);
    let n = w.fx.layers.max(0) as usize;
    let (name, i) = split_key(key);
    edit_wave(app, id, |wr| {
        for k in 0..n {
            let lb = b.fx.layer.get(k).copied().filter(|_| k < b.fx.layers.max(0) as usize);
            match (name, lb) {
                ("m.lively", Some(lb)) => {
                    waverender::edit(wr, Edit::Layer(k, "speed", num(lb.speed * v)));
                    waverender::edit(wr, Edit::Layer(k, "height", num((lb.height * (0.5 + 0.5 * v)).clamp(0.0, 0.5))));
                }
                ("m.bright", Some(lb)) => {
                    waverender::edit(wr, Edit::Layer(k, "alpha", num((lb.alpha * v).clamp(0.0, 1.0))));
                    waverender::edit(wr, Edit::Layer(k, "glow", num((lb.glow * v).clamp(0.0, 1.0))));
                }
                // (one colour for every layer, from the front one's; edges a lighter shade of it)
                ("m.color", _) => {
                    let mut c = w.fx.layer[n - 1].color;
                    c[i.min(2)] = v.clamp(0.0, 1.0);
                    waverender::edit(wr, Edit::Layer(k, "color", waverender::color_text(c)));
                    waverender::edit(wr, Edit::Layer(k, "edge", waverender::color_text(c.map(|x| x + (1.0 - x) * 0.6))));
                }
                _ => {}
            }
        }
    });
}

/// Effect `id` as it was when it was added or first shown since the Studio opened.
fn baseline(id: i32) -> Option<XmlNode> {
    let now = creator::plugin(|p| effects::effect(p, id).cloned());
    ST.with(|st| {
        let mut st = st.borrow_mut();
        if let Some(n) = st.baseline.get(&id) {
            return Some(n.clone());
        }
        let n = now?;
        st.baseline.insert(id, n.clone());
        Some(n)
    })
}

/// A wave render effect's view.
fn wave_view(node: &XmlNode) -> Option<WaveView> {
    let wr = effects::child_element(node, "WaveRender")?;
    Some(WaveView { fx: waverender::read(wr)?, sky: waverender::read_sky(wr) })
}

/// What a folded group holds, in a line: its first few values ("Speed 30–200 px/s" for a range).
fn summary(rows: &[StudioField]) -> String {
    let num = |v: f32| {
        let t = format!("{:.2}", v);
        t.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    // (words get a space before them: "12 px"; signs don't: "250°", "1×", "2/s")
    let with_unit = |v: String, unit: &str| {
        if unit.starts_with(|c: char| c.is_alphabetic()) { format!("{v} {unit}") } else { format!("{v}{unit}") }
    };
    let mut parts = Vec::new();
    let mut i = 0;
    while i < rows.len() && parts.len() < 3 {
        let r = &rows[i];
        i += 1;
        // a range: "<x> from" / "<x> at least" / "<x> at birth", then its other end
        let range = [" from", " at least", " at birth"].iter().find_map(|end| r.label.strip_suffix(end));
        if let (0, Some(name), Some(next)) = (r.kind, range, rows.get(i)) {
            if next.kind == 0 && r.key.strip_suffix(".0").is_some_and(|k| next.key.strip_suffix(".1") == Some(k)) {
                i += 1;
                parts.push(format!("{name} {}", with_unit(format!("{}–{}", num(r.value), num(next.value)), &r.unit)));
                continue;
            }
        }
        match r.kind {
            0 => parts.push(format!("{} {}", r.label, with_unit(num(r.value), &r.unit))),
            1 if r.value > 0.5 => parts.push(r.label.to_string()),
            // (a group's own on/off, off: that's all there is to say)
            1 if i == 1 => parts.push(format!("{}: off", r.label)),
            2 => parts.extend(r.options.row_data(r.value.round().max(0.0) as usize).map(|o| format!("{} {}", r.label, o))),
            _ => {}
        }
    }
    if parts.is_empty() {
        // icon cards: how many, and how many have a picture of the theme's own
        let cards = rows.iter().filter(|r| r.kind == 5).count();
        let own = rows.iter().filter(|r| r.kind == 5 && r.value > 0.5).count();
        if cards > 0 {
            return format!("{cards} icons · {own} with the theme's own picture");
        }
        let buttons: Vec<&str> = rows.iter().filter(|r| r.kind == 4).map(|r| r.label.as_str()).collect();
        if !buttons.is_empty() {
            return buttons.join(" · ");
        }
        return "Click to show".to_string();
    }
    parts.join(" · ")
}

/// What the inspector shows, for remembering folded groups: "wavelayer", "settings:theme"...
fn context_of(key: &str) -> String {
    let head = key.split(':').next().unwrap_or("");
    if head == "settings" {
        format!("settings:{}", key.rsplit(':').next().unwrap_or(""))
    } else {
        head.to_string()
    }
}

// ------------------------------------------------------------------ the page's layers

fn page_no(page: usize) -> u32 {
    page as u32 + 1
}

/// A wave render's sky as a part (`StudioLayer::sub`, `State::hidden_parts`).
const SKY_PART: i32 = -2;

/// A row of the layer list (the rest of its fields plain).
fn item(kind: &str, look: &str, shown: bool, id: i32, title: &str, detail: &str) -> StudioLayer {
    StudioLayer {
        kind: kind.into(),
        look: look.into(),
        shown,
        id,
        title: title.into(),
        detail: detail.into(),
        removable: false,
        over: false,
        sub: -1,
        folds: false,
        open: false,
        up: false,
        down: false,
        tile: 0,
        thumb: Image::default(),
        chip: Color::default(),
        chip2: Color::default(),
        chip3: Color::default(),
        divider: false,
        last_part: false,
    }
}

/// A row's tile shows a gradient: `a` at the top, `b` in the middle, `c` at the bottom.
fn gradient(mut r: StudioLayer, a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> StudioLayer {
    (r.tile, r.chip, r.chip2, r.chip3) = (3, swatch_of(a), swatch_of(b), swatch_of(c));
    r
}

/// What page `page` shows, front first: the icons, its effects (the last added in front; a wave
/// render with its parts under it, its front layer first, its sky last), its picture, its wave.
fn layers(app: &AppWindow, page: usize) -> Vec<StudioLayer> {
    let s = app.global::<Studio>();
    let pages = creator::home_pages();
    let Some((n, src, wave)) = pages.get(page).cloned() else { return Vec::new() };
    let (hidden, parts, folded) = ST.with(|st| {
        let st = st.borrow();
        (st.hidden.clone(), st.hidden_parts.clone(), st.folded.clone())
    });
    let mut out = vec![item("icons", "icons", s.get_show_icons(), 0, "Icons", "Bubbles, page dots")];
    let mut replaced = false;
    let custom = creator::plugin(|p| {
        let ids = effects::page_effects(p, n);
        for (at, &id) in ids.iter().enumerate().rev() {
            let Some(node) = effects::effect(p, id) else { continue };
            let (title, detail, look) = describe(node);
            replaced |= effects::replaces_wave(node);
            let wr = effects::child_element(node, "WaveRender");
            let fx = wr.and_then(waverender::read);
            let sky = wr.and_then(waverender::read_sky).map(|s| s.0);
            let mut row = item("effect", look, !hidden.contains(&id), id, &title, &detail);
            row.divider = at + 1 == ids.len();
            // its tile: a wave render's sky (else its front and back layers), particles' picture
            if let Some(fx) = &fx {
                let n = (fx.layers.max(1) as usize).min(fx.layer.len());
                let (front, back) = (fx.layer[n - 1].color, fx.layer[0].color);
                row = match sky {
                    Some(k) => gradient(row, k.top, k.horizon, k.bottom),
                    None => gradient(row, back, front, back),
                };
            } else if let Some(e) = Emitter::read(node) {
                if let Some(f) = creator::plugin_file(&e.image) {
                    row.thumb = picture(&f.to_string_lossy());
                    row.tile = if row.thumb.size().width > 0 { 1 } else { 0 };
                }
            }
            row.removable = true;
            row.up = at + 1 < ids.len();
            row.down = at > 0;
            row.folds = fx.is_some();
            row.open = row.folds && !folded.contains(&id);
            let open = row.open;
            out.push(row);
            // a wave render's parts, under it: click one to change it
            let (Some(fx), true) = (fx, open) else { continue };
            let count = fx.layers.max(0) as usize;
            for i in (0..count).rev() {
                let style = STYLE_NAMES.get(fx.layer[i].style as usize).copied().unwrap_or("Ribbon");
                let mut r = item("wrlayer", "render", !parts.contains(&(id, i as i32)), id, &format!("Layer {}", i + 1), style);
                (r.tile, r.chip, r.chip2) = (2, swatch_of(fx.layer[i].color), swatch_of(fx.layer[i].edge));
                r.sub = i as i32;
                r.removable = count > 1;
                r.up = i + 1 < count;
                r.down = i > 0;
                out.push(r);
            }
            if let Some(k) = sky {
                let r = item("wrsky", "render", !parts.contains(&(id, SKY_PART)), id, "Sky", "Behind the wave");
                let mut r = gradient(r, k.top, k.horizon, k.bottom);
                r.sub = SKY_PART;
                r.removable = true;
                out.push(r);
            }
            if count < waverender::LAYERS {
                out.push(item("wradd", "render", true, id, "Add a layer", ""));
            }
            if let Some(last) = out.last_mut() {
                last.last_part = true;
            }
        }
        let id = custom_waves::page_wave(p, n)?;
        let node = custom_waves::find(p, id)?;
        Some((id, wave_name(node, id)))
    });
    let file = std::path::Path::new(&src).file_name().map(|f| f.to_string_lossy().into_owned());
    let detail = match file {
        Some(f) if creator::plugin(|p| ps::hides_image(p, n)) => format!("{f} · hidden"),
        Some(f) => f,
        None => "None (the wave shows)".into(),
    };
    let mut pic = item("picture", "picture", s.get_show_picture(), 0, "Page picture", &detail);
    pic.divider = true;
    pic.thumb = picture(&src);
    pic.tile = if pic.thumb.size().width > 0 { 1 } else { 0 };
    out.push(pic);
    out.push(match custom {
        Some((id, name)) if !replaced => {
            let mut r = item("custom", "custom", s.get_show_wave(), id, "Custom wave", &name);
            r.removable = true;
            r
        }
        _ => item("wave", "stock", s.get_show_wave(), 0, "Stock wave", &if replaced { format!("Wave {wave} · off here") } else { format!("Wave {wave}") }),
    });
    out
}

/// A custom wave's name (its `name`, else "Wave <id>").
fn wave_name(node: &XmlNode, id: i32) -> String {
    let name = match node {
        XmlNode::Element { attrs, .. } => attrs.iter().find(|(k, _)| k == "name").map(|(_, v)| v.trim().to_string()),
        _ => None,
    };
    name.filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Wave {id}"))
}

/// An effect's (title, detail, look) for the layer list.
fn describe(node: &XmlNode) -> (String, String, &'static str) {
    let XmlNode::Element { attrs, children, .. } = node else { return ("Effect".into(), String::new(), "effect") };
    let image = attrs.iter().find(|(k, _)| k == "image").map(|(_, v)| v.clone()).unwrap_or_default();
    let has = |n: &str| children.iter().any(|c| matches!(c, XmlNode::Element { name, .. } if name == n));
    if let Some(g) = effects::child_element(node, "WaveRender").and_then(waverender::read) {
        let n = g.layers;
        return ("Wave render".into(), format!("{n} layer{}", if n == 1 { "" } else { "s" }), "render");
    }
    let (title, look) = if has("Emitter") {
        ("Particles", "particles")
    } else if has("Bars") {
        ("Music bars", "effect")
    } else if let Some(a) = vta_core::anim::Anim::read(node) {
        return (anim::anim_title(&a).into(), image, "effect");
    } else if has("Track") {
        ("Animation", "effect")
    } else {
        ("Effect", "effect")
    };
    (title.into(), image, look)
}

// ------------------------------------------------------------------ refreshing the screen

fn refresh_pages(app: &AppWindow) {
    let s = app.global::<Studio>();
    let items: Vec<StudioPageItem> = creator::home_pages()
        .iter()
        .map(|(n, src, wave)| {
            let count = creator::plugin(|p| effects::page_effects(p, *n).len());
            let thumb = picture(src);
            let mut detail = match count {
                0 => format!("Wave {wave}"),
                1 => format!("Wave {wave} · 1 effect"),
                k => format!("Wave {wave} · {k} effects"),
            };
            if count > 0 && creator::page_memory(*n).over() {
                detail += " · over memory";
            }
            StudioPageItem { page: *n as i32, has_thumb: thumb.size().width > 0, thumb, detail: detail.into() }
        })
        .collect();
    s.set_pages(ModelRc::new(VecModel::from(items)));
    s.set_plugin_used(!creator::plugin(|p| p.is_empty()));
}

fn picture(src: &str) -> Image {
    if src.is_empty() {
        return Image::default();
    }
    ST.with(|s| {
        s.borrow_mut()
            .pictures
            .entry(src.to_string())
            .or_insert_with(|| Image::load_from_path(std::path::Path::new(src)).unwrap_or_default())
            .clone()
    })
}

/// The selected layer, if it's an effect: its id.
fn selected_row(app: &AppWindow) -> Option<StudioLayer> {
    let s = app.global::<Studio>();
    s.get_layers().row_data(usize::try_from(s.get_layer()).ok()?)
}

/// The effect picked on the left (or one of its wave layers).
fn selected_effect_id(app: &AppWindow) -> Option<i32> {
    let l = selected_row(app)?;
    matches!(l.kind.as_str(), "effect" | "wrlayer" | "wrsky").then_some(l.id)
}

/// The wave render's layer picked on the left (None: the wave render itself).
fn selected_sub(app: &AppWindow) -> Option<usize> {
    let l = selected_row(app)?;
    (l.kind == "wrlayer").then_some(l.sub.max(0) as usize)
}

/// The wave render's sky row is picked.
fn sky_selected(app: &AppWindow) -> bool {
    selected_row(app).is_some_and(|l| l.kind == "wrsky")
}

/// Picks the row showing effect `id` (with `sub`: that wave layer of it).
fn select_row(app: &AppWindow, id: i32, sub: Option<usize>) {
    let s = app.global::<Studio>();
    let ls = s.get_layers();
    let at = (0..ls.row_count()).find(|&i| {
        let l = ls.row_data(i).unwrap();
        l.id == id
            && match sub {
                Some(n) => l.kind == "wrlayer" && l.sub == n as i32,
                None => l.kind == "effect",
            }
    });
    s.set_layer(at.map_or(-1, |i| i as i32));
    refresh_inspector(app);
}

fn selected_emitter(app: &AppWindow) -> Option<Emitter> {
    let id = selected_effect_id(app)?;
    creator::plugin(|p| effects::effect(p, id).and_then(Emitter::read))
}

fn selected_wave(app: &AppWindow) -> Option<(i32, WaveView)> {
    let id = selected_effect_id(app)?;
    creator::plugin(|p| {
        let wr = effects::child_element(effects::effect(p, id)?, "WaveRender")?;
        Some((id, WaveView { fx: waverender::read(wr)?, sky: waverender::read_sky(wr) }))
    })
}

fn refresh_layers(app: &AppWindow) {
    let page = ST.with(|s| s.borrow().page);
    let s = app.global::<Studio>();
    let mut ls = layers(app, page);
    let effects = ls.iter().filter(|l| l.kind == "effect").count();
    // what each effect takes of the Vita's memory, and the ones that won't show there
    let mem = creator::page_memory(page_no(page));
    let fit = plugin_memory::fits(&mem);
    for l in ls.iter_mut().filter(|l| l.kind == "effect") {
        let Some((_, c)) = mem.effects.iter().find(|(id, _)| *id == l.id) else { continue };
        if let Some(why) = &c.problem {
            l.over = true;
            l.detail = why.into();
        } else if !fit.contains(&l.id) {
            l.over = true;
            l.detail = format!("Won't fit in memory ({})", plugin_memory::human(c.own + c.pool)).into();
        }
    }
    refresh_memory(app, page, &mem);
    // the same thing stays picked when rows come and go (a part folded away: its wave render)
    let picked = selected_row(app);
    let find = |kind: &str, id: i32, sub: i32| ls.iter().position(|l| l.kind == kind && l.id == id && l.sub == sub);
    let at = picked.and_then(|p| {
        find(&p.kind, p.id, p.sub).or_else(|| matches!(p.kind.as_str(), "wrlayer" | "wrsky").then(|| find("effect", p.id, -1)).flatten())
    });
    s.set_layer(at.map_or(-1, |i| i as i32));
    s.set_sub_rows(ls.iter().filter(|l| matches!(l.kind.as_str(), "wrlayer" | "wrsky" | "wradd")).count() as i32);
    s.set_dividers(ls.iter().filter(|l| l.divider).count() as i32);
    s.set_layers(ModelRc::new(VecModel::from(ls)));
    s.set_effect_count(effects as i32);
    s.set_hide_picture(creator::plugin(|p| vta_core::plugin_settings::hides_image(p, page_no(page))));
    s.set_effect_limit(effects::PER_PAGE as i32);
    refresh_inspector(app);
}

/// " Takes 344 KB of the Vita's memory." for effect `id` on the page shown (or why it won't show).
fn memory_note(id: i32) -> String {
    let page = ST.with(|st| st.borrow().page);
    let mem = creator::page_memory(page_no(page));
    let Some((_, c)) = mem.effects.iter().find(|(i, _)| *i == id) else { return String::new() };
    if let Some(why) = &c.problem {
        return format!(" Won't show on the Vita: {why}.");
    }
    if !plugin_memory::fits(&mem).contains(&id) {
        return format!(" Won't show on the Vita: it needs {} and the page is out of memory.", plugin_memory::human(c.own + c.pool));
    }
    match c.own + c.pool {
        0 => String::new(),
        n => format!(" Takes {} of the Vita's memory.", plugin_memory::human(n)),
    }
}

/// The plugin memory the page being edited has free for one more effect (`except`: an effect
/// it replaces, whose memory comes back).
pub(super) fn page_room(except: Option<i32>) -> u64 {
    use plugin_memory::{OWN_BUDGET, PLUGIN_BASE, SHELL_SPARE};
    let page = ST.with(|st| st.borrow().page);
    let mem = creator::page_memory(page_no(page));
    let mine = except.and_then(|id| mem.effects.iter().find(|(i, _)| *i == id)).map_or(0, |(_, c)| c.own);
    let own = mem.own.saturating_sub(mine);
    SHELL_SPARE.saturating_sub(PLUGIN_BASE + own).min(OWN_BUDGET.saturating_sub(own))
}

/// The memory meter: what page `page` (0-based) takes of the Vita's memory for the plugin's
/// pictures, and what that means on the console.
fn refresh_memory(app: &AppWindow, page: usize, mem: &plugin_memory::PageUse) {
    use plugin_memory::{human, page_picture_cost, OWN_BUDGET, PLUGIN_BASE, POOL_BUDGET, SHELL_SPARE, STOCK_WAVE};
    use std::path::Path;
    let s = app.global::<Studio>();
    let n = page_no(page);
    // the stock parts: the page picture, the theme's icons and the wave. The home screen keeps
    // room for them (measured: the spare memory was the same on every page and theme), and has
    // ~2 MB more for anything added; the plugin and its effects come out of that.
    let picture = creator::home_pages()
        .into_iter()
        .find(|(k, _, _)| *k == n)
        .and_then(|(_, f, _)| page_picture_cost(Path::new(&f)))
        .unwrap_or(0);
    let icons: u64 = creator::theme_icon_files().iter().filter_map(|f| page_picture_cost(Path::new(f))).sum();
    let stock = picture + icons + STOCK_WAVE;
    let uses_plugin = !creator::plugin(|p| p.is_empty());
    let added = if uses_plugin { mem.shell_use() } else { 0 };
    let all = stock + SHELL_SPARE;
    s.set_mem_used((stock + added) as f32 / all as f32);
    s.set_mem_base(stock as f32 / all as f32);
    s.set_mem_cap((stock + PLUGIN_BASE + OWN_BUDGET) as f32 / all as f32);
    s.set_mem_pool(mem.pool as f32 / POOL_BUDGET as f32);
    s.set_mem_text(format!("This page: {} of {}", human(stock + added + mem.pool), human(all)).into());
    let mut parts = vec![format!("Picture {}", human(picture))];
    if icons > 0 {
        parts.push(format!("icons {}", human(icons)));
    }
    parts.push(format!("wave {}", human(STOCK_WAVE)));
    if uses_plugin {
        parts.push(format!("plugin {}", human(PLUGIN_BASE)));
        parts.push(format!("effects {}", human(mem.own)));
    }
    parts.push(format!("small pictures {} of {}", human(mem.pool), human(POOL_BUDGET)));
    s.set_mem_pool_text(parts.join(" · ").into());
    // what it means: over (some won't show), else a picture that may not load, else a swipe
    // that hitches, else fine
    let pages = creator::home_pages().len() as u32;
    let hitch: Vec<String> = [n.wrapping_sub(1), n + 1]
        .into_iter()
        .filter(|&k| k >= 1 && k <= pages && creator::swipe_short(n, k))
        .map(|k| k.to_string())
        .collect();
    let big = mem.big_blocks();
    let room = SHELL_SPARE.saturating_sub(added);
    let (level, note) = if mem.over() {
        let over = mem.own.saturating_sub(OWN_BUDGET).max(mem.pool.saturating_sub(POOL_BUDGET));
        (2, format!("Over by {}: what doesn't fit won't show on the Vita.", human(over)))
    } else if mem.effects.iter().any(|(_, c)| c.problem.is_some()) {
        (2, "An effect's picture can't be loaded on the Vita (see its layer).".to_string())
    } else if let Some((_, bytes)) = big.first() {
        (1, format!("An effect needs {} in one piece: once memory is broken up the Vita may not have a piece that big, so keep big pictures under 1 MB.", human(*bytes)))
    } else if !hitch.is_empty() {
        let pl = if hitch.len() == 1 { "page" } else { "pages" };
        (1, format!("Swiping to {pl} {}: the two pages don't fit in memory together, so the new page's effects come in a moment late (the swipe itself stays smooth).", hitch.join(" and ")))
    } else {
        (0, format!("Runs smoothly. {} left for effects.", human(room.min(OWN_BUDGET.saturating_sub(mem.own)))))
    };
    s.set_mem_level(level);
    s.set_mem_note(note.into());
}

/// Puts rows in the inspector: rebuilt when what it shows changed, else only the values (so a
/// slider being dragged stays put).
/// Shows `rows` in the inspector (`key`: what they are; the same key keeps the rows, so a
/// slider being dragged isn't rebuilt). With `base` (the rows as they were), changed values get a
/// reset arrow. Each group is one box; the first is open, the others fold away to a summary.
fn show_rows(app: &AppWindow, key: String, mut rows: Vec<StudioField>, base: Option<Vec<StudioField>>) {
    let base: HashMap<String, StudioField> = base.unwrap_or_default().into_iter().map(|r| (r.key.to_string(), r)).collect();
    for r in rows.iter_mut() {
        let Some(b) = base.get(r.key.as_str()) else { continue };
        r.changed = match r.kind {
            3 => b.swatch != r.swatch,
            0 | 1 | 2 => (b.value - r.value).abs() > 1e-4,
            7 => (b.value - r.value).abs() > 0.005,
            _ => false,
        };
    }
    app.global::<Studio>().set_any_changed(rows.iter().any(|r| r.changed));
    let ctx = context_of(&key);
    let mut groups: Vec<SharedString> = Vec::new();
    for r in &rows {
        if !groups.contains(&r.group) {
            groups.push(r.group.clone());
        }
    }
    let fold = groups.len() > 1;
    let flipped = ST.with(|st| st.borrow().flipped.clone());
    let mut shown = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        let default_open = gi == 0 || (gi == 1 && groups[0] == QUICK);
        let open = !fold || (default_open != flipped.contains(&(ctx.clone(), g.to_string())));
        let rs: Vec<StudioField> = rows.iter().filter(|r| &r.group == g).cloned().collect();
        if open {
            shown.extend(rs.into_iter().map(|mut r| {
                (r.folds, r.open) = (fold, true);
                r
            }));
        } else {
            let mut r = rs[0].clone();
            (r.kind, r.label, r.hint) = (6, summary(&rs).into(), "".into());
            (r.folds, r.open, r.changed) = (true, false, rs.iter().any(|r| r.changed));
            shown.push(r);
        }
    }
    // (each group is one box: its first and last rows close it)
    for i in 0..shown.len() {
        shown[i].first = i == 0 || shown[i - 1].group != shown[i].group;
        shown[i].last = i + 1 == shown.len() || shown[i + 1].group != shown[i].group;
    }
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.base_rows = base;
        st.view_rows = rows;
        let model = st.fields.clone();
        let same = model.row_count() == shown.len()
            && shown.iter().enumerate().all(|(i, r)| model.row_data(i).is_some_and(|o| o.key == r.key && o.kind == r.kind));
        if st.inspector_key != key || !same {
            st.inspector_key = key;
            model.set_vec(shown);
            return;
        }
        for (i, r) in shown.into_iter().enumerate() {
            let old = model.row_data(i).unwrap();
            if old.value != r.value
                || old.swatch != r.swatch
                || old.changed != r.changed
                || old.label != r.label
                || old.options.row_count() != r.options.row_count()
            {
                model.set_row_data(i, r);
            }
        }
    });
}

/// One change in the Studio: what it was, and the plugin parts from the other side of it.
struct Step {
    name: String,
    state: (vta_core::theme::PluginData, std::collections::BTreeMap<String, String>),
}

/// How many changes can be taken back.
const UNDO_STEPS: usize = 200;

/// Runs `change` as one undo step called `name` (if it changes anything). With `merge`, more of
/// the same within a moment joins the step before (a slider drag is one step, not hundreds).
fn recorded(app: &AppWindow, name: String, merge: Option<&str>, change: impl FnOnce()) {
    let before = creator::plugin_state();
    change();
    let now = Instant::now();
    let joins = ST.with(|st| {
        let mut st = st.borrow_mut();
        let joins = merge.is_some()
            && !st.undo.is_empty()
            && st.last_step.as_ref().is_some_and(|(k, t)| Some(k.as_str()) == merge && now.duration_since(*t).as_secs_f32() < 1.5);
        st.last_step = merge.map(|k| (k.to_string(), now));
        joins
    });
    if joins || creator::plugin_state() == before {
        return;
    }
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.undo.push(Step { name, state: before });
        if st.undo.len() > UNDO_STEPS {
            st.undo.remove(0);
        }
        st.redo.clear();
    });
    show_history(app);
}

/// The last change taken back (`back`), or the last one taken back put back again.
fn undo_redo(app: &AppWindow, back: bool) {
    let Some(step) = ST.with(|st| {
        let mut st = st.borrow_mut();
        st.last_step = None;
        if back { st.undo.pop() } else { st.redo.pop() }
    }) else {
        return;
    };
    let other = Step { name: step.name, state: creator::plugin_state() };
    ST.with(|st| {
        let mut st = st.borrow_mut();
        if back { st.redo.push(other) } else { st.undo.push(other) }
    });
    creator::set_plugin_state(app, step.state);
    refresh_all(app);
    show_history(app);
}

/// The Undo and Redo buttons, named for what they'd take back or put back.
fn show_history(app: &AppWindow) {
    let (u, r) = ST.with(|st| {
        let st = st.borrow();
        (st.undo.last().map(|s| s.name.clone()), st.redo.last().map(|s| s.name.clone()))
    });
    let s = app.global::<Studio>();
    s.set_undo_name(u.unwrap_or_default().into());
    s.set_redo_name(r.unwrap_or_default().into());
}

/// An inspector row's name (by key), for naming a change.
fn field_label(key: &str) -> Option<String> {
    ST.with(|st| st.borrow().view_rows.iter().find(|r| r.key == key).map(|r| r.label.to_string()))
}

/// A layer row's name, for naming a change ("layer 2", "Particles").
fn row_title(app: &AppWindow, i: i32) -> String {
    let s = app.global::<Studio>();
    usize::try_from(i)
        .ok()
        .and_then(|i| s.get_layers().row_data(i))
        .map(|l| if l.kind == "wrlayer" { l.title.to_lowercase() } else { l.title.to_string() })
        .unwrap_or_default()
}

/// An inspector group folded away or shown.
fn toggle_group(app: &AppWindow, group: &str) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        let k = (context_of(&st.inspector_key), group.to_string());
        if !st.flipped.remove(&k) {
            st.flipped.insert(k);
        }
    });
    refresh_inspector(app);
}

/// Rows as they read in the plugin settings the Studio opened with.
fn opened(rows: impl FnOnce(&vta_core::theme::PluginData) -> Vec<StudioField>) -> Option<Vec<StudioField>> {
    ST.with(|st| st.borrow().opened.as_ref().map(rows))
}

/// A value back to how it was. A switch or a "follows" choice brings back the values under it
/// too (its amount and colour), as they were.
fn reset_field(app: &AppWindow, key: &str) {
    reset_one(app, key);
    let under = match key {
        "sh.on" => Some("sh.".to_string()),
        k if k.starts_with("mu.") && k.ends_with(".band") => Some(k.trim_end_matches("band").to_string()),
        _ => None,
    };
    if let Some(prefix) = under {
        let mut keys: Vec<String> = ST.with(|st| st.borrow().base_rows.keys().filter(|k| k.starts_with(&prefix) && *k != key).cloned().collect());
        keys.sort();
        for k in keys {
            reset_one(app, &k);
        }
    }
}

fn reset_one(app: &AppWindow, key: &str) {
    let Some(b) = ST.with(|st| st.borrow().base_rows.get(key).cloned()) else { return };
    // (only when it differs: a value that's already as it was isn't set again)
    let now = ST.with(|st| st.borrow().view_rows.iter().find(|r| r.key == key).cloned());
    if now.as_ref().is_some_and(|n| !n.changed) {
        return;
    }
    if b.kind == 3 {
        let c = b.swatch;
        set_colour(app, key, [c.red() as f32 / 255.0, c.green() as f32 / 255.0, c.blue() as f32 / 255.0]);
    } else {
        set_field(app, key, b.value);
    }
}

/// Every changed value shown back to how it was (a layer's style first: it decides the rest).
fn reset_all(app: &AppWindow) {
    let mut keys: Vec<String> = ST.with(|st| st.borrow().view_rows.iter().filter(|r| r.changed).map(|r| r.key.to_string()).collect());
    // (what decides the rest goes first: a layer's style, switches, what music follows)
    keys.sort_by_key(|k| !(k == "l.style" || k == "sh.on" || k == "cw.base" || k.ends_with(".band")));
    for k in keys {
        reset_field(app, &k);
    }
}

fn refresh_inspector(app: &AppWindow) {
    let s = app.global::<Studio>();
    // (a picked layer is the page's: the inspector is back on the page)
    if s.get_layer() >= 0 {
        s.set_scope(0);
    }
    s.set_fields(ModelRc::from(ST.with(|st| st.borrow().fields.clone())));
    s.set_show_area(false);
    let vary = selected_emitter(app).is_some() || (selected_wave(app).is_some() && selected_sub(app).is_none() && !sky_selected(app));
    // (a moving picture can be saved as a preset too, its picture with it)
    let moving = anim::selected_anim(app).is_some_and(|a| !a.is_video() && !a.stream && a.frames <= 1);
    s.set_effect_tools(vary || moving);
    s.set_effect_vary(vary);
    if let Some(e) = selected_emitter(app) {
        let was = baseline(e.id).as_ref().and_then(Emitter::read);
        let mut rows = was.as_ref().map(|b| emitter_quick(&e, b)).unwrap_or_default();
        let mut base = quick_base(&rows);
        rows.extend(emitter_rows(&e));
        rows.extend(anim::emitter_timing_rows(&e));
        base.extend(was.as_ref().map(emitter_rows).unwrap_or_default());
        base.extend(was.as_ref().map(anim::emitter_timing_rows).unwrap_or_default());
        show_rows(app, format!("emitter:{}:{}:{}", e.id, e.timing.song, e.timing.to.is_some()), rows, Some(base));
        s.set_inspector_title("Particles".into());
        s.set_inspector_note(format!("Picture: {}.{}", e.image, memory_note(e.id)).into());
        s.set_area_hint("Drag the round handle to move where they start, the square one to resize it.".into());
        s.set_picture_label("Change picture".into());
        s.set_show_area(true);
        s.set_area_x(e.area[0]);
        s.set_area_y(e.area[1]);
        s.set_area_w(e.area[2]);
        s.set_area_h(e.area[3]);
        return;
    }
    if anim::inspect(app) {
        return;
    }
    if let Some((id, w)) = selected_wave(app) {
        let was = baseline(id).as_ref().and_then(wave_view);
        if sky_selected(app) && w.sky.is_some() {
            let base = was.as_ref().filter(|b| b.sky.is_some()).map(sky_rows);
            show_rows(app, format!("wavesky:{id}"), sky_rows(&w), base);
            s.set_inspector_title("Wave render · sky".into());
            s.set_inspector_note("A colour gradient behind the wave: the top, the horizon and the bottom.".into());
            return;
        }
        let Some(layer) = selected_sub(app).filter(|&l| l < w.fx.layers.max(1) as usize) else {
            // the wave render itself: its sky, its layers, where it's drawn
            let mut rows = was.as_ref().map(|b| wave_quick(&w, b)).unwrap_or_default();
            let mut base = quick_base(&rows);
            // (the shared colour as it was: the front layer's then)
            if let (Some(b), Some(c)) = (&was, base.iter_mut().find(|r| r.key == "m.color")) {
                c.swatch = swatch_of(b.fx.layer[(b.fx.layers.max(1) as usize - 1).min(b.fx.layer.len() - 1)].color);
            }
            rows.extend(wave_rows(&w));
            base.extend(was.as_ref().map(wave_rows).unwrap_or_default());
            show_rows(app, format!("wave:{id}:{}:{}", w.sky.is_some(), w.fx.layers), rows, Some(base));
            s.set_inspector_title("Wave render".into());
            let mut note = "Drawn by the plugin in place of the stock wave. Click one of its layers on the left to change how it looks.".to_string();
            note += &memory_note(id);
            s.set_inspector_note(note.into());
            return;
        };
        let l = w.fx.layer[layer];
        let style = STYLES.get(l.style as usize).copied().unwrap_or("ribbon");
        // (a layer that's new since: nothing to go back to)
        let base = was.as_ref().filter(|b| layer < b.fx.layers.max(1) as usize).map(|b| layer_rows(b, layer));
        show_rows(app, format!("wavelayer:{id}:{layer}:{style}"), layer_rows(&w, layer), base);
        s.set_inspector_title(format!("Wave render · layer {}", layer + 1).into());
        let music: Vec<String> = [
            (l.amp_band, "swing"),
            (l.glow_band, "glow"),
            (l.col_band as i32, "colour"),
            (l.spd_band as i32, "speed"),
            (l.rip_band as i32, "ripples"),
        ]
        .iter()
        .filter(|(band, _)| *band > 0)
        .map(|(band, what)| format!("{what} ({})", band_name(*band)))
        .collect();
        let mut note = "Layers are drawn back to front: layer 1 is at the back.".to_string();
        if !music.is_empty() {
            note += &format!(" Follows the music: {}.", music.join(", "));
        }
        s.set_inspector_note(note.into());
        return;
    }
    let page = ST.with(|st| st.borrow().page) + 1;
    if s.get_scope() == 1 {
        let base = opened(studio_settings::theme_rows_in);
        show_rows(app, "settings:theme".into(), studio_settings::theme_rows(), base);
        s.set_inspector_title("Whole theme".into());
        s.set_inspector_note("These apply to every page of the theme.".into());
        return;
    }
    let stock = creator::home_pages().get(page - 1).map(|p| p.2).unwrap_or(0);
    let layer = usize::try_from(s.get_layer()).ok().and_then(|i| s.get_layers().row_data(i));
    let pg = page as u32;
    let (rows, base) = match &layer {
        Some(l) if l.kind == "custom" => (studio_settings::wave_rows(pg), opened(|p| studio_settings::wave_rows_in(p, pg))),
        Some(l) if l.kind == "picture" => (studio_settings::picture_rows(pg), opened(|p| studio_settings::picture_rows_in(p, pg))),
        Some(l) if l.kind == "icons" => (studio_settings::icons_rows(), None),
        None => (studio_settings::page_rows(pg), opened(|p| studio_settings::page_rows_in(p, pg))),
        _ => (Vec::new(), None),
    };
    let kind = layer.as_ref().map(|l| l.kind.to_string()).unwrap_or_default();
    show_rows(app, format!("settings:{page}:{kind}"), rows, base);
    let (title, note) = match layer {
        Some(l) if l.kind == "wave" && l.detail.ends_with("off here") => (
            "Stock wave".to_string(),
            "The wave render takes its place on this page.".to_string(),
        ),
        Some(l) if l.kind == "wave" => (
            "Stock wave".to_string(),
            format!("Stock wave {stock}, set on the creator's Home Pages tab. To change it, add a custom wave or a wave render."),
        ),
        Some(l) if l.kind == "custom" => (
            "Custom wave".to_string(),
            format!("The Vita's own wave with your values. Without the plugin: stock wave {stock}."),
        ),
        Some(l) if l.kind == "picture" => (
            "Page picture".to_string(),
            "Chosen on the creator's Home Pages tab.".to_string(),
        ),
        Some(l) if l.kind == "icons" => (
            "Icons".to_string(),
            "Hiding them here only affects the preview. With the plugin, the theme can also give these system apps their own icons.".to_string(),
        ),
        Some(l) => (
            l.title.to_string(),
            "Can't be edited here yet; it stays as it is.".to_string(),
        ),
        None => (
            format!("Page {page}"),
            "This page's own settings. Pick a layer on the left to change it, or Add to put something new on the page.".to_string(),
        ),
    };
    s.set_inspector_title(title.into());
    s.set_inspector_note(note.into());
}

fn band_name(band: i32) -> String {
    let i = band - 1;
    match waverender::BANDS.get(i.max(0) as usize) {
        Some(n) if i >= 0 => n.to_string(),
        _ => format!("bar {}", i - waverender::BANDS.len() as i32),
    }
}

/// After a reset: nothing is selected any more (its layer may be gone), and everything shows
/// the new state.
/// The colour picker's Apply on a studio colour row: its red, green and blue (0..1).
pub(crate) fn colour_picked(app: &AppWindow, key: &str, rgb: [f32; 3]) {
    let name = format!("Change {}", field_label(key).unwrap_or_else(|| "a colour".into()));
    recorded(app, name, None, || set_colour(app, key, rgb));
}

fn set_colour(app: &AppWindow, key: &str, rgb: [f32; 3]) {
    for (part, v) in studio_settings::colour_parts(key).iter().zip(rgb) {
        set_field(app, part, v);
    }
}

pub(crate) fn reset_done(app: &AppWindow) {
    app.global::<Studio>().set_layer(-1);
    refresh_all(app);
}

fn refresh_all(app: &AppWindow) {
    refresh_pages(app);
    refresh_layers(app);
}

// ------------------------------------------------------------------ actions

pub fn open(app: &AppWindow) {
    let s = app.global::<Studio>();
    s.set_theme_title(creator::theme_title(app).into());
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.page = st.page.min(creator::home_pages().len().saturating_sub(1));
        st.stage_key = (usize::MAX, 0, 0);
        st.pictures.clear();
        st.stage.forget_pictures();
        st.hidden.clear();
        st.inspector_key.clear();
        st.baseline.clear();
        st.opened = Some(creator::plugin_state().0);
        st.undo.clear();
        st.redo.clear();
        st.last_step = None;
    });
    show_history(app);
    s.set_show_icons(true);
    s.set_show_picture(true);
    s.set_show_wave(true);
    s.set_adding(false);
    let page = ST.with(|st| st.borrow().page);
    s.set_page(page as i32);
    s.set_layer(-1);
    refresh_all(app);
    pick_first_effect(app);
    app.global::<Shell>().set_page(crate::Page::Studio);
    video::check_music(app);
}

/// Picks the page's first effect (front first), if it has one (the list is the page's already).
fn pick_first_effect(app: &AppWindow) {
    let s = app.global::<Studio>();
    let ls = s.get_layers();
    if let Some(i) = (0..ls.row_count()).find(|&i| ls.row_data(i).is_some_and(|l| l.kind == "effect")) {
        s.set_layer(i as i32);
        refresh_inspector(app);
    }
}

/// An example's picture, tinted the way the effect shows it.
fn png_image(bytes: &[u8], tint: [f32; 3]) -> Image {
    let Ok(img) = image::load_from_memory(bytes) else { return Image::default() };
    let mut rgba = img.to_rgba8();
    for p in rgba.pixels_mut() {
        for c in 0..3 {
            p[c] = (p[c] as f32 * tint[c]).round() as u8;
        }
    }
    let (w, h) = rgba.dimensions();
    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(rgba.as_raw(), w, h))
}

/// A wave preset's card picture: two seconds in, on its sky, drawn by the plugin's code.
fn preset_thumb(p: &waverender::Preset) -> Image {
    effect_thumb(&p.effect())
}

/// A wave render effect's card picture.
fn effect_thumb(effect: &XmlNode) -> Image {
    let XmlNode::Element { children, .. } = effect else { return Image::default() };
    let Some(g) = waverender::read(&children[0]) else { return Image::default() };
    let sky = waverender::read_sky(&children[0]).map(|s| s.0);
    let Some(mut sim) = waverender::WaveSim::new(&g) else { return Image::default() };
    waverender::set_music(Some(2.0));
    sim.step(2.0);
    let (w, h, px) = sim.draw();
    waverender::set_music(None);
    let mut out = Vec::with_capacity(px.len());
    for y in 0..h {
        for x in 0..w {
            let back = sky
                .map(|s| waverender::sky_at(&s, (x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32))
                .unwrap_or([0.02, 0.02, 0.05]);
            let i = ((y * w + x) * 4) as usize;
            let a = px[i + 3] as f32 / 255.0;
            for c in 0..3 {
                out.push(((px[i + c] as f32 / 255.0 * a + back[c] * (1.0 - a)) * 255.0).round() as u8);
            }
            out.push(255);
        }
    }
    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&out, w, h))
}

fn select_page(app: &AppWindow, i: i32) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.page = i.max(0) as usize;
    });
    let s = app.global::<Studio>();
    // (picking a page shows its settings: the page's, the theme's and the system icons)
    s.set_layer(-1);
    s.set_page(i);
    refresh_layers(app);
    pick_first_effect(app);
}

/// Before effect `id` is changed: when other pages show it too (one shared definition), the
/// page shown gets its own copy, so the change stays on this page. The id to change.
fn own_effect(app: &AppWindow, id: i32) -> i32 {
    let page = page_no(ST.with(|s| s.borrow().page));
    let shared = creator::plugin(|p| p.backgrounds.keys().any(|pg| *pg != page && effects::page_effects(p, *pg).contains(&id)));
    if !shared {
        return id;
    }
    let new = creator::edit_plugin(app, |p, _| effects::own_copy(p, page, id));
    if new != id {
        ST.with(|st| {
            let mut st = st.borrow_mut();
            if let Some(b) = st.baseline.get(&id).cloned() {
                st.baseline.insert(new, b);
            }
            if st.hidden.contains(&id) {
                st.hidden.insert(new);
            }
            let parts: Vec<(i32, i32)> = st.hidden_parts.iter().filter(|(e, _)| *e == id).map(|(_, k)| (new, *k)).collect();
            st.hidden_parts.extend(parts);
            if st.folded.contains(&id) {
                st.folded.insert(new);
            }
        });
        // (the rows keep their place, under the new id)
        let ls = app.global::<Studio>().get_layers();
        for i in 0..ls.row_count() {
            if let Some(mut l) = ls.row_data(i).filter(|l| l.id == id && matches!(l.kind.as_str(), "effect" | "wrlayer" | "wrsky" | "wradd")) {
                l.id = new;
                ls.set_row_data(i, l);
            }
        }
    }
    new
}

fn edit_emitter(app: &AppWindow, e: &Emitter) {
    let mut e = e.clone();
    e.id = own_effect(app, e.id);
    creator::edit_plugin(app, |p, _| {
        if let Some(n) = effects::effect_mut(p, e.id) {
            e.write(n);
        }
    });
}

fn edit_wave(app: &AppWindow, id: i32, f: impl FnOnce(&mut XmlNode)) {
    let id = own_effect(app, id);
    creator::edit_plugin(app, |p, _| {
        if let Some(wr) = effects::effect_mut(p, id).and_then(|n| effects::child_element_mut(n, "WaveRender")) {
            f(wr);
        }
    });
}

fn set_field(app: &AppWindow, key: &str, v: f32) {
    if !v.is_finite() {
        return;
    }
    match key {
        "preset.save" => return open_save_page_preset(app),
        "preset.apply" => return open_apply_page_preset(app),
        _ => {}
    }
    let page = ST.with(|st| st.borrow().page);
    if studio_settings::set(app, page_no(page), key, v) {
        refresh_all(app);
        return;
    }
    if key.starts_with("m.") {
        set_quick(app, key, v);
        refresh_layers(app);
        return;
    }
    if anim::set_field(app, key, v) {
        refresh_inspector(app);
        return;
    }
    if let Some(mut e) = selected_emitter(app) {
        emitter_put(&mut e, key, v);
        edit_emitter(app, &e);
        refresh_inspector(app);
        return;
    }
    let Some((id, w)) = selected_wave(app) else { return };
    use waverender::Edit;
    let layer = selected_sub(app).unwrap_or(0).min(waverender::LAYERS - 1);
    let l = w.fx.layer[layer];
    let (name, i) = split_key(key);
    let num = |x: f32| effects::fmt_num(x);
    let rgb = |mut c: [f32; 3]| {
        c[i.min(2)] = v.clamp(0.0, 1.0);
        waverender::color_text(c)
    };
    let sky = w.sky.map(|s| s.0).unwrap_or_default();
    match key {
        "wr.add" => edit_wave(app, id, |wr| waverender::edit(wr, Edit::Add(v > 0.5))),
        "sky.on" => edit_wave(app, id, |wr| {
            if v > 0.5 {
                waverender::edit(wr, Edit::Sky("at", "0.6".into()));
            } else {
                remove_sky(wr);
            }
        }),
        "sky.at" => edit_wave(app, id, |wr| waverender::edit(wr, Edit::Sky("at", num(v.clamp(0.01, 0.99))))),
        "l.style" => edit_wave(app, id, |wr| {
            waverender::edit(wr, Edit::Layer(layer, "style", STYLES[(v.round() as usize).min(STYLES.len() - 1)].into()))
        }),
        "l.shape" => edit_wave(app, id, |wr| {
            waverender::edit(wr, Edit::Layer(layer, "shape", SHAPES[(v.round() as usize).min(SHAPES.len() - 1)].into()))
        }),
        "l.mirror" => edit_wave(app, id, |wr| waverender::edit(wr, Edit::Layer(layer, "mirror", if v > 0.5 { "1" } else { "0" }.into()))),
        _ => {
            let text = match name {
                "wr.area" => {
                    let mut a = w.fx.area;
                    a[i.min(3)] = v;
                    // (the plugin ignores an area outside 64..960 x 32..544)
                    a[2] = a[2].clamp(64.0, 960.0);
                    a[3] = a[3].clamp(32.0, 544.0);
                    edit_wave(app, id, |wr| waverender::edit(wr, Edit::Area(a)));
                    refresh_inspector(app);
                    return;
                }
                "sky.top" => Some(("sky", "top", rgb(sky.top))),
                "sky.horizon" => Some(("sky", "horizon", rgb(sky.horizon))),
                "sky.bottom" => Some(("sky", "bottom", rgb(sky.bottom))),
                "l.color" => Some(("layer", "color", rgb(l.color))),
                "l.edge" => Some(("layer", "edge", rgb(l.edge))),
                _ => {
                    let attr = match key {
                        "l.count" => "count",
                        "l.twist" => "twist",
                        "l.strands" => "strands",
                        "l.alpha" => "alpha",
                        "l.glow" => "glow",
                        "l.y" => "y",
                        "l.height" => "height",
                        "l.thickness" => "thickness",
                        "l.waves" => "waves",
                        "l.speed" => "speed",
                        "l.phase" => "phase",
                        "l.tilt" => "tilt",
                        "l.rise" => "rise",
                        _ => return,
                    };
                    let v = if matches!(attr, "count" | "strands") { v.round() } else { v };
                    Some(("layer", attr, num(v)))
                }
            };
            if let Some((place, attr, text)) = text {
                edit_wave(app, id, |wr| {
                    if place == "sky" {
                        waverender::edit(wr, Edit::Sky(attr, text))
                    } else {
                        waverender::edit(wr, Edit::Layer(layer, attr, text))
                    }
                });
            }
        }
    }
    refresh_layers(app);
}

/// The example's picture, under a name the theme doesn't already use for something else.
fn example_picture(ex: &effects::Example) -> Result<String, String> {
    let dir = std::env::temp_dir().join("vta_studio");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ours = dir.join(format!("{}.png", ex.key));
    std::fs::write(&ours, ex.picture_png()).map_err(|e| e.to_string())?;
    let (stem, ext) = ex.image.rsplit_once('.').unwrap_or((ex.image, "png"));
    for k in 1.. {
        let name = if k == 1 { ex.image.to_string() } else { format!("{stem}_{k}.{ext}") };
        match creator::plugin_file(&name) {
            None => return Ok(name),
            Some(p) if p == ours => return Ok(name),
            Some(p) if std::fs::read(&p).ok() == std::fs::read(&ours).ok() => return Ok(name),
            Some(_) => continue,
        }
    }
    unreachable!()
}

fn add_particles(app: &AppWindow, ex: &Example, coloured: bool) {
    let page = page_no(ST.with(|s| s.borrow().page));
    let name = match example_picture(ex) {
        Ok(n) => n,
        Err(e) => return crate::show_toast(app, &format!("Couldn't make the example's picture: {e}"), true),
    };
    let ours = std::env::temp_dir().join("vta_studio").join(format!("{}.png", ex.key));
    let known = creator::plugin_file(&name).is_some();
    let added = creator::edit_plugin(app, |p, files| {
        let mut node = ex.node(&name);
        if coloured {
            recolour(&mut node, &page_palette());
        }
        let r = effects::add_effect(p, page, node);
        if r.is_ok() && !known {
            files.insert(name.clone(), ours.to_string_lossy().into_owned());
        }
        r
    });
    after_add(app, added);
}

/// The user's preset `key` added to the page (particles bring their picture).
fn add_my_preset(app: &AppWindow, kind: &str, key: &str) {
    let Some((mut node, pic)) = option_effect(kind, key) else { return };
    if kind == "render" {
        return add_wave_render(app, node);
    }
    let Some(pic) = pic else { return };
    let unstamp = |image: &str| image.split_once('_').filter(|(t, _)| t.chars().all(|c| c.is_ascii_digit())).map_or(image.to_string(), |(_, n)| n.to_string());
    let name;
    if let Some(mut e) = Emitter::read(&node) {
        name = theme_picture_name(&unstamp(&e.image), &pic);
        e.image = name.clone();
        e.write(&mut node);
    } else if let Some(mut a) = vta_core::anim::Anim::read(&node) {
        name = theme_picture_name(&unstamp(&a.image), &pic);
        a.image = name.clone();
        a.write(&mut node);
    } else {
        return;
    }
    let page = page_no(ST.with(|s| s.borrow().page));
    let known = creator::plugin_file(&name).is_some();
    let added = creator::edit_plugin(app, |p, files| {
        let r = effects::add_effect(p, page, node);
        if r.is_ok() && !known {
            files.insert(name.clone(), pic.to_string_lossy().into_owned());
        }
        r
    });
    after_add(app, added);
}

fn add_wave_render(app: &AppWindow, node: XmlNode) {
    let page = page_no(ST.with(|s| s.borrow().page));
    let added = creator::edit_plugin(app, |p, _| effects::add_effect(p, page, node));
    after_add(app, added);
}

/// Gives the page a custom wave: a new one from stock wave `stock`, or the theme's wave `share`.
fn add_custom_wave(app: &AppWindow, stock: Option<usize>, share: Option<i32>) {
    let page = page_no(ST.with(|s| s.borrow().page));
    creator::edit_plugin(app, |p, _| {
        let id = match (stock, share) {
            (_, Some(id)) => id,
            (Some(n), None) => ps::new_custom_wave(p, n),
            _ => return,
        };
        ps::set_page_wave(p, page, Some(id));
    });
    refresh_pages(app);
    refresh_layers(app);
    let s = app.global::<Studio>();
    let ls = s.get_layers();
    let i = (0..ls.row_count()).find(|&i| ls.row_data(i).is_some_and(|l| l.kind == "custom"));
    s.set_layer(i.map_or(-1, |i| i as i32));
    refresh_inspector(app);
}

// ------------------------------------------------------------------ the Add picker

/// What can go on the page now: (key, title, about, why not).
fn add_kinds(page: u32) -> Vec<StudioAddKind> {
    creator::plugin(|p| {
        let count = effects::page_effects(p, page).len();
        let full = if count >= effects::PER_PAGE {
            Some(format!("This page already shows {} effects, the most it can.", effects::PER_PAGE))
        } else if effects::all_effects(p).len() >= effects::MAX_EFFECTS {
            Some(format!("The theme already has {} effects, the most it can.", effects::MAX_EFFECTS))
        } else {
            None
        };
        let custom = custom_waves::page_wave(p, page).filter(|id| custom_waves::find(p, *id).is_some());
        let render = effects::page_wave_render(p, page);
        let replaced = effects::page_wave_replacement(p, page);
        let kind = |key: &str, title: &str, about: &str, why: Option<String>| StudioAddKind {
            key: key.into(),
            title: title.into(),
            about: about.into(),
            enabled: why.is_none(),
            reason: why.unwrap_or_default().into(),
        };
        vec![
            kind("particles", "Particles", "Petals, snow, sparkles and more, over the page.", full.clone()),
            kind("anim", "Animation", "Your pictures moving, scrolling tiles, a flip-book animation, or a video.", full.clone()),
            kind("bars", "Music bars", "Bars that rise and fall with the theme's music.", full.clone()),
            kind(
                "render",
                "Wave render",
                "The plugin draws its own wave in place of the stock one: sheets, lines, bars, music.",
                if render.is_some() {
                    Some("This page already has a wave render. Remove it to add another.".into())
                } else if custom.is_some() {
                    Some("This page has a custom wave. A page shows one or the other: remove the custom wave first.".into())
                } else {
                    full
                },
            ),
            kind(
                "custom",
                "Custom wave",
                "The Vita's own wave with your colours, light and motion.",
                if custom.is_some() {
                    Some("This page already has a custom wave. Remove it to add another.".into())
                } else if replaced.is_some() {
                    Some("This page has a wave render. A page shows one or the other: remove the wave render first.".into())
                } else {
                    None
                },
            ),
        ]
    })
}

thread_local! {
    /// The stock waves' preview pictures (made once).
    static STOCK_THUMBS: RefCell<Vec<Image>> = const { RefCell::new(Vec::new()) };
}

/// Stock wave `n`'s picture: a moment of it moving, drawn by the Vita's wave code.
fn stock_thumb(n: usize) -> Image {
    STOCK_THUMBS.with(|t| {
        let mut t = t.borrow_mut();
        if t.is_empty() {
            t.extend((0..=30).map(|k| values_thumb(WaveValues::stock(k))));
        }
        t.get(n.min(30)).cloned().unwrap_or_default()
    })
}

fn option(key: String, name: String, about: String, thumb: Image) -> StudioExample {
    StudioExample { key: key.into(), name: name.into(), about: about.into(), thumb, mine: false }
}

/// The starting points for `kind`: Blank first, then the examples.
fn add_options(page: usize, kind: &str) -> Vec<StudioExample> {
    match kind {
        "anim" | "bars" | "anim-pic" | "anim-motion" => anim::add_options(kind),
        "particles" => {
            let mut out = my_options("particles");
            let tint = |ex: &Example| {
                option_effect("particles", ex.key).and_then(|(n, _)| Emitter::read(&n)).map_or((ex.emitter)().color, |e| e.color)
            };
            out.extend(
                std::iter::once(&BLANK)
                    .chain(EXAMPLES.iter())
                    .map(|ex| option(ex.key.into(), ex.name.into(), ex.about.into(), png_image(&ex.picture_png(), tint(ex)))),
            );
            out
        }
        "render" => {
            let coloured = ST.with(|st| st.borrow().use_colours);
            let blank = option_effect("render", "blank").map(|n| n.0).unwrap_or_else(effects::blank_wave_render);
            let mut out = my_options("render");
            out.push(option("blank".into(), "Blank".into(), "One plain wave layer to build up.".into(), effect_thumb(&blank)));
            out.extend(PRESETS.iter().map(|p| {
                let thumb = match option_effect("render", p.key) {
                    Some((n, _)) if coloured => effect_thumb(&n),
                    _ => preset_thumb(p),
                };
                option(p.key.into(), p.name.into(), p.about.into(), thumb)
            }));
            out
        }
        "custom" => {
            let own = creator::home_pages().get(page).map(|p| p.2).unwrap_or(0).clamp(0, 30) as usize;
            let mut out = vec![option(
                format!("stock:{own}"),
                "This page's wave".into(),
                format!("Stock wave {own}, to change from there."),
                stock_thumb(own),
            )];
            let shared: Vec<(i32, String, Vec<u32>)> = creator::plugin(|p| {
                custom_waves::all(p)
                    .into_iter()
                    .map(|(id, _, node)| {
                        let pages = p.backgrounds.keys().copied().filter(|pg| custom_waves::page_wave(p, *pg) == Some(id)).collect();
                        (id, wave_name(node, id), pages)
                    })
                    .collect()
            });
            let this = page_no(page);
            for (id, name, pages) in shared.into_iter().filter(|w| !w.2.contains(&this)) {
                let on = pages.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                let about = if on.is_empty() { "A wave of this theme.".to_string() } else { format!("Shared with page {on}: changes show on both.") };
                let values = creator::plugin(|p| custom_waves::find(p, id).map(custom_waves::values)).unwrap_or(WaveValues::stock(0));
                out.push(option(format!("use:{id}"), name, about, values_thumb(values)));
            }
            out.extend((0..=30).filter(|k| *k != own).map(|k| option(format!("stock:{k}"), format!("Stock wave {k}"), String::new(), stock_thumb(k))));
            out
        }
        _ => Vec::new(),
    }
}

/// The user's presets of `kind` as picker options ("my:<n>"), drawn as they'd be added.
fn my_options(kind: &str) -> Vec<StudioExample> {
    my_presets()
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind == kind)
        .filter_map(|(i, p)| {
            let key = format!("my:{i}");
            let (node, pic) = option_effect(kind, &key)?;
            let thumb = match (Emitter::read(&node), pic) {
                (Some(e), Some(f)) => std::fs::read(f).map(|b| png_image(&b, e.color)).unwrap_or_default(),
                _ => effect_thumb(&node),
            };
            let mut o = option(key, p.name.clone(), "Your preset".into(), thumb);
            o.mine = true;
            Some(o)
        })
        .collect()
}

fn values_thumb(v: WaveValues) -> Image {
    let mut w = VitaWave::new(v);
    w.advance(0.13);
    let (iw, ih) = (192u32, 108u32);
    let px = w.render(iw as usize, ih as usize);
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(iw, ih);
    for (d, s) in buf.make_mut_slice().iter_mut().zip(&px) {
        *d = slint::Rgba8Pixel { r: s[0], g: s[1], b: s[2], a: 255 };
    }
    Image::from_rgba8(buf)
}

/// A page picture's main colours, darkest first (at most five, each clearly different).
fn palette_of(src: &str) -> Vec<[f32; 3]> {
    if src.is_empty() {
        return Vec::new();
    }
    if let Some(p) = ST.with(|st| st.borrow().palettes.get(src).cloned()) {
        return p;
    }
    let found = (|| {
        let img = image::open(src).ok()?.thumbnail(64, 36).to_rgb8();
        // (colours counted in coarse boxes; each box's average is its colour)
        let mut boxes: HashMap<(u8, u8, u8), ([f32; 3], u32)> = HashMap::new();
        for px in img.pixels() {
            let [r, g, b] = px.0;
            let e = boxes.entry((r >> 5, g >> 5, b >> 5)).or_insert(([0.0; 3], 0));
            for (k, v) in [r, g, b].into_iter().enumerate() {
                e.0[k] += v as f32 / 255.0;
            }
            e.1 += 1;
        }
        let mut list: Vec<([f32; 3], u32)> = boxes.into_values().map(|(sum, n)| (sum.map(|v| v / n as f32), n)).collect();
        // (how much of the picture, weighted up for colourful parts: a small bright logo counts)
        let weight = |b: &([f32; 3], u32)| b.1 as f32 * (0.2 + 2.0 * chroma(b.0));
        list.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
        let mut out: Vec<[f32; 3]> = Vec::new();
        for (c, _) in list {
            let far = out.iter().all(|o| o.iter().zip(&c).map(|(a, b)| (a - b).abs()).sum::<f32>() > 0.35);
            if far {
                out.push(c);
            }
            if out.len() == 5 {
                break;
            }
        }
        out.sort_by(|a, b| luma(*a).total_cmp(&luma(*b)));
        Some(out)
    })()
    .unwrap_or_default();
    ST.with(|st| st.borrow_mut().palettes.insert(src.to_string(), found.clone()));
    found
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// How colourful a colour is (0 grey .. 1 full colour).
fn chroma(c: [f32; 3]) -> f32 {
    let (hi, lo) = (c.iter().copied().fold(0.0, f32::max), c.iter().copied().fold(1.0, f32::min));
    hi - lo
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// The page shown's picture's colours (empty: no picture).
fn page_palette() -> Vec<[f32; 3]> {
    let page = ST.with(|st| st.borrow().page);
    creator::home_pages().get(page).map(|p| palette_of(&p.1)).unwrap_or_default()
}

/// A new effect given the page's colours: the most colourful one leads (particles' tint, the
/// front layer), the others follow; a sky goes from the darkest to the lead.
fn recolour(node: &mut XmlNode, pal: &[[f32; 3]]) {
    if pal.is_empty() {
        return;
    }
    // (most colourful first: saturation, but not from colours too dark to show it)
    let vivid = |c: &[f32; 3]| {
        let hi = c.iter().copied().fold(0.0, f32::max);
        if hi <= 0.0 { 0.0 } else { chroma(*c) / hi * (hi * 2.0).min(1.0) }
    };
    let mut by_colour = pal.to_vec();
    by_colour.sort_by(|a, b| vivid(b).total_cmp(&vivid(a)));
    let lead = by_colour[0];
    let dark = pal[0];
    if let Some(mut e) = Emitter::read(node) {
        e.color = mix(lead, [1.0; 3], 0.3);
        e.write(node);
        return;
    }
    let Some(wr) = effects::child_element_mut(node, "WaveRender") else { return };
    let Some(fx) = waverender::read(wr) else { return };
    use waverender::Edit;
    let n = fx.layers.max(1) as usize;
    for k in 0..n {
        // (front layer: the lead; further back: the next colours, a little darker)
        let c = by_colour.get(n - 1 - k).copied().unwrap_or(lead);
        let c = if k + 1 == n { lead } else { mix(c, dark, 0.15) };
        waverender::edit(wr, Edit::Layer(k, "color", waverender::color_text(c)));
        waverender::edit(wr, Edit::Layer(k, "edge", waverender::color_text(mix(c, [1.0; 3], 0.6))));
    }
    if waverender::read_sky(wr).is_some() {
        waverender::edit(wr, Edit::Sky("top", waverender::color_text(mix(dark, [0.0; 3], 0.3))));
        waverender::edit(wr, Edit::Sky("horizon", waverender::color_text(mix(dark, lead, 0.45))));
        waverender::edit(wr, Edit::Sky("bottom", waverender::color_text(mix(dark, [0.0; 3], 0.5))));
    }
}

/// The effect option `key` of `kind` would add, as it would be added (the page's colours when
/// they're on), with its picture for particles.
fn option_effect(kind: &str, key: &str) -> Option<(XmlNode, Option<std::path::PathBuf>)> {
    let mine = key.strip_prefix("my:").and_then(|i| i.parse::<usize>().ok()).and_then(|i| my_presets().get(i).cloned());
    let (mut node, pic) = match kind {
        _ if mine.is_some() => {
            let p = mine?;
            (p.node, p.picture.and_then(|f| Some(presets_dir()?.join(f))))
        }
        "particles" => {
            let ex = std::iter::once(&BLANK).chain(EXAMPLES.iter()).find(|e| e.key == key)?;
            let name = example_picture(ex).ok()?;
            let pic = std::env::temp_dir().join("vta_studio").join(format!("{}.png", ex.key));
            (ex.node(&name), Some(pic))
        }
        "anim" | "bars" | "anim-pic" | "anim-motion" => return anim::option_effect(kind, key),
        "render" if key == "blank" => (effects::blank_wave_render(), None),
        "render" => (PRESETS.iter().find(|p| p.key == key)?.effect(), None),
        _ => return None,
    };
    if ST.with(|st| st.borrow().use_colours) {
        recolour(&mut node, &page_palette());
    }
    Some((node, pic))
}

/// The preview's version of a picker option (not on the page: its own id).
fn trial_fx(node: &XmlNode, pic: Option<&std::path::PathBuf>) -> Option<crate::fx_render::StageFx> {
    use crate::fx_render::StageFx;
    if let Some(mut e) = Emitter::read(node) {
        e.id = TRIAL_ID;
        return pic.map(|f| StageFx::Particles(e, f.clone()));
    }
    if let Some(mut b) = vta_core::anim::Bars::read(node) {
        b.id = TRIAL_ID;
        return pic.map(|f| StageFx::Bars(b, f.clone()));
    }
    if let Some(mut a) = vta_core::anim::Anim::read(node) {
        a.id = TRIAL_ID;
        return pic.map(|f| StageFx::Anim(a, f.clone()));
    }
    let wr = effects::child_element(node, "WaveRender")?;
    Some(StageFx::Wave { id: TRIAL_ID, fx: waverender::read(wr)?, sky: waverender::read_sky(wr) })
}

// ------------------------------------------------------------------ the user's own presets

/// An effect the user saved to start from again (in any theme): what it is, and for particles
/// its picture (a file beside the list).
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct MyPreset {
    name: String,
    kind: String,
    node: XmlNode,
    picture: Option<String>,
}

/// Where the user's presets are kept: shared by every install of the app.
fn presets_dir() -> Option<std::path::PathBuf> {
    crate::DATA_DIRS.with(|d| d.borrow().as_ref().map(|d| d.base_support.join("studio_presets")))
}

fn my_presets() -> Vec<MyPreset> {
    presets_dir()
        .and_then(|d| std::fs::read(d.join("presets.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_my_presets(list: &[MyPreset]) -> Result<(), String> {
    let dir = presets_dir().ok_or("The app's data folder isn't known yet.")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("presets.json"), text).map_err(|e| e.to_string())
}

/// The picked effect saved as a preset called `name` (its picture copied with it).
fn save_preset(app: &AppWindow, name: &str) {
    let Some(id) = selected_effect_id(app) else { return };
    let Some(node) = creator::plugin(|p| effects::effect(p, id).cloned()) else { return };
    let anim = vta_core::anim::Anim::read(&node).filter(|a| !a.is_video() && !a.stream && a.frames <= 1);
    let image = Emitter::read(&node).map(|e| e.image).or_else(|| anim.as_ref().map(|a| a.image.clone()));
    let (kind, picture) = match image {
        Some(image) => {
            let Some(src) = creator::plugin_file(&image) else {
                return crate::show_toast(app, "Couldn't find its picture to save with it.", true);
            };
            let Some(dir) = presets_dir() else { return };
            let _ = std::fs::create_dir_all(&dir);
            let file = format!("{}_{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()), image);
            if let Err(err) = std::fs::copy(&src, dir.join(&file)) {
                return crate::show_toast(app, &format!("Couldn't save the picture: {err}"), true);
            }
            (if anim.is_some() { "anim" } else { "particles" }, Some(file))
        }
        None => ("render", None),
    };
    let mut list = my_presets();
    list.push(MyPreset { name: name.trim().to_string(), kind: kind.into(), node, picture });
    match save_my_presets(&list) {
        Ok(()) => crate::show_toast(app, &format!("Saved \"{}\": it's in Add, at the top of the list.", name.trim()), false),
        Err(e) => crate::show_toast(app, &format!("Couldn't save the preset: {e}"), true),
    }
}

/// Debug builds: saves the picked effect as a preset with no questions (for screenshots).
#[cfg(debug_assertions)]
pub(crate) fn dev_save_preset(app: &AppWindow, name: &str) {
    save_preset(app, name);
}

/// Asks for a name, then saves the picked effect as a preset.
fn ask_save_preset(app: &AppWindow) {
    use crate::dialogs::{ask_text, Kind};
    ask_text(
        app,
        crate::DialogIcon::Question,
        "Save as my preset",
        "A name for it. It shows at the top of Add, in every theme.",
        "My preset",
        false,
        &[("Cancel", Kind::Secondary), ("Save", Kind::Primary)],
        |app, i, text| {
            if i == 1 {
                let name = if text.trim().is_empty() { "My preset".to_string() } else { text };
                save_preset(app, &name);
            }
        },
    );
}

/// A preset deleted (after asking).
fn delete_preset(app: &AppWindow, key: &str) {
    let Some(i) = key.strip_prefix("my:").and_then(|i| i.parse::<usize>().ok()) else { return };
    let list = my_presets();
    let Some(p) = list.get(i).cloned() else { return };
    crate::dialogs::confirm(app, crate::DialogIcon::Warning, "Delete preset", &format!("Delete your preset \"{}\"? Effects already added stay.", p.name), "Delete", true, move |app| {
        let mut list = my_presets();
        if i < list.len() {
            let gone = list.remove(i);
            if let (Some(dir), Some(f)) = (presets_dir(), gone.picture) {
                let _ = std::fs::remove_file(dir.join(f));
            }
            if let Err(e) = save_my_presets(&list) {
                crate::show_toast(app, &format!("Couldn't delete it: {e}"), true);
            }
        }
        let kind = app.global::<Studio>().get_add_kind().to_string();
        pick_kind(app, &kind);
    });
}

/// A picture for the theme from `src`, under a name the theme doesn't use for another picture
/// (`want` if it's free or the same picture).
fn theme_picture_name(want: &str, src: &std::path::Path) -> String {
    let (stem, ext) = want.rsplit_once('.').unwrap_or((want, "png"));
    let bytes = std::fs::read(src).ok();
    for k in 1.. {
        let name = if k == 1 { want.to_string() } else { format!("{stem}_{k}.{ext}") };
        match creator::plugin_file(&name) {
            None => return name,
            Some(p) if p == src || std::fs::read(&p).ok() == bytes => return name,
            Some(_) => continue,
        }
    }
    unreachable!()
}

// ------------------------------------------------------------------ page presets

/// A saved page preset and the folder (under `pages/`) its pictures were copied to.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct SavedPage {
    preset: PagePreset,
    folder: String,
    /// Where it was saved from ("Corpse Party Theme, page 1"), and when (seconds since 1970).
    #[serde(default)]
    source: String,
    #[serde(default)]
    saved: u64,
}

/// The picture a preset keeps of the page it was saved from.
const PRESET_PICTURE: &str = "preview.png";

fn page_presets_list() -> Vec<SavedPage> {
    presets_dir()
        .and_then(|d| std::fs::read(d.join("page_presets.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_page_presets_list(list: &[SavedPage]) -> Result<(), String> {
    let dir = presets_dir().ok_or("The app's data folder isn't known yet.")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("page_presets.json"), text).map_err(|e| e.to_string())
}

/// Copies a picture, or a folder of frames, to `to`.
fn copy_any(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            if e.path().is_file() {
                std::fs::copy(e.path(), to.join(e.file_name()))?;
            }
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// What's in a preset, in a few words ("Particles, wave render, hidden picture").
fn preset_about(p: &PagePreset) -> String {
    let mut parts = Vec::new();
    let particles = p.effects.iter().filter(|n| Emitter::read(n).is_some()).count();
    match particles {
        0 => {}
        1 => parts.push("particles".to_string()),
        n => parts.push(format!("{n} particle effects")),
    }
    if p.effects.iter().any(|n| effects::child_element(n, "WaveRender").is_some()) {
        parts.push("wave render".into());
    }
    let others = p.effects.len() - particles - p.effects.iter().filter(|n| effects::child_element(n, "WaveRender").is_some()).count();
    if others > 0 {
        parts.push(format!("{others} other effects"));
    }
    if p.custom_wave.is_some() {
        parts.push("custom wave".into());
    }
    match p.hide_image {
        Some(true) => parts.push("hidden picture".into()),
        Some(false) => parts.push("picture shown".into()),
        None => {}
    }
    if p.scroll.is_some() {
        parts.push("scroll".into());
    }
    let mut s = parts.join(", ");
    if let Some(first) = s.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    s
}

/// The page's things as the save window lists them: their layer row (for its tile), and what
/// kind of thing each is.
fn part_row(app: &AppWindow, part: page_presets::Part) -> crate::StudioCheck {
    use page_presets::Part;
    let page = ST.with(|s| s.borrow().page);
    let ls = layers(app, page);
    let row = |kind: &str, id: Option<i32>| ls.iter().find(|l| l.kind == kind && id.is_none_or(|i| l.id == i)).cloned();
    let (layer, label, detail, kind) = match part {
        Part::Effect(id) => {
            let l = row("effect", Some(id)).unwrap_or_else(|| item("effect", "effect", true, id, "Effect", ""));
            let (t, d) = (l.title.to_string(), l.detail.to_string());
            (l, t, d, "Effect")
        }
        Part::CustomWave => {
            let l = row("custom", None).unwrap_or_else(|| item("custom", "custom", true, 0, "Custom wave", ""));
            let (t, d) = (l.title.to_string(), l.detail.to_string());
            (l, t, d, "Wave")
        }
        Part::HideImage => {
            let mut l = row("picture", None).unwrap_or_else(|| item("picture", "picture", true, 0, "", ""));
            l.shown = false;
            (l, "Hide page picture".into(), "See-through with the plugin, so the wave and effects show.".into(), "Page setting")
        }
        Part::Scroll => {
            let rows = studio_settings::page_rows(page_no(page));
            let name = rows
                .iter()
                .find(|r| r.key == "pg.scroll")
                .and_then(|r| r.options.row_data(r.value.max(0.0) as usize))
                .map(|o| o.to_string())
                .unwrap_or_default();
            let l = item("icons", "icons", true, 0, "", "");
            (l, "Scroll animation".into(), format!("{name}: how the icons move as you swipe to the page."), "Page setting")
        }
    };
    let mut layer = layer;
    (layer.divider, layer.last_part) = (false, false);
    crate::StudioCheck { layer, label: label.into(), detail: detail.into(), kind: kind.into(), checked: true }
}

fn show_preset_parts(app: &AppWindow) {
    let parts = ST.with(|st| st.borrow().preset_parts.clone());
    let mut rows = Vec::new();
    for &(part, checked) in &parts {
        let mut r = part_row(app, part);
        r.checked = checked;
        rows.push(r);
    }
    let s = app.global::<Studio>();
    s.set_preset_parts(ModelRc::new(VecModel::from(rows)));
    // what's ticked, and the pictures that go with it
    let picked: Vec<page_presets::Part> = parts.iter().filter(|p| p.1).map(|p| p.0).collect();
    let summary = if picked.is_empty() {
        String::new()
    } else {
        let page = page_no(ST.with(|st| st.borrow().page));
        let preset = creator::plugin(|p| page_presets::capture(p, page, &picked, ""));
        let files = page_presets::files(&preset);
        let bytes: u64 = files.iter().filter_map(|f| creator::plugin_file(f)).map(|p| dir_or_file_size(&p)).sum();
        let mut s = format!("Saves {} of {}: {}", picked.len(), parts.len(), preset_about(&preset).to_lowercase());
        if !files.is_empty() {
            s += &format!(", with {} ({})", if files.len() == 1 { "its picture".to_string() } else { format!("{} pictures", files.len()) }, plugin_memory::human(bytes));
        }
        s + "."
    };
    s.set_preset_summary(summary.into());
}

fn dir_or_file_size(p: &std::path::Path) -> u64 {
    if p.is_dir() {
        std::fs::read_dir(p).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0)
    } else {
        std::fs::metadata(p).map_or(0, |m| m.len())
    }
}

/// The preview as it shows now (a picture of the page for a preset), at most 480 wide.
fn stage_picture(app: &AppWindow) -> Option<image::RgbaImage> {
    let s = app.global::<Studio>();
    let k = app.window().scale_factor();
    let shot = app.window().take_snapshot().ok()?;
    let (w, h) = (shot.width(), shot.height());
    let x = ((s.get_stage_x() * k).round().max(0.0) as u32).min(w.saturating_sub(1));
    let y = ((s.get_stage_y() * k).round().max(0.0) as u32).min(h.saturating_sub(1));
    let cw = ((s.get_stage_w() * k).round() as u32).min(w - x);
    let ch = ((s.get_stage_h() * k).round() as u32).min(h - y);
    if cw < 16 || ch < 9 {
        return None;
    }
    let full = image::RgbaImage::from_raw(w, h, shot.as_bytes().to_vec())?;
    let crop = image::imageops::crop_imm(&full, x, y, cw, ch).to_image();
    let tw = cw.min(480);
    Some(image::imageops::resize(&crop, tw, (ch * tw / cw).max(1), image::imageops::FilterType::Triangle))
}

fn rgba_image(img: &image::RgbaImage) -> Image {
    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

/// Opens the save window: a picture of the page as it looks, and everything it has set, all ticked.
fn open_save_page_preset(app: &AppWindow) {
    let page = ST.with(|s| s.borrow().page);
    let parts = creator::plugin(|p| page_presets::parts(p, page_no(page)));
    let shot = stage_picture(app);
    let s = app.global::<Studio>();
    s.set_has_preset_preview(shot.is_some());
    s.set_preset_preview(shot.as_ref().map(rgba_image).unwrap_or_default());
    s.set_preset_from(format!("Page {} of {}, as it looks now.", page + 1, creator::theme_title(app)).into());
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.preset_parts = parts.into_iter().map(|p| (p, true)).collect();
        st.preset_shot = shot;
    });
    show_preset_parts(app);
    s.set_preset_name(format!("{} page {}", creator::theme_title(app), page + 1).into());
    s.set_preset_window(1);
}

fn toggle_preset_part(app: &AppWindow, i: usize) {
    ST.with(|st| {
        if let Some(p) = st.borrow_mut().preset_parts.get_mut(i) {
            p.1 = !p.1;
        }
    });
    show_preset_parts(app);
}

fn preset_tick_all(app: &AppWindow, on: bool) {
    ST.with(|st| st.borrow_mut().preset_parts.iter_mut().for_each(|p| p.1 = on));
    show_preset_parts(app);
}

/// Saves the ticked things of the page as a preset called `name` (their pictures copied too).
fn save_page_preset(app: &AppWindow, name: &str) {
    let picked: Vec<page_presets::Part> = ST.with(|st| st.borrow().preset_parts.iter().filter(|p| p.1).map(|p| p.0).collect());
    if picked.is_empty() {
        return crate::show_toast(app, "Tick at least one thing to keep in the preset.", true);
    }
    let name = if name.trim().is_empty() { "My page preset" } else { name.trim() };
    let page = page_no(ST.with(|s| s.borrow().page));
    let preset = creator::plugin(|p| page_presets::capture(p, page, &picked, name));
    let Some(dir) = presets_dir() else { return };
    let folder = format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()));
    let into = dir.join("pages").join(&folder);
    if let Err(e) = std::fs::create_dir_all(&into) {
        return crate::show_toast(app, &format!("Couldn't save the preset: {e}"), true);
    }
    for f in page_presets::files(&preset) {
        if let Some(src) = creator::plugin_file(&f) {
            if let Err(e) = copy_any(&src, &into.join(&f)) {
                return crate::show_toast(app, &format!("Couldn't save the picture {f}: {e}"), true);
            }
        }
    }
    if let Some(shot) = ST.with(|st| st.borrow().preset_shot.clone()) {
        let _ = shot.save(into.join(PRESET_PICTURE));
    }
    let source = format!("From {}, page {}", creator::theme_title(app), page);
    let saved = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut list = page_presets_list();
    list.push(SavedPage { preset, folder, source, saved });
    match save_page_presets_list(&list) {
        Ok(()) => {
            app.global::<Studio>().set_preset_window(0);
            crate::show_toast(app, &format!("Saved \"{name}\". Apply a page preset, in any page's settings, puts it on pages of any theme."), false);
        }
        Err(e) => crate::show_toast(app, &format!("Couldn't save the preset: {e}"), true),
    }
}

fn show_page_presets(app: &AppWindow) {
    let dir = presets_dir();
    let rows: Vec<crate::StudioPreset> = page_presets_list()
        .iter()
        .rev()
        .map(|sp| {
            let thumb = dir
                .as_ref()
                .and_then(|d| image::open(d.join("pages").join(&sp.folder).join(PRESET_PICTURE)).ok())
                .map(|i| rgba_image(&i.to_rgba8()));
            crate::StudioPreset {
                name: sp.preset.name.clone().into(),
                about: preset_about(&sp.preset).into(),
                source: sp.source.clone().into(),
                has_thumb: thumb.is_some(),
                thumb: thumb.unwrap_or_default(),
            }
        })
        .collect();
    let s = app.global::<Studio>();
    let n = rows.len() as i32;
    s.set_page_presets(ModelRc::new(VecModel::from(rows)));
    if s.get_preset_pick() >= n {
        s.set_preset_pick(n - 1);
    }
}

/// The list's index of the preset shown at `i` (the newest is shown first).
fn preset_index(i: i32) -> Option<usize> {
    let n = page_presets_list().len();
    usize::try_from(i).ok().filter(|&i| i < n).map(|i| n - 1 - i)
}

fn show_preset_targets(app: &AppWindow) {
    let t = ST.with(|st| st.borrow().preset_targets.clone());
    let s = app.global::<Studio>();
    s.set_preset_target_count(t.iter().filter(|b| **b).count() as i32);
    s.set_preset_targets(ModelRc::new(VecModel::from(t)));
}

fn open_apply_page_preset(app: &AppWindow) {
    let s = app.global::<Studio>();
    let page = ST.with(|st| st.borrow().page);
    let n = creator::home_pages().len();
    ST.with(|st| st.borrow_mut().preset_targets = (0..n).map(|i| i == page).collect());
    s.set_preset_pick(if page_presets_list().is_empty() { -1 } else { 0 });
    show_page_presets(app);
    show_preset_targets(app);
    s.set_preset_window(2);
}

fn toggle_preset_target(app: &AppWindow, i: usize) {
    ST.with(|st| {
        if let Some(t) = st.borrow_mut().preset_targets.get_mut(i) {
            *t = !*t;
        }
    });
    show_preset_targets(app);
}

/// Every page ticked, or only the page shown.
fn preset_targets_all(app: &AppWindow, all: bool) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        let page = st.page;
        for (i, t) in st.preset_targets.iter_mut().enumerate() {
            *t = all || i == page;
        }
    });
    show_preset_targets(app);
}

/// Puts preset `i` (of the saved list) on the pages ticked. Its pictures are copied into the
/// theme (under another name when the theme has a different picture by that name).
fn apply_page_preset(app: &AppWindow, i: usize) {
    let Some(sp) = page_presets_list().get(i).cloned() else { return };
    let Some(dir) = presets_dir().map(|d| d.join("pages").join(&sp.folder)) else { return };
    let mut preset = sp.preset;
    let mut add = Vec::new();
    for f in page_presets::files(&preset) {
        let src = dir.join(&f);
        if !src.exists() {
            continue;
        }
        let name = theme_picture_name(&f, &src);
        if name != f {
            page_presets::rename_file(&mut preset, &f, &name);
        }
        if creator::plugin_file(&name).is_none() {
            add.push((name, src));
        }
    }
    let pages: Vec<u32> = ST.with(|st| st.borrow().preset_targets.iter().enumerate().filter(|(_, t)| **t).map(|(i, _)| page_no(i)).collect());
    if pages.is_empty() {
        return;
    }
    let done = creator::edit_plugin(app, |p, files| {
        let r = page_presets::apply(p, &preset, &pages);
        if r.is_ok() {
            for (n, src) in &add {
                files.insert(n.clone(), src.to_string_lossy().into_owned());
            }
        }
        r
    });
    match done {
        Ok(()) => {
            app.global::<Studio>().set_preset_window(0);
            refresh_all(app);
            let n = creator::home_pages().len();
            let on = match pages.len() {
                1 => format!("page {}", pages[0]),
                k if k == n => "every page".to_string(),
                k => format!("{k} pages"),
            };
            crate::show_toast(app, &format!("\"{}\" is on {on}.", preset.name), false);
        }
        Err(e) => crate::show_toast(app, &format!("Couldn't apply it: {e}"), true),
    }
}

fn delete_page_preset(app: &AppWindow, i: usize) {
    let Some(sp) = page_presets_list().get(i).cloned() else { return };
    crate::dialogs::confirm(app, crate::DialogIcon::Warning, "Delete preset", &format!("Delete your page preset \"{}\"? Pages it was put on keep what they got.", sp.preset.name), "Delete", true, move |app| {
        let mut list = page_presets_list();
        if i < list.len() {
            let gone = list.remove(i);
            if let Some(d) = presets_dir() {
                let _ = std::fs::remove_dir_all(d.join("pages").join(gone.folder));
            }
            if let Err(e) = save_page_presets_list(&list) {
                crate::show_toast(app, &format!("Couldn't delete it: {e}"), true);
            }
        }
        show_page_presets(app);
    });
}


// ------------------------------------------------------------------ variations

/// A small random source for variations (seeded from the clock).
struct Rng(u64);

impl Rng {
    fn new() -> Rng {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Rng(t | 1)
    }
    /// A number from `lo` to `hi`.
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        lo + (hi - lo) * ((self.0 >> 40) as f32 / (1u64 << 24) as f32)
    }
}

/// The picked effect made a little different from how it was: its motion, sizes and timing
/// (its look, colours and place stay).
fn vary(app: &AppWindow) {
    let Some(id) = selected_effect_id(app) else { return };
    let Some(was) = baseline(id) else { return };
    let mut r = Rng::new();
    if let Some(mut e) = selected_emitter(app) {
        let Some(b) = Emitter::read(&was) else { return };
        let k = r.range(0.6, 1.6);
        e.rate = (b.rate * k).clamp(0.0, 200.0);
        let k = r.range(0.7, 1.4);
        e.size = b.size.map(|v| (v * k).clamp(1.0, 256.0));
        let k = r.range(0.6, 1.6);
        e.speed = b.speed.map(|v| v * k);
        let turn = r.range(-25.0, 25.0);
        e.angle = b.angle.map(|v| v + turn);
        let k = r.range(0.5, 1.8);
        e.spin = b.spin.map(|v| v * k);
        let k = r.range(0.8, 1.3);
        e.life = b.life.map(|v| (v * k).clamp(0.1, 30.0));
        edit_emitter(app, &e);
        return;
    }
    let (Some((_, w)), Some(b)) = (selected_wave(app), wave_view(&was)) else { return };
    use waverender::Edit;
    let num = |x: f32| effects::fmt_num(x);
    let n = (w.fx.layers.max(0) as usize).min(b.fx.layers.max(0) as usize);
    let mut edits = Vec::new();
    for k in 0..n {
        let l = b.fx.layer[k];
        edits.push((k, "speed", num(l.speed * r.range(0.6, 1.6))));
        edits.push((k, "height", num((l.height * r.range(0.7, 1.35)).clamp(0.0, 0.5))));
        edits.push((k, "waves", num((l.freq * r.range(0.75, 1.35)).clamp(0.1, 8.0))));
        edits.push((k, "phase", num(r.range(-3.0, 3.0))));
        edits.push((k, "thickness", num((l.thick * r.range(0.8, 1.25)).clamp(0.01, 0.5))));
    }
    edit_wave(app, id, |wr| {
        for (k, attr, v) in edits {
            waverender::edit(wr, Edit::Layer(k, attr, v));
        }
    });
}

/// The id the preview gives the option being pointed at (effects' own ids are 1 and up).
const TRIAL_ID: i32 = -100;

/// An option pointed at ("" none): it shows on the page in the preview.
fn hover_option(app: &AppWindow, key: &str) {
    let kind = app.global::<Studio>().get_add_kind().to_string();
    let trial = if key.is_empty() { None } else { option_effect(&kind, key) };
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.trial = trial;
        st.vis_gen += 1;
    });
}

/// The page's colours used for what's added (or not): the options are shown that way.
fn set_use_colours(app: &AppWindow, on: bool) {
    ST.with(|st| st.borrow_mut().use_colours = on);
    let s = app.global::<Studio>();
    s.set_use_page_colors(on);
    let kind = s.get_add_kind().to_string();
    if !kind.is_empty() {
        pick_kind(app, &kind);
    }
}

fn open_add(app: &AppWindow) {
    let s = app.global::<Studio>();
    let page = ST.with(|st| st.borrow().page);
    let pal: Vec<Color> = page_palette().into_iter().map(swatch_of).collect();
    s.set_page_colors(ModelRc::new(VecModel::from(pal)));
    s.set_use_page_colors(ST.with(|st| st.borrow().use_colours));
    s.set_add_kinds(ModelRc::new(VecModel::from(add_kinds(page_no(page)))));
    s.set_add_kind("".into());
    s.set_add_options(ModelRc::new(VecModel::from(Vec::<StudioExample>::new())));
    s.set_adding(true);
}

fn pick_kind(app: &AppWindow, kind: &str) {
    let s = app.global::<Studio>();
    let page = ST.with(|st| st.borrow().page);
    s.set_add_options(ModelRc::new(VecModel::from(add_options(page, kind))));
    s.set_add_kind(kind.into());
}

fn add_option(app: &AppWindow, key: &str) {
    let s = app.global::<Studio>();
    let kind = s.get_add_kind().to_string();
    s.set_adding(false);
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.trial = None;
        st.vis_gen += 1;
    });
    let coloured = ST.with(|st| st.borrow().use_colours);
    if key.starts_with("my:") {
        add_my_preset(app, &kind, key);
        return;
    }
    match kind.as_str() {
        "particles" => {
            if let Some(ex) = std::iter::once(&BLANK).chain(EXAMPLES.iter()).find(|e| e.key == key) {
                add_particles(app, ex, coloured);
            }
        }
        "render" => {
            if let Some((node, _)) = option_effect("render", key) {
                add_wave_render(app, node);
            }
        }
        "anim" | "bars" | "anim-pic" | "anim-motion" => anim::add_option(app, &kind, key),
        "custom" => {
            if let Some(n) = key.strip_prefix("stock:").and_then(|n| n.parse().ok()) {
                add_custom_wave(app, Some(n), None);
            } else if let Some(id) = key.strip_prefix("use:").and_then(|n| n.parse().ok()) {
                add_custom_wave(app, None, Some(id));
            }
        }
        _ => {}
    }
}

fn after_add(app: &AppWindow, added: Result<i32, String>) {
    match added {
        Ok(id) => {
            ST.with(|st| st.borrow_mut().baseline.remove(&id));
            refresh_pages(app);
            refresh_layers(app);
            select_row(app, id, None);
        }
        Err(e) => crate::show_toast(app, &e, true),
    }
}

/// Adds a layer to wave render `id` (it has `layers`) and picks it.
fn add_wave_layer(app: &AppWindow, id: i32, layers: i32) {
    if layers as usize >= waverender::LAYERS {
        return;
    }
    edit_wave(app, id, |wr| waverender::edit(wr, waverender::Edit::AddLayer));
    refresh_layers(app);
    select_row(app, id, Some(layers.max(0) as usize));
}

/// Takes layer row `i` off the page (an effect, the page's custom wave, a wave render's layer or sky).
fn remove_layer(app: &AppWindow, i: i32) {
    let s = app.global::<Studio>();
    let Some(l) = usize::try_from(i).ok().and_then(|i| s.get_layers().row_data(i)) else { return };
    let page = page_no(ST.with(|s| s.borrow().page));
    match l.kind.as_str() {
        "effect" => {
            creator::edit_plugin(app, |p, _| effects::remove_effect(p, page, l.id));
            ST.with(|st| {
                let mut st = st.borrow_mut();
                st.hidden.remove(&l.id);
                st.baseline.remove(&l.id);
            });
        }
        "custom" => creator::edit_plugin(app, |p, _| ps::remove_page_wave(p, page)),
        "wrlayer" | "wrsky" => {
            // (a wave render keeps at least one layer; then its own row is picked)
            if l.kind == "wrsky" {
                edit_wave(app, l.id, remove_sky);
            } else {
                edit_wave(app, l.id, |wr| waverender::edit(wr, waverender::Edit::RemoveLayer(l.sub.max(0) as usize)));
            }
            forget_parts(l.id);
            refresh_all(app);
            select_row(app, l.id, None);
            return;
        }
        _ => return,
    }
    s.set_layer(-1);
    refresh_all(app);
}

/// A wave render's sky taken out.
fn remove_sky(wr: &mut XmlNode) {
    if let XmlNode::Element { children, .. } = wr {
        children.retain(|c| !matches!(c, XmlNode::Element { name, .. } if name == "Sky"));
    }
}

/// Its parts' preview-only hiding is dropped (they were renumbered).
fn forget_parts(id: i32) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.hidden_parts.retain(|(i, _)| *i != id);
        st.vis_gen += 1;
    });
}

/// A wave render's parts shown or folded away in the list.
fn toggle_open(app: &AppWindow, i: i32) {
    let s = app.global::<Studio>();
    let Some(l) = usize::try_from(i).ok().and_then(|i| s.get_layers().row_data(i)) else { return };
    ST.with(|st| {
        let mut st = st.borrow_mut();
        if !st.folded.remove(&l.id) {
            st.folded.insert(l.id);
        }
    });
    refresh_layers(app);
}

/// Moves a row one place to the front (`up`) or the back: an effect among the page's effects, or a
/// wave render's layer among its layers. It stays picked.
fn move_layer(app: &AppWindow, i: i32, up: bool) {
    let s = app.global::<Studio>();
    let Some(l) = usize::try_from(i).ok().and_then(|i| s.get_layers().row_data(i)) else { return };
    let page = page_no(ST.with(|s| s.borrow().page));
    match l.kind.as_str() {
        "effect" => {
            creator::edit_plugin(app, |p, _| {
                let mut ids = effects::page_effects(p, page);
                let Some(at) = ids.iter().position(|&x| x == l.id) else { return };
                // (the list shows the last one first: up = later in the theme's list)
                let to = if up { at + 1 } else { at.wrapping_sub(1) };
                if to < ids.len() {
                    ids.swap(at, to);
                    effects::set_page_effects(p, page, &ids);
                }
            });
            refresh_all(app);
            select_row(app, l.id, None);
        }
        "wrlayer" => {
            let a = l.sub.max(0) as usize;
            let b = if up { a + 1 } else { a.wrapping_sub(1) };
            if b >= waverender::LAYERS {
                return;
            }
            edit_wave(app, l.id, |wr| waverender::edit(wr, waverender::Edit::SwapLayers(a, b)));
            ST.with(|st| {
                // (their preview-only hiding goes with them)
                let mut st = st.borrow_mut();
                let (ha, hb) = (st.hidden_parts.remove(&(l.id, a as i32)), st.hidden_parts.remove(&(l.id, b as i32)));
                if ha {
                    st.hidden_parts.insert((l.id, b as i32));
                }
                if hb {
                    st.hidden_parts.insert((l.id, a as i32));
                }
                st.vis_gen += 1;
            });
            refresh_all(app);
            select_row(app, l.id, Some(b));
        }
        _ => {}
    }
}

/// Shows or hides a layer in the preview (only here; the theme doesn't change).
fn toggle_layer(app: &AppWindow, i: i32) {
    let s = app.global::<Studio>();
    let Some(l) = usize::try_from(i).ok().and_then(|i| s.get_layers().row_data(i)) else { return };
    match l.kind.as_str() {
        "icons" => s.set_show_icons(!s.get_show_icons()),
        "picture" => s.set_show_picture(!s.get_show_picture()),
        "wave" | "custom" => s.set_show_wave(!s.get_show_wave()),
        "wradd" => return,
        "wrlayer" | "wrsky" => ST.with(|st| {
            let mut st = st.borrow_mut();
            if !st.hidden_parts.remove(&(l.id, l.sub)) {
                st.hidden_parts.insert((l.id, l.sub));
            }
            st.vis_gen += 1;
        }),
        _ => ST.with(|st| {
            let mut st = st.borrow_mut();
            if !st.hidden.remove(&l.id) {
                st.hidden.insert(l.id);
            }
            st.vis_gen += 1;
        }),
    }
    refresh_layers(app);
}

fn move_area(app: &AppWindow, dx: f32, dy: f32) {
    if anim::move_box(app, dx, dy) {
        return;
    }
    let Some(mut e) = selected_emitter(app) else { return };
    e.area[0] = (e.area[0] + dx).round();
    e.area[1] = (e.area[1] + dy).round();
    edit_emitter(app, &e);
    refresh_inspector(app);
}

fn resize_area(app: &AppWindow, dw: f32, dh: f32) {
    if anim::resize_box(app, dw, dh) {
        return;
    }
    let Some(mut e) = selected_emitter(app) else { return };
    e.area[2] = (e.area[2] + dw).round().max(0.0);
    e.area[3] = (e.area[3] + dh).round().max(0.0);
    edit_emitter(app, &e);
    refresh_inspector(app);
}

/// The biggest a particle picture is made (its side, px): it comes out of the shell's small
/// picture pool, 4 bytes a pixel, so 64x64 takes 16 KB.
const PARTICLE_PICTURE: u32 = 64;

/// The selected particles get a picture the user picks (made at most PARTICLE_PICTURE square,
/// never enlarged, as a PNG with its transparency).
fn change_picture(app: &AppWindow) {
    if anim::change_picture(app) {
        return;
    }
    if selected_emitter(app).is_none() {
        return;
    }
    if let Some(src) = creator::pick_image("Choose the particles' picture") {
        change_picture_from(app, &src);
    }
}

/// The selected particles get the picture `src` (see `change_picture`).
pub(crate) fn change_picture_from(app: &AppWindow, src: &str) {
    let Some(mut e) = selected_emitter(app) else { return };
    let made = (|| -> Result<(String, std::path::PathBuf), String> {
        let img = image::open(src).map_err(|e| e.to_string())?;
        let img = if img.width() > PARTICLE_PICTURE || img.height() > PARTICLE_PICTURE {
            img.resize(PARTICLE_PICTURE, PARTICLE_PICTURE, image::imageops::FilterType::Lanczos3)
        } else {
            img
        };
        let stem: String = std::path::Path::new(src)
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(20)
            .collect();
        let stem = if stem.trim_matches('_').is_empty() { "picture".to_string() } else { stem };
        let dir = std::env::temp_dir().join("vta_studio");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let out = dir.join(format!("fx_{stem}.png"));
        img.to_rgba8().save(&out).map_err(|e| e.to_string())?;
        Ok((theme_picture_name(&format!("fx_{stem}.png"), &out), out))
    })();
    let (name, out) = match made {
        Ok(m) => m,
        Err(err) => return crate::show_toast(app, &format!("Couldn't use that picture: {err}"), true),
    };
    recorded(app, "Change the picture".into(), None, || {
        if creator::plugin_file(&name).is_none() {
            creator::edit_plugin(app, |_, files| {
                files.insert(name.clone(), out.to_string_lossy().into_owned());
            });
        }
        e.image = name.clone();
        edit_emitter(app, &e);
    });
    refresh_inspector(app);
}

/// One preview frame: the page's wave and its effects, moved on by the real time passed.
fn tick(app: &AppWindow) {
    if app.global::<Shell>().get_page() != crate::Page::Studio {
        return;
    }
    let t0 = Instant::now();
    tick_frame(app);
    let secs = t0.elapsed().as_secs_f32();
    thread_local!(static LAST: RefCell<Option<Instant>> = const { RefCell::new(None) });
    LAST.with(|l| {
        let now = Instant::now();
        if let Some(prev) = l.borrow_mut().replace(now) {
            let gap = (now - prev).as_secs_f32();
            if gap > 0.034 {
                dev_slow(&format!("gap {:.0} ms between frames (page {})", gap * 1000.0, app.global::<Studio>().get_page() + 1));
            }
        }
    });
    if secs > 0.016 {
        dev_slow(&format!("slow frame {:.1} ms", secs * 1000.0));
    }
    dev_frame_log(secs);
}

/// (VTA_DEV_FPS=<file>: one line per slow step)
fn dev_slow(what: &str) {
    if let Some(path) = std::env::var_os("VTA_DEV_FPS") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{what}");
        }
    }
}

/// (VTA_DEV_FPS=<file>: the average time a preview frame takes, every 2 seconds)
fn dev_frame_log(secs: f32) {
    thread_local!(static LOG: RefCell<(f32, u32, Option<Instant>)> = const { RefCell::new((0.0, 0, None)) });
    let Some(path) = std::env::var_os("VTA_DEV_FPS") else { return };
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        l.0 += secs;
        l.1 += 1;
        let start = *l.2.get_or_insert_with(Instant::now);
        if start.elapsed().as_secs_f32() >= 2.0 {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(f, "{:.2} ms/frame, {} frames in {:.1} s", l.0 / l.1 as f32 * 1000.0, l.1, start.elapsed().as_secs_f32());
            }
            *l = (0.0, 0, Some(Instant::now()));
        }
    });
}

/// The wave renders' parts hidden in the preview left out (a layer drawn with no light, no sky).
fn hide_parts(fx: &mut [crate::fx_render::StageFx], parts: &BTreeSet<(i32, i32)>) {
    for f in fx {
        let crate::fx_render::StageFx::Wave { id, fx, sky } = f else { continue };
        if parts.contains(&(*id, SKY_PART)) {
            *sky = None;
        }
        for (i, l) in fx.layer.iter_mut().enumerate() {
            if parts.contains(&(*id, i as i32)) {
                (l.alpha, l.glow) = (0.0, 0.0);
            }
        }
    }
}

fn tick_frame(app: &AppWindow) {
    let s = app.global::<Studio>();
    show_music(app);
    let pages = creator::home_pages();
    let (mx, my) = crate::wave::motion(crate::wave::Sim::Studio);
    s.set_motion_x(mx);
    s.set_motion_y(my);
    // (a swipe on the preview changed the page: the list and the layers follow)
    let swiped = s.get_page();
    if swiped >= 0 && swiped as usize != ST.with(|st| st.borrow().page) && (swiped as usize) < pages.len() {
        select_page(app, swiped);
    }
    ST.with(|st| {
        let mut st = st.borrow_mut();
        let now = Instant::now();
        let dt = (now - st.last).as_secs_f32().min(0.1);
        st.last = now;
        let key = (st.page, creator::plugin_gen(), st.vis_gen);
        if st.stage_key != key {
            let restart = st.stage_key.0 != key.0;
            if st.stage_key.0 == usize::MAX {
                // "Replay page entrance"
                st.stage.replay();
            }
            let mut fx = creator::page_effects_preview(page_no(key.0), &st.hidden);
            hide_parts(&mut fx, &st.hidden_parts);
            fx.extend(st.trial.as_ref().and_then(|(n, pic)| trial_fx(n, pic.as_ref())));
            let intro = fx
                .iter()
                .find_map(|f| match f {
                    crate::fx_render::StageFx::Wave { fx, .. } if fx.intro != 0 => Some(fx.intro),
                    _ => None,
                })
                .unwrap_or(0);
            if intro != st.intro {
                st.intro = intro;
                st.intro_at = None;
            }
            s.set_has_intro(intro != 0);
            let short = restart && st.stage_key.0 != usize::MAX && creator::swipe_short(page_no(st.stage_key.0), page_no(key.0));
            st.stage.set(key.0 as i32, fx, restart, short);
            st.stage_key = key;
        }

        if s.get_playing() {
            st.stage.step(dt);
            st.clock += dt;
            st.still = None;
        } else {
            // paused: nothing moves, so draw once and then only after a change
            let now = (key.0, key.1, key.2, s.get_music());
            if st.still == Some(now) {
                return;
            }
            st.still = Some(now);
        }
        // the stock wave through a page switch, as the Vita and the plugin run it
        let stock = pages.get(st.page).map(|p| p.2).unwrap_or(0);
        let values = studio_settings::page_wave_values(page_no(st.page), stock);
        let hides = st.stage.hides_wave();
        let playing = s.get_playing();
        let sw = st.switch.get_or_insert_with(|| crate::wave::Switch::new(values, hides));
        if playing {
            sw.step(values, hides, dt);
        } else {
            // (paused: the page as it is once in, no switch half-way)
            sw.snap(values, hides);
        }
        let (shown, now, gate) = (sw.shown(), sw.values(), sw.gate());
        if !playing {
            st.stage.settle();
        }
        // (the start-up plays from when it was asked for; the drawing code reads its clock)
        if st.intro_at.is_some_and(|at| st.clock - at > INTRO_SECS) {
            st.intro_at = None;
        }
        waverender::set_intro_time(st.intro, st.intro_at.map_or(-1.0, |at| st.clock - at));
        let f = st.stage.render(gate);
        crate::wave::set_music(crate::wave::Sim::Studio, creator::plugin(|p| vta_core::custom_waves::page_music(p, page_no(st.page))));
        s.set_wave(if shown { crate::wave::frame_values(crate::wave::Sim::Studio, now, st.clock) } else { Image::default() });
        s.set_fx_behind_picture(f.behind_picture);
        s.set_fx_behind_icons(f.behind_icons);
        s.set_fx_front(f.front);
    });
}

/// How long the preview keeps the start-up's clock running (it's over well before).
const INTRO_SECS: f32 = 30.0;

/// The music panel: the music now, as the plugin hears it (live while Sound plays).
fn show_music(app: &AppWindow) {
    let s = app.global::<Studio>();
    let b = if s.get_music() { crate::music::bands() } else { crate::music::Bands::default() };
    s.set_music_live(b.playing);
    let put = |m: ModelRc<f32>, vals: &[f32], set: &dyn Fn(ModelRc<f32>)| {
        if m.row_count() == vals.len() {
            for (i, v) in vals.iter().enumerate() {
                if m.row_data(i).is_none_or(|o| (o - v).abs() > 0.004) {
                    m.set_row_data(i, *v);
                }
            }
        } else {
            set(ModelRc::new(VecModel::from(vals.to_vec())));
        }
    };
    put(s.get_music_bars(), &b.bars, &|m| s.set_music_bars(m));
    let bands = [b.level, b.bass, b.mid, b.treble, b.beat, b.peak].map(|v| v.clamp(0.0, 1.0));
    put(s.get_music_bands(), &bands, &|m| s.set_music_bands(m));
}

pub fn wire(app: &AppWindow) {
    video::wire(app);
    timeline::wire(app);
    let s = app.global::<Studio>();
    let a = app.as_weak();
    s.on_open(move || {
        if let Some(app) = a.upgrade() {
            open(&app);
        }
    });
    let a = app.as_weak();
    app.global::<Creator>().on_open_studio(move || {
        if let Some(app) = a.upgrade() {
            open(&app);
        }
    });
    let a = app.as_weak();
    s.on_close(move || {
        if let Some(app) = a.upgrade() {
            // (the start-up's clock is the drawing code's own: the creator's preview runs without it)
            ST.with(|st| st.borrow_mut().intro_at = None);
            waverender::set_intro_time(0, -1.0);
            app.global::<Shell>().set_page(crate::Page::Creator);
        }
    });
    let a = app.as_weak();
    s.on_select_page(move |i| {
        if let Some(app) = a.upgrade() {
            let t0 = Instant::now();
            select_page(&app, i);
            dev_slow(&format!("select page {} took {:.1} ms", i + 1, t0.elapsed().as_secs_f32() * 1000.0));
        }
    });
    let a = app.as_weak();
    s.on_select_layer(move |i| {
        if let Some(app) = a.upgrade() {
            // (the selected layer clicked again goes back to the page's settings)
            let s = app.global::<Studio>();
            let row = usize::try_from(i).ok().and_then(|r| s.get_layers().row_data(r));
            if let Some(l) = row.filter(|l| l.kind == "wradd") {
                // (the row after a wave render's layers: a new one, picked)
                let n = creator::plugin(|p| {
                    effects::effect(p, l.id).and_then(|e| effects::child_element(e, "WaveRender")).and_then(waverender::read).map(|f| f.layers)
                });
                recorded(&app, "Add a layer".into(), None, || add_wave_layer(&app, l.id, n.unwrap_or(waverender::LAYERS as i32)));
                return;
            }
            s.set_layer(if s.get_layer() == i { -1 } else { i });
            refresh_inspector(&app);
        }
    });
    let a = app.as_weak();
    s.on_set_field(move |key, v| {
        if let Some(app) = a.upgrade() {
            let row = ST.with(|st| st.borrow().view_rows.iter().find(|r| r.key == key).map(|r| (r.label.to_string(), r.kind)));
            let name = match row {
                Some((label, 4)) => label,
                Some((label, _)) => format!("Change {label}"),
                None if key.starts_with("sys") => "Change a system icon".into(),
                None => "Change a setting".into(),
            };
            recorded(&app, name, Some(&key), || set_field(&app, &key, v));
        }
    });
    let a = app.as_weak();
    s.on_set_scope(move |scope| {
        if let Some(app) = a.upgrade() {
            let s = app.global::<Studio>();
            s.set_scope(scope);
            if scope == 1 {
                s.set_layer(-1);
            }
            refresh_inspector(&app);
        }
    });
    let a = app.as_weak();
    s.on_pick_color(move |key, label, c| {
        if let Some(app) = a.upgrade() {
            creator::pick_studio_colour(&app, &key, &label, c);
        }
    });
    let a = app.as_weak();
    s.on_open_add(move || {
        if let Some(app) = a.upgrade() {
            open_add(&app);
        }
    });
    let a = app.as_weak();
    s.on_pick_kind(move |k| {
        if let Some(app) = a.upgrade() {
            pick_kind(&app, &k);
        }
    });
    let a = app.as_weak();
    s.on_add_option(move |k| {
        if let Some(app) = a.upgrade() {
            let name = match app.global::<Studio>().get_add_kind().as_str() {
                "particles" => "Add particles",
                "render" => "Add a wave render",
                "custom" => "Add a custom wave",
                "anim" => "Add an animation",
                "bars" => "Add music bars",
                _ => "Add an effect",
            };
            recorded(&app, name.into(), None, || add_option(&app, &k));
        }
    });
    let a = app.as_weak();
    s.on_toggle_layer(move |i| {
        if let Some(app) = a.upgrade() {
            toggle_layer(&app, i);
        }
    });
    let a = app.as_weak();
    s.on_toggle_group(move |g| {
        if let Some(app) = a.upgrade() {
            toggle_group(&app, &g);
        }
    });
    let a = app.as_weak();
    s.on_reset_field(move |k| {
        if let Some(app) = a.upgrade() {
            let name = format!("Reset {}", field_label(&k).unwrap_or_else(|| "a setting".into()));
            recorded(&app, name, None, || reset_field(&app, &k));
        }
    });
    let a = app.as_weak();
    s.on_reset_all(move || {
        if let Some(app) = a.upgrade() {
            recorded(&app, "Reset all".into(), None, || reset_all(&app));
        }
    });
    let a = app.as_weak();
    s.on_toggle_preset_part(move |i| {
        if let Some(app) = a.upgrade() {
            toggle_preset_part(&app, i.max(0) as usize);
        }
    });
    let a = app.as_weak();
    s.on_save_page_preset(move |name| {
        if let Some(app) = a.upgrade() {
            save_page_preset(&app, &name);
        }
    });
    let a = app.as_weak();
    s.on_apply_page_preset(move |i| {
        if let Some(app) = a.upgrade() {
            let Some(i) = preset_index(i) else { return };
            let name = page_presets_list().get(i).map_or("a page preset".to_string(), |p| format!("Apply {}", p.preset.name));
            recorded(&app, name, None, || apply_page_preset(&app, i));
        }
    });
    let a = app.as_weak();
    s.on_delete_page_preset(move |i| {
        if let Some(app) = a.upgrade() {
            if let Some(i) = preset_index(i) {
                delete_page_preset(&app, i);
            }
        }
    });
    let a = app.as_weak();
    s.on_preset_tick_all(move |on| {
        if let Some(app) = a.upgrade() {
            preset_tick_all(&app, on);
        }
    });
    let a = app.as_weak();
    s.on_toggle_preset_target(move |i| {
        if let Some(app) = a.upgrade() {
            toggle_preset_target(&app, i.max(0) as usize);
        }
    });
    let a = app.as_weak();
    s.on_preset_targets_all(move |all| {
        if let Some(app) = a.upgrade() {
            preset_targets_all(&app, all);
        }
    });
    let a = app.as_weak();
    s.on_play_intro(move || {
        if let Some(app) = a.upgrade() {
            ST.with(|st| {
                let mut st = st.borrow_mut();
                st.intro_at = Some(st.clock);
                st.still = None;
            });
            // (it plays: a paused preview starts)
            app.global::<Studio>().set_playing(true);
        }
    });
    let a = app.as_weak();
    s.on_vary(move || {
        if let Some(app) = a.upgrade() {
            recorded(&app, "Try a variation".into(), None, || vary(&app));
        }
    });
    let a = app.as_weak();
    s.on_save_preset(move || {
        if let Some(app) = a.upgrade() {
            ask_save_preset(&app);
        }
    });
    let a = app.as_weak();
    s.on_delete_preset(move |k| {
        if let Some(app) = a.upgrade() {
            delete_preset(&app, &k);
        }
    });
    let a = app.as_weak();
    s.on_hover_option(move |k| {
        if let Some(app) = a.upgrade() {
            hover_option(&app, &k);
        }
    });
    let a = app.as_weak();
    s.on_set_use_page_colors(move |on| {
        if let Some(app) = a.upgrade() {
            set_use_colours(&app, on);
        }
    });
    let a = app.as_weak();
    s.on_undo(move || {
        if let Some(app) = a.upgrade() {
            undo_redo(&app, true);
        }
    });
    let a = app.as_weak();
    s.on_redo(move || {
        if let Some(app) = a.upgrade() {
            undo_redo(&app, false);
        }
    });
    let a = app.as_weak();
    s.on_toggle_open(move |i| {
        if let Some(app) = a.upgrade() {
            toggle_open(&app, i);
        }
    });
    let a = app.as_weak();
    s.on_move_layer(move |i, up| {
        if let Some(app) = a.upgrade() {
            let name = format!("Move {} {}", row_title(&app, i), if up { "forward" } else { "back" });
            recorded(&app, name, None, || move_layer(&app, i, up));
        }
    });
    let a = app.as_weak();
    s.on_remove_layer(move |i| {
        if let Some(app) = a.upgrade() {
            let name = format!("Remove {}", row_title(&app, i));
            recorded(&app, name, None, || remove_layer(&app, i));
        }
    });
    let a = app.as_weak();
    s.on_move_area(move |dx, dy| {
        if let Some(app) = a.upgrade() {
            recorded(&app, "Move where they start".into(), Some("area"), || move_area(&app, dx, dy));
        }
    });
    let a = app.as_weak();
    s.on_resize_area(move |dw, dh| {
        if let Some(app) = a.upgrade() {
            recorded(&app, "Move where they start".into(), Some("area"), || resize_area(&app, dw, dh));
        }
    });
    let a = app.as_weak();
    s.on_change_picture(move || {
        if let Some(app) = a.upgrade() {
            change_picture(&app);
        }
    });
    s.on_tilt(|hover, x, y| crate::wave::set_tilt(crate::wave::Sim::Studio, hover.then_some((x, y))));
    s.on_restart(move || {
        ST.with(|st| st.borrow_mut().stage_key = (usize::MAX, 0, 0));
    });
    let a = app.as_weak();
    let timer = slint::Timer::default();
    // 60 fps, like the Vita's home screen
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(16), move || {
        if let Some(app) = a.upgrade() {
            tick(&app);
        }
    });
    ST.with(|st| st.borrow_mut().timer = Some(timer));
}
