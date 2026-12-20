//! The plugin's own drawn waves (`<WaveRender>` in an `<Effect>`): read from and written to
//! theme.xml like the plugin reads them (vtatheme `xml.c` parse_wavefx / parse_wlayer), and drawn
//! by the plugin's very own code (native/waverender, compiled in), so the preview is the Vita's.

use crate::effects::fmt_num;
use crate::theme::XmlNode;

pub const LAYERS: usize = 4;
const MUSIC_BARS: usize = 16;

/// Layer styles (`WR_*`), in the plugin's order, with their theme.xml names.
pub const STYLES: [&str; 11] = ["ribbon", "line", "fill", "fillUp", "dots", "bars", "sheet", "sparkle", "surface", "crest", "crestUp"];
/// Curve shapes (`WS_*`).
pub const SHAPES: [&str; 8] = ["sine", "saw", "square", "triangle", "noise", "flat", "spectrum", "spectrumMid"];
/// Music bands (`MB_*`): level bass mid treble beat peak, then bar0..bar15.
pub const BANDS: [&str; 6] = crate::plugin_settings::MUSIC_BANDS;

/// The plugin's `vta_wlayer`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Layer {
    pub style: u8,
    pub shape: u8,
    pub mirror: u8,
    pub count: u8,
    pub strands: u8,
    pub strand_k: f32,
    pub twist: f32,
    pub tilt: f32,
    pub rise: f32,
    pub color2: [f32; 3],
    pub edge2: [f32; 3],
    pub cycle: f32,
    pub col_band: u8,
    pub rip_band: u8,
    pub has2: u8,
    pub along: u8,
    pub color_end: [f32; 3],
    pub edge_end: [f32; 3],
    pub col_music: f32,
    pub ripple: f32,
    pub spd_band: u8,
    pub spd_music: f32,
    pub color: [f32; 3],
    pub edge: [f32; 3],
    pub alpha: f32,
    pub glow: f32,
    pub height: f32,
    pub thick: f32,
    pub speed: f32,
    pub freq: f32,
    pub phase: f32,
    pub y: f32,
    pub amp_band: i32,
    pub amp_music: f32,
    pub glow_band: i32,
    pub glow_music: f32,
}

/// The plugin's `vta_wavefx`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WaveFx {
    pub on: i32,
    /// x y w h on the 960x544 screen.
    pub area: [f32; 4],
    /// The picture's size: half the area (widths a multiple of 16).
    pub pw: i32,
    pub ph: i32,
    pub layers: i32,
    /// `blend="add"`.
    pub add: i32,
    /// `intro="psp"`: the PSP's start-up, once after a boot or theme change (INTRO_*).
    pub intro: i32,
    pub layer: [Layer; LAYERS],
}

/// The plugin's `vta_skyfx`: a gradient behind the wave.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sky {
    pub on: i32,
    pub top: [f32; 3],
    pub horizon: [f32; 3],
    pub bottom: [f32; 3],
    pub at: f32,
    pub band: i32,
    pub amt: f32,
    /// glow / glow2 = "x y radius r g b": a soft round light added (radius 0 = none)
    pub glow: [[f32; 6]; 2],
    /// Its WaveRender's `intro` (the start-up starts when the sky shows, if first).
    pub intro: i32,
}

pub const INTRO_PSP: i32 = 1;

extern "C" {
    fn vta_app_wr_layout(o: *mut i32);
    fn vta_app_wr_new(g: *const WaveFx, fps: f32) -> *mut std::ffi::c_void;
    fn vta_app_wr_set(v: *mut std::ffi::c_void, g: *const WaveFx);
    fn vta_app_wr_morph(v: *mut std::ffi::c_void, g: *const WaveFx, secs: f32) -> i32;
    fn vta_app_wr_music(playing: i32, level: f32, bass: f32, mid: f32, treble: f32, beat: f32, peak: f32, bars: *const f32);
    fn vta_app_wr_frame(v: *mut std::ffi::c_void, f: i32, rgba: *mut u8);
    fn vta_app_wr_free(v: *mut std::ffi::c_void);
    fn vta_app_wr_intro(kind: i32, e: f32);
    fn vta_app_wr_stars(out: *mut f32);
}

/// How many sharp specks a WaveRender's first sparkle layer hands to sprites (the plugin's VTA_STARS).
pub const STARS: usize = 60;

/// The frame drawn last's sharp specks as the plugin's sprites draw them on the 960x544 screen: each
/// pixel they touch with its colour and strength (0..1, times the wave's own `alpha`).
pub fn for_each_star_pixel(g: &WaveFx, alpha: f32, mut put: impl FnMut(usize, usize, [f32; 3], f32)) {
    let Some(l) = g.layer[..g.layers as usize].iter().find(|l| STYLES.get(l.style as usize) == Some(&"sparkle")) else { return };
    let mut s = [0f32; STARS * 5];
    unsafe { vta_app_wr_stars(s.as_mut_ptr()) };
    let col = l.color.map(|c| 0.55 + 0.45 * c);
    let [ax, ay, aw, ah] = g.area;
    const TINT: [[f32; 3]; 3] = [[1.0, 0.86, 0.55], [0.78, 0.88, 1.0], [1.0, 0.8, 0.9]];
    for st in s.chunks(5) {
        let a = (st[2] * alpha).min(1.0);
        if a < 0.01 {
            continue;
        }
        // the plugin's dot: 8x8 drawn 8 pixels wide on whole pixels (a 2x2 core, a soft glow); a
        // glint tinted like the flake (gold / pale blue / pink)
        let tn = TINT[(st[3] * 2.999) as usize];
        let c: [f32; 3] = std::array::from_fn(|i| col[i] + (tn[i] - col[i]) * st[4]);
        // drawn 8 + 8 x glint pixels wide (its glare grows as it flashes): the texture scaled
        let (cx, cy) = ((ax + st[0] * aw + 0.5).floor(), (ay + st[1] * ah + 0.5).floor());
        let s = (8.0 + 8.0 * st[4]) / 8.0;
        let r = (4.0 * s).ceil() as i32;
        for py in -r..r {
            for px in -r..r {
                // the texel under this pixel's centre (bilinear like the GPU is close enough at these sizes)
                let (dx, dy) = ((px as f32 + 0.5) / s, (py as f32 + 0.5) / s);
                let d = (dx * dx + dy * dy).sqrt();
                let h = if d < 0.8 { 1.0 } else if d > 4.0 { 0.0 } else { 0.5 * (1.0 - (d - 0.7) / 3.3).powi(2) };
                let (x, y) = (cx as i32 + px, cy as i32 + py);
                if h > 0.0 && (0..960).contains(&x) && (0..544).contains(&y) {
                    put(x as usize, y as usize, c, a * h);
                }
            }
        }
    }
}

