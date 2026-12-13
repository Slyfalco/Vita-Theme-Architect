//! A theme's `CustomWave`s (`m_vtaExtensions/m_customWaves`): a stock wave (`basedOn="stock:<n>"`,
//! default 0) with only the changed values written, in the Vita's own section and field names. The
//! plugin hands the result to the Vita, which draws it with its own renderer; the previews draw it
//! with `vita_wave`. Read exactly as the plugin reads it: unknown elements are skipped and an invalid
//! value only drops that value.

use crate::effects::child_element;
use crate::theme::{PluginData, XmlNode};
use crate::vita_wave::{WaveValues, BUILTIN_TIME_STEP, TIME_STEP};

const SEL: usize = 0x10;
const MAT: usize = 0x30;
const PLS: usize = 0x70;
const FOG: usize = 0xC0;
const FOG_SECOND: usize = 0x100;
const SKY: usize = 0x140;
const FFT: usize = 0x1C0;
const INST: usize = 0x1E0;
const REND: usize = 0x270;
const SIZE: usize = 0x2A0;

/// (section, field, offset in the section, written as a/b/c/d instead of r/g/b/a).
const FIELDS: &[(usize, &str, usize, bool)] = &[
    (SEL, "color0", 0x00, false),
    (SEL, "color1", 0x10, false),
    (MAT, "color", 0x00, false),
    (MAT, "diffuse_coeff", 0x10, false),
    (MAT, "specular_coeff", 0x14, false),
    (MAT, "specular_power", 0x18, false),
    (MAT, "fresnel_front", 0x1C, false),
    (MAT, "fresnel_control", 0x20, false),
    (MAT, "fresnel_coeff", 0x24, false),
    (MAT, "refraction_coeff", 0x28, false),
    (MAT, "refraction_amount", 0x2C, false),
    (MAT, "second_reflection", 0x30, false),
    (PLS, "theta_phi", 0x00, false),
    (PLS, "attn", 0x10, true),
    (PLS, "ambient_color", 0x20, false),
    (PLS, "diffuse_color", 0x30, false),
    (PLS, "distance", 0x40, false),
    (PLS, "fade", 0x44, false),
    (FOG, "color", 0x00, false),
    (FOG, "density", 0x10, true),
    (FOG, "light_color", 0x20, false),
    (FOG, "d_scale", 0x30, false),
    (FOG, "d_offset", 0x34, false),
    (SKY, "theta_phi", 0x00, false),
    (SKY, "sun_color", 0x10, false),
    (SKY, "zenith_color", 0x20, false),
    (SKY, "horizon_color", 0x30, false),
    (SKY, "distance", 0x40, false),
    (SKY, "sun_power", 0x44, false),
    (SKY, "sun_control", 0x48, false),
    (SKY, "wave_fog_alpha", 0x4C, false),
    (SKY, "radius", 0x50, false),
    (SKY, "xscale", 0x54, false),
    (SKY, "side_angle", 0x58, false),
    (SKY, "horizon_angle", 0x5C, false),
    (SKY, "horizon_blend_range", 0x60, false),
    (SKY, "horizon_curvature", 0x64, false),
    (SKY, "sky_blend_start", 0x68, false),
    (SKY, "sky_blend_range", 0x6C, false),
    (SKY, "pos_distortion_scale", 0x70, false),
    (SKY, "grad_distortion_scale", 0x74, false),
    (SKY, "horizon_distortion_scale", 0x78, false),
    (FFT, "gravity", 0x00, false),
    (FFT, "A", 0x04, false),
    (FFT, "logA", 0x08, false),
    (FFT, "patch_size", 0x0C, false),
    (FFT, "wind_speed", 0x10, false),
    (FFT, "wind_dir", 0x14, false),
    (FFT, "time_step", 0x18, false),
    (INST, "translation", 0x00, false),
    (INST, "rotation", 0x10, false),
    (INST, "scale", 0x20, false),
    (INST, "center_color", 0x30, false),
    (INST, "edge_color", 0x40, false),
    (INST, "cross_section", 0x50, false),
    (INST, "cross_section_flat", 0x60, false),
    (INST, "distortion_scale", 0x70, false),
    (INST, "global_scale", 0x74, false),
    (INST, "uv_scale", 0x78, false),
    (INST, "uv_rotate", 0x7C, false),
    (INST, "center_power", 0x80, false),
    (INST, "edge_power", 0x84, false),
    (INST, "decay", 0x88, false),
    (INST, "shadow_nor_blend", 0x8C, false),
    (REND, "edge_fog", 0x00, false),
    (REND, "pitch_max", 0x10, false),
    (REND, "pitch_rest", 0x14, false),
    (REND, "pitch_min", 0x18, false),
    (REND, "pitch_debug", 0x1C, false),
    (REND, "roll_max", 0x20, false),
    (REND, "roll_max_zone", 0x24, false),
    (REND, "zoom", 0x28, false),
    (REND, "camera_chase", 0x2C, false),
];

