//! What a page's plugin effects take from SceShell's memory on the Vita, worked out the way the
//! plugin sizes it (keep in step with the plugin's fx.c / page.cpp / video.c):
//!
//! - **Own memory** (`OWN_BUDGET`, the plugin's `OWN_MAX_TOTAL`): big pictures (DDS/GXT, PNGs
//!   over 96x96, frame animations) each get a block of their own; videos, PNG streams and wave
//!   renders get their pictures plus a work buffer. All of it shares the one budget.
//! - **Picture pool** (`POOL_BUDGET`): small PNGs (96x96 or less) are decoded into the home
//!   screen's own picture pool, which has ~90 KB free; the plugin leaves 64 KB of it alone.
//!
//! Measured on hardware (see `SHELL_SPARE`): the home screen has ~2 MB spare whatever the theme;
//! the plugin takes up to 128 KB of it, and caps its pictures and video at 1.75 MB. A page's pictures load
//! while it shows and are freed after it fades out. Over the budget, what doesn't fit waits and
//! shows only once memory is freed; two neighbouring pages that don't fit together make every
//! swipe between them free one page then load the other: a visible hitch, and the new page's
//! pictures arrive late. The simulator does the same (`swipe_fits`, `fits`).

use std::path::{Path, PathBuf};

use crate::effects;
use crate::theme::{PluginData, XmlNode};
use crate::xml_util::node_attr as attr;

/// The plugin's own memory for pictures and video (`OWN_MAX_TOTAL`).
pub const OWN_BUDGET: u64 = 1792 * 1024;
/// What the home screen has spare with any theme showing (measured on a Vita, 2026-12-19: 2048
/// KB with Sony's default theme and with a custom theme, on every page: the stock page's
/// picture, wave and icons live in memory the home screen keeps for them, the same for every
/// theme, so swiping costs nothing here).
pub const SHELL_SPARE: u64 = 2048 * 1024;
/// What the plugin itself takes of that whenever a theme uses it: the worst case measured
/// (1920 KB left on a page without effects; 1920-1936 KB over the runs, and 56-120 KB beside
/// effects).
pub const PLUGIN_BASE: u64 = 128 * 1024;
/// The biggest single block the home screen could give once memory was broken up by effects
/// coming and going (measured: 1008 KB with 1616 KB free). A picture needs one block, so one
/// bigger than this may not load even when the total fits.
pub const SAFE_BLOCK: u64 = 1008 * 1024;
/// What effects may use of the home screen's picture pool: ~90 KB free, 64 KB kept spare.
pub const POOL_BUDGET: u64 = (90 - 64) * 1024;
/// A big picture file is read whole: larger ones don't load (`OWN_FILE_MAX`).
pub const FILE_MAX: u64 = 1024 * 1024;
/// A small picture file (`FX_PNG_MAX`).
pub const PNG_MAX: u64 = 64 * 1024;

const OWN_SLACK: u64 = 16 * 1024;
const VID_PICS: u64 = 3;
const VID_ZMEM: u64 = 48 * 1024;
const FX_FRAMES: u32 = 24;

/// One effect's share.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cost {
    /// bytes of the plugin's own memory
    pub own: u64,
    /// bytes of the picture pool
    pub pool: u64,
    /// why it won't load at all (a file too big, a picture in a form the plugin can't use)
    pub problem: Option<String>,
    /// the biggest single block it needs, when it's loaded in pieces (a layered video: one per
    /// picture); else all of `own` is one
    pub block: Option<u64>,
}

/// A page's total.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageUse {
    pub own: u64,
    pub pool: u64,
    /// (effect id, its cost) in the page's order
    pub effects: Vec<(i32, Cost)>,
}

impl PageUse {
    pub fn over(&self) -> bool {
        self.own > OWN_BUDGET || self.pool > POOL_BUDGET
    }

    /// What the page takes of the home screen's spare memory with the plugin running.
    pub fn shell_use(&self) -> u64 {
        PLUGIN_BASE + self.own
    }

    /// The effects whose picture needs one block bigger than `SAFE_BLOCK` (id, bytes).
    pub fn big_blocks(&self) -> Vec<(i32, u64)> {
        self.effects.iter().map(|(id, c)| (*id, c.block.unwrap_or(c.own))).filter(|(_, b)| *b > SAFE_BLOCK).collect()
    }
}

