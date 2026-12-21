//! Reading and changing the theme's vtatheme plugin settings other than effects: per page
//! (`m_hideImage`, `m_scrollAnimation`, `m_customWave` in a `BackgroundParam`) and theme-wide
//! (`m_vtaExtensions`: `m_customWaves`, `m_customAnimations` with `MotionDepth` / `IconLayout` /
//! `AppPageAnimation`, `MusicUI`, `m_systemIcons`, `m_previews`). Written the way the plugin reads them.

use crate::custom_waves;
use crate::theme::{PluginData, XmlNode, PLUGIN_HOME_TAG};
use crate::vita_wave::WaveValues;

fn element(name: &str, attrs: Vec<(String, String)>, text: &str) -> XmlNode {
    XmlNode::Element { name: name.into(), attrs, text: text.into(), children: Vec::new() }
}

fn is(n: &XmlNode, want: &str) -> bool {
    matches!(n, XmlNode::Element { name, .. } if name == want)
}

fn kids_mut(n: &mut XmlNode) -> Option<&mut Vec<XmlNode>> {
    match n {
        XmlNode::Element { children, .. } => Some(children),
        XmlNode::Comment(_) => None,
    }
}

fn attr_of<'a>(n: &'a XmlNode, key: &str) -> Option<&'a str> {
    match n {
        XmlNode::Element { attrs, .. } => attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()),
        XmlNode::Comment(_) => None,
    }
}

fn set_attr(n: &mut XmlNode, key: &str, value: Option<&str>) {
    let XmlNode::Element { attrs, .. } = n else { return };
    match value {
        Some(v) => match attrs.iter_mut().find(|(k, _)| k == key) {
            Some(a) => a.1 = v.to_string(),
            None => attrs.push((key.to_string(), v.to_string())),
        },
        None => attrs.retain(|(k, _)| k != key),
    }
}

/// The child element `name` of `list`, made (at the end) when missing.
fn child_mut<'a>(list: &'a mut Vec<XmlNode>, name: &str) -> &'a mut XmlNode {
    let i = match list.iter().position(|c| is(c, name)) {
        Some(i) => i,
        None => {
            list.push(element(name, Vec::new(), ""));
            list.len() - 1
        }
    };
    &mut list[i]
}

fn child<'a>(list: &'a [XmlNode], name: &str) -> Option<&'a XmlNode> {
    list.iter().find(|c| is(c, name))
}

fn ext_kids(p: &PluginData) -> &[XmlNode] {
    match &p.extensions {
        Some(XmlNode::Element { children, .. }) => children,
        _ => &[],
    }
}

fn ext_kids_mut(p: &mut PluginData) -> &mut Vec<XmlNode> {
    let ext = p.extensions.get_or_insert_with(|| element(PLUGIN_HOME_TAG, vec![("version".into(), "1".into())], ""));
    kids_mut(ext).expect("an element")
}

/// Drops `m_vtaExtensions` children left empty (no attributes, children or text).
fn tidy(p: &mut PluginData) {
    if let Some(XmlNode::Element { children, .. }) = &mut p.extensions {
        children.retain(|c| match c {
            XmlNode::Element { attrs, children, text, .. } => !(attrs.is_empty() && children.is_empty() && text.trim().is_empty()),
            XmlNode::Comment(_) => true,
        });
    }
}

// ------------------------------------------------------------------ per page

/// The text of background `page`'s (1..=10) plugin element `tag`.
pub fn page_value(p: &PluginData, page: u32, tag: &str) -> Option<String> {
    p.backgrounds.get(&page)?.iter().find_map(|k| match k {
        XmlNode::Element { name, text, .. } if name == tag => Some(text.trim().to_string()),
        _ => None,
    })
}

/// Sets (or with `None` removes) background `page`'s plugin element `tag`.
pub fn set_page_value(p: &mut PluginData, page: u32, tag: &str, value: Option<&str>) {
    let kids = p.backgrounds.entry(page).or_default();
    match value {
        Some(v) => match kids.iter_mut().find(|c| is(c, tag)) {
            Some(XmlNode::Element { text, .. }) => *text = v.to_string(),
            _ => kids.push(element(tag, Vec::new(), v)),
        },
        None => kids.retain(|c| !is(c, tag)),
    }
    if kids.is_empty() {
        p.backgrounds.remove(&page);
    }
}

