//! Page presets: what's set on one home page with the plugin (its effects, its wave, its hidden
//! picture and its scroll), kept to put on other pages or in other themes.

use serde::{Deserialize, Serialize};

use crate::effects;
use crate::plugin_settings as ps;
use crate::theme::{PluginData, XmlNode};
use crate::custom_waves;

/// How the icons move as you swipe to the page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Scroll {
    /// The theme's default.
    Default,
    /// The Vita's own.
    Stock,
    /// One of the plugin's scroll effects (by name).
    Effect(String),
}

/// What a page preset holds: only what was picked when it was saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PagePreset {
    pub name: String,
    /// The page's effects (particles, wave renders), front last as the page lists them.
    #[serde(default)]
    pub effects: Vec<XmlNode>,
    /// The page's custom wave (its whole definition).
    #[serde(default)]
    pub custom_wave: Option<XmlNode>,
    #[serde(default)]
    pub hide_image: Option<bool>,
    #[serde(default)]
    pub scroll: Option<Scroll>,
}

/// One thing set on a page that a preset can keep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Effect(i32),
    CustomWave,
    HideImage,
    Scroll,
}

/// What page `page` has set that a preset can keep, in the order the page lists them.
pub fn parts(p: &PluginData, page: u32) -> Vec<Part> {
    let mut out: Vec<Part> = effects::page_effects(p, page).into_iter().filter(|id| effects::effect(p, *id).is_some()).map(Part::Effect).collect();
    if custom_waves::page_wave(p, page).and_then(|id| custom_waves::find(p, id)).is_some() {
        out.push(Part::CustomWave);
    }
    if ps::hides_image(p, page) {
        out.push(Part::HideImage);
    }
    if ps::page_scroll(p, page).is_some() {
        out.push(Part::Scroll);
    }
    out
}

/// A preset of the `picked` parts of page `page`.
pub fn capture(p: &PluginData, page: u32, picked: &[Part], name: &str) -> PagePreset {
    let mut out = PagePreset { name: name.to_string(), ..Default::default() };
    for part in picked {
        match *part {
            Part::Effect(id) => out.effects.extend(effects::effect(p, id).cloned()),
            Part::CustomWave => out.custom_wave = custom_waves::page_wave(p, page).and_then(|id| custom_waves::find(p, id)).cloned(),
            Part::HideImage => out.hide_image = Some(ps::hides_image(p, page)),
            Part::Scroll => {
                out.scroll = Some(match ps::page_scroll(p, page) {
                    None => Scroll::Default,
                    Some(0) => Scroll::Stock,
                    Some(id) => ps::scroll_effect(p, id).map_or(Scroll::Default, Scroll::Effect),
                })
            }
        }
    }
    out
}

fn image_of(n: &XmlNode) -> Option<&str> {
    let XmlNode::Element { attrs, .. } = n else { return None };
    attrs.iter().find(|(k, _)| k == "image").map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
}

/// The picture files the preset's effects use (by the names they give them).
pub fn files(preset: &PagePreset) -> Vec<String> {
    let mut out: Vec<String> = preset.effects.iter().filter_map(image_of).map(str::to_string).collect();
    out.sort();
    out.dedup();
    out
}

/// Every effect that names picture `from` names `to` instead.
pub fn rename_file(preset: &mut PagePreset, from: &str, to: &str) {
    for n in &mut preset.effects {
        if let XmlNode::Element { attrs, .. } = n {
            for (k, v) in attrs.iter_mut() {
                if k == "image" && v == from {
                    *v = to.to_string();
                }
            }
        }
    }
}