/// Where the drawing code's start-up clock is (`e` < 0: none): the app's stand-in for the plugin's.
pub fn set_intro_time(kind: i32, e: f32) {
    unsafe { vta_app_wr_intro(kind, e) }
}

fn intro_word(a: &[(String, String)]) -> i32 {
    match attr(a, "intro").map(str::trim) {
        Some("psp") => INTRO_PSP,
        _ => 0,
    }
}

/// Whether these Rust structs match the compiled C ones.
pub fn layout_matches() -> bool {
    let mut o = [0i32; 7];
    unsafe { vta_app_wr_layout(o.as_mut_ptr()) };
    let l = Layer::default();
    let base = &l as *const Layer as usize;
    o == [
        std::mem::size_of::<Layer>() as i32,
        (&l.color as *const _ as usize - base) as i32,
        (&l.glow_music as *const _ as usize - base) as i32,
        std::mem::size_of::<WaveFx>() as i32,
        std::mem::offset_of!(WaveFx, layer) as i32,
        std::mem::size_of::<Sky>() as i32,
        (&l.spd_music as *const _ as usize - base) as i32,
    ]
}

// ------------------------------------------------------------------ reading (xml.c)

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn floats(s: &str) -> Vec<f32> {
    s.split_whitespace().map_while(|w| w.parse::<f32>().ok()).filter(|v| v.is_finite()).collect()
}

fn float_attr(a: &[(String, String)], name: &str, v: &mut f32, lo: f32, hi: f32) {
    if let Some(&x) = attr(a, name).map(floats).as_ref().and_then(|f| f.first()) {
        if x >= lo && x <= hi {
            *v = x;
        }
    }
}

fn rgb_attr(a: &[(String, String)], name: &str, rgb: &mut [f32; 3]) {
    if let Some(v) = attr(a, name).map(floats) {
        if v.len() >= 3 {
            for i in 0..3 {
                rgb[i] = v[i].clamp(0.0, 1.0);
            }
        }
    }
}