fn page_int(p: &PluginData, page: u32, tag: &str) -> Option<i32> {
    page_value(p, page, tag).and_then(|t| t.parse().ok())
}

/// With the plugin, the page shows its wave, sky and effects instead of its picture.
pub fn hides_image(p: &PluginData, page: u32) -> bool {
    page_int(p, page, "m_hideImage").is_some_and(|v| v != 0)
}

pub fn set_hides_image(p: &mut PluginData, page: u32, on: bool) {
    set_page_value(p, page, "m_hideImage", on.then_some("1"));
}

/// The page's scroll animation: `None` = the theme's default, `Some(0)` = stock, else an id.
pub fn page_scroll(p: &PluginData, page: u32) -> Option<i32> {
    page_int(p, page, "m_scrollAnimation").filter(|v| *v >= 0)
}

pub fn set_page_scroll(p: &mut PluginData, page: u32, anim: Option<i32>) {
    let text = anim.map(|v| v.max(0).to_string());
    set_page_value(p, page, "m_scrollAnimation", text.as_deref());
}

/// Gives the page a custom wave (`None`: its stock wave again).
pub fn set_page_wave(p: &mut PluginData, page: u32, id: Option<i32>) {
    let text = id.map(|v| v.to_string());
    set_page_value(p, page, "m_customWave", text.as_deref());
}

// ------------------------------------------------------------------ custom waves

/// Takes the custom wave off `page` (it shows its stock wave again); the wave's definition goes
/// too once no page uses it.
pub fn remove_page_wave(p: &mut PluginData, page: u32) {
    let Some(id) = custom_waves::page_wave(p, page) else { return };
    set_page_wave(p, page, None);
    let used = p.backgrounds.keys().any(|pg| custom_waves::page_wave(p, *pg) == Some(id));
    if !used {
        if let Some(list) = kids_mut(child_mut(ext_kids_mut(p), "m_customWaves")) {
            list.retain(|n| !(is(n, "CustomWave") && attr_of(n, "id").and_then(|v| v.trim().parse().ok()) == Some(id)));
        }
    }
    tidy(p);
    crate::effects::prune(p);
}

/// Puts page `page` back to stock: its effects, wave render and custom wave go (their
/// definitions too once no page uses them), and every per-page setting.
pub fn reset_page(p: &mut PluginData, page: u32) {
    for id in crate::effects::page_effects(p, page) {
        crate::effects::remove_effect(p, page, id);
    }
    remove_page_wave(p, page);
    p.backgrounds.remove(&page);
    tidy(p);
    crate::effects::prune(p);
}

/// A new CustomWave holding every value of stock wave `stock` (the preset it starts from); its id.
pub fn new_custom_wave(p: &mut PluginData, stock: usize) -> i32 {
    let id = custom_waves::all(p).iter().map(|w| w.0).max().unwrap_or(0) + 1;
    let waves = child_mut(ext_kids_mut(p), "m_customWaves");
    let stock = stock.min(30);
    let mut node = element(
        "CustomWave",
        vec![("id".into(), id.to_string()), ("name".into(), format!("Wave {id}")), ("basedOn".into(), format!("stock:{stock}"))],
        "",
    );
    custom_waves::write(&mut node, &WaveValues::stock(stock));
    kids_mut(waves).expect("an element").push(node);
    id
}

/// Identical effects and identical custom waves become one id each, shared by the pages that
/// show them (see `effects::dedupe`); used when the theme.xml is written.
pub fn dedupe(p: &mut PluginData) {
    crate::effects::dedupe(p);
    let bare = |n: &XmlNode| {
        let mut n = n.clone();
        set_attr(&mut n, "id", None);
        set_attr(&mut n, "name", None);
        n
    };
    let waves: Vec<(i32, XmlNode)> = custom_waves::all(p).into_iter().map(|(id, _, n)| (id, bare(n))).collect();
    let pages: Vec<u32> = p.backgrounds.keys().copied().collect();
    let mut gone: Vec<i32> = Vec::new();
    for j in 1..waves.len() {
        if let Some(i) = (0..j).find(|&i| !gone.contains(&waves[i].0) && waves[i].1 == waves[j].1) {
            for &pg in &pages {
                if custom_waves::page_wave(p, pg) == Some(waves[j].0) {
                    set_page_wave(p, pg, Some(waves[i].0));
                }
            }
            gone.push(waves[j].0);
        }
    }
    if !gone.is_empty() {
        if let Some(list) = kids_mut(child_mut(ext_kids_mut(p), "m_customWaves")) {
            list.retain(|n| !(is(n, "CustomWave") && attr_of(n, "id").and_then(|v| v.trim().parse::<i32>().ok()).is_some_and(|id| gone.contains(&id))));
        }
    }
}

