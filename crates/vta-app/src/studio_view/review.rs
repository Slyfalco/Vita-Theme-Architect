//! Looking a taken-apart clip over before its layers are added: the clip and the layers side by
//! side, step by step, and fixes by hand where the taking apart got a part wrong (another of its
//! looks, a nudge, hidden where it shouldn't show). The fixes only change the layers' keys, so the
//! file stays the same size and the plugin plays it as any other.

use std::cell::RefCell;
use std::path::PathBuf;

use super::*;
use vta_core::video_import as vi;
use vta_core::vtl::{self, Layer, Layered};

/// The size the two pictures are shown at.
const SHOW: (u32, u32) = (480, 272);
/// The size of a look in the strip.
const LOOK: u32 = 64;

struct Review {
    v: Layered,
    out: PathBuf,
    /// The clip at each step (small); empty while they're still being read.
    frames: Vec<Option<image::RgbaImage>>,
    undo: Vec<Vec<Layer>>,
    sel: Option<usize>,
    /// The picked part's looks, as in the strip.
    looks: Vec<u16>,
}

thread_local! {
    static REVIEW: RefCell<Option<Review>> = const { RefCell::new(None) };
}

fn to_image(img: &image::RgbaImage) -> Image {
    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

/// Opens it over the take-apart window: the layers read back, the clip's frames read for each
/// step in the background.
fn start(app: &AppWindow) {
    let Some((path, from, out)) = video::taken() else { return };
    let Some(v) = vtl::read(&out) else {
        crate::show_toast(app, "The layers couldn't be read back to look them over.", true);
        return;
    };
    let s = app.global::<Studio>();
    s.set_review_loading(true);
    s.set_review_progress(0.0);
    s.set_review_count(v.count as i32);
    s.set_review_step(0);
    s.set_review_mark(-1);
    s.set_review_sel(-1);
    s.set_review_fixes(0);
    s.set_review_undo_ok(false);
    s.set_review_open(true);
    let (count, fps) = (v.count as usize, v.fps);
    let mine = out.clone();
    // (the steps the take-apart read: shown straight away, the clip isn't read again)
    let seen = video::seen();
    if seen.len() == count {
        let frames = seen.into_iter().map(Some).collect();
        REVIEW.with(|r| *r.borrow_mut() = Some(Review { v, out, frames, undo: Vec::new(), sel: None, looks: Vec::new() }));
        s.set_review_loading(false);
        show(app, 0);
        return;
    }
    REVIEW.with(|r| *r.borrow_mut() = Some(Review { v, out, frames: Vec::new(), undo: Vec::new(), sel: None, looks: Vec::new() }));
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let mut frames: Vec<Option<image::RgbaImage>> = vec![None; count];
        let mut next = 0usize;
        let mut shown = 0usize;
        let _ = vi::frames(&path, &mut |t, img| {
            // (step i is the clip at from + i / fps, as the layers were made)
            while next < count && t + 1e-3 >= from + next as f32 / fps {
                frames[next] = Some(vi::cover(img, SHOW.0, SHOW.1));
                next += 1;
            }
            if next >= shown + 8 {
                shown = next;
                let p = next as f32 / count as f32;
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        app.global::<Studio>().set_review_progress(p);
                    }
                });
            }
            next < count
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            let ours = REVIEW.with(|r| {
                let mut r = r.borrow_mut();
                match r.as_mut() {
                    Some(r) if r.out == mine => {
                        r.frames = frames;
                        true
                    }
                    _ => false,
                }
            });
            if ours {
                app.global::<Studio>().set_review_loading(false);
                show(&app, 0);
            }
        });
    });
}

/// Step `step` shown: the clip's frame, the layers as the Vita draws them, the picked part.
fn show(app: &AppWindow, step: i32) {
    let s = app.global::<Studio>();
    REVIEW.with(|r| {
        let r = r.borrow();
        let Some(r) = r.as_ref() else { return };
        let step = step.clamp(0, r.v.count as i32 - 1);
        s.set_review_step(step);
        if let Some(Some(f)) = r.frames.get(step as usize) {
            s.set_review_orig(to_image(f));
        }
        // (where no layer shows the Vita shows black behind)
        let drawn = r.v.draw(step as f32);
        let mut made = image::RgbaImage::from_pixel(r.v.w, r.v.h, image::Rgba([0, 0, 0, 255]));
        image::imageops::overlay(&mut made, &drawn, 0, 0);
        let made = image::imageops::resize(&made, SHOW.0, SHOW.1, image::imageops::FilterType::Triangle);
        s.set_review_made(to_image(&made));
        let (vw, vh) = (r.v.w as f32, r.v.h as f32);
        match r.sel.and_then(|l| r.v.layers[l].at(step as f32)) {
            Some((pic, cx, cy, w, h)) => {
                s.set_review_bx((cx - w * 0.5) / vw);
                s.set_review_by((cy - h * 0.5) / vh);
                s.set_review_bw(w / vw);
                s.set_review_bh(h / vh);
                s.set_review_look(r.looks.iter().position(|&p| p == pic).map_or(-1, |i| i as i32));
            }
            None => {
                s.set_review_bw(0.0);
                s.set_review_bh(0.0);
                s.set_review_look(-1);
            }
        }
        s.set_review_sel(r.sel.map_or(-1, |l| l as i32));
        s.set_review_undo_ok(!r.undo.is_empty());
        s.set_review_fixes(r.undo.len() as i32);
    });
}

