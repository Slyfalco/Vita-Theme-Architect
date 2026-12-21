//! The theme's preview images, made from the Vita simulator when the theme is
//! saved, so nobody needs a console to screenshot them: the home screen (page
//! 1, nothing open) becomes the LiveArea preview and the thumbnail, the lock
//! screen the lock-screen preview.
//!
//! A preview the user picked themselves is kept instead. The app remembers which
//! preview files in a theme are the user's own in its data folder (by content
//! fingerprint), so theme folders and theme.xml stay exactly as before.

use crate::{AppWindow, Creator, SimSnapshot};
use slint::ComponentHandle;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The preview slots made from the simulator (each one unless the user set their own).
pub const PREVIEW_IDS: [&str; 3] = ["preview_livearea.png", "preview_lockscreen.png", "preview_thumbnail.png"];

pub fn is_preview(id: &str) -> bool {
    PREVIEW_IDS.contains(&id)
}

/// Rendered previews: (home screen, lock screen) PNGs at 960x544, in the stock look, and for a
/// theme that uses the plugin, in the plugin's look too (with the page alone, no icons, for its
/// thumbnail).
pub struct Rendered {
    pub home: PathBuf,
    pub lock: PathBuf,
    pub plugin: Option<PluginRendered>,
}

pub struct PluginRendered {
    pub home: PathBuf,
    pub lock: PathBuf,
    pub page: PathBuf,
}

/// Copy the editor simulator's theme state into the snapshot's own globals.
fn copy_sim(from: &Creator, to: &Creator) {
    to.set_sim_pages(from.get_sim_pages());
    to.set_sim_font_colors(from.get_sim_font_colors());
    to.set_sim_bubbles(from.get_sim_bubbles());
    to.set_sim_lockpaper(from.get_sim_lockpaper());
    to.set_sim_has_lockpaper(from.get_sim_has_lockpaper());
    to.set_sim_lock_tint(from.get_sim_lock_tint());
    to.set_sim_clock(from.get_sim_clock());
    to.set_sim_ampm(from.get_sim_ampm());
    to.set_sim_date(from.get_sim_date());
    to.set_sim_bar_color(from.get_sim_bar_color());
    to.set_sim_indicator_color(from.get_sim_indicator_color());
    to.set_sim_date_color(from.get_sim_date_color());
    to.set_sim_notify_border(from.get_sim_notify_border());
    to.set_sim_notify_bg(from.get_sim_notify_bg());
    to.set_sim_notify_font(from.get_sim_notify_font());
    to.set_sim_friend_icon(from.get_sim_friend_icon());
    to.set_sim_notice(from.get_sim_notice());
    to.set_sim_new_notice(from.get_sim_new_notice());
    to.set_sim_notice_font(from.get_sim_notice_font());
    to.set_sim_notice_glow(from.get_sim_notice_glow());
    to.set_sim_dot_current(from.get_sim_dot_current());
    to.set_sim_dot_other(from.get_sim_dot_other());
    to.set_sim_custom_dots(from.get_sim_custom_dots());
}

fn save_png(buf: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, path: &Path) -> Result<(), String> {
    let (w, h) = (buf.width(), buf.height());
    let rgba = image::RgbaImage::from_raw(w, h, buf.as_bytes().to_vec()).ok_or("The simulator image was not valid.")?;
    // The window renders at the screen's scale; the Vita's own size is 960x544.
    let img = image::DynamicImage::ImageRgba8(rgba).resize_exact(960, 544, image::imageops::FilterType::Lanczos3).to_rgb8();
    img.save(path).map_err(|e| format!("Could not save a preview image: {e}"))
}

fn fail(e: &dyn std::fmt::Display) -> String {
    format!("Could not make the preview images from the simulator: {e}")
}

