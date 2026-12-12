//! The Home Screen Studio: the creator's screen for the theme's plugin parts. It works on the
//! creator's pages (set up on its Home Pages tab) and the theme's plugin data, which the
//! creator saves with the theme. A theme only uses the plugin once something here is added.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use vta_core::effects::{self, Attach, Emitter, EXAMPLES};
use vta_core::theme::XmlNode;

use crate::creator_view as creator;
use crate::fx_render::FxStage;
use crate::{AppWindow, Shell, Studio, StudioExample, StudioField, StudioLayer, StudioPageItem};

struct State {
    page: usize,
    stage: FxStage,
    stage_key: (usize, u64),
    fields: Rc<VecModel<StudioField>>,
    pictures: HashMap<String, Image>,
    last: Instant,
    started: Instant,
    timer: Option<slint::Timer>,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State {
        page: 0,
        stage: FxStage::default(),
        stage_key: (usize::MAX, 0),
        fields: Rc::new(VecModel::default()),
        pictures: HashMap::new(),
        last: Instant::now(),
        started: Instant::now(),
        timer: None,
    });
}

// ------------------------------------------------------------------ the inspector's settings

/// kind: 0 number, 1 switch, 2 choice, 3 colour swatch.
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

const WHERE: &str = "WHERE IT SHOWS";
const SPAWN: &str = "SPAWNING";
const LIFE: &str = "LIFE";
const MOTION: &str = "MOTION";
const LOOK: &str = "LOOK";

const EMITTER_DEFS: &[Def] = &[
    Def {
        key: "attach",
        label: "Drawn on",
        group: WHERE,
        kind: 2,
        range: (0.0, 2.0, 1.0),
        unit: "",
        options: &["Page", "Wave layer", "Behind"],
    },
    switch("front", "In front of the icons", WHERE),
    switch("hide_wave", "Takes the wave's place (the wave fades out)", WHERE),
    num("max", "Particles at once", SPAWN, 1.0, 32.0, 1.0, ""),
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
    Def { key: "swatch", label: "Tint", group: LOOK, kind: 3, range: (0.0, 1.0, 1.0), unit: "", options: &[] },
    num("color.0", "Red", LOOK, 0.0, 1.0, 0.01, ""),
    num("color.1", "Green", LOOK, 0.0, 1.0, 0.01, ""),
    num("color.2", "Blue", LOOK, 0.0, 1.0, 0.01, ""),
];

fn get(e: &Emitter, key: &str) -> f32 {
    let b = |v: bool| if v { 1.0 } else { 0.0 };
    let (name, i) = key.split_once('.').map(|(n, i)| (n, i.parse::<usize>().ok())).unwrap_or((key, None));
    let pick = |a: &[f32]| a.get(i.unwrap_or(0)).copied().unwrap_or(0.0);
    match (name, key) {
        (_, "attach") => match e.attach {
            Attach::Page => 0.0,
            Attach::Background => 1.0,
            Attach::BehindImage => 2.0,
        },
        (_, "front") => b(e.front),
        (_, "hide_wave") => b(e.hide_wave),
        (_, "prewarm") => b(e.prewarm),
        (_, "after_fade") => b(e.start_after_fade),
        (_, "max") => e.max as f32,
        (_, "rate") => e.rate,
        (_, "fade_in") => e.fade_in,
        (_, "grow") => e.grow,
        (_, "area.x") => e.area[0],
        (_, "area.y") => e.area[1],
        (_, "area.w") => e.area[2],
        (_, "area.h") => e.area[3],
        ("life", _) => pick(&e.life),
        ("speed", _) => pick(&e.speed),
        ("angle", _) => pick(&e.angle),
        ("gravity", _) => pick(&e.gravity),
        ("spin", _) => pick(&e.spin),
        ("size", _) => pick(&e.size),
        ("alpha", _) => pick(&e.alpha),
        ("color", _) => pick(&e.color),
        _ => 0.0,
    }
}

