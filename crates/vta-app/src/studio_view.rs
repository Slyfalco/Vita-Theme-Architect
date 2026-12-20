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
use vta_core::plugin_settings as ps;
use vta_core::vita_wave::{VitaWave, WaveValues};

struct State {
    page: usize,
    stage: FxStage,
    /// the stock wave across page switches (None: the next frame starts without one)
    switch: Option<crate::wave::Switch>,
    stage_key: (usize, u64, u64),
    /// Effects hidden in the preview (by id), and a count of visibility changes.
    hidden: BTreeSet<i32>,
    vis_gen: u64,
    /// The drawn wave's layer being edited.
    wave_layer: usize,
    /// What the inspector shows (its rows are rebuilt when this changes).
    inspector_key: String,
    fields: Rc<VecModel<StudioField>>,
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
        vis_gen: 0,
        wave_layer: 0,
        inspector_key: String::new(),
        fields: Rc::new(VecModel::default()),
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
struct Def {
    key: &'static str,
    label: &'static str,
    group: &'static str,
    kind: i32,
    range: (f32, f32, f32),
    unit: &'static str,
    options: &'static [&'static str],
}

const fn num(key: &'static str, label: &'static str, group: &'static str, lo: f32, hi: f32, step: f32, unit: &'static str) -> Def {
    Def { key, label, group, kind: 0, range: (lo, hi, step), unit, options: &[] }
}
const fn switch(key: &'static str, label: &'static str, group: &'static str) -> Def {
    Def { key, label, group, kind: 1, range: (0.0, 1.0, 1.0), unit: "", options: &[] }
}
const fn swatch(key: &'static str, label: &'static str, group: &'static str) -> Def {
    Def { key, label, group, kind: 3, range: (0.0, 1.0, 1.0), unit: "", options: &[] }
}
const fn choice(key: &'static str, label: &'static str, group: &'static str, options: &'static [&'static str]) -> Def {
    Def { key, label, group, kind: 2, range: (0.0, 1.0, 1.0), unit: "", options }
}
const fn button(key: &'static str, label: &'static str, group: &'static str) -> Def {
    Def { key, label, group, kind: 4, range: (0.0, 1.0, 1.0), unit: "", options: &[] }
}

const WHERE: &str = "WHERE IT SHOWS";
const SPAWN: &str = "SPAWNING";
const LIFE: &str = "LIFE";
const MOTION: &str = "MOTION";
const LOOK: &str = "LOOK";

const EMITTER_DEFS: &[Def] = &[
    choice("attach", "Drawn on", WHERE, &["Page", "Wave layer", "Behind"]),
    switch("front", "In front of the icons", WHERE),
    switch("hide_wave", "Replaces the wave", WHERE),
    num("max", "Max particles", SPAWN, 1.0, 32.0, 1.0, ""),
    num("rate", "New particles", SPAWN, 0.0, 60.0, 0.1, "/s"),
    num("area.x", "Start area left", SPAWN, -300.0, 1260.0, 1.0, "px"),
    num("area.y", "Start area top", SPAWN, -300.0, 844.0, 1.0, "px"),
    num("area.w", "Start area width", SPAWN, 0.0, 1500.0, 1.0, "px"),
    num("area.h", "Start area height", SPAWN, 0.0, 1000.0, 1.0, "px"),
    num("life.0", "Lives at least", LIFE, 0.1, 30.0, 0.1, "s"),
    num("life.1", "Lives at most", LIFE, 0.1, 30.0, 0.1, "s"),
    num("fade_in", "Fades in over", LIFE, 0.0, 10.0, 0.05, "s"),
    switch("prewarm", "Already running when the page shows", LIFE),
    switch("after_fade", "Waits for the page to fade in", LIFE),
    num("speed.0", "Speed from", MOTION, 0.0, 500.0, 1.0, "px/s"),
    num("speed.1", "Speed to", MOTION, 0.0, 500.0, 1.0, "px/s"),
    num("angle.0", "Direction from", MOTION, -360.0, 360.0, 1.0, "°"),
    num("angle.1", "Direction to", MOTION, -360.0, 360.0, 1.0, "°"),
    num("gravity.0", "Pull sideways", MOTION, -300.0, 300.0, 1.0, "px/s²"),
    num("gravity.1", "Pull down", MOTION, -300.0, 300.0, 1.0, "px/s²"),
    num("spin.0", "Spin from", MOTION, -720.0, 720.0, 1.0, "°/s"),
    num("spin.1", "Spin to", MOTION, -720.0, 720.0, 1.0, "°/s"),
    num("size.0", "Size from", LOOK, 1.0, 256.0, 1.0, "px"),
    num("size.1", "Size to", LOOK, 1.0, 256.0, 1.0, "px"),
    num("grow", "Size at the end", LOOK, 0.0, 5.0, 0.05, "×"),
    num("alpha.0", "Opacity at birth", LOOK, 0.0, 1.0, 0.01, ""),
    num("alpha.1", "Opacity at the end", LOOK, 0.0, 1.0, 0.01, ""),
    swatch("color", "Tint", LOOK),
];

const PLACE: &str = "WHERE IT'S DRAWN";
const SKY: &str = "SKY BEHIND IT";
const LAYERS: &str = "LAYERS";
const LAYER: &str = "THIS LAYER";
const LCOL: &str = "THIS LAYER'S COLOURS";
const LMOVE: &str = "THIS LAYER'S SHAPE AND MOTION";

const WAVE_DEFS: &[Def] = &[
    num("wr.area.0", "Left", PLACE, 0.0, 896.0, 1.0, "px"),
    num("wr.area.1", "Top", PLACE, 0.0, 512.0, 1.0, "px"),
    num("wr.area.2", "Width", PLACE, 64.0, 960.0, 1.0, "px"),
    num("wr.area.3", "Height", PLACE, 32.0, 544.0, 1.0, "px"),
    switch("wr.add", "Light adds up where layers cross", PLACE),
    switch("sky.on", "A sky behind the wave", SKY),
    swatch("sky.top", "Top", SKY),
    swatch("sky.horizon", "Horizon", SKY),
    swatch("sky.bottom", "Bottom", SKY),
    num("sky.at", "Horizon height", SKY, 0.01, 0.99, 0.01, ""),
    // (the layer picker's options are the wave's own layers: filled in when shown)
    choice("wave.layer", "Edit layer", LAYERS, &[]),
    button("wave.add", "Add a layer", LAYERS),
    button("wave.remove", "Remove this layer", LAYERS),
    choice("l.style", "Style", LAYER, &["Ribbon", "Line", "Fill below", "Fill above", "Dots", "Bars", "Sheet", "Sparkle", "Surface (3D)", "Crest, light below", "Crest, light above"]),
    choice("l.shape", "Curve", LAYER, &["Sine", "Saw", "Square", "Triangle", "Noise", "Flat", "Spectrum", "Spectrum (middle)"]),
    switch("l.mirror", "Mirrored copy", LAYER),
    num("l.count", "Dots or bars across", LAYER, 2.0, 64.0, 1.0, ""),
    num("l.twist", "Folds (sheet)", LAYER, 0.0, 8.0, 0.05, ""),
    num("l.strands", "Light strands (sheet)", LAYER, 0.0, 32.0, 1.0, ""),
    swatch("l.color", "Body", LCOL),
    swatch("l.edge", "Edge glow", LCOL),
    num("l.alpha", "Body opacity", LCOL, 0.0, 1.0, 0.01, ""),
    num("l.glow", "Glow opacity", LCOL, 0.0, 1.0, 0.01, ""),
    num("l.y", "Height on the area", LMOVE, 0.0, 1.0, 0.01, ""),
    num("l.height", "Swing", LMOVE, 0.0, 0.5, 0.01, ""),
    num("l.thickness", "Thickness", LMOVE, 0.01, 0.5, 0.005, ""),
    num("l.waves", "Waves across", LMOVE, 0.1, 8.0, 0.05, ""),
    num("l.speed", "Speed", LMOVE, -10.0, 10.0, 0.05, ""),
    num("l.phase", "Phase", LMOVE, -10.0, 10.0, 0.05, ""),
    num("l.tilt", "Perspective", LMOVE, -1.0, 1.0, 0.01, ""),
    num("l.rise", "Slant", LMOVE, -1.0, 1.0, 0.01, ""),
];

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
        "wave.layer" => return layer as f32,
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
    }
}