const SECTIONS: &[(&str, usize)] = &[
    ("Selector", SEL),
    ("Material", MAT),
    ("PointLightSphere", PLS),
    ("Fog", FOG),
    ("Sky", SKY),
    ("FFTWave", FFT),
    ("WaveInstance", INST),
    ("WaveRenderer", REND),
];

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// A number as the plugin accepts it (finite, within +-1e7).
fn number(s: &str) -> Option<f32> {
    let v: f64 = s.trim().parse().ok()?;
    (v > -1e7 && v < 1e7).then_some(v as f32)
}

fn put(w: &mut WaveValues, off: usize, v: f32) {
    if off >= 0x10 && off + 4 <= SIZE {
        w.0[off / 4] = v;
    }
}

/// One field element: `<name>v</name>`, `<name r= g= b= a=/>` (or x/y/z/w, or a/b/c/d for planes),
/// `<name values="v0 v1"/>`.
fn apply_field(w: &mut WaveValues, off: usize, plane: bool, attrs: &[(String, String)], text: &str) {
    if let Some(list) = attr(attrs, "values") {
        // the plugin stops at the first value that doesn't read
        for (i, v) in list.split_whitespace().take(4).map(number).enumerate() {
            let Some(v) = v else { break };
            put(w, off + 4 * i, v);
        }
        return;
    }
    let names: &[[&str; 4]] = if plane { &[["a", "b", "c", "d"]] } else { &[["r", "g", "b", "a"], ["x", "y", "z", "w"]] };
    let mut set = false;
    for set_names in names {
        for (i, n) in set_names.iter().enumerate() {
            if let Some(v) = attr(attrs, n).and_then(number) {
                put(w, off + 4 * i, v);
                set = true;
            }
        }
    }
    if !set {
        if let Some(v) = text.split_whitespace().next().and_then(number) {
            put(w, off, v);
        }
    }
}

fn wave_list(p: &PluginData) -> &[XmlNode] {
    let Some(ext) = &p.extensions else { return &[] };
    match child_element(ext, "m_customWaves") {
        Some(XmlNode::Element { children, .. }) => children,
        _ => &[],
    }
}

fn wave_id(n: &XmlNode) -> Option<i32> {
    match n {
        XmlNode::Element { name, attrs, .. } if name == "CustomWave" => {
            attr(attrs, "id")?.trim().parse().ok().filter(|&v: &i32| v > 0)
        }
        _ => None,
    }
}

/// The stock wave a CustomWave starts from (0..=30, as the plugin reads it).
pub fn based_on(node: &XmlNode) -> usize {
    let XmlNode::Element { attrs, .. } = node else { return 0 };
    attr(attrs, "basedOn")
        .and_then(|s| s.trim().strip_prefix("stock:"))
        .and_then(|n| n.trim().parse::<usize>().ok())
        .filter(|&n| n <= 30)
        .unwrap_or(0)
}

/// A CustomWave element's full values: its stock wave with the changed values applied.
///
/// A time_step still equal to its stock wave's stored one is the stock speed (the plugin
/// keeps the Vita's built-in speed for it), so it reads as the built-in time_step.
pub fn values(node: &XmlNode) -> WaveValues {
    let base = based_on(node);
    let mut w = WaveValues::stock(base);
    let XmlNode::Element { children, .. } = node else { return w };
    for sec in children {
        let XmlNode::Element { name, attrs, children: fields, .. } = sec else { continue };
        let Some(&(_, section)) = SECTIONS.iter().find(|(n, _)| n == name) else { continue };
        let base = if section == FOG && attr(attrs, "index").and_then(|s| s.trim().parse::<i32>().ok()) == Some(1) {
            FOG_SECOND
        } else {
            section
        };
        for f in fields {
            let XmlNode::Element { name, attrs, text, .. } = f else { continue };
            if let Some(&(_, _, off, plane)) = FIELDS.iter().find(|(s, n, _, _)| *s == section && n == name) {
                apply_field(&mut w, base + off, plane, attrs, text);
            }
        }
    }
    if w.0[TIME_STEP / 4] == WaveValues::stock_stored_time_step(base) {
        w.0[TIME_STEP / 4] = BUILTIN_TIME_STEP;
    }
    w
}

/// The theme's CustomWave with this id.
pub fn find(p: &PluginData, id: i32) -> Option<&XmlNode> {
    wave_list(p).iter().find(|n| wave_id(n) == Some(id))
}

/// Every CustomWave the theme defines: (id, name, node).
pub fn all(p: &PluginData) -> Vec<(i32, String, &XmlNode)> {
    wave_list(p)
        .iter()
        .filter_map(|n| {
            let id = wave_id(n)?;
            let XmlNode::Element { attrs, .. } = n else { return None };
            Some((id, attr(attrs, "name").unwrap_or_default().to_string(), n))
        })
        .collect()
}