/// Adds a whole CustomWave definition (from a preset) under a free id; its id.
pub fn add_custom_wave(p: &mut PluginData, mut node: XmlNode) -> i32 {
    let id = custom_waves::all(p).iter().map(|w| w.0).max().unwrap_or(0) + 1;
    set_attr(&mut node, "id", Some(&id.to_string()));
    set_attr(&mut node, "name", Some(&format!("Wave {id}")));
    let waves = child_mut(ext_kids_mut(p), "m_customWaves");
    kids_mut(waves).expect("an element").push(node);
    id
}

fn custom_wave_mut(p: &mut PluginData, id: i32) -> Option<&mut XmlNode> {
    let waves = kids_mut(child_mut(ext_kids_mut(p), "m_customWaves"))?;
    waves.iter_mut().find(|n| is(n, "CustomWave") && attr_of(n, "id").and_then(|v| v.trim().parse().ok()) == Some(id))
}

/// Loads a preset (stock wave `stock`) into the wave: every value is replaced by the preset's.
/// `basedOn` names it too, but only as a fallback: the wave holds all its values itself.
pub fn load_preset(p: &mut PluginData, id: i32, stock: usize) {
    if let Some(w) = custom_wave_mut(p, id) {
        set_attr(w, "basedOn", Some(&format!("stock:{}", stock.min(30))));
        custom_waves::write(w, &WaveValues::stock(stock.min(30)));
    }
}

/// Sets one number of the wave's values (`word` = index into `WaveValues`); the wave is written
/// in full, so it doesn't depend on the Vita's stock wave.
pub fn set_wave_word(p: &mut PluginData, id: i32, word: usize, v: f32) {
    let Some(node) = custom_wave_mut(p, id) else { return };
    let mut full = custom_waves::values(node);
    if let Some(slot) = full.0.get_mut(word) {
        *slot = v;
    }
    custom_waves::write(node, &full);
}

/// A wave value as section + field name (the plugin's names) and its offset in the value block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveField {
    pub section: &'static str,
    pub field: &'static str,
    pub offset: usize,
    /// How many floats it has (1..=4); colours are written r/g/b/a, vectors x/y/z/w.
    pub count: usize,
    pub color: bool,
}

/// The wave values the studio offers (the rest stay as their stock wave has them).
pub const WAVE_FIELDS: &[WaveField] = &[
    WaveField { section: "Material", field: "color", offset: 0x30, count: 3, color: true },
    WaveField { section: "WaveInstance", field: "center_color", offset: 0x210, count: 3, color: true },
    WaveField { section: "WaveInstance", field: "edge_color", offset: 0x220, count: 3, color: true },
    WaveField { section: "Fog", field: "color", offset: 0xC0, count: 3, color: true },
    WaveField { section: "Fog", field: "light_color", offset: 0xE0, count: 3, color: true },
    WaveField { section: "Sky", field: "zenith_color", offset: 0x160, count: 3, color: true },
    WaveField { section: "Sky", field: "horizon_color", offset: 0x170, count: 3, color: true },
    WaveField { section: "PointLightSphere", field: "ambient_color", offset: 0x90, count: 3, color: true },
    WaveField { section: "PointLightSphere", field: "diffuse_color", offset: 0xA0, count: 3, color: true },
    WaveField { section: "FFTWave", field: "time_step", offset: 0x1D8, count: 1, color: false },
    WaveField { section: "WaveInstance", field: "distortion_scale", offset: 0x250, count: 1, color: false },
    WaveField { section: "WaveInstance", field: "uv_scale", offset: 0x258, count: 1, color: false },
    WaveField { section: "WaveInstance", field: "uv_rotate", offset: 0x25C, count: 1, color: false },
    WaveField { section: "WaveInstance", field: "translation", offset: 0x1E0, count: 3, color: false },
    WaveField { section: "WaveInstance", field: "global_scale", offset: 0x254, count: 1, color: false },
    WaveField { section: "WaveInstance", field: "center_power", offset: 0x260, count: 1, color: false },
    WaveField { section: "WaveInstance", field: "edge_power", offset: 0x264, count: 1, color: false },
    WaveField { section: "Fog", field: "d_offset", offset: 0xF4, count: 1, color: false },
    WaveField { section: "Fog", field: "d_scale", offset: 0xF0, count: 1, color: false },
];