/// "band n" (music): the band (MB_* + 1, 0 if unknown) and its amount.
fn band_attr(a: &[(String, String)], name: &str) -> Option<(i32, f32)> {
    let s = attr(a, name)?.trim();
    let (w, rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    let band = match BANDS.iter().position(|b| *b == w) {
        Some(i) => i as i32,
        None => {
            let k: usize = w.strip_prefix("bar").filter(|d| (1..=2).contains(&d.len()))?.parse().ok()?;
            if k >= MUSIC_BARS {
                return None;
            }
            (BANDS.len() + k) as i32
        }
    };
    let m = floats(rest).first().copied().unwrap_or(0.0).clamp(-1.0, 10.0);
    Some((band + 1, m))
}

/// `parse_wlayer`: one layer's settings (what the element doesn't set stays).
fn read_layer(a: &[(String, String)], l: &mut Layer) {
    if let Some(i) = attr(a, "style").and_then(|s| STYLES.iter().position(|w| *w == s.trim())) {
        l.style = i as u8;
    }
    if let Some(i) = attr(a, "shape").and_then(|s| SHAPES.iter().position(|w| *w == s.trim())) {
        l.shape = i as u8;
    }
    let mut f = l.mirror as f32;
    float_attr(a, "mirror", &mut f, 0.0, 1.0);
    l.mirror = (f >= 0.5) as u8;
    let mut f = l.count as f32;
    float_attr(a, "count", &mut f, 2.0, 64.0);
    l.count = f as u8;
    float_attr(a, "tilt", &mut l.tilt, -1.0, 1.0);
    float_attr(a, "twist", &mut l.twist, 0.0, 8.0);
    let mut f = l.strands as f32;
    float_attr(a, "strands", &mut f, 0.0, 32.0);
    l.strands = f as u8;
    float_attr(a, "rise", &mut l.rise, -1.0, 1.0);
    float_attr(a, "colorCycle", &mut l.cycle, 0.0, 600.0);
    rgb_attr(a, "color", &mut l.color);
    rgb_attr(a, "edge", &mut l.edge);
    if attr(a, "color2").is_some() || attr(a, "edge2").is_some() {
        if l.has2 == 0 {
            l.color2 = l.color;
            l.edge2 = l.edge;
        }
        l.has2 = 1;
    }
    rgb_attr(a, "color2", &mut l.color2);
    if attr(a, "colorEnd").is_some() || attr(a, "edgeEnd").is_some() {
        if l.along == 0 {
            l.color_end = l.color;
            l.edge_end = l.edge;
        }
        l.along = 1;
    }
    rgb_attr(a, "colorEnd", &mut l.color_end);
    rgb_attr(a, "edgeEnd", &mut l.edge_end);
    rgb_attr(a, "edge2", &mut l.edge2);
    float_attr(a, "alpha", &mut l.alpha, 0.0, 1.0);
    float_attr(a, "glow", &mut l.glow, 0.0, 1.0);
    float_attr(a, "height", &mut l.height, 0.0, 0.5);
    float_attr(a, "thickness", &mut l.thick, 0.01, 0.5);
    float_attr(a, "speed", &mut l.speed, -10.0, 10.0);
    float_attr(a, "waves", &mut l.freq, 0.1, 8.0);
    float_attr(a, "phase", &mut l.phase, -100.0, 100.0);
    float_attr(a, "y", &mut l.y, 0.0, 1.0);
    if let Some((b, m)) = band_attr(a, "music") {
        (l.amp_band, l.amp_music) = (b, m);
    }
    if let Some((b, m)) = band_attr(a, "glowMusic") {
        (l.glow_band, l.glow_music) = (b, m);
    }
    if let Some((b, m)) = band_attr(a, "colorMusic") {
        (l.col_band, l.col_music) = (b as u8, m);
    }
    if let Some((b, m)) = band_attr(a, "ripple") {
        (l.rip_band, l.ripple) = (b as u8, m);
    }
    if let Some((b, m)) = band_attr(a, "speedMusic") {
        (l.spd_band, l.spd_music) = (b as u8, m);
    }
}

/// A layer's settings before the WaveRender's own attributes (the plugin's defaults).
pub fn default_layer() -> Layer {
    Layer {
        style: 0,
        color: [0.30, 0.50, 1.00],
        edge: [0.85, 0.92, 1.00],
        alpha: 0.30,
        glow: 0.90,
        height: 0.22,
        thick: 0.10,
        speed: 1.0,
        freq: 1.0,
        y: 0.5,
        count: 24,
        twist: 1.0,
        strand_k: 1.0,
        ..Layer::default()
    }
}

fn layer_elements(children: &[XmlNode]) -> impl Iterator<Item = &[(String, String)]> {
    children.iter().filter_map(|c| match c {
        XmlNode::Element { name, attrs, .. } if name == "Layer" => Some(attrs.as_slice()),
        _ => None,
    })
}

/// `parse_wavefx`: a `<WaveRender>` element.
pub fn read(wr: &XmlNode) -> Option<WaveFx> {
    let XmlNode::Element { name, attrs: a, children, .. } = wr else { return None };
    if name != "WaveRender" {
        return None;
    }
    let mut g = WaveFx { on: 1, area: [0.0, 150.0, 960.0, 320.0], ..WaveFx::default() };
    if let Some(v) = attr(a, "area").map(floats) {
        if v.len() >= 4 && v[2] >= 64.0 && v[3] >= 32.0 && v[2] <= 960.0 && v[3] <= 544.0 {
            g.area = [v[0], v[1], v[2], v[3]];
        }
    }
    g.pw = (((g.area[2] / 2.0) as i32 + 15) & !15).min(480);
    g.ph = ((g.area[3] / 2.0) as i32).clamp(16, 272);
    let mut d = default_layer();
    read_layer(a, &mut d);
    g.add = (attr(a, "blend").map(str::trim) == Some("add")) as i32;
    g.intro = intro_word(a);
    for la in layer_elements(children).take(LAYERS) {
        let l = &mut g.layer[g.layers as usize];
        *l = d;
        l.phase += 1.7 * g.layers as f32;
        read_layer(la, l);
        g.layers += 1;
    }
    if g.layers == 0 {
        let mut n = 3.0;
        float_attr(a, "layers", &mut n, 1.0, LAYERS as f32);
        g.layers = n as i32;
        for i in 0..g.layers as usize {
            let l = &mut g.layer[i];
            *l = d;
            // copies differ a little: shape, speed and fade (the back ones fainter)
            l.phase += 1.7 * i as f32;
            l.freq *= 1.0 + 0.3 * i as f32;
            l.speed *= 1.0 + 0.2 * i as f32;
            let fade = 1.0 - 0.22 * (g.layers as usize - 1 - i) as f32;
            l.alpha *= fade;
            l.glow *= fade;
        }
    }
    Some(g)
}

/// The `<Sky>` inside a WaveRender, and its area (the whole screen unless set).
pub fn read_sky(wr: &XmlNode) -> Option<(Sky, [f32; 4])> {
    let XmlNode::Element { children, attrs: wa, .. } = wr else { return None };
    let XmlNode::Element { attrs: a, .. } =
        children.iter().find(|c| matches!(c, XmlNode::Element { name, .. } if name == "Sky"))?
    else {
        return None;
    };
    let mut y = Sky {
        on: 1,
        top: [0.02, 0.03, 0.12],
        horizon: [0.10, 0.18, 0.45],
        bottom: [0.03, 0.05, 0.18],
        at: 0.6,
        ..Sky::default()
    };
    rgb_attr(a, "top", &mut y.top);
    rgb_attr(a, "horizon", &mut y.horizon);
    rgb_attr(a, "bottom", &mut y.bottom);
    float_attr(a, "at", &mut y.at, 0.01, 0.99);
    for (g, name) in ["glow", "glow2"].into_iter().enumerate() {
        if let Some(v) = attr(a, name).map(floats).filter(|v| v.len() >= 6) {
            y.glow[g] = [v[0], v[1], v[2].clamp(0.0, 2.0), v[3].clamp(-1.0, 1.0), v[4].clamp(-1.0, 1.0), v[5].clamp(-1.0, 1.0)];
        }
    }
    if let Some((b, m)) = band_attr(a, "music") {
        (y.band, y.amt) = (b, m);
    }
    y.intro = intro_word(wa);
    let mut area = [0.0, 0.0, 960.0, 544.0];
    if let Some(v) = attr(a, "area").map(floats) {
        for (i, x) in v.into_iter().take(4).enumerate() {
            area[i] = x;
        }
    }
    Some((y, area))
}

/// The sky's colour at (`fx`, `f`) (0..1 across, 0 top .. 1 bottom), as vta.h's vta_sky_at.
pub fn sky_at(y: &Sky, fx: f32, f: f32) -> [f32; 3] {
    let mut c = [0.0; 3];
    for n in 0..3 {
        c[n] = if f < y.at {
            y.top[n] + (y.horizon[n] - y.top[n]) * (f / y.at)
        } else {
            y.horizon[n] + (y.bottom[n] - y.horizon[n]) * ((f - y.at) / (1.0 - y.at))
        };
    }
    for v in &y.glow {
        if v[2] <= 0.0 {
            continue;
        }
        let (dx, dy) = ((fx - v[0]) / v[2], (f - v[1]) * (544.0 / 960.0) / v[2]);
        let d2 = dx * dx + dy * dy;
        if d2 < 1.0 {
            let w = (1.0 - d2) * (1.0 - d2);
            for n in 0..3 {
                c[n] += w * v[3 + n];
            }
        }
    }
    c.map(|v| v.clamp(0.0, 1.0))
}

/// Whether the sky changes across (has a glow), so it must be worked out per pixel.
pub fn sky_has_glow(y: &Sky) -> bool {
    y.glow.iter().any(|v| v[2] > 0.0)
}

// ------------------------------------------------------------------ writing

fn set(attrs: &mut Vec<(String, String)>, name: &str, value: Option<String>) {
    let at = attrs.iter().position(|(k, _)| k == name);
    match (at, value) {
        (Some(i), Some(v)) => attrs[i].1 = v,
        (None, Some(v)) => attrs.push((name.to_string(), v)),
        (Some(i), None) => {
            attrs.remove(i);
        }
        (None, None) => {}
    }
}

fn rgb_text(c: [f32; 3]) -> String {
    c.iter().map(|v| fmt_num(*v)).collect::<Vec<_>>().join(" ")
}

/// Gives the WaveRender explicit `<Layer>`s (one per layer it shows), so each can be changed on
/// its own; what each shows stays the same.
fn materialize_layers(wr: &mut XmlNode) {
    let Some(g) = read(wr) else { return };
    let XmlNode::Element { attrs, children, .. } = wr else { return };
    if layer_elements(children).next().is_some() {
        return;
    }
    // the WaveRender's own attributes stay the defaults; each copy's differences go on its Layer
    let mut d = default_layer();
    read_layer(attrs, &mut d);
    set(attrs, "layers", None);
    for i in 0..g.layers as usize {
        let l = &g.layer[i];
        let mut la: Vec<(String, String)> = Vec::new();
        let base_phase = d.phase + 1.7 * i as f32;
        if (l.phase - base_phase).abs() > 1e-4 {
            la.push(("phase".into(), fmt_num(l.phase - 1.7 * i as f32)));
        }
        for (name, v, dv) in [
            ("waves", l.freq, d.freq),
            ("speed", l.speed, d.speed),
            ("alpha", l.alpha, d.alpha),
            ("glow", l.glow, d.glow),
        ] {
            if (v - dv).abs() > 1e-4 {
                la.push((name.into(), fmt_num(v)));
            }
        }
        children.push(XmlNode::Element { name: "Layer".into(), attrs: la, text: String::new(), children: Vec::new() });
    }
}

/// One setting of the WaveRender as the designer changes it.
pub enum Edit<'a> {
    Area([f32; 4]),
    Add(bool),
    /// A layer's attribute (its theme.xml name) and text.
    Layer(usize, &'a str, String),
    Sky(&'a str, String),
    AddLayer,
    RemoveLayer(usize),
    /// Two layers trade places (layer 0 is drawn at the back).
    SwapLayers(usize, usize),
}

/// Changes a `<WaveRender>` element; everything else in it (music, comments) stays.
pub fn edit(wr: &mut XmlNode, e: Edit) {
    match e {
        Edit::Area(a) => {
            if let XmlNode::Element { attrs, .. } = wr {
                set(attrs, "area", Some(a.iter().map(|v| fmt_num(*v)).collect::<Vec<_>>().join(" ")));
            }
        }
        Edit::Add(on) => {
            if let XmlNode::Element { attrs, .. } = wr {
                set(attrs, "blend", on.then(|| "add".into()));
            }
        }
        Edit::Layer(i, name, value) => {
            materialize_layers(wr);
            let XmlNode::Element { children, .. } = wr else { return };
            if let Some(XmlNode::Element { attrs, .. }) =
                children.iter_mut().filter(|c| matches!(c, XmlNode::Element { name, .. } if name == "Layer")).nth(i)
            {
                set(attrs, name, Some(value));
            }
        }
        Edit::Sky(name, value) => {
            let XmlNode::Element { children, .. } = wr else { return };
            let i = match children.iter().position(|c| matches!(c, XmlNode::Element { name, .. } if name == "Sky")) {
                Some(i) => i,
                None => {
                    children.insert(0, XmlNode::Element { name: "Sky".into(), attrs: Vec::new(), text: String::new(), children: Vec::new() });
                    0
                }
            };
            if let XmlNode::Element { attrs, .. } = &mut children[i] {
                set(attrs, name, Some(value));
            }
        }
        Edit::AddLayer => {
            materialize_layers(wr);
            let Some(g) = read(wr) else { return };
            if g.layers as usize >= LAYERS {
                return;
            }
            let XmlNode::Element { children, .. } = wr else { return };
            children.push(XmlNode::Element {
                name: "Layer".into(),
                attrs: vec![("y".into(), fmt_num(0.4 + 0.1 * g.layers as f32)), ("alpha".into(), "0.2".into())],
                text: String::new(),
                children: Vec::new(),
            });
        }
        Edit::RemoveLayer(i) => {
            materialize_layers(wr);
            let XmlNode::Element { children, .. } = wr else { return };
            if layer_elements(children).count() <= 1 {
                return;
            }
            let mut k = 0;
            children.retain(|c| {
                let layer = matches!(c, XmlNode::Element { name, .. } if name == "Layer");
                let keep = !(layer && k == i);
                k += layer as usize;
                keep
            });
        }
        Edit::SwapLayers(a, b) => {
            materialize_layers(wr);
            let XmlNode::Element { children, .. } = wr else { return };
            let at: Vec<usize> = children
                .iter()
                .enumerate()
                .filter(|(_, c)| matches!(c, XmlNode::Element { name, .. } if name == "Layer"))
                .map(|(k, _)| k)
                .collect();
            if let (Some(&x), Some(&y)) = (at.get(a), at.get(b)) {
                children.swap(x, y);
            }
        }
    }
}

/// Text for a colour setting.
pub fn color_text(c: [f32; 3]) -> String {
    rgb_text(c)
}

// ------------------------------------------------------------------ presets

/// A wave to start from: its `<WaveRender>` as written in theme.xml.
pub struct Preset {
    pub key: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub xml: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        key: "ps3",
        name: "PS3 style",
        about: "A soft glowing sheet that rocks and folds, with glinting specks, like the PS3.",
        xml: r#"<WaveRender area="0 40 960 480" blend="add" speedMusic="level 0.4" color="1 0.92 0.9" edge="1 0.92 0.9"><Sky top="0.34 0.23 0.22" horizon="0.37 0.26 0.25" bottom="0.40 0.30 0.29" at="0.55" glow="0.15 1.4 1.0 0.24 0.23 0.22" glow2="1.0 0.25 0.55 0.13 0.12 0.12"/><Layer style="surface" count="48" thickness="0.035" tilt="0.13" height="0.26" y="0.63" alpha="0.65" glow="0.42" speed="2" waves="1.1" phase="5"/><Layer style="sparkle" count="64" thickness="0.016" height="0.12" y="0.5" waves="1.1" speed="2" alpha="1" glow="0.3"/></WaveRender>"#,
    },
    Preset {
        key: "psp",
        name: "PSP style",
        about: "The PSP's long drifting wave and glowing sky, with its start-up after a boot.",
        xml: r#"<WaveRender area="0 40 960 480" blend="add" intro="psp" color="1 0.6 0.35" edge="1 0.75 0.62"><Sky top="0.72 0.08 0.06" horizon="0.82 0.09 0.02" bottom="0.95 0.26 0.08" at="0.62" glow="0 0 0.7 -0.16 -0.02 -0.02"/><Layer style="crest" thickness="0.08" height="0.14" y="0.645" waves="0.2" speed="0.75" alpha="0.14" glow="0.3"/><Layer style="crest" thickness="0.068" height="0.12" y="0.71" waves="0.18" speed="0.7" phase="0.6" alpha="0.12" glow="0.28"/><Layer style="crest" thickness="0.057" height="0.06" y="0.88" waves="0.25" speed="0.6" phase="2" alpha="0.07" glow="0.18"/></WaveRender>"#,
    },
    Preset {
        key: "vita",
        name: "Modern Vita style",
        about: "A blue sheet and two glowing lines that swing with the bass.",
        xml: r#"<WaveRender area="0 120 960 330" blend="add" color="0.35 0.55 1" edge="0.9 0.95 1" tilt="0.4" music="bass 0.4"><Sky top="0.01 0.02 0.08" horizon="0.05 0.10 0.25" bottom="0.01 0.02 0.07" at="0.55"/><Layer style="sheet" thickness="0.2" height="0.18" twist="1.3" alpha="0.3" glow="0.55"/><Layer style="line" thickness="0.03" glow="0.7" height="0.2" phase="1.2"/><Layer style="line" thickness="0.02" glow="0.5" height="0.22" phase="2.6" waves="1.3"/></WaveRender>"#,
    },
    Preset {
        key: "ribbons",
        name: "Glow ribbons",
        about: "Three glowing ribbons that shift colour and pulse with the beat.",
        xml: r#"<WaveRender area="0 150 960 320" layers="3" music="bass 0.5" glowMusic="beat 0.35" speedMusic="level 0.8" tilt="0.6" rise="-0.15" ripple="beat 0.2" colorEnd="0.8 0.15 0.5" edgeEnd="1 0.75 0.9" color2="0.75 0.3 0.9" colorCycle="12"><Sky top="0.02 0.02 0.10" horizon="0.35 0.12 0.40" bottom="0.04 0.03 0.14" at="0.62" music="bass 0.25"/></WaveRender>"#,
    },
    Preset {
        key: "spectrum",
        name: "Spectrum",
        about: "The music's spectrum as a filled wave and a mirrored line.",
        xml: r#"<WaveRender area="0 100 960 360"><Layer style="fill" shape="spectrum" y="0.9" height="0.35" color="0.2 0.1 0.5" edge="0.6 0.8 1" alpha="0.5"/><Layer style="line" shape="spectrumMid" mirror="1" y="0.45" height="0.2" thickness="0.03" edge="1 0.6 0.9"/></WaveRender>"#,
    },
    Preset {
        key: "bars",
        name: "Equaliser bars",
        about: "Mirrored bars that jump with the music and change colour.",
        xml: r#"<WaveRender area="0 120 960 320"><Sky top="0.04 0.02 0.08" horizon="0.25 0.08 0.25" bottom="0.04 0.02 0.08" at="0.5" music="bass 0.2"/><Layer style="bars" count="32" mirror="1" thickness="0.03" height="0.3" music="bass 0.6" color="0.3 0.5 1" edge="0.85 0.92 1" color2="0.9 0.2 0.5" edge2="1 0.8 0.6" colorCycle="4" colorMusic="beat 0.5"/></WaveRender>"#,
    },
    Preset {
        key: "fireflies",
        name: "Noise ribbon and fireflies",
        about: "A wandering green ribbon with glowing dots.",
        xml: r#"<WaveRender area="0 150 960 320"><Sky top="0.01 0.04 0.05" horizon="0.05 0.22 0.20" bottom="0.01 0.04 0.05" at="0.55"/><Layer shape="noise" alpha="0.25" color="0.1 0.5 0.4" edge="0.5 1 0.8" colorEnd="0.6 0.25 0.05" edgeEnd="1 0.85 0.4" music="mid 0.6"/><Layer style="dots" count="20" thickness="0.035" y="0.45" phase="1" edge="0.3 1 0.6" edgeEnd="1 0.4 0.3" glowMusic="treble 0.8"/></WaveRender>"#,
    },
    Preset {
        key: "shapes",
        name: "Shape lines",
        about: "Saw, square and triangle lines, one above the other.",
        xml: r#"<WaveRender area="0 120 960 330"><Layer style="line" shape="saw" y="0.25"/><Layer style="line" shape="square" y="0.5"/><Layer style="line" shape="triangle" y="0.75"/></WaveRender>"#,
    },
];

impl Preset {
    /// The preset as an `<Effect>` (its id is set when it's added).
    pub fn effect(&self) -> XmlNode {
        let doc = roxmltree::Document::parse(self.xml).expect("presets are valid XML");
        XmlNode::Element {
            name: "Effect".into(),
            attrs: vec![("id".into(), "1".into())],
            text: String::new(),
            children: vec![crate::theme::node_from_xml(doc.root_element())],
        }
    }
}

// ------------------------------------------------------------------ drawing

/// A WaveRender running in the preview, drawn by the plugin's own code.
pub struct WaveSim {
    ptr: *mut std::ffi::c_void,
    g: WaveFx,
    frame: i32,
    carry: f32,
}

pub const FPS: f32 = 30.0;

impl WaveSim {
    pub fn new(g: &WaveFx) -> Option<WaveSim> {
        let ptr = unsafe { vta_app_wr_new(g, FPS) };
        (!ptr.is_null()).then_some(WaveSim { ptr, g: *g, frame: 0, carry: 0.0 })
    }

    pub fn fx(&self) -> &WaveFx {
        &self.g
    }

    /// The plugin frame the clock is at (the picture only changes when this does).
    pub fn frame(&self) -> i32 {
        self.frame
    }

    /// New settings: the wave carries on (a new picture size starts it again).
    pub fn set(&mut self, g: &WaveFx) {
        if (g.pw, g.ph) != (self.g.pw, self.g.ph) {
            if let Some(n) = WaveSim::new(g) {
                let f = self.frame;
                *self = n;
                self.frame = f;
            }
            return;
        }
        self.g = *g;
        unsafe { vta_app_wr_set(self.ptr, g) };
    }

    /// Becomes `g` over `secs` by the plugin's own morph, as when the Vita moves to a page with
    /// another WaveRender; false when it can't (another picture size).
    pub fn morph(&mut self, g: &WaveFx, secs: f32) -> bool {
        if unsafe { vta_app_wr_morph(self.ptr, g, secs) } != 0 {
            return false;
        }
        self.g = *g;
        true
    }

    /// Moves the clock on by `dt` seconds (frames at the plugin's 30 fps).
    pub fn step(&mut self, dt: f32) {
        self.carry += dt * FPS;
        let n = self.carry.floor();
        self.carry -= n;
        self.frame = self.frame.wrapping_add(n as i32) % 108_000;
    }

    /// The current frame: straight RGBA, pw x ph (stretched over the area to show).
    pub fn draw(&mut self) -> (u32, u32, Vec<u8>) {
        let (w, h) = (self.g.pw as u32, self.g.ph as u32);
        let mut out = vec![0u8; (w * h * 4) as usize];
        unsafe { vta_app_wr_frame(self.ptr, self.frame, out.as_mut_ptr()) };
        (w, h, out)
    }
}

impl Drop for WaveSim {
    fn drop(&mut self) {
        unsafe { vta_app_wr_free(self.ptr) };
    }
}

/// The music the previews play along to: quiet, or a made-up tune (like the plugin's test
/// harness), so music settings can be seen without a song.
pub fn set_music(t: Option<f32>) {
    match t {
        None => unsafe { vta_app_wr_music(0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, std::ptr::null()) },
        Some(t) => {
            let mut bars = [0f32; MUSIC_BARS];
            for (i, b) in bars.iter_mut().enumerate() {
                *b = (0.75 - 0.035 * i as f32 + 0.2 * (t * 3.0 + i as f32 * 0.7).sin()).max(0.0);
            }
            let bass = 0.5 + 0.4 * (t * 4.0).sin();
            let beat = (1.0 - (t * 2.0).fract() * 4.0).max(0.0);
            let mid = 0.45 + 0.3 * (t * 2.3 + 1.0).sin();
            let treble = 0.4 + 0.3 * (t * 5.1).sin();
            let peak = (1.0 - (t * 2.0 + 0.5).fract() * 6.0).max(0.0);
            unsafe { vta_app_wr_music(1, 0.5, bass, mid, treble, beat, peak, bars.as_ptr()) };
        }
    }
}

/// The music the previews play along to, as measured: (level, bass, mid, treble, beat, peak), the bars.
pub fn set_music_bands(level: f32, bass: f32, mid: f32, treble: f32, beat: f32, peak: f32, bars: &[f32; MUSIC_BARS]) {
    unsafe { vta_app_wr_music(1, level, bass, mid, treble, beat, peak, bars.as_ptr()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structs_match_the_plugin() {
        assert!(layout_matches());
    }

    #[test]
    fn presets_read_and_draw() {
        for p in PRESETS {
            let e = p.effect();
            let XmlNode::Element { children, .. } = &e else { panic!() };
            let g = read(&children[0]).unwrap_or_else(|| panic!("{}", p.key));
            assert!(g.layers >= 1, "{}", p.key);
            let mut s = WaveSim::new(&g).unwrap();
            s.step(2.0);
            let (w, h, px) = s.draw();
            assert_eq!(px.len(), (w * h * 4) as usize);
            assert!(px.chunks(4).any(|p| p[3] > 0), "{} draws nothing", p.key);
        }
    }

    #[test]
    fn copies_become_layers_without_changing_the_look() {
        let p = &PRESETS[3]; // layers="3", no <Layer>s
        let XmlNode::Element { children, .. } = p.effect() else { panic!() };
        let mut wr = children[0].clone();
        let before = read(&wr).unwrap();
        materialize_layers(&mut wr);
        let after = read(&wr).unwrap();
        assert_eq!(before.layers, after.layers);
        for i in 0..before.layers as usize {
            let (a, b) = (before.layer[i], after.layer[i]);
            for (x, y) in [(a.phase, b.phase), (a.freq, b.freq), (a.speed, b.speed), (a.alpha, b.alpha), (a.glow, b.glow)] {
                assert!((x - y).abs() < 1e-3, "layer {i}: {x} vs {y}");
            }
        }
    }
}

#[cfg(test)]
mod designer_tests {
    use super::*;

    /// The designer's steps on a preset: a new layer, then its style and colour.
    #[test]
    fn a_new_layer_takes_its_settings() {
        // (a preset with room for one more layer)
        let room = PRESETS
            .iter()
            .find(|p| {
                let XmlNode::Element { children, .. } = p.effect() else { return false };
                (read(&children[0]).unwrap().layers as usize) < LAYERS
            })
            .unwrap();
        let XmlNode::Element { mut children, .. } = room.effect() else { panic!() };
        let wr = &mut children[0];
        let before = read(wr).unwrap().layers as usize;
        edit(wr, Edit::AddLayer);
        edit(wr, Edit::Layer(before, "style", "dots".into()));
        edit(wr, Edit::Layer(before, "color", color_text([0.2, 1.0, 0.0])));
        let g = read(wr).unwrap();
        assert_eq!(g.layers as usize, before + 1);
        let l = g.layer[before];
        assert_eq!(l.style, 4);
        assert_eq!(l.color, [0.2, 1.0, 0.0]);
        println!("edge {:?} alpha {} glow {}", l.edge, l.alpha, l.glow);
    }

    /// Moving a layer to the front: the two trade places, everything else stays.
    #[test]
    fn layers_trade_places() {
        let p = PRESETS.iter().find(|p| p.key == "ps3").unwrap();
        let XmlNode::Element { mut children, .. } = p.effect() else { panic!() };
        let wr = &mut children[0];
        let before = read(wr).unwrap();
        edit(wr, Edit::SwapLayers(0, 1));
        let after = read(wr).unwrap();
        assert_eq!(after.layers, before.layers);
        assert_eq!(after.layer[0].style, before.layer[1].style);
        assert_eq!(after.layer[1].style, before.layer[0].style);
        assert_eq!(after.layer[0].color, before.layer[1].color);
        assert!(read_sky(wr).is_some(), "the sky stays");
    }
}

#[cfg(test)]
mod looks {
    use super::*;

    /// (VTA_LOOKS=<out dir> [VTA_LOOKS_XML=<file of WaveRender lines>]: each preset, or each line
    /// of the file, drawn by the plugin's code over its sky at two moments, as <n>.png)
    #[test]
    #[ignore]
    fn render_looks() {
        let Some(out) = std::env::var_os("VTA_LOOKS") else { return };
        let xmls: Vec<String> = match std::env::var_os("VTA_LOOKS_XML") {
            Some(f) => std::fs::read_to_string(f).unwrap().lines().filter(|l| l.trim_start().starts_with('<')).map(String::from).collect(),
            None => PRESETS.iter().map(|p| p.xml.to_string()).collect(),
        };
        for (n, xml) in xmls.iter().enumerate() {
            let doc = roxmltree::Document::parse(xml).unwrap();
            let node = crate::theme::node_from_xml(doc.root_element());
            let g = read(&node).unwrap();
            let sky = read_sky(&node);
            let mut sheet = image::RgbImage::new(960 * 2, 544);
            let mut sim = WaveSim::new(&g).unwrap();
            for k in 0..2 {
                sim.step(if k == 0 { 2.0 } else { 3.3 });
                let (w, h, px) = sim.draw();
                for y in 0..544u32 {
                    let f = y as f32 / 543.0;
                    for x in 0..960u32 {
                        let bg = sky.as_ref().map(|(s, _)| sky_at(s, x as f32 / 959.0, f)).unwrap_or([0.0, 0.0, 0.0]);
                        let mut c = [bg[0] * 255.0, bg[1] * 255.0, bg[2] * 255.0];
                        let (ax, ay, aw, ah) = (g.area[0], g.area[1], g.area[2], g.area[3]);
                        let (fx, fy) = ((x as f32 - ax) / aw, (y as f32 - ay) / ah);
                        if (0.0..1.0).contains(&fx) && (0.0..1.0).contains(&fy) {
                            let (sx, sy) = ((fx * w as f32) as u32, (fy * h as f32) as u32);
                            let i = ((sy * w + sx) * 4) as usize;
                            let a = px[i + 3] as f32 / 255.0;
                            for ch in 0..3 {
                                c[ch] = if g.add != 0 { c[ch] + px[i + ch] as f32 * a } else { c[ch] * (1.0 - a) + px[i + ch] as f32 * a };
                            }
                        }
                        sheet.put_pixel(x + 960 * k, y, image::Rgb([c[0].min(255.0) as u8, c[1].min(255.0) as u8, c[2].min(255.0) as u8]));
                    }
                }
            }
            sheet.save(std::path::Path::new(&out).join(format!("{n}.png"))).unwrap();
        }
    }

    /// (VTA_LOOKS_SEQ=<out dir> VTA_LOOKS_XML=<file>: the first line drawn at VTA_LOOKS_N (8)
    /// moments VTA_LOOKS_GAP seconds apart (default 1.35), stepped in small steps, as seq<k>.png)
    #[test]
    #[ignore]
    fn render_sequence() {
        let (Some(out), Some(f)) = (std::env::var_os("VTA_LOOKS_SEQ"), std::env::var_os("VTA_LOOKS_XML")) else { return };
        let gap: f32 = std::env::var("VTA_LOOKS_GAP").ok().and_then(|s| s.parse().ok()).unwrap_or(1.35);
        let frames: usize = std::env::var("VTA_LOOKS_N").ok().and_then(|s| s.parse().ok()).unwrap_or(8);
        let text = std::fs::read_to_string(f).unwrap();
        let xml = text.lines().find(|l| l.trim_start().starts_with('<')).unwrap();
        let doc = roxmltree::Document::parse(xml).unwrap();
        let node = crate::theme::node_from_xml(doc.root_element());
        let g = read(&node).unwrap();
        let sky = read_sky(&node);
        let intro = std::env::var_os("VTA_LOOKS_INTRO").is_some() && g.intro != 0;
        let mut sim = WaveSim::new(&g).unwrap();
        let steps = (gap / 0.05).round() as usize;
        let mut e = 0.0f32;
        for k in 0..frames {
            for _ in 0..if k == 0 { if intro { 0 } else { 40 } } else { steps } {
                sim.step(0.05);
                e += 0.05;
                if intro {
                    set_intro_time(g.intro, e);
                }
                let _ = sim.draw();
            }
            if intro {
                set_intro_time(g.intro, e);
            }
            let (w, h, px) = sim.draw();
            let mut im = image::RgbImage::new(960, 544);
            for y in 0..544u32 {
                for x in 0..960u32 {
                    let bg = sky.as_ref().map(|(s, _)| sky_at(s, x as f32 / 959.0, y as f32 / 543.0)).unwrap_or([0.0, 0.0, 0.0]);
                    let mut c = [bg[0].clamp(0.0, 1.0) * 255.0, bg[1].clamp(0.0, 1.0) * 255.0, bg[2].clamp(0.0, 1.0) * 255.0];
                    let (fx, fy) = ((x as f32 - g.area[0]) / g.area[2], (y as f32 - g.area[1]) / g.area[3]);
                    if (0.0..1.0).contains(&fx) && (0.0..1.0).contains(&fy) {
                        let i = ((((fy * h as f32) as u32) * w + (fx * w as f32) as u32) * 4) as usize;
                        let a = px[i + 3] as f32 / 255.0;
                        for ch in 0..3 {
                            c[ch] = if g.add != 0 { c[ch] + px[i + ch] as f32 * a } else { c[ch] * (1.0 - a) + px[i + ch] as f32 * a };
                        }
                    }
                    im.put_pixel(x, y, image::Rgb([c[0].min(255.0) as u8, c[1].min(255.0) as u8, c[2].min(255.0) as u8]));
                }
            }
            for_each_star_pixel(&g, 1.0, |x, y, col, a| {
                let p = im.get_pixel_mut(x as u32, y as u32);
                for ch in 0..3 {
                    p.0[ch] = (p.0[ch] as f32 * (1.0 - a) + col[ch] * 255.0 * a).min(255.0) as u8;
                }
            });
            im.save(std::path::Path::new(&out).join(format!("seq{k}.png"))).unwrap();
        }
        set_intro_time(0, -1.0);
    }

    /// VTA_LOOKS_SEQ + VTA_LOOKS_XML (two lines: from, to): the swipe from one to the other (a
    /// morph over SWITCH secs) and, if the second has an intro, its start-up once the morph is done.
    /// seqN.png every 0.1 s; prints how far the picture changed each frame (motion).
    #[test]
    #[ignore]
    fn render_morph_intro() {
        let (Some(out), Some(f)) = (std::env::var_os("VTA_LOOKS_SEQ"), std::env::var_os("VTA_LOOKS_XML")) else { return };
        let text = std::fs::read_to_string(f).unwrap();
        let fx: Vec<(WaveFx, Option<(Sky, [f32; 4])>)> = text
            .lines()
            .filter(|l| l.trim_start().starts_with('<'))
            .map(|l| {
                let doc = roxmltree::Document::parse(l).unwrap();
                let n = crate::theme::node_from_xml(doc.root_element());
                (read(&n).unwrap(), read_sky(&n))
            })
            .collect();
        let (a, b) = (&fx[0], &fx[1]);
        let mut sim = WaveSim::new(&a.0).unwrap();
        for _ in 0..40 {
            sim.step(0.05);
            let _ = sim.draw();
        }
        let secs = 1.1f32;
        sim.morph(&b.0, secs);
        let mut prev: Option<Vec<u8>> = None;
        for k in 0..45 {
            let t = k as f32 * 0.1;
            set_intro_time(b.0.intro, if t < secs { 0.0 } else { t - secs });
            sim.step(0.1);
            let (w, h, px) = sim.draw();
            let sky = if t < secs { &a.1 } else { &b.1 };
            let mut im = image::RgbImage::new(480, 272);
            for y in 0..272u32 {
                for x in 0..480u32 {
                    let bg = sky.as_ref().map(|(s, _)| sky_at(s, x as f32 / 479.0, y as f32 / 271.0)).unwrap_or([0.0; 3]);
                    let mut c = bg.map(|v| v * 255.0);
                    let g = &b.0;
                    let (fx, fy) = ((x as f32 * 2.0 - g.area[0]) / g.area[2], (y as f32 * 2.0 - g.area[1]) / g.area[3]);
                    if (0.0..1.0).contains(&fx) && (0.0..1.0).contains(&fy) {
                        let i = ((((fy * h as f32) as u32) * w + (fx * w as f32) as u32) * 4) as usize;
                        let al = px[i + 3] as f32 / 255.0;
                        for ch in 0..3 {
                            c[ch] += px[i + ch] as f32 * al;
                        }
                    }
                    im.put_pixel(x, y, image::Rgb(c.map(|v| v.min(255.0) as u8)));
                }
            }
            let motion = prev.as_ref().map_or(0.0, |p| {
                p.iter().zip(px.iter()).map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as f64).sum::<f64>() / px.len() as f64
            });
            println!("t {t:.1} motion {motion:.2}");
            prev = Some(px);
            im.save(std::path::Path::new(&out).join(format!("seq{k}.png"))).unwrap();
        }
        set_intro_time(0, -1.0);
    }

    #[test]
    #[ignore]
    fn time_looks() {
        let Some(f) = std::env::var_os("VTA_LOOKS_XML") else { return };
        for xml in std::fs::read_to_string(f).unwrap().lines().filter(|l| l.trim_start().starts_with('<')) {
            let doc = roxmltree::Document::parse(xml).unwrap();
            let g = read(&crate::theme::node_from_xml(doc.root_element())).unwrap();
            let mut sim = WaveSim::new(&g).unwrap();
            let t0 = std::time::Instant::now();
            for i in 0..120 {
                sim.step(1.0 + i as f32 / 30.0);
                let _ = sim.draw();
            }
            println!("TIME {:.2} ms/frame  {}", t0.elapsed().as_secs_f64() * 1000.0 / 120.0, &xml[..60.min(xml.len())]);
        }
    }
}