/// Background `page`'s (1..=10) custom wave id (`m_customWave`; 0 or missing = none).
pub fn page_wave(p: &PluginData, page: u32) -> Option<i32> {
    let kids = p.backgrounds.get(&page)?;
    kids.iter().find_map(|k| match k {
        XmlNode::Element { name, text, .. } if name == "m_customWave" => text.trim().parse().ok().filter(|&v: &i32| v != 0),
        _ => None,
    })
}

/// The values the Vita draws on background `page` with the plugin: its custom wave when it has
/// one that exists, otherwise `None` (the page's stock wave).
pub fn page_values(p: &PluginData, page: u32) -> Option<WaveValues> {
    page_wave(p, page).and_then(|id| find(p, id)).map(values)
}

/// A `<Music section field band add>` of a custom wave: that field follows the music, `add` x the
/// band's 0..1 value per component (as the plugin's `parse_wave_music`).
#[derive(Clone, Debug, PartialEq)]
pub struct MusicBind {
    /// Where the field is in `WaveValues`, in bytes.
    pub offset: usize,
    /// The band (`MB_*`).
    pub band: usize,
    pub add: Vec<f32>,
}

/// The usable `Music` elements of a custom wave (the plugin uses the first 8).
pub fn music(node: &XmlNode) -> Vec<MusicBind> {
    let XmlNode::Element { children, .. } = node else { return Vec::new() };
    let mut out = Vec::new();
    for c in children {
        let XmlNode::Element { name, attrs, .. } = c else { continue };
        if name != "Music" || out.len() >= 8 {
            continue;
        }
        let get = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.trim());
        let Some(&(_, base)) = get("section").and_then(|s| SECTIONS.iter().find(|(n, _)| *n == s)) else { continue };
        let Some(f) = get("field").and_then(|s| FIELDS.iter().find(|f| f.0 == base && f.1 == s)) else { continue };
        let Some((band, _)) = crate::effects::band_attr(attrs, "band", 0) else { continue };
        let add: Vec<f32> = get("add")
            .unwrap_or("")
            .split_whitespace()
            .map_while(|w| w.parse::<f32>().ok())
            .take(4)
            .map(|v| v.clamp(-100.0, 100.0))
            .collect();
        let offset = base + f.2;
        if add.is_empty() || offset < 0x10 || offset + 4 * add.len() > std::mem::size_of::<WaveValues>() {
            continue;
        }
        out.push(MusicBind { offset, band, add });
    }
    out
}

/// The music bindings of the custom wave on background `page` (none: a stock wave).
pub fn page_music(p: &PluginData, page: u32) -> Vec<MusicBind> {
    page_wave(p, page).and_then(|id| find(p, id)).map(music).unwrap_or_default()
}

/// One value of a custom wave as the app edits it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// The section element's name (`Fog` for both fog blocks; see `second_fog`).
    pub section: &'static str,
    /// The second fog block (`<Fog index="1">`).
    pub second_fog: bool,
    pub name: &'static str,
    /// Where it is in the value block (`WaveValues`), in bytes.
    pub offset: usize,
    /// How many numbers it has (1..=4).
    pub count: usize,
}

/// Every value of a wave, section by section (both fog blocks). A field has as many numbers as
/// fit before the next field (up to 4); a section's last field has one.
pub fn fields() -> Vec<Field> {
    let mut out = Vec::new();
    for &(name, base) in SECTIONS {
        let blocks: &[(usize, bool)] = if base == FOG { &[(FOG, false), (FOG_SECOND, true)] } else { &[(base, false)] };
        for &(at, second_fog) in blocks {
            let list: Vec<_> = FIELDS.iter().filter(|f| f.0 == base).collect();
            for (i, f) in list.iter().enumerate() {
                let count = list.get(i + 1).map(|n| ((n.2 - f.2) / 4).min(4)).unwrap_or(1);
                out.push(Field { section: name, second_fog, name: f.1, offset: at + f.2, count });
            }
        }
    }
    out
}

/// A number as the shortest text that reads back as the same value.
fn num_text(v: f32) -> String {
    if v == 0.0 {
        "0".into()
    } else {
        format!("{v}")
    }
}