/// Shows one look in the snapshot: its pages and bubbles, and with the plugin its effects and
/// wave (the effects as drawn now).
fn show_look(snap: &SimSnapshot, look: &crate::creator_view::PreviewLook, fx: &mut crate::fx_render::FxStage, page1_wave: i32) {
    snap.global::<Creator>().set_sim_pages(look.pages.clone());
    snap.global::<Creator>().set_sim_bubbles(look.bubbles.clone());
    snap.set_depth_style(look.depth.0);
    snap.set_depth_strength(look.depth.1);
    match &look.plugin {
        None => {
            snap.set_plugin(false);
            snap.set_fx_on(false);
            snap.set_wave(crate::wave::frame_values(crate::wave::Sim::Snapshot, crate::wave::stock(page1_wave), 0.0));
        }
        Some((_, values)) => {
            snap.set_plugin(true);
            let f = fx.render(1.0);
            snap.set_fx_behind_picture(f.behind_picture);
            snap.set_fx_behind_icons(f.behind_icons);
            snap.set_fx_front(f.front);
            snap.set_fx_on(!fx.is_empty());
            // (a drawn wave, or hideWave, takes the stock wave's place)
            let wave = if fx.hides_wave() { slint::Image::default() } else { crate::wave::frame_values(crate::wave::Sim::Snapshot, *values, 0.0) };
            snap.set_wave(wave);
        }
    }
}

/// Render the simulator for the previews, then call `done` (UI thread): the stock look always
/// (whatever the editor's simulator shows), and the plugin's look too when the theme uses it.
/// `page1_wave` is home page 1's wave type (the editor's simulator may be showing another page).
/// It plays no sound or music: this copy of the simulator isn't connected to any player.
pub fn render(app: &AppWindow, page1_wave: i32, done: impl FnOnce(Result<Rendered, String>) + 'static) {
    let snap = match SimSnapshot::new() {
        Ok(s) => s,
        Err(e) => return done(Err(fail(&e))),
    };
    let creator = app.global::<Creator>();
    copy_sim(&creator, &snap.global::<Creator>());
    crate::home3d::install(&snap.global::<Creator>());
    let Some(stock) = crate::creator_view::preview_look(&creator, false) else {
        return done(Err(fail(&"no theme is open")));
    };
    let mut plugin = crate::creator_view::preview_look(&creator, true);
    let mut fx = crate::fx_render::FxStage::default();
    if let Some((effects, _)) = plugin.as_mut().and_then(|p| p.plugin.as_mut()) {
        // (the stage keeps them; the look keeps only the wave)
        fx.set(0, std::mem::take(effects), false, false);
        fx.settle();
    }
    show_look(&snap, &stock, &mut fx, page1_wave);
    // Shown off screen (the renderer only has its graphics device once the
    // window has drawn), captured a moment later, then closed.
    snap.window().set_position(slint::PhysicalPosition::new(-32000, -32000));
    if let Err(e) = snap.show() {
        return done(Err(fail(&e)));
    }
    let dir = temp_dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut done = Some(done);
    let mut stock_shots: Option<(PathBuf, PathBuf)> = None;
    // (the plugin's look: shown a few frames before it's taken, so its icon layout and motion
    // have settled and its effects' pictures have loaded)
    let mut plugin_frames = 0u32;
    let tries = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let timer = std::rc::Rc::new(slint::Timer::default());
    let t2 = timer.clone();
    let finish = move |snap: &SimSnapshot, done: &mut Option<Box<dyn FnOnce(Result<Rendered, String>)>>, r: Result<Rendered, String>| {
        let _ = snap.hide();
        if let Some(d) = done.take() {
            d(r);
        }
    };
    let mut done: Option<Box<dyn FnOnce(Result<Rendered, String>)>> = done.take().map(|d| Box::new(d) as Box<dyn FnOnce(_)>);
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(60), move || {
        // 1. the stock look: the home screen, then the lock screen
        if stock_shots.is_none() {
            snap.set_lock(false);
            let home = match snap.window().take_snapshot() {
                Ok(h) => h,
                // Not drawn yet: try again shortly (give up after ~3 s).
                Err(e) => {
                    tries.set(tries.get() + 1);
                    if tries.get() < 50 {
                        return;
                    }
                    t2.stop();
                    return finish(&snap, &mut done, Err(fail(&e)));
                }
            };
            let shots = (|| {
                snap.set_lock(true);
                let lock = snap.window().take_snapshot().map_err(|e| fail(&e))?;
                snap.set_lock(false);
                let out = (dir.join("home.png"), dir.join("lock.png"));
                save_png(&home, &out.0)?;
                save_png(&lock, &out.1)?;
                Ok(out)
            })();
            match shots {
                Ok(s) => stock_shots = Some(s),
                Err(e) => {
                    t2.stop();
                    return finish(&snap, &mut done, Err(e));
                }
            }
            if plugin.is_none() {
                t2.stop();
                let (home, lock) = stock_shots.take().expect("just taken");
                return finish(&snap, &mut done, Ok(Rendered { home, lock, plugin: None }));
            }
        }
        // 2. the plugin's look
        let Some(look) = &plugin else { return };
        show_look(&snap, look, &mut fx, page1_wave);
        plugin_frames += 1;
        let ready = fx.pictures_ready();
        // (each frame drawn moves the icons on; the pictures get up to ~3 s)
        if snap.window().take_snapshot().is_err() || plugin_frames < 25 || (!ready && plugin_frames < 50) {
            return;
        }
        t2.stop();
        let result = (|| {
            let home = snap.window().take_snapshot().map_err(|e| fail(&e))?;
            snap.set_lock(true);
            let lock = snap.window().take_snapshot().map_err(|e| fail(&e))?;
            snap.set_lock(false);
            snap.set_show_icons(false);
            snap.set_show_bar(false);
            let page = snap.window().take_snapshot().map_err(|e| fail(&e))?;
            snap.set_show_icons(true);
            snap.set_show_bar(true);
            let out = PluginRendered { home: dir.join("plugin_home.png"), lock: dir.join("plugin_lock.png"), page: dir.join("plugin_page.png") };
            save_png(&home, &out.home)?;
            save_png(&lock, &out.lock)?;
            save_png(&page, &out.page)?;
            Ok(out)
        })();
        let (home, lock) = stock_shots.take().expect("taken first");
        let r = result.map(|p| Rendered { home, lock, plugin: Some(p) });
        finish(&snap, &mut done, r);
    });
}