/// Puts the preset on `pages`. What it holds replaces the same kind of thing on each page:
/// its effects replace the page's effects, a wave (render or custom) replaces the page's wave,
/// and its picture and scroll settings replace the page's. The pages share one copy of each
/// effect and wave. Nothing changes if it doesn't fit (the reason is returned).
pub fn apply(p: &mut PluginData, preset: &PagePreset, pages: &[u32]) -> Result<(), String> {
    let mut q = p.clone();
    let new_wave = preset.custom_wave.is_some() || preset.effects.iter().any(effects::replaces_wave);
    for &page in pages {
        if !preset.effects.is_empty() {
            for id in effects::page_effects(&q, page) {
                effects::remove_effect(&mut q, page, id);
            }
        }
        if new_wave {
            if let Some(id) = effects::page_wave_replacement(&q, page) {
                effects::remove_effect(&mut q, page, id);
            }
            ps::remove_page_wave(&mut q, page);
        }
    }
    if preset.effects.len() > effects::PER_PAGE {
        return Err(format!("A page can show at most {} effects.", effects::PER_PAGE));
    }
    if let Some((&first, rest)) = pages.split_first() {
        for node in &preset.effects {
            let id = effects::add_effect(&mut q, first, node.clone())?;
            for &page in rest {
                let mut ids = effects::page_effects(&q, page);
                ids.push(id);
                effects::set_page_effects(&mut q, page, &ids);
            }
        }
        if let Some(node) = &preset.custom_wave {
            let id = ps::add_custom_wave(&mut q, node.clone());
            for &page in pages {
                ps::set_page_wave(&mut q, page, Some(id));
            }
        }
    }
    for &page in pages {
        if let Some(on) = preset.hide_image {
            ps::set_hides_image(&mut q, page, on);
        }
        match &preset.scroll {
            None => {}
            Some(Scroll::Default) => ps::set_page_scroll(&mut q, page, None),
            Some(Scroll::Stock) => ps::set_page_scroll(&mut q, page, Some(0)),
            Some(Scroll::Effect(name)) => {
                let id = ps::scroll_animation_for(&mut q, name);
                ps::set_page_scroll(&mut q, page, Some(id));
            }
        }
    }
    effects::prune(&mut q);
    *p = q;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn particles(image: &str) -> XmlNode {
        XmlNode::Element {
            name: "Effect".into(),
            attrs: vec![("id".into(), "1".into()), ("image".into(), image.into())],
            text: String::new(),
            children: Vec::new(),
        }
    }

    #[test]
    fn a_page_carried_to_every_page() {
        let mut p = PluginData::default();
        effects::add_effect(&mut p, 1, particles("petal.png")).unwrap();
        effects::add_effect(&mut p, 1, effects::blank_wave_render()).unwrap();
        ps::set_hides_image(&mut p, 1, true);
        ps::set_page_scroll(&mut p, 1, Some(0));
        let all = parts(&p, 1);
        assert_eq!(all.len(), 4);
        let preset = capture(&p, 1, &all, "Mine");
        assert_eq!(files(&preset), vec!["petal.png".to_string()]);

        // page 3 had a custom wave and its own particles: both are replaced
        let wave = ps::new_custom_wave(&mut p, 2);
        ps::set_page_wave(&mut p, 3, Some(wave));
        effects::add_effect(&mut p, 3, particles("snow.png")).unwrap();
        apply(&mut p, &preset, &[2, 3, 4]).unwrap();
        for page in [1, 2, 3, 4] {
            assert_eq!(effects::page_effects(&p, page).len(), 2, "page {page}");
            assert!(effects::page_wave_render(&p, page).is_some());
            assert!(custom_waves::page_wave(&p, page).is_none());
            assert!(ps::hides_image(&p, page) && ps::page_scroll(&p, page) == Some(0));
        }
        // shared: the theme defines page 1's two effects and the preset's two, nothing more
        assert_eq!(effects::all_effects(&p).len(), 4);
        assert!(custom_waves::find(&p, wave).is_none(), "the replaced wave's definition went");
    }

    #[test]
    fn only_what_was_picked() {
        let mut p = PluginData::default();
        effects::add_effect(&mut p, 1, particles("petal.png")).unwrap();
        let wave = ps::new_custom_wave(&mut p, 5);
        ps::set_page_wave(&mut p, 1, Some(wave));
        let preset = capture(&p, 1, &[Part::CustomWave], "Wave");
        assert!(preset.effects.is_empty() && preset.hide_image.is_none());
        effects::add_effect(&mut p, 2, particles("snow.png")).unwrap();
        apply(&mut p, &preset, &[2]).unwrap();
        assert_eq!(effects::page_effects(&p, 2).len(), 1, "its particles stay");
        let id = custom_waves::page_wave(&p, 2).unwrap();
        assert_ne!(id, wave);
        assert_eq!(custom_waves::values(custom_waves::find(&p, id).unwrap()), custom_waves::values(custom_waves::find(&p, wave).unwrap()));
    }

    #[test]
    fn too_many_changes_nothing() {
        let mut p = PluginData::default();
        let preset = PagePreset { effects: vec![particles("a.png"); 5], ..Default::default() };
        let before = p.clone();
        assert!(apply(&mut p, &preset, &[1]).is_err());
        assert_eq!(p, before);
    }
}