fn round4k(n: u64) -> u64 {
    (n + 0xFFF) & !0xFFF
}

/// The first `n` bytes of a file (fewer if it's shorter).
fn head(path: &Path, n: usize) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(n as u64).read_to_end(&mut out);
    }
    out
}

fn ext(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// A PNG's (width, height, bit depth, colour type) from its header.
fn png_header(b: &[u8]) -> Option<(u64, u64, u8, u8)> {
    if b.len() < 26 || &b[..4] != b"\x89PNG" || &b[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]) as u64;
    let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]) as u64;
    Some((w, h, b[24], b[25]))
}

/// What a page picture (the stock wallpaper, or a theme icon) takes once the home screen has loaded it: palette
/// pictures stay one byte per pixel (measured on a Vita), others four. This is the home
/// screen's own memory for the page, not the spare memory effects use.
pub fn page_picture_cost(path: &Path) -> Option<u64> {
    let (w, h, depth, colour) = png_header(&head(path, 32))?;
    Some(if colour == 3 { w * h * depth.max(1) as u64 / 8 + 1024 } else { w * h * 4 })
}

/// The stock wave's own state in the home screen (Paf's wave context, 0x2090 bytes in the
/// firmware; the wave is drawn from it each frame).
pub const STOCK_WAVE: u64 = 0x2090;

/// The bytes Paf keeps for a DDS (`dds_need`).
fn dds_need(b: &[u8]) -> Option<u64> {
    if b.len() < 128 || &b[..4] != b"DDS " {
        return None;
    }
    let h = u32::from_le_bytes([b[12], b[13], b[14], b[15]]) as u64;
    let w = u32::from_le_bytes([b[16], b[17], b[18], b[19]]) as u64;
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    let mut bpp = if &b[0x54..0x58] == b"DXT1" { 4 } else { 8 };
    if b[0x50] & 4 == 0 {
        bpp = if b[0x58] != 0 { b[0x58] as u64 } else { 32 };
    }
    Some(((w + 3) & !3) * ((h + 3) & !3) * bpp / 8)
}

/// The file frame `k` of an animation that starts at `first` (the number before the extension
/// counts up: pulse_00.png, pulse_01.png ...).
use crate::anim::frame_name;

/// A big picture's block (`vta_tex_load_own`): its need + Paf's 1 KB header per frame + slack.
fn own_block(need: u64, frames: u64) -> u64 {
    round4k((need + 1024) * frames + OWN_SLACK)
}

/// The pictures + work buffer of a video-like effect `w` x `h` (`video_start`): `buffer` is its
/// read-ahead / scratch memory.
fn video_cost(w: u64, h: u64, buffer: u64) -> u64 {
    round4k(buffer) + round4k((w * h + 4096) * VID_PICS + OWN_SLACK)
}