/// A wave value as text: the shortest that reads back as the same number.
fn num_text(v: f32) -> String {
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

/// Sets component `i` of a studio wave value.
pub fn set_wave_value(p: &mut PluginData, id: i32, f: &WaveField, i: usize, v: f32) {
    set_wave_word(p, id, f.offset / 4 + i.min(f.count - 1), v);
}

// ------------------------------------------------------------------ animations

/// The scroll animation effects (engram's keys, the plugin's order).
pub const SCROLL_EFFECTS: [&str; 15] = [
    "stay_put", "stairs", "cascade", "wave", "chomp", "vortex", "scatter", "cube_out", "cube_in", "hinge", "card", "blinds",
    "spin", "shrink", "fade",
];

/// The effects app pages take.
pub const APP_PAGE_EFFECTS: [&str; 2] = ["cube_in", "shrink"];

/// The elements in `m_customAnimations` (ScrollAnimation, MotionDepth, IconLayout, ...).
pub fn animation_nodes(p: &PluginData) -> &[XmlNode] {
    anims(p)
}

/// An attribute of an element.
pub fn node_attr<'a>(n: &'a XmlNode, key: &str) -> Option<&'a str> {
    attr_of(n, key)
}

fn anims(p: &PluginData) -> &[XmlNode] {
    match child(ext_kids(p), "m_customAnimations") {
        Some(XmlNode::Element { children, .. }) => children,
        _ => &[],
    }
}

fn anims_mut(p: &mut PluginData) -> &mut XmlNode {
    child_mut(ext_kids_mut(p), "m_customAnimations")
}

/// The effect a ScrollAnimation id shows (its first one), if it exists.
pub fn scroll_effect(p: &PluginData, id: i32) -> Option<String> {
    anims(p).iter().find_map(|n| {
        let this: i32 = attr_of(n, "id")?.trim().parse().ok()?;
        (is(n, "ScrollAnimation") && this == id).then(|| attr_of(n, "effects").unwrap_or("").split_whitespace().next().unwrap_or("").to_string())
    })
}

/// The id of a ScrollAnimation showing just `effect`, made when the theme has none.
pub fn scroll_animation_for(p: &mut PluginData, effect: &str) -> i32 {
    if let Some(id) = anims(p).iter().find_map(|n| {
        (is(n, "ScrollAnimation") && attr_of(n, "effects").map(str::trim) == Some(effect))
            .then(|| attr_of(n, "id")?.trim().parse::<i32>().ok())
            .flatten()
    }) {
        return id;
    }
    let id = anims(p).iter().filter_map(|n| attr_of(n, "id")?.trim().parse::<i32>().ok()).max().unwrap_or(0) + 1;
    let node = element("ScrollAnimation", vec![("id".into(), id.to_string()), ("effects".into(), effect.into())], "");
    kids_mut(anims_mut(p)).expect("an element").push(node);
    id
}

/// The theme's default scroll animation id (0 = stock).
pub fn default_scroll(p: &PluginData) -> i32 {
    child(ext_kids(p), "m_customAnimations")
        .and_then(|n| attr_of(n, "scroll"))
        .and_then(|v| v.trim().parse().ok())
        .filter(|v: &i32| *v >= 0)
        .unwrap_or(0)
}

pub fn set_default_scroll(p: &mut PluginData, id: i32) {
    set_attr(anims_mut(p), "scroll", (id > 0).then(|| id.to_string()).as_deref());
    tidy(p);
}

/// An attribute of a theme-wide setting element (`MotionDepth`, `IconLayout`,
/// `AppPageAnimation`) in `m_customAnimations`.
pub fn setting(p: &PluginData, elem: &str, key: &str) -> Option<String> {
    child(anims(p), elem).and_then(|n| attr_of(n, key)).map(|v| v.trim().to_string())
}