/// Where this run keeps the rendered previews and thumbnail until a build uses them.
pub fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("vta_previews_{}", std::process::id()))
}

// ---- the thumbnail

/// Icons shown on the automatic thumbnail, in order (the theme's own where set).
pub const THUMB_ICONS: [&str; 6] = ["icon_photos.png", "icon_trophy.png", "icon_near.png", "icon_calendar.png", "icon_music.png", "icon_friend.png"];

/// The automatic package thumbnail, in the style many themes use: home page 1's
/// wallpaper with six of the theme's icons as round bubbles in two rows on the
/// left. Drawn at twice 226x128; the build scales and converts it.
pub fn thumbnail(wallpaper: Option<&Path>, icons: &[image::DynamicImage]) -> Result<PathBuf, String> {
    thumbnail_named(wallpaper, icons, "thumb.png")
}

/// The same, saved as `name` (the plugin's look has its own).
pub fn thumbnail_named(wallpaper: Option<&Path>, icons: &[image::DynamicImage], name: &str) -> Result<PathBuf, String> {
    use image::{imageops, Rgba, RgbaImage};
    let (w, h) = (452u32, 256u32);
    let mut canvas = match wallpaper.and_then(|p| image::open(p).ok()) {
        Some(img) => img.resize_to_fill(w, h, imageops::FilterType::Lanczos3).to_rgba8(),
        None => RgbaImage::from_fn(w, h, |_, y| {
            let k = y as f32 / h as f32;
            Rgba([(20.0 + 30.0 * k) as u8, (40.0 + 60.0 * k) as u8, (120.0 + 80.0 * k) as u8, 255])
        }),
    };
    let d = 66u32;
    let r = d as f32 / 2.0;
    for (i, icon) in icons.iter().take(6).enumerate() {
        let (cx, cy) = (62 + (i as u32 % 3) * 76, 86 + (i as u32 / 3) * 80);
        let (x0, y0) = (cx - d / 2, cy - d / 2);
        let icon = icon.resize_to_fill(d, d, imageops::FilterType::Lanczos3).to_rgba8();
        for yy in 0..d + 8 {
            for xx in 0..d + 8 {
                let (px, py) = (x0 + xx, y0 + yy);
                if px >= w || py >= h {
                    continue;
                }
                let (fx, fy) = (xx as f32 + 0.5 - r, yy as f32 + 0.5 - r);
                // Soft shadow, down and to the right.
                let sd = ((fx - 3.0).powi(2) + (fy - 4.0).powi(2)).sqrt();
                let shadow = ((r + 3.0 - sd) / 5.0).clamp(0.0, 1.0) * 0.5;
                let dist = (fx * fx + fy * fy).sqrt();
                let inside = (r - dist + 0.5).clamp(0.0, 1.0);
                let rim = (1.0 - ((dist - (r - 1.5)).abs() / 1.5)).clamp(0.0, 1.0) * inside;
                let base = *canvas.get_pixel(px, py);
                let mut out = [base[0] as f32, base[1] as f32, base[2] as f32];
                for c in 0..3 {
                    out[c] *= 1.0 - shadow * (1.0 - inside);
                }
                if inside > 0.0 && xx < d && yy < d {
                    let p = icon.get_pixel(xx, yy);
                    let a = p[3] as f32 / 255.0;
                    for c in 0..3 {
                        let ic = p[c] as f32 * a + 236.0 * (1.0 - a);
                        out[c] = out[c] * (1.0 - inside) + ic * inside;
                        out[c] = out[c] * (1.0 - rim * 0.6) + 20.0 * rim * 0.6;
                    }
                }
                canvas.put_pixel(px, py, Rgba([out[0] as u8, out[1] as u8, out[2] as u8, 255]));
            }
        }
    }
    let dir = temp_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(name);
    image::DynamicImage::ImageRgba8(canvas).to_rgb8().save(&path).map_err(|e| format!("Could not save the thumbnail: {e}"))?;
    Ok(path)
}

