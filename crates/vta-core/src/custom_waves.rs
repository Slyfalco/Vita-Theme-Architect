//! A theme's `CustomWave`s (`m_vtaExtensions/m_customWaves`): a stock wave (`basedOn="stock:<n>"`,
//! default 0) with only the changed values written, in the Vita's own section and field names. The
//! plugin hands the result to the Vita, which draws it with its own renderer; the previews draw it
//! with `vita_wave`. Read exactly as the plugin reads it: unknown elements are skipped and an invalid
//! value only drops that value.

use crate::effects::child_element;
use crate::theme::{PluginData, XmlNode};
use crate::vita_wave::WaveValues;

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
pub fn values(node: &XmlNode) -> WaveValues {
    let mut w = WaveValues::stock(based_on(node));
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
    fn bad_based_on_is_the_default_wave() {
        for b in ["stock:31", "stock:-1", "wave:3", "stock:x"] {
            assert_eq!(based_on(&el("CustomWave", &[("id", "1"), ("basedOn", b)], "", vec![])), 0, "{b}");
        }
    }
}