// ------------------------------------------------------------------ the page's layers

fn page_no(page: usize) -> u32 {
    page as u32 + 1
}

/// What page `page` shows, top first: the icons, its effects, its picture, its wave.
fn layers(app: &AppWindow, page: usize) -> Vec<StudioLayer> {
    let s = app.global::<Studio>();
    let pages = creator::home_pages();
    let Some((n, src, wave)) = pages.get(page).cloned() else { return Vec::new() };
    let hidden = ST.with(|st| st.borrow().hidden.clone());
    let mut out = vec![StudioLayer {
        kind: "icons".into(),
        look: "icons".into(),
        shown: s.get_show_icons(),
        id: 0,
        title: "Icons".into(),
        detail: "Bubbles and page dots".into(),
        removable: false,
        over: false,
    }];
    let mut replaced = false;
    let custom = creator::plugin(|p| {
        for id in effects::page_effects(p, n) {
            let Some(node) = effects::effect(p, id) else { continue };
            let (title, detail, look) = describe(node);
            replaced |= effects::replaces_wave(node);
            out.push(StudioLayer {
                kind: "effect".into(),
                look: look.into(),
                shown: !hidden.contains(&id),
                id,
                title: title.into(),
                detail: detail.into(),
                removable: true,
                over: false,
            });
        }
        let id = custom_waves::page_wave(p, n)?;
        let node = custom_waves::find(p, id)?;
        Some((id, wave_name(node, id)))
    });
    let file = std::path::Path::new(&src).file_name().map(|f| f.to_string_lossy().into_owned());
    out.push(StudioLayer {
        kind: "picture".into(),
        look: "picture".into(),
        shown: s.get_show_picture(),
        id: 0,
        title: "Page picture".into(),
        detail: match file {
            Some(f) if creator::plugin(|p| ps::hides_image(p, n)) => format!("{f} · hidden"),
            Some(f) => f,
            None => "None (the wave shows)".into(),
        }
        .into(),
        removable: false,
        over: false,
    });
    out.push(match custom {
        Some((id, name)) if !replaced => StudioLayer {
            kind: "custom".into(),
            look: "custom".into(),
            shown: s.get_show_wave(),
            id,
            title: "Custom wave".into(),
            detail: name.into(),
            removable: true,
            over: false,
        },
        _ => StudioLayer {
            kind: "wave".into(),
            look: "stock".into(),
            shown: s.get_show_wave(),
            id: 0,
            title: if replaced { "Stock wave (off)".into() } else { "Stock wave".into() },
            detail: format!("Wave {wave}").into(),
            removable: false,
            over: false,
        },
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
fn selected_effect_id(app: &AppWindow) -> Option<i32> {
    let s = app.global::<Studio>();
    let l = s.get_layers().row_data(usize::try_from(s.get_layer()).ok()?)?;
    (l.kind == "effect").then_some(l.id)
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
    if s.get_layer() >= ls.len() as i32 {
        s.set_layer(-1);
    }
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
fn show_rows(key: String, mut rows: Vec<StudioField>) {
    // (each group is one box: its first and last rows close it)
    for i in 0..rows.len() {
        rows[i].first = i == 0 || rows[i - 1].group != rows[i].group;
        rows[i].last = i + 1 == rows.len() || rows[i + 1].group != rows[i].group;
    }
    ST.with(|st| {
        let mut st = st.borrow_mut();
        let model = st.fields.clone();
        if st.inspector_key != key || model.row_count() != rows.len() {
            st.inspector_key = key;
            model.set_vec(rows);
            return;
        }
        for (i, r) in rows.into_iter().enumerate() {
            let old = model.row_data(i).unwrap();
            if old.value != r.value || old.swatch != r.swatch || old.options.row_count() != r.options.row_count() {
                model.set_row_data(i, r);
            }
        }
    });
}

fn refresh_inspector(app: &AppWindow) {
    let s = app.global::<Studio>();
    // (a picked layer is the page's: the inspector is back on the page)
    if s.get_layer() >= 0 {
        s.set_scope(0);
    }
    s.set_fields(ModelRc::from(ST.with(|st| st.borrow().fields.clone())));
    s.set_show_area(false);
    if let Some(e) = selected_emitter(app) {
        let mut group = "";
        let rows = EMITTER_DEFS
            .iter()
            .map(|d| {
                let first = d.group != group;
                group = d.group;
                let sw = if d.kind == 3 { swatch_of(e.color) } else { Color::default() };
                row(d, emitter_get(&e, d.key), sw, first, Vec::new())
            })
            .collect();
        show_rows(format!("emitter:{}", e.id), rows);
        s.set_inspector_title("Particles".into());
        s.set_inspector_note(format!("Picture: {}.{}", e.image, memory_note(e.id)).into());
        s.set_show_area(true);
        s.set_area_x(e.area[0]);
        s.set_area_y(e.area[1]);
        s.set_area_w(e.area[2]);
        s.set_area_h(e.area[3]);
        return;
    }
    if let Some((id, w)) = selected_wave(app) {
        let layer = ST.with(|st| {
            let mut st = st.borrow_mut();
            st.wave_layer = st.wave_layer.min(w.fx.layers.max(1) as usize - 1);
            st.wave_layer
        });
        let l = w.fx.layer[layer];
        let sky = w.sky.map(|s| s.0).unwrap_or_default();
        let layer_names: Vec<SharedString> = (1..=w.fx.layers).map(|i| format!("Layer {i}").into()).collect();
        let mut group = "";
        let rows = WAVE_DEFS
            .iter()
            .filter(|d| !(d.key.starts_with("sky.") && d.key != "sky.on" && w.sky.is_none()))
            .filter(|d| !(d.key == "wave.add" && w.fx.layers as usize >= waverender::LAYERS))
            .filter(|d| !(d.key == "wave.remove" && w.fx.layers <= 1))
            .map(|d| {
                let first = d.group != group;
                group = d.group;
                let sw = match d.key {
                    "sky.top" => swatch_of(sky.top),
                    "sky.horizon" => swatch_of(sky.horizon),
                    "sky.bottom" => swatch_of(sky.bottom),
                    "l.color" => swatch_of(l.color),
                    "l.edge" => swatch_of(l.edge),
                    _ => Color::default(),
                };
                let opts = if d.key == "wave.layer" { layer_names.clone() } else { Vec::new() };
                row(d, wave_get(&w, layer, d.key), sw, first, opts)
            })
            .collect();
        show_rows(format!("wave:{id}:{}:{}", w.sky.is_some(), w.fx.layers), rows);
        s.set_inspector_title("Wave render".into());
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
        let mut note = "Drawn by the plugin in place of the stock wave.".to_string();
        if !music.is_empty() {
            note += &format!(" Layer {} follows the music: {}.", layer + 1, music.join(", "));
        }
        note += &memory_note(id);
        s.set_inspector_note(note.into());
        return;
    }
    let page = ST.with(|st| st.borrow().page) + 1;
    if s.get_scope() == 1 {
        show_rows("settings:theme".into(), studio_settings::theme_rows());
        s.set_inspector_title("Whole theme".into());
        s.set_inspector_note("These apply to every page of the theme.".into());
        return;
    }
    let stock = creator::home_pages().get(page - 1).map(|p| p.2).unwrap_or(0);
    let layer = usize::try_from(s.get_layer()).ok().and_then(|i| s.get_layers().row_data(i));
    let rows = match &layer {
        Some(l) if l.kind == "custom" => studio_settings::wave_rows(page as u32),
        Some(l) if l.kind == "picture" => studio_settings::picture_rows(page as u32),
        Some(l) if l.kind == "icons" => studio_settings::icons_rows(),
        None => studio_settings::page_rows(page as u32),
        _ => Vec::new(),
    };
    let kind = layer.as_ref().map(|l| l.kind.to_string()).unwrap_or_default();
    show_rows(format!("settings:{page}:{kind}"), rows);
    let (title, note) = match layer {
        Some(l) if l.kind == "wave" && l.title.ends_with("(off)") => (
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
    });
    s.set_show_icons(true);
    s.set_show_picture(true);
    s.set_show_wave(true);
    s.set_adding(false);
    let page = ST.with(|st| st.borrow().page);
    s.set_page(page as i32);
    s.set_layer(first_effect(app, page));
    refresh_all(app);
    app.global::<Shell>().set_page(crate::Page::Studio);
}

/// The first effect's row on the page (-1 when it has none).
fn first_effect(app: &AppWindow, page: usize) -> i32 {
    layers(app, page).iter().position(|l| l.kind == "effect").map(|i| i as i32).unwrap_or(-1)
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
        st.wave_layer = 0;
    });
    let s = app.global::<Studio>();
    // (picking a page shows its settings: the page's, the theme's and the system icons)
    s.set_layer(-1);
    s.set_page(i);
    s.set_layer(first_effect(app, i.max(0) as usize));
    refresh_layers(app);
}

fn edit_emitter(app: &AppWindow, e: &Emitter) {
    creator::edit_plugin(app, |p, _| {
        if let Some(n) = effects::effect_mut(p, e.id) {
            e.write(n);
        }
    });
}

fn edit_wave(app: &AppWindow, id: i32, f: impl FnOnce(&mut XmlNode)) {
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
    let page = ST.with(|st| st.borrow().page);
    if studio_settings::set(app, page_no(page), key, v) {
        refresh_all(app);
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
    let layer = ST.with(|st| st.borrow().wave_layer);
    let l = w.fx.layer[layer];
    let (name, i) = split_key(key);
    let num = |x: f32| effects::fmt_num(x);
    let rgb = |mut c: [f32; 3]| {
        c[i.min(2)] = v.clamp(0.0, 1.0);
        waverender::color_text(c)
    };
    let sky = w.sky.map(|s| s.0).unwrap_or_default();
    match key {
        "wave.layer" => {
            ST.with(|st| st.borrow_mut().wave_layer = v.round().max(0.0) as usize);
            refresh_inspector(app);
            return;
        }
        "wave.add" => {
            edit_wave(app, id, |wr| waverender::edit(wr, Edit::AddLayer));
            ST.with(|st| st.borrow_mut().wave_layer = w.fx.layers as usize);
        }
        "wave.remove" => {
            edit_wave(app, id, |wr| waverender::edit(wr, Edit::RemoveLayer(layer)));
            ST.with(|st| st.borrow_mut().wave_layer = layer.saturating_sub(1));
        }
        "wr.add" => edit_wave(app, id, |wr| waverender::edit(wr, Edit::Add(v > 0.5))),
        "sky.on" => edit_wave(app, id, |wr| {
            if v > 0.5 {
                waverender::edit(wr, Edit::Sky("at", "0.6".into()));
            } else if let XmlNode::Element { children, .. } = wr {
                children.retain(|c| !matches!(c, XmlNode::Element { name, .. } if name == "Sky"));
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

fn add_particles(app: &AppWindow, ex: &Example) {
    let page = page_no(ST.with(|s| s.borrow().page));
    let name = match example_picture(ex) {
        Ok(n) => n,
        Err(e) => return crate::show_toast(app, &format!("Couldn't make the example's picture: {e}"), true),
    };
    let ours = std::env::temp_dir().join("vta_studio").join(format!("{}.png", ex.key));
    let known = creator::plugin_file(&name).is_some();
    let added = creator::edit_plugin(app, |p, files| {
        let r = effects::add_effect(p, page, ex.node(&name));
        if r.is_ok() && !known {
            files.insert(name.clone(), ours.to_string_lossy().into_owned());
        }
        r
    });
    after_add(app, added);
}

fn add_wave_render(app: &AppWindow, node: XmlNode) {
    let page = page_no(ST.with(|s| s.borrow().page));
    ST.with(|st| st.borrow_mut().wave_layer = 0);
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
    let i = layers(app, page as usize - 1).iter().position(|l| l.kind == "custom").map(|i| i as i32).unwrap_or(-1);
    app.global::<Studio>().set_layer(i);
    refresh_layers(app);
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
    StudioExample { key: key.into(), name: name.into(), about: about.into(), thumb }
}

/// The starting points for `kind`: Blank first, then the examples.
fn add_options(page: usize, kind: &str) -> Vec<StudioExample> {
    match kind {
        "particles" => std::iter::once(&BLANK)
            .chain(EXAMPLES.iter())
            .map(|ex| option(ex.key.into(), ex.name.into(), ex.about.into(), png_image(&ex.picture_png(), (ex.emitter)().color)))
            .collect(),
        "render" => {
            let blank = effects::blank_wave_render();
            let mut out = vec![option("blank".into(), "Blank".into(), "One plain wave layer to build up.".into(), effect_thumb(&blank))];
            out.extend(PRESETS.iter().map(|p| option(p.key.into(), p.name.into(), p.about.into(), preset_thumb(p))));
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

fn open_add(app: &AppWindow) {
    let s = app.global::<Studio>();
    let page = ST.with(|st| st.borrow().page);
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
    match kind.as_str() {
        "particles" => {
            if let Some(ex) = std::iter::once(&BLANK).chain(EXAMPLES.iter()).find(|e| e.key == key) {
                add_particles(app, ex);
            }
        }
        "render" if key == "blank" => add_wave_render(app, effects::blank_wave_render()),
        "render" => {
            if let Some(p) = PRESETS.iter().find(|p| p.key == key) {
                add_wave_render(app, p.effect());
            }
        }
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
            refresh_pages(app);
            let page = ST.with(|s| s.borrow().page);
            let i = layers(app, page).iter().position(|l| l.kind == "effect" && l.id == id).map(|i| i as i32).unwrap_or(-1);
            app.global::<Studio>().set_layer(i);
            refresh_layers(app);
        }
        Err(e) => crate::show_toast(app, &e, true),
    }
}

/// Takes layer row `i` off the page (an effect, or the page's custom wave).
fn remove_layer(app: &AppWindow, i: i32) {
    let s = app.global::<Studio>();
    let Some(l) = usize::try_from(i).ok().and_then(|i| s.get_layers().row_data(i)) else { return };
    let page = page_no(ST.with(|s| s.borrow().page));
    match l.kind.as_str() {
        "effect" => {
            creator::edit_plugin(app, |p, _| effects::remove_effect(p, page, l.id));
            ST.with(|st| st.borrow_mut().hidden.remove(&l.id));
        }
        "custom" => creator::edit_plugin(app, |p, _| ps::remove_page_wave(p, page)),
        _ => return,
    }
    s.set_layer(-1);
    refresh_all(app);
}

/// Shows or hides a layer in the preview (only here; the theme doesn't change).
fn toggle_layer(app: &AppWindow, i: i32) {
    let s = app.global::<Studio>();
    let Some(l) = usize::try_from(i).ok().and_then(|i| s.get_layers().row_data(i)) else { return };
    match l.kind.as_str() {
        "icons" => s.set_show_icons(!s.get_show_icons()),
        "picture" => s.set_show_picture(!s.get_show_picture()),
        "wave" | "custom" => s.set_show_wave(!s.get_show_wave()),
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
    let Some(mut e) = selected_emitter(app) else { return };
    e.area[0] = (e.area[0] + dx).round();
    e.area[1] = (e.area[1] + dy).round();
    edit_emitter(app, &e);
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

fn tick_frame(app: &AppWindow) {
    let s = app.global::<Studio>();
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
                // "Page comes into view"
                st.stage.replay();
            }
            let fx = creator::page_effects_preview(page_no(key.0), &st.hidden);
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
        let f = st.stage.render(gate);
        crate::wave::set_music(crate::wave::Sim::Studio, creator::plugin(|p| vta_core::custom_waves::page_music(p, page_no(st.page))));
        s.set_wave(if shown { crate::wave::frame_values(crate::wave::Sim::Studio, now, st.clock) } else { Image::default() });
        s.set_fx_behind_picture(f.behind_picture);
        s.set_fx_behind_icons(f.behind_icons);
        s.set_fx_front(f.front);
    });
}

pub fn wire(app: &AppWindow) {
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
            s.set_layer(if s.get_layer() == i { -1 } else { i });
            ST.with(|st| st.borrow_mut().wave_layer = 0);
            refresh_inspector(&app);
        }
    });
    let a = app.as_weak();
    s.on_set_field(move |key, v| {
        if let Some(app) = a.upgrade() {
            set_field(&app, &key, v);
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
            add_option(&app, &k);
        }
    });
    let a = app.as_weak();
    s.on_toggle_layer(move |i| {
        if let Some(app) = a.upgrade() {
            toggle_layer(&app, i);
        }
    });
    let a = app.as_weak();
    s.on_remove_layer(move |i| {
        if let Some(app) = a.upgrade() {
            remove_layer(&app, i);
        }
    });
    let a = app.as_weak();
    s.on_move_area(move |dx, dy| {
        if let Some(app) = a.upgrade() {
            move_area(&app, dx, dy);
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