/// Writes every value of `v` into a CustomWave element (each section in full), so the wave no
/// longer depends on the stock wave it was started from. Its attributes and `Music` children stay.
pub fn write(node: &mut XmlNode, v: &WaveValues) {
    let XmlNode::Element { children, .. } = node else { return };
    children.retain(|c| !matches!(c, XmlNode::Element { name, .. } if SECTIONS.iter().any(|(n, _)| n == name)));
    let mut sections: Vec<XmlNode> = Vec::new();
    for f in fields() {
        let starts = match sections.last() {
            Some(XmlNode::Element { name, attrs, .. }) => *name != f.section || attrs.is_empty() == f.second_fog,
            _ => true,
        };
        if starts {
            let attrs = if f.second_fog { vec![("index".to_string(), "1".to_string())] } else { Vec::new() };
            sections.push(XmlNode::Element { name: f.section.into(), attrs, text: String::new(), children: Vec::new() });
        }
        let nums: Vec<String> = (0..f.count).map(|k| num_text(v.0[f.offset / 4 + k])).collect();
        let el = if f.count == 1 {
            XmlNode::Element { name: f.name.into(), attrs: Vec::new(), text: nums[0].clone(), children: Vec::new() }
        } else {
            XmlNode::Element { name: f.name.into(), attrs: vec![("values".into(), nums.join(" "))], text: String::new(), children: Vec::new() }
        };
        if let Some(XmlNode::Element { children, .. }) = sections.last_mut() {
            children.push(el);
        }
    }
    // (sections first, then the Music elements, as the plugin's own example has them)
    let rest = std::mem::take(children);
    children.extend(sections);
    children.extend(rest);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, attrs: &[(&str, &str)], text: &str, children: Vec<XmlNode>) -> XmlNode {
        XmlNode::Element {
            name: name.into(),
            attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            text: text.into(),
            children,
        }
    }

    #[test]
    fn changed_values_go_over_the_stock_wave() {
        let wave = el(
            "CustomWave",
            &[("id", "2"), ("basedOn", "stock:12")],
            "",
            vec![
                el("Material", &[], "", vec![el("color", &[("r", "0.5"), ("g", "0.2"), ("b", "bad")], "", vec![])]),
                el("Fog", &[("index", "1")], "", vec![el("d_scale", &[], " 3.5 ", vec![])]),
                el("WaveInstance", &[], "", vec![el("scale", &[("values", "1 2 x 4")], "", vec![]), el("nope", &[], "9", vec![])]),
                el("PointLightSphere", &[], "", vec![el("attn", &[("c", "0.25"), ("r", "7")], "", vec![])]),
            ],
        );
        let stock = WaveValues::stock(12);
        let v = values(&wave);
        assert_eq!((v.f(0x30), v.f(0x34), v.f(0x38)), (0.5, 0.2, stock.f(0x38)));
        assert_eq!(v.f(0x130), 3.5);
        assert_eq!(v.f(0xF0), stock.f(0xF0));
        assert_eq!((v.f(0x200), v.f(0x204), v.f(0x208)), (1.0, 2.0, stock.f(0x208)));
        assert_eq!((v.f(0x88), v.f(0x80)), (0.25, stock.f(0x80)));
        let changed = (0..168).filter(|&i| v.0[i] != stock.0[i]).count();
        assert!(changed <= 6, "{changed}");
    }

    #[test]
    fn a_written_wave_reads_back_exactly() {
        let mut v = WaveValues::stock(7);
        v.0[0x34 / 4] = 0.123_456_7;
        v.0[0x130 / 4] = -2.5;
        let mut node = el("CustomWave", &[("id", "1"), ("basedOn", "stock:3")], "", vec![el("Music", &[("band", "bass")], "", vec![])]);
        write(&mut node, &v);
        let back = values(&node);
        // (the plugin's header words before 0x10 aren't wave values)
        assert_eq!(&back.0[4..], &v.0[4..]);
        let XmlNode::Element { children, .. } = &node else { panic!() };
        assert!(matches!(children.last(), Some(XmlNode::Element { name, .. }) if name == "Music"));
        assert_eq!(fields().len(), FIELDS.len() + FIELDS.iter().filter(|f| f.0 == FOG).count());
    }

    #[test]
    fn a_stock_time_step_moves_at_the_built_in_speed() {
        let ts = |t: &str| {
            let fft = el("FFTWave", &[], "", vec![el("time_step", &[], t, vec![])]);
            values(&el("CustomWave", &[("id", "1"), ("basedOn", "stock:0")], "", vec![fft])).f(TIME_STEP)
        };
        // (written by earlier versions: stock 0's stored value, which the Vita never moved by)
        assert_eq!(ts(&WaveValues::stock_stored_time_step(0).to_string()), BUILTIN_TIME_STEP);
        assert_eq!(ts("0.05"), 0.05);
        assert_eq!(WaveValues::stock(4).f(TIME_STEP), BUILTIN_TIME_STEP);
    }

    #[test]
    fn bad_based_on_is_the_default_wave() {
        for b in ["stock:31", "stock:-1", "wave:3", "stock:x"] {
            assert_eq!(based_on(&el("CustomWave", &[("id", "1"), ("basedOn", b)], "", vec![])), 0, "{b}");
        }
    }
}