/// What one effect node costs; `file` finds a theme file by name.
pub fn effect_cost(node: &XmlNode, file: &dyn Fn(&str) -> Option<PathBuf>) -> Cost {
    let mut c = Cost::default();
    // A wave render: its picture is half the area, width a multiple of 16 (<= 480)
    if let Some(wr) = effects::child_element(node, "WaveRender") {
        let area: Vec<f32> = attr(wr, "area").unwrap_or("0 120 960 330").split_whitespace().filter_map(|v| v.parse().ok()).collect();
        let (aw, ah) = (area.get(2).copied().unwrap_or(960.0), area.get(3).copied().unwrap_or(330.0));
        let w = ((((aw / 2.0) as i64 + 15) & !15).clamp(16, 480)) as u64;
        let h = ((ah / 2.0) as i64).clamp(16, 272) as u64;
        c.own = video_cost(w, h, w * h);
        return c;
    }
    let Some(image) = attr(node, "image").filter(|s| !s.is_empty()) else { return c };
    let stream = attr(node, "stream") == Some("1");
    let frames: u32 = attr(node, "frames").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    let Some(path) = file(image) else {
        c.problem = Some(format!("{image} is missing"));
        return c;
    };
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    // (headers only: a video's frame table, else the first 128 bytes)
    let mut bytes = head(&path, 128);
    if ext(image) == "vtv" && bytes.len() >= 12 {
        let count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]).min(100_000) as usize;
        bytes = head(&path, 32 + (count + 1) * 4);
    }
    match ext(image).as_str() {
        "vtv" => {
            // the biggest packed frame is the read-ahead buffer
            if bytes.len() < 32 || &bytes[..4] != b"VTV1" {
                c.problem = Some(format!("{image} isn't a video the plugin reads"));
                return c;
            }
            let w = u16::from_le_bytes([bytes[4], bytes[5]]) as u64;
            let h = u16::from_le_bytes([bytes[6], bytes[7]]) as u64;
            let count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            let off = |f: usize| bytes.get(32 + f * 4..36 + f * 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64);
            let biggest = (0..count).filter_map(|f| Some(off(f + 1)?.saturating_sub(off(f)?))).max().unwrap_or(w * h);
            let rowb = 2 * ((w + 16) & !15);
            c.own = video_cost(w, h, ((biggest + 15) & !15) + rowb + VID_ZMEM) + round4k((count as u64 + 1) * 4);
        }
        "vtl" => {
            // a layered video: all its pictures, kept while it shows (nothing read as it plays)
            let Some(sizes) = crate::vtl::picture_sizes(&path) else {
                c.problem = Some(format!("{image} isn't a layered video the plugin reads"));
                return c;
            };
            // (and its set-up, kept while it shows: the picture table, the layers and their keys)
            let num = |i: usize, n: usize| bytes.get(i..i + n).map_or(0u64, |b| b.iter().rev().fold(0u64, |v, &x| v << 8 | x as u64));
            let (np, nl, nk) = (num(24, 2), num(26, 2), num(28, 4));
            let meta = round4k(np * 24 + nl * 10 + nk * 16 + 64);
            // (and, while they unpack, the plugin's working memory)
            c.own = round4k(sizes.iter().map(|&(w, h)| w as u64 * h as u64 + 1024 + crate::vtl::PICTURE_OBJECT).sum::<u64>() + OWN_SLACK) + meta + crate::vtl::UNPACK_BYTES;
            c.block = sizes.iter().map(|&(w, h)| w as u64 * h as u64 + 1024 + crate::vtl::PICTURE_OBJECT).max();
        }
        "png" if stream => {
            let Some((w, h, ..)) = png_header(&bytes) else {
                c.problem = Some(format!("{image} isn't a PNG"));
                return c;
            };
            let unpacked = 1024 + w * h;
            let rowb = 2 * ((w + 16) & !15);
            c.own = video_cost(w, h, ((unpacked * 3 / 4 + 4096 + 15) & !15) + rowb + VID_ZMEM);
        }
        "dds" | "gxt" => {
            if size > FILE_MAX {
                c.problem = Some(format!("{image} is over 1 MB"));
                return c;
            }
            let need = if ext(image) == "gxt" { Some(size) } else { dds_need(&bytes) };
            let Some(need) = need else {
                c.problem = Some(format!("{image} can't be read"));
                return c;
            };
            c.own = own_block(need, frames.min(FX_FRAMES) as u64);
        }
        _ => {
            let Some((w, h, depth, kind)) = png_header(&bytes) else {
                c.problem = Some(format!("{image} isn't a PNG"));
                return c;
            };
            let big = frames > 1 || w * h > 96 * 96;
            if big {
                // 8-bit indexed: one byte a pixel (+ its palette) in memory of its own
                if depth != 8 || kind != 3 {
                    c.problem = Some(format!("{image} must be an 8-bit indexed PNG"));
                    return c;
                }
                if size > FILE_MAX || w > 1024 || h > 1024 {
                    c.problem = Some(format!("{image} is too big (1 MB file, 1024x1024 at most)"));
                    return c;
                }
                let n = frames.min(FX_FRAMES) as u64;
                c.own = if w % 16 == 0 {
                    // decoded in the background: one picture with a palette per frame
                    round4k((w * h + 4096) * n + OWN_SLACK)
                } else {
                    own_block(w * h + 1024, n)
                };
                // (each frame is its own file: a missing one ends the animation early)
                if frames > 1 && file(&frame_name(image, frames - 1)).is_none() {
                    c.problem = Some(format!("frame {} ({}) is missing", frames - 1, frame_name(image, frames - 1)));
                }
            } else {
                if size > PNG_MAX {
                    c.problem = Some(format!("{image} is over 64 KB"));
                    return c;
                }
                c.pool = w * h * 4 + 16;
            }
        }
    }
    c
}

