//! Plugin theme rules: the checks a theme.xml using the plugin's features (custom waves, wave renders, backdrops,
//! effects) must pass. The editor runs `check` before saving and refuses to write a theme
//! with errors; warnings are shown but don't block. The rules mirror what the Vita plugin does
//! with the file, so a theme that passes here behaves the same on the console.
//!
//! What a background shows in the wave's place is exactly ONE of: the stock wave, a custom
//! wave (a recoloured stock wave, `m_customWave`), a wave render (`<Effect><WaveRender>`), or a
//! backdrop (a solid full-screen picture / video on the wave layer). Effects are only what's
//! drawn over that (particles, see-through layers, small pictures).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Effects one background can show at once (the plugin's FX_PER_ENTRY).
pub const EFFECTS_PER_BACKGROUND: usize = 4;
/// Layers in one wave render (the plugin's WR_LAYERS).
pub const WAVE_RENDER_LAYERS: usize = 4;
/// Custom wave definitions in a theme (the plugin's MAX_WAVES).
pub const MAX_CUSTOM_WAVES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Breaks a rule: the editor must not save it.
    Error,
    /// Allowed, but probably not what was meant (or ignored by the plugin).
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub severity: Severity,
    /// 1-based background (`BackgroundParam`) number, if it's about one.
    pub background: Option<usize>,
    pub message: String,
}

/// What a wave-layer effect is, as the plugin sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    /// Our own drawn wave (`<WaveRender>`): replaces the wave.
    WaveRender,
    /// `hideWave="1"` on a plain effect: turns the wave off (effects on black). Not a wave of its
    /// own, so it's never a wave-list tile; it still can't share a background with a custom wave.
    HidesWave,
    /// A solid full-screen picture / video on the wave layer: replaces the wave.
    Backdrop,
    /// Drawn over the wave or the page.
    Effect,
}

#[derive(Debug, Clone)]
struct Effect {
    id: i64,
    image: String,
    /// attach="background" (or depth="behindImage", or a wave render / hideWave)
    wave_layer: bool,
    kind: EffectKind,
    layers: usize,
    /// stream="1": a folder of numbered frames played as a video (must be 8-bit PNGs)
    stream: bool,
}

#[derive(Debug, Clone, Default)]
struct Background {
    image: String,
    custom: Option<i64>,
    effects: Vec<i64>,
    hide_image: bool,
}

fn child<'a>(n: roxmltree::Node<'a, 'a>, name: &str) -> Option<roxmltree::Node<'a, 'a>> {
    n.children().find(|c| c.is_element() && c.has_tag_name(name))
}