/// Sets one setting, kept inside what the plugin accepts.
fn put(e: &mut Emitter, key: &str, v: f32) {
    if !v.is_finite() {
        return;
    }
    let on = v > 0.5;
    let (name, i) = key.split_once('.').map(|(n, i)| (n, i.parse::<usize>().unwrap_or(0))).unwrap_or((key, 0));
    match (name, key) {
        (_, "attach") => {
            e.attach = match v.round() as i32 {
                1 => Attach::Background,
                2 => Attach::BehindImage,
                _ => Attach::Page,
            }
        }
        (_, "front") => e.front = on,
        (_, "hide_wave") => e.hide_wave = on,
        (_, "prewarm") => e.prewarm = on,
        (_, "after_fade") => e.start_after_fade = on,
        (_, "max") => e.max = v.round().clamp(1.0, effects::MAX_SPRITES as f32) as u32,
        (_, "rate") => e.rate = v.clamp(0.0, 200.0),
        (_, "fade_in") => e.fade_in = v.clamp(0.0, 10.0),
        (_, "grow") => e.grow = v.clamp(0.0, 20.0),
        (_, "area.x") => e.area[0] = v,
        (_, "area.y") => e.area[1] = v,
        (_, "area.w") => e.area[2] = v.max(0.0),
        (_, "area.h") => e.area[3] = v.max(0.0),
        ("life", _) => e.life[i.min(1)] = v.max(0.05),
        ("speed", _) => e.speed[i.min(1)] = v,
        ("angle", _) => e.angle[i.min(1)] = v,
        ("gravity", _) => e.gravity[i.min(1)] = v,
        ("spin", _) => e.spin[i.min(1)] = v,
        ("size", _) => e.size[i.min(1)] = v.max(0.0),
        ("alpha", _) => e.alpha[i.min(1)] = v.clamp(0.0, 1.0),
        ("color", _) => e.color[i.min(2)] = v.clamp(0.0, 1.0),
        _ => {}
    }
}

fn field_row(d: &Def, e: &Emitter, first: bool) -> StudioField {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    StudioField {
        key: d.key.into(),
        label: d.label.into(),
        group: d.group.into(),
        first,
        kind: d.kind,
        value: get(e, d.key),
        minimum: d.range.0,
        maximum: d.range.1,
        step: d.range.2,
        unit: d.unit.into(),
        options: ModelRc::new(VecModel::from(d.options.iter().map(|o| SharedString::from(*o)).collect::<Vec<_>>())),
        swatch: Color::from_rgb_u8(c(e.color[0]), c(e.color[1]), c(e.color[2])),
    }
}

// ------------------------------------------------------------------ the page's layers

fn page_no(page: usize) -> u32 {
    page as u32 + 1
}

/// What page `page` shows, top first: its effects, its picture, its wave.
fn layers(page: usize) -> Vec<StudioLayer> {
    let pages = creator::home_pages();
    let Some((n, src, wave)) = pages.get(page).cloned() else { return Vec::new() };
    let mut out = Vec::new();
    let custom_wave = creator::plugin(|p| {
        for id in effects::page_effects(p, n) {
            let Some(node) = effects::effect(p, id) else { continue };
            let (title, detail) = describe(node);
            out.push(StudioLayer { kind: "effect".into(), id, title: title.into(), detail: detail.into(), removable: true });
        }
        p.backgrounds.get(&n).is_some_and(|kids| {
            kids.iter().any(|k| matches!(k, XmlNode::Element { name, text, .. } if name == "m_customWave" && text.trim() != "0"))
        })
    });
    let file = std::path::Path::new(&src).file_name().map(|f| f.to_string_lossy().into_owned());
    out.push(StudioLayer {
        kind: "picture".into(),
        id: 0,
        title: "Page picture".into(),
        detail: file.unwrap_or_else(|| "None (the wave shows)".into()).into(),
        removable: false,
    });
    out.push(StudioLayer {
        kind: "wave".into(),
        id: 0,
        title: "Wave".into(),
        detail: if custom_wave { format!("Custom · stock {wave} without plugin") } else { format!("Stock wave {wave}") }.into(),
        removable: false,
    });
    out
}

fn describe(node: &XmlNode) -> (String, String) {
    let XmlNode::Element { attrs, children, .. } = node else { return ("Effect".into(), String::new()) };
    let image = attrs.iter().find(|(k, _)| k == "image").map(|(_, v)| v.clone()).unwrap_or_default();
    let has = |n: &str| children.iter().any(|c| matches!(c, XmlNode::Element { name, .. } if name == n));
    let title = if has("Emitter") {
        "Particles"
    } else if has("WaveRender") {
        "Drawn wave"
    } else if has("Bars") {
        "Music bars"
    } else if has("Track") {
        "Animation"
    } else {
        "Effect"
    };
    (title.into(), image)
}

// ------------------------------------------------------------------ refreshing the screen