/// What page `page`'s effects take together (a picture used by more than one effect is loaded
/// once; `hidden` ids are left out).
pub fn page_use(p: &PluginData, page: u32, file: &dyn Fn(&str) -> Option<PathBuf>) -> PageUse {
    let mut out = PageUse::default();
    let mut seen: Vec<String> = Vec::new();
    for id in effects::page_effects(p, page) {
        let Some(node) = effects::effect(p, id) else { continue };
        let cost = effect_cost(node, file);
        // (a plain picture another effect already loaded is shared)
        let shared_key = match attr(node, "image") {
            Some(img) if effects::child_element(node, "WaveRender").is_none() && attr(node, "stream") != Some("1") && attr(node, "frames").is_none() => {
                Some(img.to_string())
            }
            _ => None,
        };
        let shared = shared_key.as_ref().is_some_and(|k| seen.contains(k));
        if let Some(k) = shared_key {
            seen.push(k);
        }
        if !shared {
            out.own += cost.own;
            out.pool += cost.pool;
        }
        out.effects.push((id, cost));
    }
    out
}

/// Whether pages `a` and `b` fit in memory together (a swipe between them loads the new page
/// before the old one is freed; if not, the swipe hitches and the pictures show late).
pub fn swipe_fits(a: &PageUse, b: &PageUse) -> bool {
    a.own + b.own <= OWN_BUDGET && a.pool + b.pool <= POOL_BUDGET
}

/// The effects of `page` that get their memory, in load order: those that don't fit wait (on
/// the Vita they retry until memory is freed, so with the page alone they never show).
pub fn fits(page: &PageUse) -> Vec<i32> {
    let (mut own, mut pool) = (0u64, 0u64);
    let mut out = Vec::new();
    for (id, c) in &page.effects {
        if c.problem.is_some() {
            continue;
        }
        if own + c.own <= OWN_BUDGET && pool + c.pool <= POOL_BUDGET {
            own += c.own;
            pool += c.pool;
            out.push(*id);
        }
    }
    out
}

/// A byte count for people: "512 B", "26 KB", "1.2 MB".
pub fn human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", (bytes + 512) / 1024)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_names_count_up() {
        assert_eq!(frame_name("pulse_00.png", 7), "pulse_07.png");
        assert_eq!(frame_name("f9.png", 3), "f12.png");
        assert_eq!(frame_name("solo.png", 3), "solo.png");
    }

    #[test]
    fn a_full_size_wave_render_fits() {
        let node = effects::blank_wave_render();
        let c = effect_cost(&node, &|_| None);
        assert!(c.own > 0 && c.own < OWN_BUDGET, "{c:?}");
        assert_eq!(c.pool, 0);
    }

    fn page(costs: &[(i32, u64, u64)]) -> PageUse {
        let mut p = PageUse::default();
        for &(id, own, pool) in costs {
            p.own += own;
            p.pool += pool;
            p.effects.push((id, Cost { own, pool, problem: None, block: None }));
        }
        p
    }

    #[test]
    fn what_doesnt_fit_waits() {
        // three 700 KB pictures: the third doesn't fit, a small one after it still does
        let p = page(&[(1, 700 << 10, 0), (2, 700 << 10, 0), (3, 700 << 10, 0), (4, 100 << 10, 0)]);
        assert!(p.over());
        assert_eq!(fits(&p), vec![1, 2, 4]);
        // the small-picture pool has its own limit
        let p = page(&[(1, 0, 20 << 10), (2, 0, 20 << 10)]);
        assert_eq!(fits(&p), vec![1]);
    }

    #[test]
    fn swipes_between_big_pages_wait() {
        let a = page(&[(1, 870 << 10, 0)]);
        let b = page(&[(2, 1044 << 10, 0)]);
        // (the 0.11d hardware case: 870 KB + 1044 KB didn't fit, every swipe hitched)
        assert!(!swipe_fits(&a, &b));
        assert!(swipe_fits(&a, &page(&[(3, 400 << 10, 0)])));
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(human(100), "100 B");
        assert_eq!(human(26 * 1024), "26 KB");
        assert_eq!(human(1792 * 1024), "1.75 MB");
    }
}