/// The part under (x, y) (fractions of the frame) picked, and its looks put in the strip.
fn pick(app: &AppWindow, x: f32, y: f32) {
    let step = app.global::<Studio>().get_review_step();
    let looks = REVIEW.with(|r| {
        let mut r = r.borrow_mut();
        let r = r.as_mut()?;
        r.sel = r.v.layer_at(step as u32, x * r.v.w as f32, y * r.v.h as f32);
        r.looks = r.sel.map(|l| r.v.looks_of(l)).unwrap_or_default();
        Some(
            r.looks
                .iter()
                .map(|&p| {
                    let pic = &r.v.pictures[p as usize];
                    let k = LOOK as f32 / pic.width().max(pic.height()) as f32;
                    let (w, h) = (((pic.width() as f32 * k) as u32).max(1), ((pic.height() as f32 * k) as u32).max(1));
                    to_image(&image::imageops::resize(pic, w, h, image::imageops::FilterType::Triangle))
                })
                .collect::<Vec<_>>(),
        )
    });
    if let Some(looks) = looks {
        app.global::<Studio>().set_review_looks(slint::ModelRc::new(slint::VecModel::from(looks)));
    }
    show(app, step);
}

/// A fix to the picked part, kept for undo.
fn fix(app: &AppWindow, f: impl FnOnce(&mut Layered, usize, u32)) {
    let step = app.global::<Studio>().get_review_step();
    REVIEW.with(|r| {
        let mut r = r.borrow_mut();
        let Some(r) = r.as_mut() else { return };
        let Some(l) = r.sel else { return };
        r.undo.push(r.v.layers.clone());
        f(&mut r.v, l, step as u32);
    });
    show(app, step);
}

fn close(app: &AppWindow, keep: bool) {
    let s = app.global::<Studio>();
    let r = REVIEW.with(|r| r.borrow_mut().take());
    s.set_review_open(false);
    s.set_review_looks(slint::ModelRc::default());
    let Some(r) = r else { return };
    if keep && !r.undo.is_empty() {
        match vtl::write(&r.out, &r.v) {
            Ok(()) => {
                let thumb = vi::cover(&r.v.draw(0.0), 320, 184);
                s.set_video_thumb(to_image(&thumb));
                let n = r.undo.len();
                s.set_video_status(format!("{n} fix{} made by hand. Add the layers to put them on the page.", if n == 1 { "" } else { "es" }).into());
            }
            Err(e) => crate::show_toast(app, &format!("The fixes couldn't be saved: {e}"), true),
        }
    }
}

pub(super) fn wire(app: &AppWindow) {
    let s = app.global::<Studio>();
    let a = app.as_weak();
    s.on_review_start(move || {
        if let Some(app) = a.upgrade() {
            start(&app);
        }
    });
    let a = app.as_weak();
    s.on_review_show(move |step| {
        if let Some(app) = a.upgrade() {
            show(&app, step);
        }
    });
    let a = app.as_weak();
    s.on_review_pick(move |x, y| {
        if let Some(app) = a.upgrade() {
            pick(&app, x, y);
        }
    });
    let a = app.as_weak();
    s.on_review_hide(move |only_here| {
        if let Some(app) = a.upgrade() {
            let s = app.global::<Studio>();
            let (step, mark) = (s.get_review_step(), s.get_review_mark());
            s.set_review_mark(-1);
            let (a, b) = if only_here || mark < 0 { (step, step) } else { (mark.min(step), mark.max(step)) };
            fix(&app, |v, l, _| v.hide_steps(l, a as u32, b as u32));
        }
    });
    let a = app.as_weak();
    s.on_review_set_look(move |i| {
        if let Some(app) = a.upgrade() {
            let Some(pic) = REVIEW.with(|r| r.borrow().as_ref().and_then(|r| r.looks.get(i as usize).copied())) else { return };
            fix(&app, |v, l, step| v.set_look(l, step, pic));
        }
    });
    let a = app.as_weak();
    s.on_review_nudge(move |dx, dy| {
        if let Some(app) = a.upgrade() {
            fix(&app, |v, l, step| v.nudge(l, step, dx, dy));
        }
    });
    let a = app.as_weak();
    s.on_review_undo(move || {
        if let Some(app) = a.upgrade() {
            REVIEW.with(|r| {
                if let Some(r) = r.borrow_mut().as_mut() {
                    if let Some(layers) = r.undo.pop() {
                        r.v.layers = layers;
                    }
                }
            });
            let step = app.global::<Studio>().get_review_step();
            show(&app, step);
        }
    });
    let a = app.as_weak();
    s.on_review_close(move |keep| {
        if let Some(app) = a.upgrade() {
            close(&app, keep);
        }
    });
}