// ---- which preview files are the user's own

/// The lists of preview files (by content): the user's own (picked with Browse), and the ones
/// this app made from the simulator.
fn registry(name: &str) -> Option<PathBuf> {
    crate::DATA_DIRS.with(|d| d.borrow().as_ref().map(|d| d.app_support.join(name)))
}
const OWN: &str = "custom_previews.txt";
const MADE: &str = "made_previews.txt";

fn fingerprint(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    Some(format!("{h:016x}-{}", bytes.len()))
}

fn load(name: &str) -> BTreeSet<String> {
    registry(name).and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.lines().map(str::to_string).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}

/// Who made a theme's preview file: `Some(true)` this app (remade on save), `Some(false)` the user
/// picked it, `None` not known (it came with the theme: made by hand, with another tool or by
/// another install of this app). Unknown ones are kept as the user's own unless they say otherwise.
pub fn made_by_app(path: &Path) -> Option<bool> {
    let f = fingerprint(path)?;
    if load(OWN).contains(&f) {
        Some(false)
    } else if load(MADE).contains(&f) {
        Some(true)
    } else {
        None
    }
}

/// After a save: remember which previews in `dest` are the user's own and which were made.
pub fn record(dest: &Path, custom: &BTreeSet<String>) {
    let (Some(own_reg), Some(made_reg)) = (registry(OWN), registry(MADE)) else { return };
    let (mut own, mut made) = (load(OWN), load(MADE));
    for id in PREVIEW_IDS {
        if let Some(f) = fingerprint(&dest.join(id)) {
            if custom.contains(id) {
                own.insert(f.clone());
                made.remove(&f);
            } else {
                made.insert(f.clone());
                own.remove(&f);
            }
        }
    }
    let _ = std::fs::write(own_reg, own.into_iter().collect::<Vec<_>>().join("\n"));
    let _ = std::fs::write(made_reg, made.into_iter().collect::<Vec<_>>().join("\n"));
}
