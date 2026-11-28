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

/// Rendered previews: (home screen, lock screen) PNGs at 960x544.
pub struct Rendered {
    pub home: PathBuf,
    pub lock: PathBuf,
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

/// Render the simulator for the previews, then call `done` (UI thread).
/// `page1_wave` is home page 1's wave type (the editor's simulator may be
/// showing another page). It plays no sound or music: this copy of the
/// simulator isn't connected to any player.
pub fn render(app: &AppWindow, page1_wave: i32, done: impl FnOnce(Result<Rendered, String>) + 'static) {
    let snap = match SimSnapshot::new() {
        Ok(s) => s,
        Err(e) => return done(Err(fail(&e))),
    };
    copy_sim(&app.global::<Creator>(), &snap.global::<Creator>());
    snap.set_wave(crate::wave::frame(page1_wave, page1_wave, 1.0, 0.0));
    // Shown off screen (the renderer only has its graphics device once the
    // window has drawn), captured a moment later, then closed.
    snap.window().set_position(slint::PhysicalPosition::new(-32000, -32000));
    if let Err(e) = snap.show() {
        return done(Err(fail(&e)));
    }
    let mut done = Some(done);
    let tries = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let timer = std::rc::Rc::new(slint::Timer::default());
    let t2 = timer.clone();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(60), move || {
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
                let _ = snap.hide();
                if let Some(d) = done.take() {
                    d(Err(fail(&e)));
                }
                return;
            }
        };
        t2.stop();
        let result = (|| {
            snap.set_lock(true);
            let lock = snap.window().take_snapshot().map_err(|e| fail(&e))?;
            let dir = std::env::temp_dir().join(format!("vta_previews_{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            let out = Rendered { home: dir.join("home.png"), lock: dir.join("lock.png") };
            save_png(&home, &out.home)?;
            save_png(&lock, &out.lock)?;
            Ok(out)
        })();
        let _ = snap.hide();
        if let Some(d) = done.take() {
            d(result);
        }
    });
}

// ---- which preview files are the user's own

fn registry() -> Option<PathBuf> {
    crate::DATA_DIRS.with(|d| d.borrow().as_ref().map(|d| d.app_support.join("custom_previews.txt")))
}

fn fingerprint(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    Some(format!("{h:016x}-{}", bytes.len()))
}

fn load() -> BTreeSet<String> {
    registry().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.lines().map(str::to_string).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}

/// Whether a theme's preview file is one the user set themselves (else it was
/// made from the simulator, or came with an imported theme: both get remade).
pub fn is_custom(path: &Path) -> bool {
    fingerprint(path).is_some_and(|f| load().contains(&f))
}

/// After a save: remember the user's own previews in `dest`, forget the others.
pub fn record(dest: &Path, custom: &BTreeSet<String>) {
    let Some(reg) = registry() else { return };
    let mut set = load();
    for id in PREVIEW_IDS {
        if let Some(f) = fingerprint(&dest.join(id)) {
            if custom.contains(id) {
                set.insert(f);
            } else {
                set.remove(&f);
            }
        }
    }
    let _ = std::fs::write(reg, set.into_iter().collect::<Vec<_>>().join("\n"));
}