/// Sets (or removes) it; an element left with no attributes is removed (stock again).
pub fn set_setting(p: &mut PluginData, elem: &str, key: &str, value: Option<&str>) {
    let list = kids_mut(anims_mut(p)).expect("an element");
    if value.is_none() && child(list, elem).is_none() {
        tidy(p);
        return;
    }
    let n = child_mut(list, elem);
    set_attr(n, key, value);
    list.retain(|c| !(is(c, elem) && matches!(c, XmlNode::Element { attrs, .. } if attrs.is_empty())));
    tidy(p);
}

// ------------------------------------------------------------------ music UI

/// The music bands the plugin follows (`bar0`..`bar15` work too).
pub const MUSIC_BANDS: [&str; 6] = ["level", "bass", "mid", "treble", "beat", "peak"];

/// `<MusicUI iconPulse="band amount" iconTint="band amount r g b" statusTint="band amount r g b"/>`:
/// one of its attributes as (band, numbers).
pub fn music_ui(p: &PluginData, key: &str) -> Option<(String, Vec<f32>)> {
    let v = attr_of(child(ext_kids(p), "MusicUI")?, key)?;
    let mut words = v.split_whitespace();
    let band = words.next()?.to_string();
    Some((band, words.filter_map(|w| w.parse().ok()).collect()))
}

/// Sets (or removes) one; `MusicUI` left empty is removed.
pub fn set_music_ui(p: &mut PluginData, key: &str, value: Option<(&str, &[f32])>) {
    let text = value.map(|(band, nums)| {
        let mut s = band.to_string();
        for n in nums {
            s.push(' ');
            s.push_str(&num_text(*n));
        }
        s
    });
    if text.is_none() && child(ext_kids(p), "MusicUI").is_none() {
        return;
    }
    set_attr(child_mut(ext_kids_mut(p), "MusicUI"), key, text.as_deref());
    tidy(p);
}

// ------------------------------------------------------------------ system icons

/// The stock system apps the plugin can give the theme's own icon: (tag, name).
pub const SYSTEM_ICONS: [(&str, &str); 4] = [
    ("m_store", "PS Store"),
    ("m_welcomePark", "Welcome Park"),
    ("m_panoramicCamera", "Panorama Camera"),
    ("m_packageInstaller", "Package Installer"),
];

/// The icon file a system app has in the theme.
pub fn system_icon(p: &PluginData, tag: &str) -> Option<String> {
    let XmlNode::Element { children, .. } = child(child_list(p, "m_systemIcons"), tag)? else { return None };
    match child(children, "m_iconFilePath") {
        Some(XmlNode::Element { text, .. }) if !text.trim().is_empty() => Some(text.trim().to_string()),
        _ => None,
    }
}

fn child_list<'a>(p: &'a PluginData, name: &str) -> &'a [XmlNode] {
    match child(ext_kids(p), name) {
        Some(XmlNode::Element { children, .. }) => children,
        _ => &[],
    }
}

/// Gives a system app the theme's icon file (`None`: its stock icon).
pub fn set_system_icon(p: &mut PluginData, tag: &str, file: Option<&str>) {
    let icons = kids_mut(child_mut(ext_kids_mut(p), "m_systemIcons")).expect("an element");
    icons.retain(|c| !is(c, tag));
    if let Some(f) = file {
        let mut app = element(tag, Vec::new(), "");
        kids_mut(&mut app).expect("an element").push(element("m_iconFilePath", Vec::new(), f));
        icons.push(app);
    }
    tidy(p);
}

// ------------------------------------------------------------------ preview pictures

/// The theme's pictures with the plugin's look, which Settings shows in place of the stock ones
/// when the plugin is on: `<m_previews>` with the same tags as `InfomationProperty`'s.
pub const PREVIEWS_TAG: &str = "m_previews";

/// The three pictures: (tag, the file the app writes).
pub const PREVIEW_FILES: [(&str, &str); 3] = [
    ("m_packageImageFilePath", "preview_thumbnail_plugin.png"),
    ("m_homePreviewFilePath", "preview_livearea_plugin.png"),
    ("m_startPreviewFilePath", "preview_lockscreen_plugin.png"),
];