fn refresh_pages(app: &AppWindow) {
    let s = app.global::<Studio>();
    let items: Vec<StudioPageItem> = creator::home_pages()
        .iter()
        .map(|(n, src, wave)| {
            let count = creator::plugin(|p| effects::page_effects(p, *n).len());
            let thumb = picture(src);
            let detail = match count {
                0 => format!("Wave {wave}"),
                1 => format!("Wave {wave} · 1 effect"),
                k => format!("Wave {wave} · {k} effects"),
            };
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

fn selected_effect(app: &AppWindow) -> Option<(u32, Emitter)> {
    let s = app.global::<Studio>();
    let i = s.get_layer();
    let l = s.get_layers().row_data(usize::try_from(i).ok()?)?;
    if l.kind != "effect" {
        return None;
    }
    let page = page_no(ST.with(|s| s.borrow().page));
    creator::plugin(|p| effects::effect(p, l.id).and_then(Emitter::read)).map(|e| (page, e))
}

fn refresh_layers(app: &AppWindow) {
    let page = ST.with(|s| s.borrow().page);
    let s = app.global::<Studio>();
    let ls = layers(page);
    let effects = ls.iter().filter(|l| l.kind == "effect").count();
    if s.get_layer() >= ls.len() as i32 {
        s.set_layer(-1);
    }
    s.set_layers(ModelRc::new(VecModel::from(ls)));
    s.set_effect_count(effects as i32);
    s.set_effect_limit(effects::PER_PAGE as i32);
    s.set_picture(picture(&creator::home_pages().get(page).map(|p| p.1.clone()).unwrap_or_default()));
    refresh_inspector(app, true);
}

/// The inspector for the selected layer. `rebuild`: a new layer (else only values change, so
/// a slider being dragged stays put).
fn refresh_inspector(app: &AppWindow, rebuild: bool) {
    let s = app.global::<Studio>();
    let model = ST.with(|st| st.borrow().fields.clone());
    if let Some((_, e)) = selected_effect(app) {
        if rebuild || model.row_count() != EMITTER_DEFS.len() {
            let mut group = "";
            let rows: Vec<StudioField> = EMITTER_DEFS
                .iter()
                .map(|d| {
                    let first = d.group != group;
                    group = d.group;
                    field_row(d, &e, first)
                })
                .collect();
            model.set_vec(rows);
        } else {
            for (i, d) in EMITTER_DEFS.iter().enumerate() {
                let mut row = model.row_data(i).unwrap();
                let fresh = field_row(d, &e, row.first);
                if fresh.value != row.value || fresh.swatch != row.swatch {
                    row.value = fresh.value;
                    row.swatch = fresh.swatch;
                    model.set_row_data(i, row);
                }
            }
        }
        s.set_fields(ModelRc::from(model.clone()));
        s.set_inspector_title("Particles".into());
        s.set_inspector_note(format!("Picture: {}", e.image).into());
        s.set_show_area(true);
        s.set_area_x(e.area[0]);
        s.set_area_y(e.area[1]);
        s.set_area_w(e.area[2]);
        s.set_area_h(e.area[3]);
        return;
    }
    model.set_vec(Vec::new());
    s.set_fields(ModelRc::from(model));
    s.set_show_area(false);
    let page = ST.with(|st| st.borrow().page) + 1;
    let layer = usize::try_from(s.get_layer()).ok().and_then(|i| s.get_layers().row_data(i));
    let (title, note) = match layer {
        Some(l) if l.kind == "wave" => (
            "Wave".to_string(),
            "The page's stock wave is chosen on the creator's Home Pages tab. Designing custom waves comes next in this screen.".to_string(),
        ),
        Some(l) if l.kind == "picture" => {
            ("Page picture".to_string(), "The picture is chosen on the creator's Home Pages tab.".to_string())
        }
        Some(l) => (
            l.title.to_string(),
            "This kind of effect can't be edited here yet. It stays in the theme as it is, and you can remove it from the page.".to_string(),
        ),
        None => (
            format!("Page {page}"),
            "Pick a layer to change it, or add an effect from an example below. A theme only uses the vtatheme plugin once you add something here.".to_string(),
        ),
    };
    s.set_inspector_title(title.into());
    s.set_inspector_note(note.into());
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
        st.stage_key = (usize::MAX, 0);
        st.pictures.clear();
        st.stage.forget_pictures();
    });
    let examples: Vec<StudioExample> = EXAMPLES
        .iter()
        .map(|ex| StudioExample {
            key: ex.key.into(),
            name: ex.name.into(),
            about: ex.about.into(),
            thumb: png_image(&ex.picture_png(), (ex.emitter)().color),
        })
        .collect();
    s.set_examples(ModelRc::new(VecModel::from(examples)));
    s.set_page(ST.with(|st| st.borrow().page) as i32);
    // the first effect is selected, if the page has one
    s.set_layer(if layers(ST.with(|st| st.borrow().page)).first().is_some_and(|l| l.kind == "effect") { 0 } else { -1 });
    refresh_all(app);
    app.global::<Shell>().set_page(crate::Page::Studio);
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

fn select_page(app: &AppWindow, i: i32) {
    ST.with(|st| st.borrow_mut().page = i.max(0) as usize);
    let s = app.global::<Studio>();
    s.set_page(i);
    s.set_layer(if layers(i.max(0) as usize).first().is_some_and(|l| l.kind == "effect") { 0 } else { -1 });
    refresh_layers(app);
}

fn set_field(app: &AppWindow, key: &str, v: f32) {
    let Some((_, mut e)) = selected_effect(app) else { return };
    put(&mut e, key, v);
    creator::edit_plugin(app, |p, _| {
        if let Some(n) = effects::effect_mut(p, e.id) {
            e.write(n);
        }
    });
    refresh_inspector(app, false);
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

fn add_example(app: &AppWindow, key: &str) {
    let Some(ex) = EXAMPLES.iter().find(|e| e.key == key) else { return };
    let page = page_no(ST.with(|s| s.borrow().page));
    let name = match example_picture(ex) {
        Ok(n) => n,
        Err(e) => return crate::show_toast(app, &format!("Couldn't make the example's picture: {e}"), true),
    };
    let ours = std::env::temp_dir().join("vta_studio").join(format!("{}.png", ex.key));
    let added = creator::edit_plugin(app, |p, files| {
        let r = effects::add_effect(p, page, ex.node(&name));
        if r.is_ok() && !files.contains_key(&name) && creator_has_no_file(&name) {
            files.insert(name.clone(), ours.to_string_lossy().into_owned());
        }
        r
    });
    match added {
        Ok(_) => {
            let s = app.global::<Studio>();
            s.set_layer(effects_on_page(page) as i32 - 1);
            refresh_all(app);
        }
        Err(e) => crate::show_toast(app, &e, true),
    }
}

fn creator_has_no_file(name: &str) -> bool {
    creator::plugin_file(name).is_none()
}

fn effects_on_page(page: u32) -> usize {
    creator::plugin(|p| effects::page_effects(p, page).len())
}

fn remove_layer(app: &AppWindow, id: i32) {
    let page = page_no(ST.with(|s| s.borrow().page));
    creator::edit_plugin(app, |p, _| effects::remove_effect(p, page, id));
    app.global::<Studio>().set_layer(-1);
    refresh_all(app);
}

fn move_area(app: &AppWindow, dx: f32, dy: f32) {
    let Some((_, mut e)) = selected_effect(app) else { return };
    e.area[0] = (e.area[0] + dx).round();
    e.area[1] = (e.area[1] + dy).round();
    creator::edit_plugin(app, |p, _| {
        if let Some(n) = effects::effect_mut(p, e.id) {
            e.write(n);
        }
    });
    refresh_inspector(app, false);
}

/// One canvas frame: the page's wave and its effects, moved on by the real time passed.
fn tick(app: &AppWindow) {
    if app.global::<Shell>().get_page() != crate::Page::Studio {
        return;
    }
    let s = app.global::<Studio>();
    let pages = creator::home_pages();
    ST.with(|st| {
        let mut st = st.borrow_mut();
        let now = Instant::now();
        let dt = (now - st.last).as_secs_f32().min(0.1);
        st.last = now;
        let key = (st.page, creator::plugin_gen());
        if st.stage_key != key {
            let restart = st.stage_key.0 != key.0;
            st.stage.set(creator::page_emitters(page_no(key.0)), restart);
            st.stage_key = key;
        }
        if s.get_playing() {
            st.stage.step(dt);
        }
        let wave = pages.get(st.page).map(|p| p.2).unwrap_or(0);
        let secs = st.started.elapsed().as_secs_f32();
        s.set_wave(crate::wave::frame(wave, wave, 1.0, secs));
        let f = st.stage.render();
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
    s.on_close(move || {
        if let Some(app) = a.upgrade() {
            app.global::<Shell>().set_page(crate::Page::Creator);
        }
    });
    let a = app.as_weak();
    s.on_select_page(move |i| {
        if let Some(app) = a.upgrade() {
            select_page(&app, i);
        }
    });
    let a = app.as_weak();
    s.on_select_layer(move |i| {
        if let Some(app) = a.upgrade() {
            app.global::<Studio>().set_layer(i);
            refresh_inspector(&app, true);
        }
    });
    let a = app.as_weak();
    s.on_set_field(move |key, v| {
        if let Some(app) = a.upgrade() {
            set_field(&app, &key, v);
        }
    });
    let a = app.as_weak();
    s.on_add_example(move |key| {
        if let Some(app) = a.upgrade() {
            add_example(&app, &key);
        }
    });
    let a = app.as_weak();
    s.on_remove_layer(move |id| {
        if let Some(app) = a.upgrade() {
            remove_layer(&app, id);
        }
    });
    let a = app.as_weak();
    s.on_move_area(move |dx, dy| {
        if let Some(app) = a.upgrade() {
            move_area(&app, dx, dy);
        }
    });
    let a = app.as_weak();
    s.on_restart(move || {
        if a.upgrade().is_some() {
            ST.with(|st| st.borrow_mut().stage_key = (usize::MAX, 0));
        }
    });
    let a = app.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(33), move || {
        if let Some(app) = a.upgrade() {
            tick(&app);
        }
    });
    ST.with(|st| st.borrow_mut().timer = Some(timer));
}