fn text_of(n: roxmltree::Node, name: &str) -> Option<String> {
    child(n, name).and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

fn floats(s: &str) -> Vec<f32> {
    s.split_whitespace().filter_map(|v| v.parse().ok()).collect()
}

/// Whether a picture / video file is solid (no see-through colour): `Some(true/false)`, or
/// `None` when it can't be told (missing, a PNG with an alpha channel, not a PNG / .vtv).
/// Same test as the plugin (8-bit PNG palette transparency; a .vtv's first frame palette).
pub fn file_is_solid(path: &Path) -> Option<bool> {
    let data = std::fs::read(path).ok()?;
    if data.starts_with(b"\x89PNG") {
        let mut p = 8usize;
        let mut ctype = None;
        while p + 8 <= data.len() {
            let len = u32::from_be_bytes(data[p..p + 4].try_into().ok()?) as usize;
            let kind = &data[p + 4..p + 8];
            let body = data.get(p + 8..p + 8 + len)?;
            match kind {
                b"IHDR" => ctype = body.get(9).copied(),
                b"tRNS" => {
                    if ctype != Some(3) {
                        return Some(false); // a colour-keyed grey / RGB PNG
                    }
                    if body.iter().any(|&a| a != 255) {
                        return Some(false);
                    }
                }
                b"IDAT" | b"IEND" => return matches!(ctype, Some(0 | 2 | 3)).then_some(true),
                _ => {}
            }
            p += 12 + len;
        }
        return None;
    }
    if data.starts_with(b"VTV1") && data.len() >= 36 {
        let off = u32::from_le_bytes(data[32..36].try_into().ok()?) as usize;
        let kind = u32::from_le_bytes(data.get(off..off + 4)?.try_into().ok()?);
        let stored = u32::from_le_bytes(data.get(off + 4..off + 8)?.try_into().ok()?) as usize;
        let frame = data.get(off + 8..off + 8 + stored)?;
        let pal: Vec<u8> = match kind {
            0 => frame.get(..1024)?.to_vec(),
            1 => {
                use std::io::Read;
                let mut out = vec![0u8; 1024];
                flate2::read::ZlibDecoder::new(frame).read_exact(&mut out).ok()?;
                out
            }
            _ => return None,
        };
        return Some(pal.chunks(4).all(|c| c[3] == 255));
    }
    None
}

/// A PNG's width, height, whether it's 8-bit indexed, and its file size. `None`: not a PNG.
fn png_info(path: &Path) -> Option<(u32, u32, bool, u64)> {
    let data = std::fs::read(path).ok()?;
    if !data.starts_with(b"\x89PNG") || data.len() < 29 {
        return None;
    }
    let w = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(data[20..24].try_into().ok()?);
    Some((w, h, data[24] == 8 && data[25] == 3, data.len() as u64))
}

/// Small pictures (up to 96 x 96) go into the Vita's own small picture pool: any PNG up to this.
const SMALL_PNG_MAX_BYTES: u64 = 64 * 1024;

fn parse_effect(e: roxmltree::Node, theme_dir: Option<&Path>) -> Option<Effect> {
    let id: i64 = e.attribute("id")?.trim().parse().ok()?;
    let image = e.attribute("image").unwrap_or("").to_string();
    let wr = child(e, "WaveRender");
    let hide = e.attribute("hideWave") == Some("1");
    let attach_bg = e.attribute("attach").map(|a| a == "background").unwrap_or(hide);
    let wave_layer = wr.is_some() || attach_bg || e.attribute("depth") == Some("behindImage");
    let mut kind = if wr.is_some() {
        EffectKind::WaveRender
    } else if hide {
        EffectKind::HidesWave
    } else {
        EffectKind::Effect
    };
    let layers = wr.map(|w| w.children().filter(|c| c.is_element() && c.has_tag_name("Layer")).count()).unwrap_or(0);
    // a backdrop: on the wave layer, not tiled, its first track covering the screen at full
    // alpha on every key, and the file solid
    if kind == EffectKind::Effect && wave_layer && e.attribute("tile") != Some("1") {
        if let Some(track) = child(e, "Track") {
            let (mut x, mut y, mut w, mut h, mut a) = (480.0f32, 272.0f32, 32.0f32, 32.0f32, 1.0f32);
            let mut covers = true;
            let mut keys = 0;
            for k in track.children().filter(|c| c.is_element() && c.has_tag_name("Key")) {
                keys += 1;
                if let Some(v) = k.attribute("x").and_then(|s| s.trim().parse().ok()) {
                    x = v;
                }
                if let Some(v) = k.attribute("y").and_then(|s| s.trim().parse().ok()) {
                    y = v;
                }
                if let Some(s) = k.attribute("size") {
                    let f = floats(s);
                    match f.len() {
                        1 => (w, h) = (f[0], f[0]),
                        2 => (w, h) = (f[0], f[1]),
                        _ => {}
                    }
                }
                if let Some(v) = k.attribute("alpha").and_then(|s| s.trim().parse().ok()) {
                    a = v;
                }
                if x - w / 2.0 > 1.0 || x + w / 2.0 < 959.0 || y - h / 2.0 > 33.0 || y + h / 2.0 < 543.0 || a < 0.999 {
                    covers = false;
                }
            }
            let solid = theme_dir.and_then(|d| file_is_solid(&d.join(&image))).unwrap_or(false);
            if keys > 0 && covers && solid {
                kind = EffectKind::Backdrop;
            }
        }
    }
    let stream = e.attribute("stream") == Some("1");
    Some(Effect { id, image, wave_layer, kind, layers, stream })
}

/// Checks a theme.xml's plugin parts against the rules. `theme_dir` (the folder holding the
/// pictures) lets it tell backdrops from see-through layers and check picture formats; without
/// it a full-screen picture counts as an effect.
pub fn check(xml: &str, theme_dir: Option<&Path>) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut err = |bg: Option<usize>, m: String| out.push(Issue { severity: Severity::Error, background: bg, message: m });
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = match roxmltree::Document::parse_with_options(xml, options) {
        Ok(d) => d,
        Err(e) => {
            err(None, format!("theme.xml can't be read: {e}"));
            return out;
        }
    };
    let home = doc.descendants().find(|n| n.has_tag_name("HomeProperty"));
    let Some(home) = home else { return out };

    let mut backgrounds = Vec::new();
    if let Some(bgp) = child(home, "m_bgParam") {
        for b in bgp.children().filter(|c| c.is_element() && c.has_tag_name("BackgroundParam")) {
            backgrounds.push(Background {
                image: text_of(b, "m_imageFilePath").unwrap_or_default(),
                custom: text_of(b, "m_customWave").and_then(|t| t.parse().ok()).filter(|&v: &i64| v != 0),
                effects: text_of(b, "m_effects").map(|t| floats(&t).iter().map(|&f| f as i64).collect()).unwrap_or_default(),
                hide_image: text_of(b, "m_hideImage").as_deref() == Some("1"),
            });
        }
    }

    let mut waves = BTreeSet::new();
    let mut wave_count = 0;
    if let Some(cw) = home.descendants().find(|n| n.has_tag_name("m_customWaves")) {
        for w in cw.children().filter(|c| c.is_element() && c.has_tag_name("CustomWave")) {
            wave_count += 1;
            match w.attribute("id").and_then(|s| s.trim().parse::<i64>().ok()) {
                Some(id) if id > 0 => {
                    if !waves.insert(id) {
                        err(None, format!("custom wave id {id} is defined more than once"));
                    }
                }
                _ => err(None, "a CustomWave has no valid id".into()),
            }
        }
    }
    if wave_count > MAX_CUSTOM_WAVES {
        err(None, format!("{wave_count} custom waves: at most {MAX_CUSTOM_WAVES}"));
    }

    let mut effects: BTreeMap<i64, Effect> = BTreeMap::new();
    if let Some(fx) = home.descendants().find(|n| n.has_tag_name("m_effects") && n.children().any(|c| c.has_tag_name("Effect"))) {
        for e in fx.children().filter(|c| c.is_element() && c.has_tag_name("Effect")) {
            match parse_effect(e, theme_dir) {
                Some(x) => {
                    if effects.contains_key(&x.id) {
                        err(None, format!("effect id {} is defined more than once", x.id));
                    } else {
                        effects.insert(x.id, x);
                    }
                }
                None => err(None, "an Effect has no valid id".into()),
            }
        }
    }

    let mut used_waves = BTreeSet::new();
    let mut used_fx = BTreeSet::new();
    let mut warns = Vec::new();
    for (i, b) in backgrounds.iter().enumerate() {
        let n = Some(i + 1);
        if let Some(c) = b.custom {
            used_waves.insert(c);
            if !waves.contains(&c) {
                err(n, format!("names custom wave {c}, which isn't defined"));
            }
        }
        if b.effects.len() > EFFECTS_PER_BACKGROUND {
            err(n, format!("{} effects: at most {EFFECTS_PER_BACKGROUND} per background", b.effects.len()));
        }
        let mut replacing = Vec::new();
        for id in &b.effects {
            used_fx.insert(*id);
            match effects.get(id) {
                None => err(n, format!("names effect {id}, which isn't defined")),
                Some(e) => match e.kind {
                    EffectKind::WaveRender => replacing.push(format!("wave render {id}")),
                    EffectKind::HidesWave => replacing.push(format!("effect {id} (hideWave)")),
                    EffectKind::Backdrop => replacing.push(format!("backdrop {id}")),
                    EffectKind::Effect => {}
                },
            }
        }
        // the rule: one thing in the wave's place
        if let (Some(c), false) = (b.custom, replacing.is_empty()) {
            err(n, format!("has custom wave {c} and {}: a background shows one wave or backdrop, never both", replacing.join(", ")));
        }
        let wave_renders = b.effects.iter().filter(|id| effects.get(id).map(|e| e.kind) == Some(EffectKind::WaveRender)).count();
        if wave_renders > 1 {
            err(n, format!("{wave_renders} wave renders: one per background"));
        }
        let wave_layer = b.effects.iter().any(|id| effects.get(id).is_some_and(|e| e.wave_layer));
        if b.hide_image && !wave_layer {
            warns.push((n, "m_hideImage is set but nothing is on the wave layer: the picture stays".to_string()));
        }
        if b.image.is_empty() {
            err(n, "has no picture (m_imageFilePath): it's the fallback without the plugin".into());
        }
    }
    for (id, e) in &effects {
        if e.layers > WAVE_RENDER_LAYERS {
            err(None, format!("wave render {id} has {} layers: at most {WAVE_RENDER_LAYERS}", e.layers));
        }
        if let (Some(dir), false) = (theme_dir, e.image.is_empty()) {
            let lower = e.image.to_ascii_lowercase();
            // what the plugin's loaders take: video frames must be 8-bit; a small picture
            // (<= 96 x 96) any PNG up to 64 KB; bigger ones load best as 8-bit, width a multiple of 16
            if let (true, Some((w, h, idx8, bytes))) = (lower.ends_with(".png"), png_info(&dir.join(&e.image))) {
                if e.stream && !idx8 {
                    err(None, format!("effect {id}: video frames ({}) must be 8-bit indexed PNGs", e.image));
                } else if w * h <= 96 * 96 && !idx8 && bytes > SMALL_PNG_MAX_BYTES {
                    err(None, format!("effect {id}: {} is over 64 KB (small pictures load from the Vita's own pool)", e.image));
                } else if w * h > 96 * 96 && (!idx8 || w % 16 != 0) {
                    warns.push((None, format!(
                        "effect {id}: {} ({w}x{h}) loads faster as an 8-bit indexed PNG with a width that's a multiple of 16 \
                         (else it's decoded on the home screen's own thread and may hitch)", e.image)));
                }
            }
            if !dir.join(&e.image).exists() {
                err(None, format!("effect {id}: {} is missing", e.image));
            }
        }
    }
    for id in waves.difference(&used_waves) {
        warns.push((None, format!("custom wave {id} isn't used by any background (the Vita lists it under Unused Theme Waves)")));
    }
    for (id, e) in effects.iter().filter(|(id, _)| !used_fx.contains(id)) {
        let m = if matches!(e.kind, EffectKind::Effect | EffectKind::HidesWave) {
            format!("effect {id} isn't used by any background (the plugin doesn't read it)")
        } else {
            let what = match e.kind {
                EffectKind::WaveRender => "wave render",
                _ => "backdrop",
            };
            format!("{what} {id} replaces the wave but no background uses it (the Vita lists it under Unused Theme Waves)")
        };
        warns.push((None, m));
    }
    out.extend(warns.into_iter().map(|(bg, m)| Issue { severity: Severity::Warning, background: bg, message: m }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(bgs: &str, waves: &str, fx: &str) -> String {
        format!(
            "<theme><HomeProperty><m_bgParam>{bgs}</m_bgParam><m_customWaves>{waves}</m_customWaves>\
             <m_effects>{fx}</m_effects></HomeProperty></theme>"
        )
    }
    fn errors(x: &str) -> Vec<String> {
        check(x, None).into_iter().filter(|i| i.severity == Severity::Error).map(|i| i.message).collect()
    }

    #[test]
    fn custom_wave_and_wave_render_on_one_background_is_an_error() {
        let x = theme(
            "<BackgroundParam><m_imageFilePath>br1.png</m_imageFilePath><m_customWave>1</m_customWave><m_effects>34</m_effects></BackgroundParam>",
            r#"<CustomWave id="1" basedOn="stock:12"/>"#,
            r#"<Effect id="34"><WaveRender><Layer/></WaveRender></Effect>"#,
        );
        let e = errors(&x);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("never both"));
    }

    #[test]
    fn custom_wave_alone_and_wave_render_alone_are_fine() {
        let x = theme(
            "<BackgroundParam><m_imageFilePath>br1.png</m_imageFilePath><m_customWave>1</m_customWave></BackgroundParam>\
             <BackgroundParam><m_imageFilePath>br2.png</m_imageFilePath><m_effects>34</m_effects></BackgroundParam>",
            r#"<CustomWave id="1" basedOn="stock:12"/>"#,
            r#"<Effect id="34"><WaveRender><Layer/></WaveRender></Effect>"#,
        );
        assert!(errors(&x).is_empty());
    }

    #[test]
    fn undefined_ids_and_too_many_effects() {
        let x = theme(
            "<BackgroundParam><m_imageFilePath>br1.png</m_imageFilePath><m_customWave>9</m_customWave><m_effects>1 2 3 4 5</m_effects></BackgroundParam>",
            "",
            r#"<Effect id="1" image="a.png"/><Effect id="2" image="a.png"/><Effect id="3" image="a.png"/><Effect id="4" image="a.png"/>"#,
        );
        let e = errors(&x);
        assert!(e.iter().any(|m| m.contains("custom wave 9")));
        assert!(e.iter().any(|m| m.contains("effect 5")));
        assert!(e.iter().any(|m| m.contains("at most 4")));
    }

    #[test]
    fn hide_wave_counts_as_replacing() {
        let x = theme(
            "<BackgroundParam><m_imageFilePath>br1.png</m_imageFilePath><m_customWave>1</m_customWave><m_effects>3</m_effects></BackgroundParam>",
            r#"<CustomWave id="1"/>"#,
            r#"<Effect id="3" image="o.png" hideWave="1"/>"#,
        );
        assert!(errors(&x).iter().any(|m| m.contains("never both")));
    }
}