/// The plugin-look pictures the theme names: (tag, file).
pub fn previews(p: &PluginData) -> Vec<(String, String)> {
    child_list(p, PREVIEWS_TAG)
        .iter()
        .filter_map(|c| match c {
            XmlNode::Element { name, text, .. } if !text.trim().is_empty() => Some((name.clone(), text.trim().to_string())),
            _ => None,
        })
        .collect()
}

/// Sets the plugin-look pictures (tag, file); none removes them.
pub fn set_previews(p: &mut PluginData, files: &[(&str, &str)]) {
    if files.is_empty() {
        if let Some(XmlNode::Element { children, .. }) = &mut p.extensions {
            children.retain(|c| !is(c, PREVIEWS_TAG));
        }
        crate::effects::prune(p);
        return;
    }
    let list = kids_mut(child_mut(ext_kids_mut(p), PREVIEWS_TAG)).expect("an element");
    list.clear();
    list.extend(files.iter().map(|(tag, file)| element(tag, Vec::new(), file)));
}

/// Every picture file the plugin parts name (effect pictures, system icons, preview pictures).
pub fn used_files(p: &PluginData) -> Vec<String> {
    let mut out: Vec<String> = crate::effects::all_effects(p).into_iter().filter_map(|n| attr_of(n, "image").map(str::to_string)).collect();
    out.extend(SYSTEM_ICONS.iter().filter_map(|(tag, _)| system_icon(p, tag)));
    out.extend(previews(p).into_iter().map(|(_, f)| f));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_effects_and_waves_share_one_id() {
        use crate::effects;
        let mut p = PluginData::default();
        let fx = |img: &str| XmlNode::Element { name: "Effect".into(), attrs: vec![("id".into(), "1".into()), ("image".into(), img.into())], text: String::new(), children: Vec::new() };
        effects::add_effect(&mut p, 1, fx("a.png")).unwrap();
        effects::add_effect(&mut p, 2, fx("a.png")).unwrap();
        effects::add_effect(&mut p, 2, fx("b.png")).unwrap();
        // (a page showing the same effect twice keeps both)
        effects::add_effect(&mut p, 3, fx("c.png")).unwrap();
        effects::add_effect(&mut p, 3, fx("c.png")).unwrap();
        let w1 = new_custom_wave(&mut p, 4);
        let w2 = new_custom_wave(&mut p, 4);
        let w3 = new_custom_wave(&mut p, 7);
        set_page_wave(&mut p, 4, Some(w1));
        set_page_wave(&mut p, 5, Some(w2));
        set_page_wave(&mut p, 6, Some(w3));
        dedupe(&mut p);
        assert_eq!(effects::page_effects(&p, 1), effects::page_effects(&p, 2)[..1]);
        assert_eq!(effects::all_effects(&p).len(), 4);
        assert_eq!(custom_waves::page_wave(&p, 5), Some(w1));
        assert_eq!(custom_waves::page_wave(&p, 6), Some(w3));
        assert_eq!(custom_waves::all(&p).len(), 2);
        // editing page 2's shared effect gives page 2 its own copy
        let shared = effects::page_effects(&p, 2)[0];
        let mine = effects::own_copy(&mut p, 2, shared);
        assert_ne!(mine, shared);
        assert_eq!(effects::page_effects(&p, 1), vec![shared]);
        assert_eq!(effects::page_effects(&p, 2)[0], mine);
    }

    #[test]
    fn previews_alone_are_no_plugin_use() {
        let mut p = PluginData::default();
        set_hides_image(&mut p, 1, true);
        set_previews(&mut p, &PREVIEW_FILES);
        assert_eq!(previews(&p).len(), 3);
        assert!(used_files(&p).contains(&"preview_livearea_plugin.png".to_string()));
        // the last plugin feature gone: the pictures alone don't keep the plugin in use
        set_hides_image(&mut p, 1, false);
        assert!(p.is_empty());
        set_previews(&mut p, &[]);
        assert!(p.extensions.is_none() && p.is_empty());
    }

    #[test]
    fn page_values_come_and_go() {
        let mut p = PluginData::default();
        set_hides_image(&mut p, 2, true);
        set_page_scroll(&mut p, 2, Some(0));
        assert!(hides_image(&p, 2) && page_scroll(&p, 2) == Some(0));
        set_hides_image(&mut p, 2, false);
        set_page_scroll(&mut p, 2, None);
        assert!(p.backgrounds.is_empty());
    }

    #[test]
    fn removing_a_custom_wave() {
        let mut p = PluginData::default();
        let id = new_custom_wave(&mut p, 4);
        set_page_wave(&mut p, 1, Some(id));
        set_page_wave(&mut p, 2, Some(id));
        remove_page_wave(&mut p, 1);
        assert!(custom_waves::find(&p, id).is_some(), "page 2 still uses it");
        remove_page_wave(&mut p, 2);
        assert!(custom_waves::find(&p, id).is_none());
        assert!(p.is_empty());
    }

    #[test]
    fn custom_waves_hold_all_their_values() {
        let mut p = PluginData::default();
        let id = new_custom_wave(&mut p, 12);
        set_page_wave(&mut p, 1, Some(id));
        assert_eq!(custom_waves::page_values(&p, 1).unwrap().0[4..], WaveValues::stock(12).0[4..]);
        set_wave_value(&mut p, id, &WAVE_FIELDS[0], 1, 0.25);
        assert_eq!(custom_waves::page_values(&p, 1).unwrap().f(0x34), 0.25);
        // (the wave no longer needs its stock slot: another basedOn changes nothing)
        load_preset(&mut p, id, 3);
        assert_eq!(custom_waves::page_values(&p, 1).unwrap().0[4..], WaveValues::stock(3).0[4..]);
        let node = custom_waves::find(&p, id).unwrap();
        let XmlNode::Element { attrs, .. } = node else { panic!() };
        assert!(attrs.iter().any(|(k, v)| k == "basedOn" && v == "stock:3"));
    }

    #[test]
    fn resetting_a_page_leaves_the_others() {
        let mut p = PluginData::default();
        let ex = &crate::effects::EXAMPLES[0];
        crate::effects::add_effect(&mut p, 1, ex.node(ex.image)).unwrap();
        let kept = crate::effects::add_effect(&mut p, 2, ex.node(ex.image)).unwrap();
        let id = new_custom_wave(&mut p, 4);
        set_page_wave(&mut p, 1, Some(id));
        set_hides_image(&mut p, 1, true);
        reset_page(&mut p, 1);
        assert!(crate::effects::page_effects(&p, 1).is_empty());
        assert!(!hides_image(&p, 1) && custom_waves::find(&p, id).is_none());
        assert_eq!(crate::effects::page_effects(&p, 2), vec![kept]);
        reset_page(&mut p, 2);
        assert!(p.is_empty());
    }

    #[test]
    fn animations_and_settings() {
        let mut p = PluginData::default();
        let a = scroll_animation_for(&mut p, "cascade");
        assert_eq!(scroll_animation_for(&mut p, "cascade"), a);
        assert_eq!(scroll_effect(&p, a).as_deref(), Some("cascade"));
        set_default_scroll(&mut p, a);
        assert_eq!(default_scroll(&p), a);
        set_setting(&mut p, "MotionDepth", "style", Some("turn"));
        assert_eq!(setting(&p, "MotionDepth", "style").as_deref(), Some("turn"));
        set_setting(&mut p, "MotionDepth", "style", None);
        assert_eq!(setting(&p, "MotionDepth", "style"), None);
        set_system_icon(&mut p, "m_store", Some("sys_store.png"));
        assert_eq!(system_icon(&p, "m_store").as_deref(), Some("sys_store.png"));
        assert_eq!(used_files(&p), vec!["sys_store.png".to_string()]);
        set_system_icon(&mut p, "m_store", None);
        assert_eq!(system_icon(&p, "m_store"), None);
    }

    #[test]
    fn music_ui_comes_and_goes() {
        let mut p = PluginData::default();
        set_music_ui(&mut p, "iconTint", Some(("bass", &[0.5, 1.0, 0.25, 0.0])));
        assert_eq!(music_ui(&p, "iconTint"), Some(("bass".to_string(), vec![0.5, 1.0, 0.25, 0.0])));
        set_music_ui(&mut p, "iconTint", None);
        assert!(p.extensions.as_ref().is_none_or(|e| matches!(e, XmlNode::Element { children, .. } if children.is_empty())));
    }
}
