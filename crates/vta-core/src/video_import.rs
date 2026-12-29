//! Video clips for the plugin: read a clip (MP4 / MOV with H.264, animated GIF, APNG, animated
//! WebP), turn it into a `.vtv` the Vita streams, or take it apart into layers (a still
//! background, its pan, and the parts that move with their paths) so it can be rebuilt light
//! and sharp from pictures.

use std::io::BufReader;
use std::path::Path;

use image::{AnimationDecoder, RgbaImage};

use crate::vtv;

// ------------------------------------------------------------------ the H.264 decoder

/// MP4s are decoded with Cisco's OpenH264, downloaded from Cisco the first time it's needed
/// (Cisco pays the H.264 patent fees for the copies it hands out; a copy built into the app
/// wouldn't be covered). Before it's loaded its SHA-256 is checked against Cisco's published one.
pub const H264_NOTICE: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";
const H264_VERSION: &str = "2.6.0";

static CODEC_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Where the downloaded decoder is kept (set once by the app: its shared data folder).
pub fn set_codec_dir(dir: std::path::PathBuf) {
    let _ = CODEC_DIR.set(dir);
}

/// Cisco's file for this computer, as Cisco names it.
fn h264_file() -> Option<String> {
    let v = H264_VERSION;
    let name = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => format!("openh264-{v}-win64.dll"),
        ("windows", "x86") => format!("openh264-{v}-win32.dll"),
        ("windows", "aarch64") => format!("openh264-{v}-win-arm64.dll"),
        ("macos", "x86_64") => format!("libopenh264-{v}-mac-x64.dylib"),
        ("macos", "aarch64") => format!("libopenh264-{v}-mac-arm64.dylib"),
        ("linux", "x86_64") => format!("libopenh264-{v}-linux64.8.so"),
        ("linux", "x86") => format!("libopenh264-{v}-linux32.8.so"),
        ("linux", "aarch64") => format!("libopenh264-{v}-linux-arm64.8.so"),
        ("linux", "arm") => format!("libopenh264-{v}-linux-arm.8.so"),
        _ => return None,
    };
    Some(name)
}

fn h264_path() -> Option<std::path::PathBuf> {
    Some(CODEC_DIR.get()?.join(h264_file()?))
}

/// The decoder is here (MP4s can be read).
pub fn h264_ready() -> bool {
    h264_path().is_some_and(|p| p.is_file())
}

/// Cisco offers a decoder for this computer.
pub fn h264_available() -> bool {
    h264_file().is_some() && CODEC_DIR.get().is_some()
}

fn h264_api() -> Result<openh264::OpenH264API, String> {
    let path = h264_path().filter(|p| p.is_file()).ok_or("MP4 clips need Cisco's free H.264 decoder, which isn't downloaded yet.")?;
    // (checks the file is one of Cisco's own before loading it)
    openh264::OpenH264API::from_blob_path(&path).map_err(|e| format!("Cisco's H.264 decoder couldn't be loaded ({e})."))
}

/// Downloads Cisco's decoder for this computer (about 0.5 MB). `progress(done, total)`.
pub fn download_h264(progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    use std::io::Read;
    let (Some(file), Some(path)) = (h264_file(), h264_path()) else { return Err("Cisco has no H.264 decoder for this computer.".into()) };
    let url = format!("https://ciscobinary.openh264.org/{file}.bz2");
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(120))).build().into();
    let mut resp = agent.get(&url).header("User-Agent", "VitaThemeArchitect").call().map_err(|e| format!("Couldn't download the decoder: {e}"))?;
    let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut reader = resp.body_mut().with_config().limit(16 << 20).reader();
    let mut packed = Vec::new();
    let mut buf = vec![0u8; 1 << 15];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Couldn't download the decoder: {e}"))?;
        if n == 0 {
            break;
        }
        packed.extend_from_slice(&buf[..n]);
        progress(packed.len() as u64, total);
    }
    let mut lib = Vec::new();
    bzip2::read::BzDecoder::new(packed.as_slice()).take(64 << 20).read_to_end(&mut lib).map_err(|e| format!("The download was damaged ({e})."))?;
    let dir = path.parent().ok_or("No folder for the decoder.")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = path.with_extension("part");
    std::fs::write(&part, &lib).map_err(|e| e.to_string())?;
    // (only Cisco's own file is kept: the same check as before loading it)
    if let Err(e) = openh264::OpenH264API::from_blob_path(&part) {
        let _ = std::fs::remove_file(&part);
        return Err(format!("The downloaded decoder isn't Cisco's own ({e}), so it wasn't kept."));
    }
    std::fs::rename(&part, &path).map_err(|e| e.to_string())
}

/// What a clip is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipInfo {
    pub w: u32,
    pub h: u32,
    pub fps: f32,
    pub frames: u32,
    pub seconds: f32,
}

/// The file types read.
pub const EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "gif", "png", "apng", "webp"];

fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn is_mp4(path: &Path) -> bool {
    matches!(ext(path).as_str(), "mp4" | "m4v" | "mov")
}

/// Calls `f(time, frame)` for every frame of the clip in order (straight RGBA) until it returns
/// false.
pub fn frames(path: &Path, f: &mut dyn FnMut(f32, &RgbaImage) -> bool) -> Result<(), String> {
    if is_mp4(path) {
        return mp4_frames(path, f);
    }
    if ext(path) == "vtv" || ext(path) == "vtl" {
        // (a video made for the plugin: its timing is edited on its own frames; a layered one's
        // are drawn from its layers)
        let mut r = vtv::Reader::open(path).ok_or("Not a video the plugin plays.")?;
        let (w, h, fps) = (r.info.w, r.info.h, r.info.fps);
        for i in 0..r.info.count {
            let px = r.frame(i).ok_or("A frame of the video can't be read.")?;
            let img = RgbaImage::from_raw(w, h, px).ok_or("A frame of the video can't be read.")?;
            if !f(i as f32 / fps, &img) {
                break;
            }
        }
        return Ok(());
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let r = BufReader::new(file);
    let list: Box<dyn Iterator<Item = image::ImageResult<image::Frame>>> = match ext(path).as_str() {
        "gif" => Box::new(image::codecs::gif::GifDecoder::new(r).map_err(|e| e.to_string())?.into_frames()),
        "webp" => {
            let d = image::codecs::webp::WebPDecoder::new(r).map_err(|e| e.to_string())?;
            if !d.has_animation() {
                return Err("That WebP picture doesn't move.".into());
            }
            Box::new(d.into_frames())
        }
        "png" | "apng" => {
            let d = image::codecs::png::PngDecoder::new(r).map_err(|e| e.to_string())?;
            if !d.is_apng().unwrap_or(false) {
                return Err("That PNG picture doesn't move.".into());
            }
            Box::new(d.apng().map_err(|e| e.to_string())?.into_frames())
        }
        _ => return Err("That kind of file can't be read: use an MP4, MOV, GIF, APNG or WebP clip.".into()),
    };
    let mut t = 0.0f32;
    for fr in list {
        let fr = fr.map_err(|e| e.to_string())?;
        let (n, d) = fr.delay().numer_denom_ms();
        // (browsers show a 0 or 10 ms delay as 100 ms)
        let ms = if d == 0 { 100.0 } else { n as f32 / d as f32 };
        let ms = if ms <= 10.0 { 100.0 } else { ms };
        if !f(t, fr.buffer()) {
            return Ok(());
        }
        t += ms / 1000.0;
    }
    Ok(())
}

/// MP4 / MOV: its H.264 track decoded (Cisco's OpenH264), frames in the order they're shown.
fn mp4_frames(path: &Path, f: &mut dyn FnMut(f32, &RgbaImage) -> bool) -> Result<(), String> {
    use openh264::formats::YUVSource;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let mut mp4 = mp4::Mp4Reader::read_header(BufReader::new(file), size).map_err(|e| format!("Not a video that can be read ({e})."))?;
    let (id, count, fps, avcc) = {
        let (_, t) = mp4
            .tracks()
            .iter()
            .find(|(_, t)| t.media_type().ok() == Some(mp4::MediaType::H264))
            .ok_or("The video isn't H.264 (the usual MP4 kind): convert it to an H.264 MP4 or a GIF first.")?;
        let avc = t.trak.mdia.minf.stbl.stsd.avc1.as_ref().ok_or("The video has no H.264 settings.")?;
        let secs = t.duration().as_secs_f32();
        let n = t.sample_count();
        let fps = if secs > 0.0 { n as f32 / secs } else { t.frame_rate() as f32 };
        let c = &avc.avcc;
        let sets: Vec<Vec<u8>> = c.sequence_parameter_sets.iter().chain(c.picture_parameter_sets.iter()).map(|p| p.bytes.clone()).collect();
        (t.track_id(), n, fps.max(1.0), (c.length_size_minus_one as usize + 1, sets))
    };
    // (no flush after each frame: clips with B-frames, as screen and game recordings often have,
    // hold frames back to put them in order, and flushing them early broke the rest of the clip)
    let config = openh264::decoder::DecoderConfig::new().flush_after_decode(openh264::decoder::Flush::NoFlush);
    let mut dec = openh264::decoder::Decoder::with_api_config(h264_api()?, config).map_err(|e| e.to_string())?;
    let mut lost = false;
    let (len_size, sets) = avcc;
    let mut annexb = Vec::new();
    let mut shown = 0u32;
    let mut emit = |yuv: &openh264::decoder::DecodedYUV, shown: &mut u32| -> bool {
        let (w, h) = yuv.dimensions();
        let mut rgba = vec![0u8; w * h * 4];
        yuv.write_rgba8(&mut rgba);
        let Some(img) = RgbaImage::from_raw(w as u32, h as u32, rgba) else { return true };
        let t = *shown as f32 / fps;
        *shown += 1;
        f(t, &img)
    };
    for i in 1..=count {
        let Some(s) = mp4.read_sample(id, i).map_err(|e| e.to_string())? else { continue };
        annexb.clear();
        // (its settings before every key frame: start codes instead of lengths)
        if s.is_sync || i == 1 || lost {
            for p in &sets {
                annexb.extend_from_slice(&[0, 0, 0, 1]);
                annexb.extend_from_slice(p);
            }
        }
        let mut b: &[u8] = &s.bytes;
        while b.len() >= len_size {
            let n = b[..len_size].iter().fold(0usize, |a, &x| (a << 8) | x as usize);
            b = &b[len_size..];
            if n == 0 || n > b.len() {
                break;
            }
            annexb.extend_from_slice(&[0, 0, 0, 1]);
            annexb.extend_from_slice(&b[..n]);
            b = &b[n..];
        }
        match dec.decode(&annexb) {
            Ok(Some(yuv)) => {
                lost = false;
                if !emit(&yuv, &mut shown) {
                    return Ok(());
                }
            }
            Ok(None) => lost = false,
            // (a damaged frame: its settings go with the next one, so the decoder carries on)
            Err(_) => lost = true,
        }
    }
    if let Ok(rest) = dec.flush_remaining() {
        for yuv in rest {
            if !emit(&yuv, &mut shown) {
                break;
            }
        }
    }
    if shown == 0 {
        return Err("No frames could be read from the video.".into());
    }
    Ok(())
}

/// An MP4 / MOV clip (it needs the H.264 decoder).
pub fn is_h264_clip(path: &Path) -> bool {
    is_mp4(path)
}

/// The clip's size, frame rate and length (reads it through once, except an MP4's header).
pub fn probe(path: &Path) -> Result<ClipInfo, String> {
    if is_mp4(path) {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        let mp4 = mp4::Mp4Reader::read_header(BufReader::new(file), size).map_err(|e| format!("Not a video that can be read ({e})."))?;
        let t = mp4
            .tracks()
            .values()
            .find(|t| t.media_type().ok() == Some(mp4::MediaType::H264))
            .ok_or("The video isn't H.264 (the usual MP4 kind): convert it to an H.264 MP4 or a GIF first.")?;
        let avc = t.trak.mdia.minf.stbl.stsd.avc1.as_ref();
        let (w, h) = avc.map(|a| (a.width as u32, a.height as u32)).unwrap_or((t.width() as u32, t.height() as u32));
        let secs = t.duration().as_secs_f32();
        let n = t.sample_count();
        let fps = if secs > 0.0 { n as f32 / secs } else { t.frame_rate() as f32 };
        return Ok(ClipInfo { w, h, fps: fps.max(1.0), frames: n, seconds: secs.max(n as f32 / fps.max(1.0)) });
    }
    if ext(path) == "vtv" || ext(path) == "vtl" {
        let r = vtv::Reader::open(path).ok_or("Not a video the plugin plays.")?;
        return Ok(ClipInfo { w: r.info.w, h: r.info.h, fps: r.info.fps, frames: r.info.count, seconds: r.info.seconds() });
    }
    let mut info = ClipInfo { w: 0, h: 0, fps: 10.0, frames: 0, seconds: 0.0 };
    let mut last = 0.0;
    frames(path, &mut |t, img| {
        if info.frames == 0 {
            (info.w, info.h) = img.dimensions();
        }
        info.frames += 1;
        last = t;
        true
    })?;
    if info.frames == 0 {
        return Err("The clip has no frames.".into());
    }
    let step = if info.frames > 1 { last / (info.frames - 1) as f32 } else { 0.1 };
    info.seconds = last + step.max(0.01);
    info.fps = (info.frames as f32 / info.seconds).max(0.1);
    Ok(info)
}

/// The middle part of `img` with the aspect `w`:`h`, scaled to `w` x `h` (fills it, cutting off
/// the sides or the top and bottom).
pub fn cover(img: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let (sw, sh) = img.dimensions();
    let (cw, ch) = if sw as u64 * h as u64 > sh as u64 * w as u64 { ((sh as u64 * w as u64 / h as u64) as u32, sh) } else { (sw, (sw as u64 * h as u64 / w as u64) as u32) };
    let (x, y) = ((sw - cw.min(sw)) / 2, (sh - ch.min(sh)) / 2);
    let crop = image::imageops::crop_imm(img, x, y, cw.max(1), ch.max(1)).to_image();
    image::imageops::resize(&crop, w, h, image::imageops::FilterType::Triangle)
}

/// A chroma key: the colour `rgb` (and colours near it) made see-through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChromaKey {
    pub rgb: [u8; 3],
    /// How far from the colour still goes fully clear (0..1 of the widest difference).
    pub tolerance: f32,
    /// Then how far it takes to fade back in (soft edges).
    pub softness: f32,
    /// How see-through the colour goes: 1 fully clear, 0.5 half, 0 not at all.
    pub strength: f32,
}

/// The colour around a picture's edge (its most common, roughly): what a green / blue screen is.
pub fn edge_colour(img: &RgbaImage) -> [u8; 3] {
    let (w, h) = img.dimensions();
    let mut counts: std::collections::HashMap<[u8; 3], (u32, [u32; 3])> = Default::default();
    let mut add = |x: u32, y: u32| {
        let p = img.get_pixel(x, y);
        let e = counts.entry([p[0] >> 4, p[1] >> 4, p[2] >> 4]).or_default();
        e.0 += 1;
        for c in 0..3 {
            e.1[c] += p[c] as u32;
        }
    };
    for x in (0..w).step_by(2) {
        add(x, 0);
        add(x, h - 1);
    }
    for y in (0..h).step_by(2) {
        add(0, y);
        add(w - 1, y);
    }
    let (n, sum) = counts.into_values().max_by_key(|v| v.0).unwrap_or((1, [0; 3]));
    [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
}

/// The key's colour made see-through in `img` (by its hue and strength, so shadows on a green
/// screen go too), and the key's colour taken out of what's left near it (no green fringes).
pub fn chroma_key(img: &mut RgbaImage, k: &ChromaKey) {
    // chroma (Cb, Cr) and brightness of a colour
    let cc = |r: f32, g: f32, b: f32| (-0.1687 * r - 0.3313 * g + 0.5 * b, 0.5 * r - 0.4187 * g - 0.0813 * b, 0.299 * r + 0.587 * g + 0.114 * b);
    let [kr, kg, kb] = k.rgb.map(|v| v as f32);
    let (kcb, kcr, ky) = cc(kr, kg, kb);
    let grey_key = kcb.hypot(kcr) < 24.0; // black / white / grey: by brightness instead
    let lo = k.tolerance.clamp(0.0, 1.0) * 180.0;
    let hi = lo + k.softness.clamp(0.0, 1.0) * 180.0 + 1.0;
    // the channel the key is strongest in (for taking the spill out)
    let main = if kg >= kr && kg >= kb { 1 } else if kb >= kr { 2 } else { 0 };
    for p in img.pixels_mut() {
        let [r, g, b, a] = p.0;
        let (r, g, b) = (r as f32, g as f32, b as f32);
        let (cb, cr, y) = cc(r, g, b);
        let d = if grey_key { (y - ky).abs() * 1.4 + (cb.hypot(cr)) } else { (cb - kcb).hypot(cr - kcr) + (y - ky).abs() * 0.15 };
        let keep = ((d - lo) / (hi - lo)).clamp(0.0, 1.0);
        let keep = keep * keep * (3.0 - 2.0 * keep);
        // (strength: how far towards clear the key takes it)
        let keep = 1.0 - (1.0 - keep) * k.strength.clamp(0.0, 1.0);
        if keep < 1.0 && !grey_key {
            // near the key: its colour pulled down to the others' (the spill)
            let mut c = [r, g, b];
            let others = (0..3).filter(|&i| i != main).map(|i| c[i]).fold(0.0f32, f32::max);
            if c[main] > others {
                c[main] = others + (c[main] - others) * keep;
            }
            p.0 = [c[0] as u8, c[1] as u8, c[2] as u8, (a as f32 * keep) as u8];
        } else {
            p.0[3] = (a as f32 * keep) as u8;
        }
    }
}

/// How a clip is made into a video for the Vita.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoOptions {
    /// Its size (`w` a multiple of 16): 480x272 plays smoothly; drawn stretched to the screen.
    pub w: u32,
    pub h: u32,
    pub fps: f32,
    /// The part of the clip used (seconds).
    pub start: f32,
    pub end: f32,
    /// How long it lasts once made (seconds): the part used, sped up or slowed down to fit.
    pub length: f32,
    /// Where it goes back to after its end (seconds into what's made).
    pub loop_at: f32,
    /// A colour made see-through (None: as the clip is).
    pub key: Option<ChromaKey>,
    /// Song sections: only these parts of the clip (seconds, in order, not overlapping; see
    /// `plan_pieces`), one after another at their own speed. Empty: `start`..`end`.
    pub pieces: Vec<[f32; 2]>,
    /// The song timing written into the video (see `vtv::SongTiming`).
    pub song: Option<SongPlan>,
}

/// A video's song timing as planned: the music it's timed to (length, loop start, loop end) and
/// its sections, each a stretch of song and the part of the made video it loops (seconds).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongPlan {
    pub bgm: [f32; 3],
    pub sections: Vec<([f32; 2], [f32; 2])>,
    /// On its own clock, not the music's (`bgm` is then its length, 0, its length).
    pub own: bool,
    /// Stretches of song with nothing: empty sections (no frames: the plugin shows nothing and
    /// reads nothing there).
    pub gaps: Vec<[f32; 2]>,
}

impl SongPlan {
    /// As frames of a video `count` frames long at `fps`.
    pub fn timing(&self, fps: f32, count: u32) -> vtv::SongTiming {
        let sections = self
            .sections
            .iter()
            .map(|(song, part)| {
                let a = ((part[0] * fps).round() as u32).min(count.saturating_sub(1));
                let b = ((part[1] * fps).round() as u32).clamp(a + 1, count.max(a + 1));
                vtv::VSection { song: *song, frames: [a, b] }
            })
            .collect::<Vec<_>>();
        let mut sections = sections;
        for g in &self.gaps {
            sections.push(vtv::VSection { song: *g, frames: [0, 0] });
        }
        sections.sort_by(|a, b| a.song[0].total_cmp(&b.song[0]));
        vtv::SongTiming { bgm: self.bgm, sections, own: self.own }
    }
}

/// The parts of the clip song sections loop (`clips`, seconds into the clip): sorted, the
/// overlapping ones joined, so the clip is read once and nothing is stored twice. Gives the
/// pieces to make, and each section's part in the video made from them (seconds into it).
pub fn plan_pieces(clips: &[[f32; 2]]) -> (Vec<[f32; 2]>, Vec<[f32; 2]>) {
    let mut sorted: Vec<[f32; 2]> = clips.iter().copied().filter(|c| c[1] > c[0]).collect();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut pieces: Vec<[f32; 2]> = Vec::new();
    for c in sorted {
        match pieces.last_mut() {
            Some(p) if c[0] <= p[1] => p[1] = p[1].max(c[1]),
            _ => pieces.push(c),
        }
    }
    let at = |t: f32| {
        let mut out = 0.0;
        for p in &pieces {
            if t <= p[1] {
                return out + (t - p[0]).max(0.0);
            }
            out += p[1] - p[0];
        }
        out
    };
    let parts = clips.iter().map(|c| [at(c[0]), at(c[1].max(c[0]))]).collect();
    (pieces, parts)
}

impl VideoOptions {
    pub fn frame_count(&self) -> u32 {
        ((self.length * self.fps).round() as u32).clamp(1, vtv::MAX_FRAMES)
    }

    /// The frame rate stored, so `frame_count` frames last exactly `length`.
    pub fn stored_fps(&self) -> f32 {
        (self.frame_count() as f32 / self.length.max(0.01)).clamp(1.0, 60.0)
    }

    /// The clip time output frame `i` shows.
    fn source_time(&self, i: u32) -> f32 {
        if !self.pieces.is_empty() {
            let mut t = i as f32 / self.stored_fps();
            for p in &self.pieces {
                if t < p[1] - p[0] {
                    return p[0] + t;
                }
                t -= p[1] - p[0];
            }
            return self.pieces.last().map_or(0.0, |p| p[1]);
        }
        let speed = (self.end - self.start) / self.length.max(0.01);
        self.start + i as f32 / self.stored_fps() * speed
    }
}

/// A whole number of plays of `clip` seconds that fill `music` seconds (at least one): how long
/// each lasts.
pub fn fit_length(clip: f32, music: f32) -> f32 {
    if clip <= 0.0 || music <= 0.0 {
        return clip;
    }
    let n = (music / clip).round().max(1.0);
    music / n
}

/// The clip's output frames, in order, made `o.w` x `o.h` (each the clip frame showing then).
fn output_frames(path: &Path, o: &VideoOptions, cancel: &dyn Fn() -> bool, f: &mut dyn FnMut(u32, RgbaImage) -> bool) -> Result<u32, String> {
    let n = o.frame_count();
    let mut next = 0u32;
    // (the clip frame showing now, as read; made Vita size only once it's used: most clip
    // frames are passed over, and sizing every one took most of the time)
    let mut raw: Option<RgbaImage> = None;
    let mut held: Option<RgbaImage> = None;
    let make = |img: &RgbaImage| {
        let mut c = cover(img, o.w, o.h);
        if let Some(k) = &o.key {
            chroma_key(&mut c, k);
        }
        c
    };
    let mut stopped = false;
    frames(path, &mut |t, img| {
        if cancel() {
            stopped = true;
            return false;
        }
        // every output frame due before this clip frame shows the one before it
        while next < n && o.source_time(next) < t {
            if held.is_none() {
                held = raw.as_ref().map(&make);
            }
            let Some(h) = &held else { break };
            if !f(next, h.clone()) {
                return false;
            }
            next += 1;
        }
        if next >= n {
            return false;
        }
        if o.source_time(next) >= t - 1e-4 {
            match &mut raw {
                Some(r) if r.dimensions() == img.dimensions() => r.copy_from_slice(img),
                r => *r = Some(img.clone()),
            }
            held = None;
        }
        true
    })?;
    if stopped {
        return Err("Stopped.".into());
    }
    // (the clip's last frame holds to the end)
    if held.is_none() {
        held = raw.as_ref().map(&make);
    }
    while next < n {
        let Some(h) = &held else { break };
        if !f(next, h.clone()) {
            break;
        }
        next += 1;
    }
    Ok(next)
}

/// Makes the `.vtv` at `out` from the clip. `progress(0..1)`; `cancel` stops it.
pub fn convert(path: &Path, out: &Path, o: &VideoOptions, progress: &(dyn Fn(f32) + Sync), cancel: &(dyn Fn() -> bool + Sync)) -> Result<vtv::Info, String> {
    let n = o.frame_count();
    // first, the colours of up to 32 frames across it: one palette for the whole video
    let every = (n / 32).max(1);
    let mut samples: Vec<RgbaImage> = Vec::new();
    output_frames(path, o, cancel, &mut |i, img| {
        if i % every == 0 {
            samples.push(img);
        }
        progress(0.25 * i as f32 / n as f32);
        true
    })?;
    if samples.is_empty() {
        return Err("No frames could be read from the clip.".into());
    }
    let refs: Vec<&[u8]> = samples.iter().map(|s| s.as_raw().as_slice()).collect();
    let mut pal = vtv::Palette::new(&refs);
    drop(samples);
    // then the frames, made as they're read
    let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(4);
    let err = std::thread::scope(|sc| {
        let h = sc.spawn(move || {
            output_frames(path, o, cancel, &mut |_, img| tx.send(img.into_raw()).is_ok())
        });
        let timing = o.song.as_ref().map(|p| p.timing(o.stored_fps(), n));
        let made = vtv::write(out, o.w, o.h, o.stored_fps(), (o.loop_at * o.stored_fps()).round() as u32, &mut rx.into_iter(), n, &mut pal, timing.as_ref(), &mut |d, t| {
            progress(0.25 + 0.75 * d as f32 / t as f32)
        });
        let read = h.join().map_err(|_| "The clip couldn't be read.".to_string())?;
        read.and(made)
    });
    if cancel() {
        let _ = std::fs::remove_file(out);
        return Err("Stopped.".into());
    }
    err
}

/// What a clip was taken apart into, at the Vita's own 960 x 544: one or more shots (the clip cut
/// at its scene changes), each a background (with the camera's path over it), what stays put on
/// the screen, and the parts that move. Times are in steps of `1 / fps` seconds from its start.
pub struct Rebuilt {
    pub fps: f32,
    /// Steps it lasts.
    pub count: u32,
    pub shots: Vec<Shot>,
    /// Every picture used (backgrounds, still parts, moving parts' looks), straight RGBA.
    pub pictures: Vec<RgbaImage>,
    /// The clip at each step, small (`SEEN_W` x `SEEN_H`): to show beside the layers and judge
    /// them without reading the clip again.
    pub seen: Vec<RgbaImage>,
}

/// The size `Rebuilt::seen` keeps the clip's steps at.
pub const SEEN_W: u32 = 480;
pub const SEEN_H: u32 = 272;

/// One scene of the clip, from step `from` to `to` (not included).
pub struct Shot {
    /// The clip's steps it shows at, in order (a scene the clip cuts back to has more than one
    /// run of them; between them it's hidden).
    pub steps: Vec<u32>,
    /// Its background (an index into `pictures`), bigger than the screen when the camera moves.
    pub plate: usize,
    /// Where the background is on the screen at each of its steps: middle x, y, width, height.
    pub path: Vec<(f32, f32, f32, f32)>,
    /// What stays put on the screen while the scene moves (a HUD), in pieces: picture, top-left x, y.
    pub fixed: Vec<(usize, i32, i32)>,
    pub parts: Vec<Part>,
    /// Thin things all over it (rain, snow), in front of the parts: pieces laid side by side.
    pub overlay: Vec<Part>,
    /// How many of its pictures are rigged pieces (and their backdrops).
    pub rigged: usize,
    /// How far its background is turned clockwise (radians): bands drawn as one thin strip of
    /// their colours, turned across them and stretched along them.
    pub turn: f32,
}

/// A part that moves: at each step it shows, its picture and where (centre x, y, w, h).
#[derive(Debug, Clone)]
pub struct Part {
    pub keys: Vec<PartKey>,
    /// Bent (`crate::bend`): where its pictures' cells' corners are at each key.
    pub bend: Option<PartBend>,
}

/// A part's grid: its pictures cut evenly into cols x rows cells, and for each of its keys the
/// screen px of the cells' corners (row by row from the top left).
#[derive(Debug, Clone, PartialEq)]
pub struct PartBend {
    pub cols: u8,
    pub rows: u8,
    pub points: Vec<Vec<(f32, f32)>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartKey {
    pub step: u32,
    pub picture: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Turned clockwise round its centre (radians): a rigged piece.
    pub angle: f32,
}

/// The size it works at: the Vita's screen.
pub const REBUILD_W: u32 = 960;
pub const REBUILD_H: u32 = 544;
const AW: u32 = 240;
const AH: u32 = 136;

fn luma(p: &[u8]) -> i32 {
    (p[0] as i32 * 77 + p[1] as i32 * 150 + p[2] as i32 * 29) >> 8
}

/// The shift (dx, dy) that best puts frame `b` on frame `a` (both AW x AH grey), within Â±r px,
/// and how far apart they still are then (average difference, 0..255).
/// The mean of the nine tenths of the differences counted in `hist` (n of them) that are smallest:
/// how well two pictures fit, what moves on its own left out.
fn trimmed_mean(hist: &[u32; 256], n: u32) -> f32 {
    let (mut left, mut sum) = (n * 9 / 10, 0u64);
    for (d, &c) in hist.iter().enumerate() {
        let t = c.min(left);
        sum += t as u64 * d as u64;
        left -= t;
        if left == 0 {
            break;
        }
    }
    sum as f32 / (n * 9 / 10).max(1) as f32
}

/// Each picture's grey (one byte a px).
fn grey_of(f: &RgbaImage) -> Vec<u8> {
    f.pixels().map(|p| luma(&p.0) as u8).collect()
}

/// Each frame's brightness (every 97th px), and the middle one of them.
fn brightness<'a>(frames: impl IntoIterator<Item = &'a RgbaImage>) -> (Vec<i32>, i32) {
    let b: Vec<i32> = frames.into_iter().map(|f| f.pixels().step_by(97).map(|p| luma(&p.0)).sum::<i32>() / (f.pixels().len() / 97).max(1) as i32).collect();
    let mut sorted = b.clone();
    sorted.sort();
    let usual = sorted[sorted.len() / 2];
    (b, usual)
}

fn best_shift(a: &[u8], b: &[u8], r: i32) -> (i32, i32, f32) {
    // (judged on the nine tenths of the picture that fit best: what moves on its own, a
    // figure crossing a plain wall, can't drag the camera along with it; a tie goes to the
    // smaller shift. The difference given back is over all of it, as scene cuts are judged.)
    let (w, h) = (AW as i32, AH as i32);
    let pts: Vec<(i32, i32)> = (r..h - r).step_by(2).flat_map(|y| (r..w - r).step_by(2).map(move |x| (x, y))).collect();
    // (where there's detail: on a mostly plain picture, a page, flat areas match at any shift
    // and outvote the few edges that show it didn't move)
    let detail: Vec<bool> = pts.iter().map(|&(x, y)| busy(a, w, x, y, 6)).collect();
    let use_detail = detail.iter().filter(|&&d| d).count() >= 150;
    // (dx, dy, fit, fit on the detail, difference over all)
    let mut best = (0, 0, f32::MAX, 0f32, 0f32);
    let mut still = (f32::MAX, 0f32);
    for dy in -r..=r {
        for dx in -r..=r {
            let mut hist = [0u32; 256];
            let mut hd = [0u32; 256];
            let (mut s, mut n, mut nd) = (0u64, 0u32, 0u32);
            for (i, &(x, y)) in pts.iter().enumerate() {
                let pa = a[(y * w + x) as usize] as i32;
                let pb = b[((y + dy) * w + x + dx) as usize] as i32;
                let d = (pa - pb).unsigned_abs();
                s += d as u64;
                hist[d as usize] += 1;
                n += 1;
                if detail[i] {
                    hd[d as usize] += 1;
                    nd += 1;
                }
            }
            let fd = trimmed_mean(&hd, nd);
            let all = s as f32 / n.max(1) as f32;
            let fit = trimmed_mean(&hist, n) + 0.02 * (dx.abs() + dy.abs()) as f32;
            if (dx, dy) == (0, 0) {
                still = (fd, all);
            }
            if fit < best.2 {
                best = (dx, dy, fit, fd, all);
            }
        }
    }
    // (the edges fit standing still as well as the shift: it didn't move - judged area by area
    // over the screen, not edge by edge, and by clearly most of it, so what the camera follows -
    // a figure, the HUD - can't outvote the rest of the scene going by)
    if use_detail && (best.0, best.1) != (0, 0) && still.0 <= best.3 {
        let area = |x: i32, y: i32| ((x * 4 / w).min(3) + (y * 3 / h).min(2) * 4) as usize;
        let mut hs = vec![[0u32; 256]; 12];
        let mut hb = vec![[0u32; 256]; 12];
        let mut ns = [0u32; 12];
        for (i, &(x, y)) in pts.iter().enumerate() {
            if detail[i] {
                let (pa, k) = (a[(y * w + x) as usize] as i32, area(x, y));
                hs[k][(pa - b[(y * w + x) as usize] as i32).unsigned_abs() as usize] += 1;
                hb[k][(pa - b[((y + best.1) * w + x + best.0) as usize] as i32).unsigned_abs() as usize] += 1;
                ns[k] += 1;
            }
        }
        let (mut st, mut mv) = (0, 0);
        for k in 0..12 {
            if ns[k] >= 12 {
                if trimmed_mean(&hs[k], ns[k]) <= trimmed_mean(&hb[k], ns[k]) {
                    st += 1;
                } else {
                    mv += 1;
                }
            }
        }
        if st >= 2 * mv {
            return (0, 0, still.1);
        }
    }
    (best.0, best.1, best.4)
}

/// Whether a grey picture (w wide) has detail at x, y: its neighbours differ from it by more
/// than `t` (the edge of the picture: none).
fn busy(g: &[u8], w: i32, x: i32, y: i32, t: i32) -> bool {
    let h = g.len() as i32 / w;
    if x < 1 || y < 1 || x >= w - 1 || y >= h - 1 {
        return false;
    }
    let v = |x: i32, y: i32| g[(y * w + x) as usize] as i32;
    let c = v(x, y);
    (v(x + 1, y) - c).abs() + (v(x - 1, y) - c).abs() + (v(x, y + 1) - c).abs() + (v(x, y - 1) - c).abs() > t * 2
}

/// How differently two grey frames' brightness is spread (32 steps; 0 the same .. 2 nothing
/// shared): a new scene changes it, fast movement in the same scene hardly does.
fn hist_diff(a: &[u8], b: &[u8]) -> f32 {
    let (mut ha, mut hb) = ([0u32; 32], [0u32; 32]);
    for (&x, &y) in a.iter().zip(b) {
        ha[x as usize >> 3] += 1;
        hb[y as usize >> 3] += 1;
    }
    let n = a.len().max(1) as f32;
    ha.iter().zip(&hb).map(|(x, y)| (*x as f32 - *y as f32).abs()).sum::<f32>() / n
}

/// How far apart two grey frames are, as they are (average difference, 0..255).
fn grey_diff(a: &[u8], b: &[u8]) -> f32 {
    let s: u64 = a.iter().zip(b).step_by(3).map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64).sum();
    s as f32 / (a.len() / 3).max(1) as f32
}

/// A grey frame with its brightness and contrast evened out (middle 128, spread 48), so a frame
/// lit up by a flash still matches itself unlit, and another picture doesn't.
fn evened(g: &[u8]) -> Vec<u8> {
    evened_by(g, 4.0)
}

/// `evened`, its spread never taken as under `least` (so a flat picture's noise isn't blown up).
fn evened_by(g: &[u8], least: f32) -> Vec<u8> {
    let n = g.len().max(1) as f32;
    let mean = g.iter().map(|&v| v as f32).sum::<f32>() / n;
    let sd = (g.iter().map(|&v| (v as f32 - mean).powi(2)).sum::<f32>() / n).sqrt().max(least);
    g.iter().map(|&v| (128.0 + (v as f32 - mean) * 48.0 / sd).clamp(0.0, 255.0) as u8).collect()
}

/// Takes the part of the clip from `start` to `end` apart (see `Rebuilt`), reading it at up to
/// 12 frames a second.
pub fn rebuild(path: &Path, start: f32, end: f32, progress: &(dyn Fn(f32) + Sync), cancel: &(dyn Fn() -> bool + Sync)) -> Result<Rebuilt, String> {
    // (every frame read is kept whole while it works: at most this many, about 2 MB each)
    const MOST: usize = 160;
    let span = (end - start).max(0.2);
    let want = ((span * 12.0) as usize).clamp(2, MOST);
    let fps = want as f32 / span;
    let o = VideoOptions { w: REBUILD_W, h: REBUILD_H, fps, start, end, length: span, loop_at: 0.0, key: None, pieces: Vec::new(), song: None };
    let mut big: Vec<RgbaImage> = Vec::new();
    output_frames(path, &o, cancel, &mut |i, img| {
        big.push(img);
        progress(0.3 * i as f32 / want as f32);
        big.len() < want
    })?;
    if big.len() < 2 {
        return Err("The clip is too short to take apart.".into());
    }
    let grey: Vec<Vec<u8>> = big
        .iter()
        .map(|f| grey_of(&image::imageops::resize(f, AW, AH, image::imageops::FilterType::Triangle)))
        .collect();
    // 1. frame to frame: the camera's move, and the scene changes (a frame unlike the one before
    // that the next frames carry on from; a flash, gone a frame later, isn't one)
    // (step[k]: the move from the frame before it in its own scene)
    let mut step = vec![Move::NONE; big.len()];
    // each scene's frames; a clip that cuts back to a scene it showed before (shot and reverse
    // shot, or cutting fast between a few) carries on that scene, so it shows its own background
    // again instead of a colour over another's
    let mut scenes: Vec<Vec<usize>> = vec![vec![0]];
    let mut cur = 0usize;
    let mut since_cut = 0usize;
    let shift = |a: &[u8], b: &[u8]| -> (Move, f32) {
        let (dx, dy, mut left) = best_shift(a, b, 6);
        let mut mv = Move { z: 1.0, dx: dx as f32, dy: dy as f32 };
        // (still off after sliding: the camera may have zoomed)
        if left > 4.0 {
            if let Some((m, l)) = best_zoom(a, b, 6, left) {
                (mv, left) = (m, l);
            }
        }
        (mv, left)
    };
    // (each scene's last frame that was the scene itself, not a flash over it: what a frame cut
    // back to it is matched against)
    let mut real: Vec<usize> = vec![0];
    let mut flash = vec![false; big.len()];
    for k in 1..big.len() {
        since_cut += 1;
        // (after a flash, what's next is matched against the scene as it was before it)
        let from = if flash[k - 1] { real[cur] } else { k - 1 };
        let (mv, left) = shift(&grey[from], &grey[k]);
        let unlike = left > 28.0 && hist_diff(&grey[from], &grey[k]) > 0.45;
        if !unlike {
            if left <= 28.0 {
                step[k] = mv;
                real[cur] = k;
            } else {
                // (lighter or darker all over but the same picture: a flash coming or going)
                flash[k] = true;
            }
            scenes[cur].push(k);
        } else if let Some((s, m)) = (0..scenes.len())
            .filter(|&s| s != cur)
            .map(|s| (s, shift(&grey[real[s]], &grey[k])))
            .filter(|(_, (_, l))| *l <= 28.0)
            .min_by(|a, b| a.1 .1.total_cmp(&b.1 .1))
            .map(|(s, (m, _))| (s, m))
        {
            // (back to a scene shown before)
            step[k] = m;
            scenes[s].push(k);
            real[s] = k;
            cur = s;
            since_cut = 0;
        } else {
            // (a flash - the same picture lighter, darker or another colour for a frame or two -
            // isn't a new scene; another picture is, however short, and a frame part way through
            // a fade from one scene to the next goes with the one before)
            let same = shift(&evened(&grey[from]), &evened(&grey[k])).1 <= 20.0;
            let back = (k + 1..(k + 3).min(big.len())).map(|j| grey_diff(&grey[from], &grey[j])).fold(f32::MAX, f32::min);
            let between = k + 1 < big.len() && {
                let mid: Vec<u8> = grey[from].iter().zip(&grey[k + 1]).map(|(a, b)| ((*a as u16 + *b as u16) / 2) as u8).collect();
                grey_diff(&mid, &grey[k]) * 2.0 < grey_diff(&grey[from], &grey[k + 1])
            };
            if (same && back <= 28.0) || (between && since_cut < 2) {
                flash[k] = true;
                scenes[cur].push(k);
            } else {
                scenes.push(vec![k]);
                real.push(k);
                cur = scenes.len() - 1;
                since_cut = 0;
            }
        }
        if cancel() {
            return Err("Stopped.".into());
        }
    }
    // 2. where one background can't stand for a whole scene (the camera turns or zooms, so the
    // picture doesn't just slide), the worst stretch is split until each fits or the most are made
    let gather = |f: &[usize]| -> (Vec<Vec<u8>>, Vec<Move>) {
        let mut st: Vec<Move> = f.iter().map(|&k| step[k]).collect();
        st[0] = Move::NONE;
        (f.iter().map(|&k| grey[k].clone()).collect(), st)
    };
    let misfit = |f: &[usize]| {
        let (g, st) = gather(f);
        plate_misfit(&g, &st)
    };
    let even_misfit = |f: &[usize]| {
        let (g, st) = gather(f);
        plate_misfit(&g.iter().map(|g| evened_by(g, 16.0)).collect::<Vec<_>>(), &st)
    };
    // (split where the two parts fit their own backgrounds best)
    let best_split = |f: &[usize], fit: &dyn Fn(&[usize]) -> f32| -> usize {
        let len = f.len();
        (MIN_SPLIT..=len - MIN_SPLIT)
            .step_by((len / 12).max(1))
            .min_by(|&x, &y| {
                let e = |m: usize| fit(&f[..m]) * m as f32 + fit(&f[m..]) * (len - m) as f32;
                e(x).total_cmp(&e(y))
            })
            .unwrap_or(len / 2)
    };
    let mut segs: Vec<Vec<usize>> = scenes;
    // a scene that turns into another slowly (a fade, a window opening over another) has no cut
    // to find, and when both are mostly plain - a white page and another - one background seems
    // to fit both well enough, a faint mix of the two: split where each part fits its own far
    // better than the whole fits one (contrast evened out, so faint detail counts; noise all over
    // - rain - fits no better in parts, so it isn't split for that; a plain picture's contrast
    // raised at most 3 times, so one small thing moving over it doesn't count as all of it). Only
    // where the camera stays put: one going a long way fits a little better in parts anyway (its
    // steps a little off), and a scene that doesn't fit a moving camera is split below.
    let travel = |f: &[usize]| f[1..].iter().map(|&k| step[k].dx.abs() + step[k].dy.abs() + (step[k].z - 1.0).abs() * AW as f32).sum::<f32>();
    let mut i = 0;
    while i < segs.len() && segs.len() < MAX_SHOTS {
        let f = segs[i].clone();
        if f.len() >= 2 * MIN_SPLIT && travel(&f) <= 8.0 {
            let whole = even_misfit(&f);
            let at = best_split(&f, &even_misfit);
            let parts = even_misfit(&f[..at]).max(even_misfit(&f[at..]));
            if whole > 4.0 && whole > SPLIT_GAIN * parts {
                segs.splice(i..=i, [f[..at].to_vec(), f[at..].to_vec()]);
                continue;
            }
        }
        i += 1;
    }
    while segs.len() < MAX_SHOTS {
        let worst = segs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.len() >= 2 * MIN_SPLIT)
            .map(|(i, s)| (i, misfit(s)))
            .filter(|(_, e)| *e > MISFIT)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = worst else { break };
        let f = segs[i].clone();
        let at = best_split(&f, &misfit);
        segs.splice(i..=i, [f[..at].to_vec(), f[at..].to_vec()]);
        if cancel() {
            return Err("Stopped.".into());
        }
    }
    segs.sort_by_key(|f| f[0]);
    progress(0.35);
    let mut pictures: Vec<RgbaImage> = Vec::new();
    let mut shots = Vec::new();
    let n_shots = segs.len();
    // (the parts' looks share what's left of the pictures once each scene has its background,
    // what stays put and room for the flashes' colours)
    let looks = (MAX_PICTURES - MAX_TINTS - 2 * n_shots) / n_shots;
    // (a scene's rigged pieces may take more than its share at first; if the clip then has
    // more pictures than the Vita takes, the scenes with the most go back to their share)
    let rig_room = looks + crate::rig::MAX_PIECES + 1;
    let take = |f: &[usize], mode: HudMode, pictures: &mut Vec<RgbaImage>, p0: f32, p1: f32, inner: bool, room: usize| -> Result<Taken, String> {
        let sub = |x: f32| p0 + (p1 - p0) * x;
        let quiet = |_: f32| {};
        let shown: &(dyn Fn(f32) + Sync) = if inner { &|x| progress(sub(x)) } else { &quiet };
        let mut st: Vec<Move> = f.iter().map(|&k| step[k]).collect();
        st[0] = Move::NONE;
        let steps: Vec<u32> = f.iter().map(|&k| k as u32).collect();
        // (a scene shown in one run: its frames as they are; one cut back to: gathered)
        let together = f[f.len() - 1] - f[0] + 1 == f.len();
        let gathered: Vec<RgbaImage> = if together { Vec::new() } else { f.iter().map(|&k| big[k].clone()).collect() };
        let frames = if together { &big[f[0]..=f[f.len() - 1]] } else { &gathered[..] };
        take_apart_shot(frames, &st, &steps, looks.max(2), room, pictures, mode, shown, cancel)
    };
    // (several scenes are taken apart side by side, each into pictures of its own, then put
    // together in order: the same result as one after another. The bar moves on as each is done)
    use rayon::prelude::*;
    let done = std::sync::atomic::AtomicUsize::new(0);
    let one_done = |b0: f32, b1: f32| {
        let d = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        progress(b0 + b1 * d as f32 / n_shots as f32);
    };
    // (the HUD: what each scene finds, then what they agree on; one scene keeps what it finds)
    let hud = if n_shots >= 2 {
        let mut found = Vec::new();
        let all: Vec<Result<Taken, String>> = segs
            .par_iter()
            .map(|f| {
                let t = take(f, HudMode::FindOnly, &mut Vec::new(), 0.0, 0.0, false, looks);
                one_done(0.35, 0.15);
                t
            })
            .collect();
        for r in all {
            if let Taken::Hud(m) = r? {
                found.push(m);
            }
        }
        agree_hud(&found, &segs, &big)
    } else {
        None
    };
    // (where each scene shows it: a scene it's gone from or only partly in has its scenery
    // there taken apart like the rest)
    let shown = hud.as_ref().map(|h| hud_by_shot(h, &segs, &big)).unwrap_or_default();
    if n_shots >= 2 {
        done.store(0, std::sync::atomic::Ordering::Relaxed);
        let take_one = |si: usize, room: usize| -> Result<(Taken, Vec<RgbaImage>), String> {
            let mut own = Vec::new();
            let t = take(&segs[si], HudMode::Given(shown.get(si).and_then(|m| m.as_ref())), &mut own, 0.0, 0.0, false, room)?;
            Ok((t, own))
        };
        let mut all: Vec<(Taken, Vec<RgbaImage>)> = (0..n_shots)
            .into_par_iter()
            .map(|si| {
                let r = take_one(si, rig_room);
                one_done(0.5, 0.5);
                r
            })
            .collect::<Result<_, String>>()?;
        let rig_of = |t: &Taken| if let Taken::Shot(s) = t { s.rigged } else { 0 };
        loop {
            let total: usize = all.iter().map(|(_, own)| own.len()).sum();
            if total + MAX_TINTS <= MAX_PICTURES {
                break;
            }
            let Some(si) = (0..n_shots).filter(|&i| rig_of(&all[i].0) > 0).max_by_key(|&i| (rig_of(&all[i].0), std::cmp::Reverse(i))) else { break };
            all[si] = take_one(si, looks)?;
            if cancel() {
                return Err("Stopped.".into());
            }
        }
        for r in all {
            if let (Taken::Shot(mut shot), own) = r {
                // (its pictures after the scenes before it)
                let off = pictures.len();
                shot.plate += off;
                for f in shot.fixed.iter_mut() {
                    f.0 += off;
                }
                for k in shot.parts.iter_mut().chain(shot.overlay.iter_mut()).flat_map(|p| p.keys.iter_mut()) {
                    k.picture += off;
                }
                pictures.extend(own);
                shots.push(shot);
            }
        }
    } else if let Taken::Shot(shot) = take(&segs[0], HudMode::Find, &mut pictures, 0.35, 1.0, true, rig_room)? {
        shots.push(shot);
    }
    let seen = {
        use rayon::prelude::*;
        big.par_iter().map(|f| image::imageops::resize(f, SEEN_W, SEEN_H, image::imageops::FilterType::Triangle)).collect()
    };
    let mut r = Rebuilt { fps, count: big.len() as u32, shots, pictures, seen };
    if let Some(h) = &hud {
        hud_pictures(&mut r, h, &shown);
    }
    if PUPPETS && r.shots.len() == segs.len() {
        puppet_pass(&mut r, &big, cancel);
    }
    // 3. a flash or a fade (the whole picture lighter, darker or another colour for a moment):
    // the layers as they are, with a see-through colour over them matched to that step
    let v = crate::vtl::Layered::from_rebuilt(&r);
    let mut tints: Vec<(f32, usize, [u8; 4])> = Vec::new();
    for k in 0..big.len() {
        let made = image::imageops::resize(&v.draw(k as f32), AW, AH, image::imageops::FilterType::Triangle);
        let real = image::imageops::resize(&big[k], AW, AH, image::imageops::FilterType::Triangle);
        let px = |img: &RgbaImage| -> Vec<[f32; 3]> { img.pixels().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect() };
        let (m, t) = (px(&made), px(&real));
        let cnt = m.len() as f32;
        let err = |a: f32, c: [f32; 3]| -> f32 {
            m.iter().zip(&t).map(|(mp, tp)| (0..3).map(|ch| (mp[ch] * (1.0 - a) + c[ch] * a - tp[ch]).abs()).sum::<f32>()).sum::<f32>() / (cnt * 3.0)
        };
        let before = err(0.0, [0.0; 3]);
        // (the real = layers + a (colour - layers): a and the colour by least squares)
        let mean = |f: &dyn Fn(usize, usize) -> f32| -> [f32; 3] { [0, 1, 2].map(|ch| (0..m.len()).map(|i| f(i, ch)).sum::<f32>() / cnt) };
        let mm = mean(&|i, ch| m[i][ch]);
        let dd = mean(&|i, ch| t[i][ch] - m[i][ch]);
        let (mut num, mut den) = (0.0f32, 0.0f32);
        for i in 0..m.len() {
            for ch in 0..3 {
                let mc = m[i][ch] - mm[ch];
                num += (t[i][ch] - m[i][ch] - dd[ch]) * mc;
                den += mc * mc;
            }
        }
        // (only when the whole frame's colour has moved: a flash or a fade, not a part the
        // layers miss)
        if dd.iter().map(|d| d.abs()).sum::<f32>() / 3.0 < 10.0 {
            continue;
        }
        let a = (-num / den.max(1.0)).clamp(0.0, 0.95);
        if a < 0.04 {
            continue;
        }
        let c = [0, 1, 2].map(|ch| ((dd[ch] + a * mm[ch]) / a).clamp(0.0, 255.0));
        let after = err(a, c);
        if before - after > 2.0 && after < before * 0.7 {
            tints.push((before - after, k, [c[0] as u8, c[1] as u8, c[2] as u8, (a * 255.0).round() as u8]));
        }
    }
    tints.sort_by(|a, b| b.0.total_cmp(&a.0));
    tints.truncate(MAX_TINTS);
    for (_, k, rgba) in tints {
        let Some(shot) = r.shots.iter_mut().find(|s| s.steps.contains(&(k as u32))) else { continue };
        r.pictures.push(RgbaImage::from_pixel(16, 16, image::Rgba(rgba)));
        let (w, h) = (REBUILD_W as f32, REBUILD_H as f32);
        shot.parts.push(Part { keys: vec![PartKey { step: k as u32, picture: r.pictures.len() - 1, x: w * 0.5, y: h * 0.5, w, h, angle: 0.0 }], bend: None });
    }
    progress(1.0);
    Ok(r)
}

/// The clip's HUD: what's on the screen in the same place through the whole clip. Within one
/// scene something the camera follows stays put on the screen too, so it's only what the scenes
/// that found something agree on (and what that encloses); `None`: no HUD.
struct Hud {
    on: Vec<bool>,
    /// What it encloses (a map turning in its ring): shown as one frame had it.
    held: Vec<bool>,
    /// What its outline closes round (of `held`): it changes, so whether it's there in a scene
    /// is whether its outline is.
    inner: Vec<bool>,
    /// Its pieces (x0, y0, x1, y1, area), each a picture of its own.
    pieces: Vec<(u32, u32, u32, u32, u32)>,
}

fn agree_hud(found: &[Option<RgbaImage>], segs: &[Vec<usize>], big: &[RgbaImage]) -> Option<Hud> {
    let middles: Vec<usize> = segs.iter().map(|f| f[f.len() / 2]).collect();
    let (w, h) = big[0].dimensions();
    let n = (w * h) as usize;
    let mut votes = vec![0u16; n];
    let mut found_in = 0u16;
    for f in found.iter().flatten() {
        found_in += 1;
        for (x, y, p) in f.enumerate_pixels() {
            if p[3] > 0 {
                votes[(y * w + x) as usize] += 1;
            }
        }
    }
    if found_in < 2 {
        return None;
    }
    let mut agreed: Vec<bool> = votes.iter().map(|&v| v >= 2 && v * 2 >= found_in).collect();
    // (and a HUD looks the same in nearly every scene: a figure that stood at the same place in
    // two scenes isn't one - it was pasted into scenes it was never in)
    for i in 0..n {
        if !agreed[i] {
            continue;
        }
        let (x, y) = (i as u32 % w, i as u32 / w);
        let mut cols: Vec<[i32; 3]> = middles.iter().map(|&k| big[k].get_pixel(x, y)).map(|p| [p[0] as i32, p[1] as i32, p[2] as i32]).collect();
        let mid = [0, 1, 2].map(|c| {
            let mut v: Vec<i32> = cols.iter().map(|q| q[c]).collect();
            let m = v.len() / 2;
            *v.select_nth_unstable(m).1
        });
        cols.retain(|q| (0..3).map(|c| (q[c] - mid[c]).abs()).sum::<i32>() <= 48);
        if cols.len() * 3 < middles.len() * 2 {
            agreed[i] = false;
        }
    }
    // (in pieces of some size, as screen_fixed keeps them)
    let mut hud = vec![false; n];
    for b in blobs(&agreed, w, h, 320) {
        for y in b.1..=b.3 {
            for x in b.0..=b.2 {
                let i = (y * w + x) as usize;
                hud[i] = agreed[i];
            }
        }
    }
    // (what it encloses changes - a map turning - so the middle value of it would be a blur of
    // places: it's shown as one frame had it, the same one in every scene, so it's one picture)
    let inside = enclosed(&hud, w, h, 4, n / 20);
    let mut held = vec![false; n];
    for &i in &inside {
        hud[i] = true;
        held[i] = true;
    }
    // (a solid shape found fixed to the screen in a third of the scenes or more, that most
    // frames of most scenes show alike, not too big, is the HUD whole: a map whose roads turn
    // in it agrees between them only in bits too small to keep (one frame of each scene has
    // roads somewhere else). It's shown as one frame had it, there in a scene when the rest of
    // the HUD is. A figure that stood at the same place in a few scenes isn't in most of them)
    // (the usual colour of each px over the clip, and in how many scenes most frames show it)
    let (bright, usual) = brightness(big.iter());
    let picks: Vec<Vec<usize>> = segs
        .iter()
        .map(|f| {
            let ok: Vec<usize> = f.iter().copied().filter(|&k| (bright[k] - usual).abs() <= 12).collect();
            let ok = if ok.is_empty() { f.clone() } else { ok };
            ok.iter().copied().step_by((ok.len() / 6).max(1)).collect()
        })
        .collect();
    let all: Vec<usize> = picks.iter().flatten().copied().collect();
    let mut vals: Vec<u8> = Vec::with_capacity(all.len());
    let voted: Vec<bool> = (0..n)
        .map(|i| {
            if votes[i] * 3 < found_in {
                return false;
            }
            let (x, y) = (i as u32 % w, i as u32 / w);
            let mid = [0, 1, 2].map(|c| {
                vals.clear();
                vals.extend(all.iter().map(|&k| big[k].get_pixel(x, y)[c]));
                let m = vals.len() / 2;
                *vals.select_nth_unstable(m).1 as i32
            });
            let near = |k: usize| {
                let p = big[k].get_pixel(x, y);
                (0..3).map(|c| (p[c] as i32 - mid[c]).abs()).sum::<i32>() <= 60
            };
            let scenes = picks.iter().filter(|p| p.iter().filter(|&&k| near(k)).count() * 2 >= p.len()).count();
            scenes >= 3 && scenes * 3 >= picks.len() * 2
        })
        .collect();
    // (in bits where its insides cover a px in most frames of some scenes: gaps closed)
    let voted = solid_mask(&open_mask(&voted, w, h, 1), w, h, 8);
    let (label, shapes) = labelled(&voted, w, h);
    for (bi, b) in shapes.iter().enumerate().filter(|(_, b)| b.4 >= 1500) {
        let this: Vec<bool> = label.iter().map(|&l| l == bi as u32 + 1).collect();
        let (set, fill) = hull_of(&this, w, b);
        if set * 100 < fill.len() * 80 || fill.len() > n / 12 {
            continue;
        }
        // (the shape itself: what its hull adds round it is the scene)
        for i in (0..n).filter(|&i| this[i]) {
            hud[i] = true;
            held[i] = true;
        }
    }
    let inner = held.clone();
    if !hud.iter().any(|&b| b) {
        return None;
    }
    let to_mask = |hud: &[bool]| {
        let mut mask = RgbaImage::new(w, h);
        for (i, _) in hud.iter().enumerate().filter(|(_, &b)| b) {
            mask.put_pixel(i as u32 % w, i as u32 / w, image::Rgba([255, 255, 255, 255]));
        }
        mask
    };
    // (each piece of the HUD a picture of its own: one over the whole screen would take the
    // memory the rest needs; pieces within 12 px of each other go together)
    let near: Vec<bool> = grow(&to_mask(&hud), 6).pixels().map(|p| p[3] > 0).collect();
    let pieces = blobs(&near, w, h, 1);
    // (a solid piece - a map in a ring with gaps - is the whole of its outline: what changes in
    // it otherwise shows the scene through it; sparse ones, lettering, keep their gaps)
    for b in &pieces {
        let (set, fill) = hull_of(&hud, w, b);
        if set < 1500 {
            continue;
        }
        if set * 100 >= fill.len() * 45 {
            for i in fill {
                if !hud[i] {
                    hud[i] = true;
                    held[i] = true;
                }
            }
        }
    }
    Some(Hud { on: hud, held, inner, pieces })
}

/// The HUD as each scene shows it (`segs`: each scene's frames), a picture over the screen
/// (clear where it isn't): a HUD can be gone for a moment (a flash, a cut scene) or tinted by
/// the light round it (it's see-through), so where it is in a scene is where that scene looks
/// like the HUD of the longest one with its colours shifted - what the scene has there taken
/// as it has it; what the HUD encloses is the longest scene's frame shifted the same way (one
/// picture of the map, not a blur of it turning, and no other one showing through)
fn hud_by_shot(hud: &Hud, segs: &[Vec<usize>], big: &[RgbaImage]) -> Vec<Option<RgbaImage>> {
    let (w, h) = big[0].dimensions();
    let px: Vec<usize> = (0..hud.on.len()).filter(|&i| hud.on[i]).collect();
    // (each scene's usual look of each of those px, flashes left out)
    let usual_of = |f: &[usize]| -> Vec<[f32; 3]> {
        let frames: Vec<&RgbaImage> = f.iter().map(|&k| &big[k]).collect();
        let (bright, usual) = brightness(frames.iter().copied());
        let steady: Vec<&RgbaImage> = frames.iter().zip(&bright).filter(|(_, b)| (**b - usual).abs() <= 12).map(|(f, _)| *f).collect();
        let use_frames = if steady.is_empty() { &frames } else { &steady };
        let mut vals: Vec<u8> = Vec::with_capacity(use_frames.len());
        px.iter()
            .map(|&i| {
                let (x, y) = (i as u32 % w, i as u32 / w);
                [0, 1, 2].map(|c| {
                    vals.clear();
                    vals.extend(use_frames.iter().map(|f| f.get_pixel(x, y)[c]));
                    let k = vals.len() / 2;
                    *vals.select_nth_unstable(k).1 as f32
                })
            })
            .collect()
    };
    let Some(longest) = (0..segs.len()).max_by_key(|&s| segs[s].len()) else { return Vec::new() };
    let one = segs[longest][segs[longest].len() / 2];
    let mut base = usual_of(&segs[longest]);
    for (j, &i) in px.iter().enumerate() {
        if hud.held[i] {
            let p = big[one].get_pixel(i as u32 % w, i as u32 / w);
            base[j] = [p[0] as f32, p[1] as f32, p[2] as f32];
        }
    }
    // (which piece each px is in: each piece has its own light)
    let mut piece_of = vec![usize::MAX; hud.on.len()];
    for (pi, b) in hud.pieces.iter().enumerate() {
        for y in b.1..=b.3 {
            for x in b.0..=b.2 {
                let i = (y * w + x) as usize;
                if piece_of[i] == usize::MAX {
                    piece_of[i] = pi;
                }
            }
        }
    }
    let mut of_piece: Vec<Vec<usize>> = vec![Vec::new(); hud.pieces.len()];
    for (j, &i) in px.iter().enumerate() {
        if piece_of[i] != usize::MAX {
            of_piece[piece_of[i]].push(j);
        }
    }
    segs.iter()
        .map(|f| {
            let seen = usual_of(f);
            let mut there = vec![false; hud.on.len()];
            let mut fits = vec![[(1f32, 0f32); 3]; hud.pieces.len()];
            for (pi, js) in of_piece.iter().enumerate() {
                // (the shift: each colour as gain x the longest scene's + offset, fitted to the
                // px that fit it best, twice, so what isn't the HUD there doesn't pull it; not to
                // what it encloses, which changes anyway; too few to go by: none)
                let mut use_px: Vec<usize> = js.iter().copied().filter(|&j| !hud.inner[px[j]]).collect();
                if use_px.len() < 30 {
                    continue;
                }
                let fit_from = use_px.len();
                let mut fit = [(1f32, 0f32); 3];
                for round in 0..2 {
                    for c in 0..3 {
                        let k = use_px.len() as f32;
                        let (mb, ms) = (use_px.iter().map(|&j| base[j][c]).sum::<f32>() / k, use_px.iter().map(|&j| seen[j][c]).sum::<f32>() / k);
                        let (mut num, mut den) = (0f32, 0f32);
                        for &j in &use_px {
                            num += (base[j][c] - mb) * (seen[j][c] - ms);
                            den += (base[j][c] - mb) * (base[j][c] - mb);
                        }
                        let g = (num / den.max(1.0)).clamp(0.3, 3.0);
                        fit[c] = (g, ms - g * mb);
                    }
                    if round == 0 {
                        let off = |j: usize| (0..3).map(|c| (fit[c].0 * base[j][c] + fit[c].1 - seen[j][c]).abs()).sum::<f32>();
                        use_px.sort_by(|&a, &b| off(a).total_cmp(&off(b)));
                        use_px.truncate(fit_from * 7 / 10);
                    }
                }
                // (a shift too small to see is none: the scene shows the same picture as others)
                if fit.iter().all(|&(g, o)| (g - 1.0).abs() < 0.08 && (o + (g - 1.0) * 128.0).abs() < 8.0) {
                    fit = [(1.0, 0.0); 3];
                }
                fits[pi] = fit;
            }
            let shifted = |j: usize| {
                let fit = fits.get(piece_of[px[j]]).copied().unwrap_or([(1.0, 0.0); 3]);
                [0, 1, 2].map(|c| (fit[c].0 * base[j][c] + fit[c].1).clamp(0.0, 255.0))
            };
            for (j, &i) in px.iter().enumerate() {
                let s = shifted(j);
                there[i] = !hud.inner[i] && (0..3).map(|c| (s[c] - seen[j][c]).abs()).sum::<f32>() <= 48.0;
            }
            let mut there = open_mask(&there, w, h, 1);
            // (a piece mostly not there isn't there: what's left of it is the scene looking like
            // it by chance; what it encloses is there when it is)
            for js in &of_piece {
                let all = js.iter().filter(|&&j| !hud.inner[px[j]]).count();
                let on = js.iter().filter(|&&j| there[px[j]]).count();
                for &j in js {
                    let i = px[j];
                    there[i] = on * 10 >= all * 4 && (there[i] || hud.inner[i]);
                }
            }
            if !there.iter().any(|&b| b) {
                return None;
            }
            let mut img = RgbaImage::new(w, h);
            for (j, &i) in px.iter().enumerate() {
                if there[i] {
                    let v = if hud.held[i] { shifted(j) } else { seen[j] };
                    img.put_pixel(i as u32 % w, i as u32 / w, image::Rgba([v[0].round() as u8, v[1].round() as u8, v[2].round() as u8, 255]));
                }
            }
            Some(img)
        })
        .collect()
}

/// Each scene's pictures of the HUD's pieces (`shown`: as `hud_by_shot` has it for each scene),
/// a piece that looks the same as in an earlier scene showing that scene's picture; moving
/// parts that are mostly the HUD's place dropped.
fn hud_pictures(r: &mut Rebuilt, hud: &Hud, shown: &[Option<RgbaImage>]) {
    let pieces = &hud.pieces;
    // (the pictures the scenes were made with give way to these)
    for s in r.shots.iter_mut() {
        s.fixed.clear();
    }
    drop_unused(r);
    // (a piece that looks the same as in an earlier scene shows that scene's picture)
    let mut made: Vec<Vec<(usize, i32, i32)>> = vec![Vec::new(); pieces.len()];
    for si in 0..r.shots.len() {
        let Some(Some(on)) = shown.get(si) else { continue };
        let (w, h) = on.dimensions();
        let around = grow(on, 8);
        let mut fixed = Vec::new();
        for (pi, b) in pieces.iter().enumerate() {
            let img = image::imageops::crop_imm(on, b.0, b.1, b.2 - b.0 + 1, b.3 - b.1 + 1).to_image();
            let Some((img, cx, cy)) = crop_to_content(img) else { continue };
            let (x, y) = ((b.0 + cx) as i32, (b.1 + cy) as i32);
            let like = |q: &RgbaImage| -> f32 {
                if q.dimensions() != img.dimensions() {
                    return f32::MAX;
                }
                img.pixels().zip(q.pixels()).map(|(a, b)| (0..3).map(|c| (a[c] as i32 - b[c] as i32).unsigned_abs()).sum::<u32>() as f32).sum::<f32>()
                    / (img.width() * img.height() * 3) as f32
            };
            let best = made[pi].iter().filter(|m| (m.1, m.2) == (x, y)).map(|m| (m.0, like(&r.pictures[m.0]))).min_by(|a, b| a.1.total_cmp(&b.1));
            let full = r.pictures.len() + MAX_TINTS >= MAX_PICTURES;
            let at = match best {
                Some((k, d)) if d < 6.0 || full => k,
                _ if full => continue,
                _ => {
                    r.pictures.push(img);
                    made[pi].push((r.pictures.len() - 1, x, y));
                    r.pictures.len() - 1
                }
            };
            fixed.push((at, x, y));
        }
        let s = &mut r.shots[si];
        s.fixed = fixed;
        // (moving parts that are mostly the HUD's place: they were the HUD changing)
        for part in s.parts.iter_mut() {
            part.keys.retain(|k| {
                let (x0, y0) = ((k.x - k.w * 0.5).max(0.0) as u32, (k.y - k.h * 0.5).max(0.0) as u32);
                let (x1, y1) = (((k.x + k.w * 0.5) as u32).min(w), ((k.y + k.h * 0.5) as u32).min(h));
                let (mut on, mut all) = (0u32, 0u32);
                for yy in (y0..y1).step_by(2) {
                    for xx in (x0..x1).step_by(2) {
                        all += 1;
                        on += (around.get_pixel(xx, yy)[3] > 0) as u32;
                    }
                }
                all == 0 || on * 10 < all * 6
            });
        }
        s.parts.retain(|p| !p.keys.is_empty());
    }
    drop_unused(r);
}

/// How many px of `mask` (`w` wide) are set in the box `b` (x0, y0, x1, y1, ..), and every px
/// in the box inside the smallest shape with no dents round them.
fn hull_of(mask: &[bool], w: u32, b: &(u32, u32, u32, u32, u32)) -> (usize, Vec<usize>) {
    let pts: Vec<(i32, i32)> =
        (b.1..=b.3).flat_map(|y| (b.0..=b.2).map(move |x| (x, y))).filter(|&(x, y)| mask[(y * w + x) as usize]).map(|(x, y)| (x as i32, y as i32)).collect();
    if pts.len() < 3 {
        return (pts.len(), pts.iter().map(|&(x, y)| (y as u32 * w + x as u32) as usize).collect());
    }
    let hull = convex_hull(&pts);
    let inside = |x: i32, y: i32| hull.iter().zip(hull.iter().cycle().skip(1)).all(|(a, c)| (c.0 - a.0) as i64 * (y - a.1) as i64 - (c.1 - a.1) as i64 * (x - a.0) as i64 >= 0);
    let fill = (b.1..=b.3).flat_map(|y| (b.0..=b.2).map(move |x| (x, y))).filter(|&(x, y)| inside(x as i32, y as i32)).map(|(x, y)| (y * w + x) as usize).collect();
    (pts.len(), fill)
}

/// The smallest shape with no dents round `pts`: its corners in turn.
fn convex_hull(pts: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut p = pts.to_vec();
    p.sort();
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: (i32, i32), a: (i32, i32), b: (i32, i32)| (a.0 - o.0) as i64 * (b.1 - o.1) as i64 - (a.1 - o.1) as i64 * (b.0 - o.0) as i64;
    let mut lower: Vec<(i32, i32)> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<(i32, i32)> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Scenes whose figure may be shown as a puppet (`crate::puppet`) where that's closer.
const PUPPETS: bool = true;
/// ...and the clip only when it's this much closer as a whole: a puppet clip (drawn figures
/// moved about) gains far more than this; flames or smoke that happen to fit a little don't.
const PUPPET_CLIP_GAIN: f64 = 0.85;
/// A scene is shown as a puppet only when that's this much closer to the clip (a share).
const PUPPET_GAIN: f64 = 0.8;
/// The rig moves one grid over each whole picture (a skin) instead of cut-out parts: the
/// parts' cut edges showed.
const PUPPET_SKIN: bool = true;
/// A puppet is shown as parts that each move whole (a rig), not bent.
const PUPPET_RIG: bool = true;
/// The sprites a puppet's grid may take.
const PUPPET_SPRITES: usize = 9;

/// How far each step of `v` (within the Vita's picture memory) is from the clip (`seen`).
fn step_misfits(v: &crate::vtl::Layered, seen: &[RgbaImage]) -> Vec<f64> {
    use rayon::prelude::*;
    (0..seen.len())
        .into_par_iter()
        .map(|k| {
            let made = image::imageops::resize(&v.draw(k as f32), SEEN_W, SEEN_H, image::imageops::FilterType::Triangle);
            made.pixels().zip(seen[k].pixels()).map(|(a, b)| (0..3).map(|c| (a[c] as f64 - b[c] as f64).abs()).sum::<f64>()).sum::<f64>() / (SEEN_W * SEEN_H * 3) as f64
        })
        .collect()
}

/// The scenes whose figure is closer to the clip as a puppet shown that way: the clip's figure
/// cut whole from a few frames and bent to each, the scenes' own parts left out.
fn puppet_pass(r: &mut Rebuilt, big: &[RgbaImage], cancel: &(dyn Fn() -> bool + Sync)) {
    let n = big.len();
    // (each step's scene and place in it)
    let mut at: Vec<Option<(usize, usize)>> = vec![None; n];
    for (si, s) in r.shots.iter().enumerate() {
        for (j, &k) in s.steps.iter().enumerate() {
            if (k as usize) < n {
                at[k as usize] = Some((si, j));
            }
        }
    }
    if at.iter().any(|a| a.is_none()) {
        return;
    }
    let others = r.shots.iter().map(|s| 1 + s.fixed.len() + s.overlay.len()).max().unwrap_or(1);
    let sprites = crate::vtl::SPRITES.saturating_sub(others).min(PUPPET_SPRITES);
    if sprites < 1 {
        return;
    }
    // (its pictures at their own size: they're made smaller with the rest to fit the Vita, and
    // the scenes judge whether that's still closer)
    let bytes = crate::vtl::MAX_BYTES * 4;
    let frames: Vec<&RgbaImage> = big.iter().collect();
    let scenes: Vec<crate::puppet::Scene> = r
        .shots
        .iter()
        .map(|s| crate::puppet::Scene { frames: s.steps.iter().map(|&k| k as usize).collect(), size: r.pictures[s.plate].dimensions(), path: s.path.clone() })
        .collect();
    let Some(mut pup) = crate::puppet::puppet(&frames, &scenes, sprites, bytes, cancel) else { return };
    if pup.pictures.is_empty() || cancel() {
        return;
    }
    // (taken apart into parts that each move whole, never bent: the figure keeps its shape)
    let mut rig = PUPPET_RIG.then(|| crate::puppet::rig(&pup));
    if let Some(rg) = rig.as_mut() {
        crate::puppet::settle_rig(rg, &frames);
    }
    // (skinned: each picture shown whole on one grid the rig's parts move - no joins to see)
    if PUPPET_SKIN {
        if let Some(rg) = rig.take() {
            pup.frames = crate::puppet::skinned(&rg, &pup);
        }
    }
    // (and each part bent a little where it's placed, when that's asked for)
    let rig_bends = rig.as_ref().map(|rg| crate::puppet::bend_rig(rg, &frames));
    // the clip with every scene a puppet, and as it was: each scene the closer of the two
    let with = |use_puppet: &[bool]| -> Rebuilt {
        let mut out = Rebuilt { fps: r.fps, count: r.count, shots: Vec::new(), pictures: r.pictures.clone(), seen: Vec::new() };
        let off = out.pictures.len();
        match &rig {
            Some(rg) => out.pictures.extend(rg.parts.iter().map(|p| p.0.clone())),
            None => out.pictures.extend(pup.pictures.iter().cloned()),
        }
        let plain = out.pictures.len();
        out.pictures.extend(pup.backgrounds.iter().cloned());
        for (si, s) in r.shots.iter().enumerate() {
            let mut shot = Shot { steps: s.steps.clone(), plate: s.plate, path: s.path.clone(), fixed: s.fixed.clone(), parts: s.parts.clone(), overlay: s.overlay.clone(), rigged: s.rigged, turn: s.turn };
            if use_puppet[si] && rig.is_some() {
                let rg = rig.as_ref().unwrap();
                // (each part on a layer of its own while its drawing shows: when the drawing
                // changes the old parts stay put until the step it changes at, then the new ones
                // show - nothing slides from one drawing to the other)
                let mut lay: Vec<Vec<PartKey>> = Vec::new();
                let mut grids: Vec<Vec<Vec<(f32, f32)>>> = Vec::new();
                let mut last: Vec<(usize, f32, f32, u32)> = Vec::new();
                for &k in &s.steps {
                    let list = &rg.frames[k as usize];
                    let mut taken = vec![false; last.len()];
                    let mut put: Vec<Option<usize>> = vec![None; list.len()];
                    // (the same part as the step before keeps its layer)
                    for (e, &(pi, ..)) in list.iter().enumerate() {
                        if let Some(l) = (0..last.len()).find(|&l| !taken[l] && last[l].0 == pi && last[l].3 + 1 >= k) {
                            taken[l] = true;
                            put[e] = Some(l);
                        }
                    }
                    // (a part of another drawing never takes over a layer: it would slide from
                    // where the old part was, and two drawings' parts don't line up)
                    for (e, &(pi, x, y, sc, a)) in list.iter().enumerate() {
                        // (a layer gone for a step or more takes a new part: it shows there
                        // straight away, never sliding from the old one)
                        if put[e].is_none() {
                            if let Some(l) = (0..last.len()).find(|&l| !taken[l] && last[l].3 + 1 < k) {
                                taken[l] = true;
                                put[e] = Some(l);
                            }
                        }
                        let l = match put[e] {
                            Some(l) => l,
                            None => {
                                lay.push(Vec::new());
                                grids.push(Vec::new());
                                last.push((pi, x, y, k));
                                taken.push(true);
                                last.len() - 1
                            }
                        };
                        last[l] = (pi, x, y, k);
                        let (w, h) = rg.parts[pi].0.dimensions();
                        lay[l].push(PartKey { step: k, picture: off + pi, x, y, w: w as f32 * sc, h: h as f32 * sc, angle: a });
                        if let Some(b) = &rig_bends {
                            grids[l].push(b[k as usize][e].clone());
                        }
                    }
                }
                let (tc, tr) = crate::vtl::TILE;
                shot.parts = lay
                    .into_iter()
                    .zip(grids)
                    .filter(|(l, _)| !l.is_empty())
                    .map(|(keys, points)| {
                        let bend = (points.len() == keys.len()).then(|| PartBend { cols: tc as u8, rows: tr as u8, points });
                        Part { keys, bend }
                    })
                    .collect();
                shot.rigged = 0;
                shot.plate = plain + pup.scene_bg[si];
                shot.turn = pup.turns[pup.scene_bg[si]];
                shot.path = pup.paths[si].clone();
            } else if use_puppet[si] {
                let mut keys = Vec::new();
                let mut points = Vec::new();
                for &k in &s.steps {
                    if let Some((p, g)) = &pup.frames[k as usize] {
                        let (x, y, w, h) = crate::vtl::Mesh::bounds(g);
                        keys.push(PartKey { step: k, picture: off + p, x, y, w, h, angle: 0.0 });
                        points.push(g.clone());
                    }
                }
                shot.parts = if keys.is_empty() { Vec::new() } else { vec![Part { keys, bend: Some(PartBend { cols: pup.cols as u8, rows: pup.rows as u8, points }) }] };
                shot.rigged = 0;
                // (its background without the figure, moving with the scenery behind it: the
                // figure was cut against it)
                shot.plate = plain + pup.scene_bg[si];
                shot.turn = pup.turns[pup.scene_bg[si]];
                shot.path = pup.paths[si].clone();
            }
            out.shots.push(shot);
        }
        drop_unused(&mut out);
        out
    };
    let misfits = |rb: &Rebuilt| {
        let mut v = crate::vtl::Layered::from_rebuilt(rb);
        v.fit_pictures_within(crate::vtl::MAX_BYTES);
        step_misfits(&v, &r.seen)
    };
    let ns = r.shots.len();
    let plain = misfits(&with(&vec![false; ns]));
    let all = misfits(&with(&vec![true; ns]));
    let pick: Vec<bool> = r.shots.iter().map(|s| {
        let sum = |m: &[f64]| s.steps.iter().map(|&k| m[k as usize]).sum::<f64>();
        sum(&all) < sum(&plain) * PUPPET_GAIN
    }).collect();
    if cancel() {
        return;
    }
    let chosen = with(&pick);
    let now = misfits(&chosen);
    // (the best of the three as a whole: shots each taking their own way can be worse together,
    // as they share the Vita's memory)
    let total = |m: &[f64]| m.iter().sum::<f64>();
    let all_better = total(&all) < total(&now);
    let (best, best_total) = if all_better { (with(&vec![true; ns]), total(&all)) } else { (chosen, total(&now)) };
    if best_total < total(&plain) * PUPPET_CLIP_GAIN {
        let seen = std::mem::take(&mut r.seen);
        *r = best;
        r.seen = seen;
    }
}

/// Pictures nothing shows any more left out (the rest renumbered).
fn drop_unused(r: &mut Rebuilt) {
    let mut used = vec![false; r.pictures.len()];
    for s in &r.shots {
        used[s.plate] = true;
        for f in &s.fixed {
            used[f.0] = true;
        }
        for p in s.parts.iter().chain(&s.overlay) {
            for k in &p.keys {
                used[k.picture] = true;
            }
        }
    }
    let mut to = vec![usize::MAX; used.len()];
    let mut kept = Vec::new();
    for (i, pic) in std::mem::take(&mut r.pictures).into_iter().enumerate() {
        if used[i] {
            to[i] = kept.len();
            kept.push(pic);
        }
    }
    r.pictures = kept;
    for s in r.shots.iter_mut() {
        s.plate = to[s.plate];
        for f in s.fixed.iter_mut() {
            f.0 = to[f.0];
        }
        for p in s.parts.iter_mut().chain(s.overlay.iter_mut()) {
            for k in p.keys.iter_mut() {
                k.picture = to[k.picture];
            }
        }
    }
}

/// Steps of flashes and fades given a colour over them, at most (each a small picture).
const MAX_TINTS: usize = 24;

/// The most backgrounds a clip is given (each takes memory; more of them are each kept smaller).
const MAX_SHOTS: usize = 16;
/// The fewest frames a split-off part of a scene has.
const MIN_SPLIT: usize = 4;
/// How badly (typical frame, grey levels) one background may fit its frames before the scene is
/// split.
const MISFIT: f32 = 9.0;
/// How many times better two parts of a scene must each fit their own backgrounds than the whole
/// fits one (contrast evened out) for it to be split there anyway: one scene turning slowly into
/// another (when the whole fits more than 4 levels off: one that fits well already is left be). A
/// scene with things moving all over fits about as well in parts (1 to 1.4 times).
const SPLIT_GAIN: f32 = 1.6;

/// How the camera moved from one frame to the next (small grey frames' px): what was at `p` is
/// at `z * (p - middle) + middle + (dx, dy)`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Move {
    z: f32,
    dx: f32,
    dy: f32,
}

impl Move {
    const NONE: Move = Move { z: 1.0, dx: 0.0, dy: 0.0 };
}

/// Where a frame's pixels are in the scene: scene point = `s * p + (tx, ty)` (the first frame's
/// pixels are the scene's).
#[derive(Debug, Clone, Copy)]
struct Cam {
    s: f32,
    tx: f32,
    ty: f32,
}

/// Each frame's camera from the steps between them, for frames `up` times the small grey ones.
fn cams(step: &[Move], up: f32) -> Vec<Cam> {
    let (cx, cy) = (AW as f32 * 0.5, AH as f32 * 0.5);
    let mut out = Vec::with_capacity(step.len());
    let (mut s, mut tx, mut ty) = (1.0f32, 0.0f32, 0.0f32);
    for (k, m) in step.iter().enumerate() {
        if k > 0 {
            // p_before = (p - middle - d) / z + middle
            tx += s * (cx - (cx + m.dx) / m.z);
            ty += s * (cy - (cy + m.dy) / m.z);
            s /= m.z;
        }
        out.push(Cam { s, tx: tx * up, ty: ty * up });
    }
    out
}

/// The zoom (and slide) that best puts frame `b` on frame `a`, if it's clearly better than
/// sliding alone (`left` off).
fn best_zoom(a: &[u8], b: &[u8], r: i32, left: f32) -> Option<(Move, f32)> {
    let (w, h) = (AW as i32, AH as i32);
    let (cx, cy) = (AW as f32 * 0.5, AH as f32 * 0.5);
    let mut best: Option<(Move, f32)> = None;
    for z in [0.92f32, 0.95, 0.97, 0.985, 1.015, 1.03, 1.05, 1.08] {
        for dy in -r..=r {
            for dx in -r..=r {
                let (mut sum, mut n) = (0u64, 0u64);
                for y in (2..h - 2).step_by(3) {
                    for x in (2..w - 2).step_by(3) {
                        let bx = (z * (x as f32 - cx) + cx + dx as f32) as i32;
                        let by = (z * (y as f32 - cy) + cy + dy as f32) as i32;
                        if bx < 0 || by < 0 || bx >= w || by >= h {
                            continue;
                        }
                        sum += (a[(y * w + x) as usize] as i32 - b[(by * w + bx) as usize] as i32).unsigned_abs() as u64;
                        n += 1;
                    }
                }
                if n < (w * h / 18) as u64 {
                    continue;
                }
                let e = sum as f32 / n as f32;
                if best.is_none_or(|b| e < b.1) {
                    best = Some((Move { z, dx: dx as f32, dy: dy as f32 }, e));
                }
            }
        }
    }
    best.filter(|b| b.1 < left * 0.85)
}

/// How badly one background fits these frames (small grey frames, the camera's steps between
/// them): the typical frame's average difference from the background, slid to where the camera
/// is.
fn plate_misfit(grey: &[Vec<u8>], step: &[Move]) -> f32 {
    let n = grey.len();
    if n < 2 {
        return 0.0;
    }
    let mut st = step.to_vec();
    st[0] = Move::NONE;
    let cam = cams(&st, 1.0);
    let (aw, ah) = (AW as f32, AH as f32);
    let x0 = cam.iter().map(|c| c.tx).fold(f32::MAX, f32::min);
    let y0 = cam.iter().map(|c| c.ty).fold(f32::MAX, f32::min);
    let x1 = cam.iter().map(|c| c.tx + c.s * aw).fold(f32::MIN, f32::max);
    let y1 = cam.iter().map(|c| c.ty + c.s * ah).fold(f32::MIN, f32::max);
    let (cw, ch) = (((x1 - x0).ceil() as i32).clamp(1, 4 * AW as i32), ((y1 - y0).ceil() as i32).clamp(1, 4 * AH as i32));
    let at = |c: &Cam, wx: f32, wy: f32| (((wx - c.tx) / c.s) as i32, ((wy - c.ty) / c.s) as i32);
    let mut plate = vec![0u8; (cw * ch) as usize];
    let mut vals = Vec::with_capacity(n);
    for y in 0..ch {
        for x in 0..cw {
            vals.clear();
            for (g, c) in grey.iter().zip(&cam) {
                let (fx, fy) = at(c, x0 + x as f32 + 0.5, y0 + y as f32 + 0.5);
                if fx >= 0 && fy >= 0 && fx < AW as i32 && fy < AH as i32 {
                    vals.push(g[(fy * AW as i32 + fx) as usize]);
                }
            }
            if !vals.is_empty() {
                let m = vals.len() / 2;
                plate[(y * cw + x) as usize] = *vals.select_nth_unstable(m).1;
            }
        }
    }
    let mut errs: Vec<f32> = grey
        .iter()
        .zip(&cam)
        .map(|(g, c)| {
            let (mut sum, mut cnt) = (0u32, 0u32);
            for fy in (0..AH as i32).step_by(2) {
                for fx in (0..AW as i32).step_by(2) {
                    let x = ((c.s * (fx as f32 + 0.5) + c.tx - x0) as i32).clamp(0, cw - 1);
                    let y = ((c.s * (fy as f32 + 0.5) + c.ty - y0) as i32).clamp(0, ch - 1);
                    sum += (g[(fy * AW as i32 + fx) as usize] as i32 - plate[(y * cw + x) as usize] as i32).unsigned_abs();
                    cnt += 1;
                }
            }
            sum as f32 / cnt.max(1) as f32
        })
        .collect();
    errs.sort_by(|a, b| a.total_cmp(b));
    // (the frame three quarters up: a scene mostly fitting still splits when part of it doesn't)
    errs[(n * 3 / 4).min(n - 1)]
}

/// One scene: its background, the camera's path, what stays put and the parts that move.
/// How a scene's HUD is had: found in it (one scene in the clip), only found (and nothing else
/// done: the clip's HUD is what the scenes agree on), or the clip's.
#[derive(Clone, Copy)]
enum HudMode<'a> {
    Find,
    FindOnly,
    Given(Option<&'a RgbaImage>),
}

enum Taken {
    Shot(Shot),
    Hud(Option<RgbaImage>),
}

#[allow(clippy::too_many_arguments)]
fn take_apart_shot(
    big: &[RgbaImage],
    step: &[Move],
    steps: &[u32],
    look_budget: usize,
    rig_room: usize,
    pictures: &mut Vec<RgbaImage>,
    hud: HudMode,
    progress: &dyn Fn(f32),
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Taken, String> {
    let (pw, ph) = (REBUILD_W, REBUILD_H);
    let n = big.len();
    // (worked out over its own frames, 0..n, and given the clip's steps at the end)
    let first = 0u32;
    // the camera: where each frame is in the scene (screen px)
    let k_up = (pw / AW) as f32;
    let mut st = step.to_vec();
    st[0] = Move::NONE;
    let mut cam = cams(&st, k_up);
    let moves = |f: fn(&Cam) -> f32| cam.iter().map(f).fold(f32::MIN, f32::max) - cam.iter().map(f).fold(f32::MAX, f32::min);
    let panning = moves(|c| c.tx) >= 2.0 * k_up || moves(|c| c.ty) >= 2.0 * k_up || moves(|c| c.s) > 0.02;
    if !panning {
        cam.iter_mut().for_each(|c| *c = Cam { s: 1.0, tx: 0.0, ty: 0.0 });
    }
    // (found on small greys each step is right to about 2 px here, and those add up over a
    // scene: each step is set again at full size against the frame before, so they don't)
    let greys: Vec<Vec<u8>> = if panning { big.iter().map(grey_of).collect() } else { Vec::new() };
    if panning {
        chain_cams(big, &greys, &mut cam);
    }
    // the background: each place's middle value over the frames that show it, on a grid over
    // the whole part of the scene seen (a px of it is `ps` scene px: kept to a size that's
    // quick to make)
    let (fw, fh) = (pw as f32, ph as f32);
    let x0 = cam.iter().map(|c| c.tx).fold(f32::MAX, f32::min);
    let y0 = cam.iter().map(|c| c.ty).fold(f32::MAX, f32::min);
    let x1 = cam.iter().map(|c| c.tx + c.s * fw).fold(f32::MIN, f32::max);
    let y1 = cam.iter().map(|c| c.ty + c.s * fh).fold(f32::MIN, f32::max);
    let ps = (((x1 - x0) * (y1 - y0)) / 3.0e6).sqrt().max(1.0);
    let (cw, ch) = ((((x1 - x0) / ps).ceil() as u32).max(1), (((y1 - y0) / ps).ceil() as u32).max(1));
    // (`skip`: what's left out of it, frame and screen px)
    // (rows side by side on all the cores: each px is its own middle value, so the same picture)
    let make_plate = |cam: &[Cam], skip: &(dyn Fn(usize, u32, u32) -> bool + Sync), p0: f32, p1: f32| -> Result<RgbaImage, String> {
        use rayon::prelude::*;
        let mut plate = RgbaImage::new(cw, ch);
        const BAND: u32 = 32;
        for y0b in (0..ch).step_by(BAND as usize) {
            let rows: Vec<Vec<Option<[u8; 4]>>> = (y0b..(y0b + BAND).min(ch))
                .into_par_iter()
                .map_init(
                    || [Vec::new(), Vec::new(), Vec::new()],
                    |vals: &mut [Vec<u8>; 3], y| {
                        let wy = y0 + (y as f32 + 0.5) * ps;
                        (0..cw)
                            .map(|x| {
                                let wx = x0 + (x as f32 + 0.5) * ps;
                                for v in vals.iter_mut() {
                                    v.clear();
                                }
                                for (k, (f, c)) in big.iter().zip(cam).enumerate() {
                                    let (fx, fy) = ((wx - c.tx) / c.s, (wy - c.ty) / c.s);
                                    if fx >= 0.0 && fy >= 0.0 && fx < fw && fy < fh && !skip(k, fx as u32, fy as u32) {
                                        let p = f.get_pixel(fx as u32, fy as u32);
                                        for c in 0..3 {
                                            vals[c].push(p[c]);
                                        }
                                    }
                                }
                                if vals[0].is_empty() {
                                    return None;
                                }
                                let mut px = [0u8, 0, 0, 255];
                                for c in 0..3 {
                                    let m = vals[c].len() / 2;
                                    px[c] = *vals[c].select_nth_unstable(m).1;
                                }
                                Some(px)
                            })
                            .collect()
                    },
                )
                .collect();
            for (dy, row) in rows.into_iter().enumerate() {
                for (x, px) in row.into_iter().enumerate() {
                    if let Some(px) = px {
                        plate.put_pixel(x as u32, y0b + dy as u32, image::Rgba(px));
                    }
                }
            }
            progress(p0 + (p1 - p0) * y0b as f32 / ch as f32);
            if cancel() {
                return Err("Stopped.".into());
            }
        }
        Ok(plate)
    };
    let mut plate = make_plate(&cam, &|_, _, _| false, 0.0, 0.2)?;
    // (the camera was found on small greys, to about 4 px here: each frame is now set against
    // the background to the px, and the background made again from frames that line up, so
    // what's in it is sharp instead of a faint smear of copies a few px apart)
    if panning {
        for _ in 0..2 {
            refine_cams(big, &greys, &mut cam, &plate, x0, y0, ps);
            plate = make_plate(&cam, &|_, _, _| false, 0.2, 0.3)?;
        }
    }
    // what stays put on the screen while the scene moves (a HUD, a logo): a picture of its own in
    // front, kept out of the background (made again without it) and the moving parts
    let fixed = if let HudMode::Given(m) = hud {
        m.cloned()
    } else if panning && n >= 4 {
        // (what a frame the camera has moved well away from shows at the same place in the
        // scene: scenery shows the same there, something fixed to the screen doesn't; the
        // furthest of a few such frames that still shows that place)
        // (never a flash or a fade frame: everything looks different there)
        let (bright, usual) = brightness(big.iter());
        let far: Vec<Vec<usize>> = (0..n)
            .map(|i| {
                let d = |j: usize| (cam[j].tx - cam[i].tx).abs() + (cam[j].ty - cam[i].ty).abs() + (cam[j].s - cam[i].s).abs() * fw;
                let mut o: Vec<usize> = (0..n).filter(|&j| d(j) >= 8.0 && (bright[j] - usual).abs() <= 12).collect();
                o.sort_by(|&a, &b| d(b).total_cmp(&d(a)));
                // (spread out: the furthest, then ever nearer)
                let step = (o.len() / 6).max(1);
                o.into_iter().step_by(step).take(6).collect()
            })
            .collect();
        let elsewhere = |fi: usize, x: u32, y: u32| -> Option<image::Rgba<u8>> {
            let a = cam[fi];
            let (wx, wy) = (a.s * (x as f32 + 0.5) + a.tx, a.s * (y as f32 + 0.5) + a.ty);
            far[fi].iter().find_map(|&j| {
                let b = cam[j];
                let (sx, sy) = ((wx - b.tx) / b.s, (wy - b.ty) / b.s);
                let moved = (sx - x as f32 - 0.5).abs().max((sy - y as f32 - 0.5).abs());
                (moved >= 8.0 && sx >= 0.0 && sy >= 0.0 && sx < fw && sy < fh).then(|| *big[j].get_pixel(sx as u32, sy as u32))
            })
        };
        screen_fixed(big, &bright, usual, &elsewhere)
    } else {
        None
    };
    if let HudMode::FindOnly = hud {
        return Ok(Taken::Hud(fixed));
    }
    // (kept out with a few px around it: its soft edges and shadows would leave smears)
    let around = fixed.as_ref().map(|f| grow(f, 8));
    if let Some(f) = &around {
        plate = make_plate(&cam, &|_, x, y| f.get_pixel(x, y)[3] > 0, 0.3, 0.5)?;
        // (where only the HUD was ever seen: filled in from round it, not left black)
        fill_holes(&mut plate, 24);
    }
    // what the camera follows (a figure kept near the same place on the screen while the world
    // goes by) covers the same place in the scene for much of the scene, so the background's
    // middle value there is the figure, smeared, and the figure itself would only come out
    // where it differs from that - see-through, in pieces: where it is, it's a moving part whole
    let follow = if panning && n >= 4 {
        let (bright, usual) = brightness(big.iter());
        followed(&greys, &cam, &bright, usual, pw, ph)
    } else {
        None
    };
    let on_fixed = |x: u32, y: u32| around.as_ref().is_some_and(|f| f.get_pixel(x, y)[3] > 0);
    // (where something is in a good share of the frames - someone talking to the camera, the
    // camera still - the background's middle value there is them, smeared, and what moves shows
    // only as bits where they differ from it, each from another moment: that whole place is a
    // moving part in every frame, so they're whole)
    const CELL: u32 = 4;
    let (gw, gh) = (pw / CELL, ph / CELL);
    let busy: Option<Vec<bool>> = {
        let mut hits = vec![0u32; (gw * gh) as usize];
        let mut sums = vec![0u32; (gw * gh) as usize];
        let mut frames = 0u32;
        let (bright, usual) = brightness(big.iter());
        for (fi, f) in big.iter().enumerate().filter(|(fi, _)| (bright[*fi] - usual).abs() <= 12) {
            frames += 1;
            for gy in 0..gh {
                for gx in 0..gw {
                    let (x, y) = (gx * CELL + CELL / 2, gy * CELL + CELL / 2);
                    if on_fixed(x, y) {
                        continue;
                    }
                    let c = cam[fi];
                    let px = ((c.s * (x as f32 + 0.5) + c.tx - x0) / ps) as i32;
                    let py = ((c.s * (y as f32 + 0.5) + c.ty - y0) / ps) as i32;
                    let (p, q) = (f.get_pixel(x, y), plate.get_pixel(px.clamp(0, cw as i32 - 1) as u32, py.clamp(0, ch as i32 - 1) as u32));
                    let d = (0..3).map(|c| (p[c] as i32 - q[c] as i32).abs()).sum::<i32>();
                    hits[(gy * gw + gx) as usize] += (d > 60) as u32;
                    sums[(gy * gw + gx) as usize] += d as u32;
                }
            }
        }
        // (often off it by a lot, or always off it a fair way: the middle value of something
        // moving all the time is a smear it's rarely far from)
        let m: Vec<bool> = hits.iter().zip(&sums).map(|(&h, &d)| frames >= 4 && (h * 100 >= frames * 35 || d >= frames * 70)).collect();
        let m = grow_mask(&solid_mask(&open_mask(&m, gw, gh, 1), gw, gh, 3), gw, gh, 1);
        let set = m.iter().filter(|&&b| b).count();
        (set * 100 >= m.len() && set * 5 <= m.len() * 4).then_some(m)
    };
    // (a quarter of the screen or more: something fills it - a face up close - and it's there
    // whole in every frame, however little of it a frame has far off the smear)
    let fills = busy.as_ref().is_some_and(|b| b.iter().filter(|&&b| b).count() * 4 >= b.len());
    // (there the background is one frame - the one most like the middle value - not each px's
    // middle value, which is pieces of many moments of it with seams between them)
    if let Some(b) = busy.as_ref().filter(|_| fills) {
        let cell = |x: u32, y: u32| b[((y / CELL).min(gh - 1) * gw + (x / CELL).min(gw - 1)) as usize];
        let at = |fi: usize, x: u32, y: u32| {
            let c = cam[fi];
            let px = ((c.s * (x as f32 + 0.5) + c.tx - x0) / ps) as i32;
            let py = ((c.s * (y as f32 + 0.5) + c.ty - y0) / ps) as i32;
            *plate.get_pixel(px.clamp(0, cw as i32 - 1) as u32, py.clamp(0, ch as i32 - 1) as u32)
        };
        let (bright, usual) = brightness(big.iter());
        let best = (0..n)
            .filter(|&fi| (bright[fi] - usual).abs() <= 12)
            .min_by_key(|&fi| {
                let mut d = 0u64;
                for y in (0..ph).step_by(4) {
                    for x in (0..pw).step_by(4) {
                        if cell(x, y) && !on_fixed(x, y) {
                            let (p, q) = (big[fi].get_pixel(x, y), at(fi, x, y));
                            d += (0..3).map(|c| (p[c] as i32 - q[c] as i32).unsigned_abs() as u64).sum::<u64>();
                        }
                    }
                }
                d
            });
        if let Some(k) = best {
            let c = cam[k];
            let mut put = Vec::new();
            for y in 0..ch {
                for x in 0..cw {
                    let (wx, wy) = (x0 + (x as f32 + 0.5) * ps, y0 + (y as f32 + 0.5) * ps);
                    let (fx, fy) = ((wx - c.tx) / c.s, (wy - c.ty) / c.s);
                    if fx >= 0.0 && fy >= 0.0 && fx < pw as f32 && fy < ph as f32 && cell(fx as u32, fy as u32) && !on_fixed(fx as u32, fy as u32) {
                        put.push((x, y, *big[k].get_pixel(fx as u32, fy as u32)));
                    }
                }
            }
            for (x, y, p) in put {
                plate.put_pixel(x, y, p);
            }
        }
    }
    // the moving parts: what differs from the background in each frame, each piece followed
    // only while it's there frame after frame (one piece to one piece: two figures walking side
    // by side can't swap or turn into one), its look cut out of that frame
    let behind_raw = |fi: usize, x: u32, y: u32| -> image::Rgba<u8> {
        let c = cam[fi];
        let px = ((c.s * (x as f32 + 0.5) + c.tx - x0) / ps) as i32;
        let py = ((c.s * (y as f32 + 0.5) + c.ty - y0) / ps) as i32;
        *plate.get_pixel(px.clamp(0, cw as i32 - 1) as u32, py.clamp(0, ch as i32 - 1) as u32)
    };
    // (each frame's light: the background as that frame has it, lighter, darker or tinted in a
    // fade or a flash, so the whole picture changing isn't taken for things moving)
    let lit: Vec<([f32; 3], [f32; 3])> = big
        .iter()
        .enumerate()
        .map(|(fi, f)| {
            let (mut sp, mut sq, mut spq, mut sqq, mut k) = ([0f64; 3], [0f64; 3], [0f64; 3], [0f64; 3], 0f64);
            for y in (0..ph).step_by(6) {
                for x in (0..pw).step_by(6) {
                    if on_fixed(x, y) {
                        continue;
                    }
                    let (p, q) = (f.get_pixel(x, y), behind_raw(fi, x, y));
                    for c in 0..3 {
                        let (a, b) = (p[c] as f64, q[c] as f64);
                        sp[c] += a;
                        sq[c] += b;
                        spq[c] += a * b;
                        sqq[c] += b * b;
                    }
                    k += 1.0;
                }
            }
            let mut g = [1f32; 3];
            let mut o = [0f32; 3];
            for c in 0..3 {
                let (mp, mq) = (sp[c] / k.max(1.0), sq[c] / k.max(1.0));
                let var = sqq[c] / k.max(1.0) - mq * mq;
                let gc = if var > 4.0 { ((spq[c] / k.max(1.0) - mp * mq) / var).clamp(0.3, 3.0) } else { 1.0 };
                g[c] = gc as f32;
                o[c] = (mp - gc * mq) as f32;
            }
            // (about the same light: left as it is)
            let same = (0..3).all(|c| (g[c] - 1.0).abs() < 0.06 && o[c].abs() < 6.0);
            if same { ([1.0; 3], [0.0; 3]) } else { (g, o) }
        })
        .collect();
    let behind = |fi: usize, x: u32, y: u32| -> image::Rgba<u8> {
        let q = behind_raw(fi, x, y);
        let (g, o) = lit[fi];
        image::Rgba([0, 1, 2].map(|c| (q[c] as f32 * g[c] + o[c]).round().clamp(0.0, 255.0) as u8).into_iter().chain([255]).collect::<Vec<u8>>().try_into().unwrap())
    };
    let mut runs: Vec<Run> = Vec::new();
    let mut open: Vec<usize> = Vec::new(); // the runs seen in the last frame
    let mut washed = vec![false; n]; // frames of a flash or a fade
    let mut lit_used = vec![false; n]; // frames seen in their own light
    for (fi, f) in big.iter().enumerate() {
        let mask_with = |look: &dyn Fn(u32, u32) -> image::Rgba<u8>| -> (Vec<bool>, u32) {
            let mut mask = vec![false; (pw * ph) as usize];
            let mut changed = 0u32;
            for y in 0..ph {
                for x in 0..pw {
                    if on_fixed(x, y) {
                        continue;
                    }
                    let p = f.get_pixel(x, y);
                    let q = look(x, y);
                    let d: i32 = (0..3).map(|c| (p[c] as i32 - q[c] as i32).abs()).sum();
                    mask[(y * pw + x) as usize] = d > 60;
                    changed += (d > 60) as u32;
                }
            }
            (mask, changed)
        };
        let (mut mask, mut changed) = mask_with(&|x, y| behind_raw(fi, x, y));
        // (much of it changed: when the frame's light explains most of that, it's a fade or a
        // flash, and what moves is found against the background in that light)
        let mut lit_on = false;
        if changed > pw * ph / 10 && lit[fi] != ([1.0; 3], [0.0; 3]) {
            let (m2, c2) = mask_with(&|x, y| behind(fi, x, y));
            if c2 * 3 < changed {
                (mask, changed, lit_on) = (m2, c2, true);
            }
        }
        lit_used[fi] = lit_on;
        // (a flash or a fade changes most of the picture: it isn't something moving)
        // (the parts go on through it: picked up again after, and shown where they were heading)
        // (what fills the screen isn't counted: it changes all the time without being a flash)
        let changed = match busy.as_ref().filter(|_| fills && !lit_on) {
            Some(b) => (0..ph).flat_map(|y| (0..pw).map(move |x| (x, y))).filter(|&(x, y)| mask[(y * pw + x) as usize] && !b[((y / CELL).min(gh - 1) * gw + (x / CELL).min(gw - 1)) as usize]).count() as u32,
            None => changed,
        };
        if changed > pw * ph * 2 / 5 {
            washed[fi] = true;
            continue;
        }
        // (thin lines aren't things: rain, sparks, a seam where the background is a px out)
        let mut mask = open_mask(&mask, pw, ph, 2);
        // (what the camera follows is a thing all of it, even where it looks like what the
        // background has there - which, behind it, is mostly itself; not in a fade or a flash,
        // where what's round it, cut out in that light, would get the light again over it)
        // (what fills the screen, in any light: coming close it changes the whole picture's
        // light without being a flash)
        if (!lit_on || fills) && (follow.is_some() || busy.is_some()) {
            // (the busy place only near what this frame has there: a window dragged across it
            // isn't joined to all of it, too big then to be a part)
            let near = busy.as_ref().map(|b| {
                let mut c = vec![false; b.len()];
                for y in 0..ph {
                    for x in 0..pw {
                        if mask[(y * pw + x) as usize] {
                            c[((y / CELL).min(gh - 1) * gw + (x / CELL).min(gw - 1)) as usize] = true;
                        }
                    }
                }
                // (where it differs over much of the place, it's all there: the place whole)
                let (on, all) = b.iter().zip(&c).fold((0, 0), |(o, a), (&b, &c)| (o + (b && c) as usize, a + b as usize));
                if fills || on * 10 >= all * 3 {
                    return b.clone();
                }
                let c = grow_mask(&c, gw, gh, 3);
                b.iter().zip(c).map(|(&b, c)| b && c).collect::<Vec<bool>>()
            });
            for y in 0..ph {
                for x in 0..pw {
                    let here = follow.as_ref().is_some_and(|fl| !lit_on && fl.at(fi, x, y)) || near.as_ref().is_some_and(|b| b[((y / CELL).min(gh - 1) * gw + (x / CELL).min(gw - 1)) as usize]);
                    if here && !on_fixed(x, y) {
                        mask[(y * pw + x) as usize] = true;
                    }
                }
            }
        }
        // (a thing is whole: where it happens to look like the background behind it - dark
        // clothes on dark ground - it's still there, not see-through and not split in pieces that
        // each go their own way)
        // (something filling the screen: the frame is it, all of it but what stays put on the
        // screen - what little the background shows round it would be pieces of other moments)
        let whole = if fills { (0..pw * ph).map(|i| !on_fixed(i % pw, i / pw)).collect() } else { solid_mask(&mask, pw, ph, 4) };
        let inner = shrink_mask(&whole, pw, ph, 2);
        let mut here: Vec<Seen> = Vec::new();
        let (label, found) = labelled(&whole, pw, ph);
        for (bi, blob) in found.into_iter().enumerate() {
            // (nor is anything nearly as big as the screen, unless something fills it: a face up
            // close is one thing, not the bits of it under a quarter of the screen, each from
            // another moment)
            if blob.4 < 240 || blob.4 > if fills { pw * ph } else { pw * ph / 4 } {
                continue;
            }
            // (a few px round it: what the clean-up took off its edges)
            const EDGE: u32 = 3;
            let (bx0, by0) = (blob.0.saturating_sub(EDGE), blob.1.saturating_sub(EDGE));
            let (bx1, by1) = ((blob.2 + EDGE).min(pw - 1), (blob.3 + EDGE).min(ph - 1));
            let (w, h) = (bx1 - bx0 + 1, by1 - by0 + 1);
            // (only it and its edge: another thing, or the background a px out, inside its box
            // isn't part of it - cut off at the box, it showed as a hard-edged patch)
            let own: Vec<bool> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| label[((by0 + y) * pw + bx0 + x) as usize] == bi as u32 + 1).collect();
            // (how far out each px of the edge is: 1..=EDGE)
            let mut ring = vec![0u8; (w * h) as usize];
            let mut grown = own.clone();
            for r in 1..=EDGE as u8 {
                grown = grow_mask(&grown, w, h, 1);
                for (i, &g) in grown.iter().enumerate() {
                    if g && !own[i] && ring[i] == 0 {
                        ring[i] = r;
                    }
                }
            }
            let near = grown;
            let mut look = RgbaImage::new(w, h);
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) as usize;
                    if !near[i] {
                        continue;
                    }
                    let p = f.get_pixel(bx0 + x, by0 + y);
                    let q = if lit_on { behind(fi, bx0 + x, by0 + y) } else { behind_raw(fi, bx0 + x, by0 + y) };
                    // (round its edge, as much of it as it differs from the background by: what it
                    // shows there is then never more than a few levels off either way, so its
                    // outline doesn't show - from solid inside to faint at once, a glow's edge did;
                    // and fading out to nothing over the few px round it, so a glow still well off
                    // the background where it's cut off isn't cut off in a line)
                    let d: i32 = (0..3).map(|c| (p[c] as i32 - q[c] as i32).abs()).sum();
                    let fade = (EDGE as i32 + 1 - ring[i] as i32) * 255 / (EDGE as i32 + 1);
                    let a = if own[i] && inner[((by0 + y) * pw + bx0 + x) as usize] {
                        255
                    } else {
                        (d * 255 / 60).clamp(0, 255).min(if own[i] { 255 } else { fade }) as u8
                    };
                    look.put_pixel(x, y, image::Rgba([p[0], p[1], p[2], a]));
                }
            }
            let (cx, cy) = (bx0 as f32 + w as f32 * 0.5, by0 as f32 + h as f32 * 0.5);
            here.push(Seen { fi, cx, cy, bw: w as f32, bh: h as f32, area: blob.4, look });
        }
        // each piece goes on with the run it best follows from the last frame (near where that one
        // was heading, about its size), closest pairs first, each run and piece once
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (oi, &r) in open.iter().enumerate() {
            let l = runs[r].seen.last().unwrap();
            // (frames since: more than one when a flash came between)
            let gap = (fi - l.fi) as f32;
            let (vx, vy) = match runs[r].seen.len() {
                n if n >= 2 => {
                    let p = &runs[r].seen[n - 2];
                    let t = (l.fi - p.fi).max(1) as f32;
                    ((l.cx - p.cx) / t, (l.cy - p.cy) / t)
                }
                _ => (0.0, 0.0),
            };
            for (hi, s) in here.iter().enumerate() {
                let d = (s.cx - (l.cx + vx * gap)).hypot(s.cy - (l.cy + vy * gap));
                let ratio = (s.area as f32 / l.area as f32).max(l.area as f32 / s.area as f32);
                if d < (l.bw.max(l.bh) * 0.75).max(12.0) * gap.sqrt() && ratio < 2.0 {
                    pairs.push((d, oi, hi));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut run_of: Vec<Option<usize>> = vec![None; here.len()];
        let mut taken = vec![false; open.len()];
        for (_, oi, hi) in pairs {
            if !taken[oi] && run_of[hi].is_none() {
                taken[oi] = true;
                run_of[hi] = Some(open[oi]);
            }
        }
        open.clear();
        for (s, r) in here.into_iter().zip(run_of) {
            let r = match r {
                Some(r) => r,
                None => {
                    runs.push(Run { seen: Vec::new() });
                    runs.len() - 1
                }
            };
            runs[r].seen.push(s);
            open.push(r);
        }
        if fi % 4 == 0 {
            progress(0.5 + 0.3 * fi as f32 / n as f32);
            if cancel() {
                return Err("Stopped.".into());
            }
        }
    }
    // (a piece seen once is noise unless it's big; one that keeps its place in the scene while
    // the camera moves is part of the background, which already shows it)
    let world = |s: &Seen| {
        let c = cam[s.fi];
        (c.s * s.cx + c.tx, c.s * s.cy + c.ty)
    };
    // (the background a few px out: it already shows this, the piece is only where it's a px
    // or two off - or more, where near and far things moved apart as the camera moved; most of
    // the frames like that: scenery, not something moving)
    let in_background = |s: &Seen| -> bool {
        let (w, h) = s.look.dimensions();
        let (bx0, by0) = ((s.cx - w as f32 * 0.5).round() as i32, (s.cy - h as f32 * 0.5).round() as i32);
        let solid: Vec<(u32, u32)> = s.look.enumerate_pixels().filter(|p| p.2[3] > 128).map(|p| (p.0, p.1)).step_by(2).collect();
        if solid.len() < 20 {
            return false;
        }
        let mut best = f32::MAX;
        for dy in -8..=8i32 {
            for dx in -8..=8i32 {
                let mut d = 0u64;
                for &(x, y) in &solid {
                    let (sx, sy) = (bx0 + x as i32 + dx, by0 + y as i32 + dy);
                    let (bx, by) = (sx.clamp(0, pw as i32 - 1) as u32, sy.clamp(0, ph as i32 - 1) as u32);
                    let q = if lit_used[s.fi] { behind(s.fi, bx, by) } else { behind_raw(s.fi, bx, by) };
                    let p = s.look.get_pixel(x, y);
                    d += (0..3).map(|c| (p[c] as i32 - q[c] as i32).unsigned_abs() as u64).sum::<u64>();
                }
                best = best.min(d as f32 / (solid.len() * 3) as f32);
            }
        }
        best < 14.0
    };
    runs.retain(|r| {
        if r.seen.len() < 2 && r.seen[0].area < 900 {
            return false;
        }
        if r.seen.iter().filter(|s| in_background(s)).count() * 5 >= r.seen.len() * 3 {
            return false;
        }
        if panning && r.seen.len() >= 4 {
            let (xs, ys): (Vec<f32>, Vec<f32>) = r.seen.iter().map(world).unzip();
            let spread = |v: &[f32]| v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min);
            if spread(&xs) < 4.0 && spread(&ys) < 4.0 {
                return false;
            }
        }
        true
    });
    // thin things all over the scene (rain, snow, falling sparks): too thin to be parts, and
    // the whole screen of them too big to keep; a few pieces of them at their own size, laid
    // over the screen side by side and changed each step, so it rains as it did
    const TILE_W: u32 = REBUILD_W / 4;
    const TILE_H: u32 = REBUILD_H / 4;
    const SHEETS: usize = 3;
    let thin_of = |fi: usize| -> Vec<i32> {
        // (how much lighter than the background each px is, where that's a line or a speck:
        // well over what's round it, and not by something big that changed - the edge of a
        // figure moving)
        let f = &big[fi];
        let (mut r, mut a) = (vec![0i32; (pw * ph) as usize], vec![0i32; (pw * ph) as usize]);
        for y in 0..ph {
            for x in 0..pw {
                if on_fixed(x, y) {
                    continue;
                }
                let q = if lit_used[fi] { behind(fi, x, y) } else { behind_raw(fi, x, y) };
                let d = luma(&f.get_pixel(x, y).0) - luma(&q.0);
                r[(y * pw + x) as usize] = d.max(0);
                a[(y * pw + x) as usize] = d.abs();
            }
        }
        let summed = |v: &[i32]| -> Vec<i64> {
            let mut sum = vec![0i64; ((pw + 1) * (ph + 1)) as usize];
            for y in 0..ph {
                let mut row = 0i64;
                for x in 0..pw {
                    row += v[(y * pw + x) as usize] as i64;
                    sum[((y + 1) * (pw + 1) + x + 1) as usize] = sum[(y * (pw + 1) + x + 1) as usize] + row;
                }
            }
            sum
        };
        let (sr, sa) = (summed(&r), summed(&a));
        let mean = |sum: &[i64], x: u32, y: u32, rr: u32| -> f32 {
            let (x0, y0) = (x.saturating_sub(rr), y.saturating_sub(rr));
            let (x1, y1) = ((x + rr + 1).min(pw), (y + rr + 1).min(ph));
            let at = |x: u32, y: u32| sum[(y * (pw + 1) + x) as usize];
            (at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0)) as f32 / ((x1 - x0) * (y1 - y0)) as f32
        };
        (0..pw * ph)
            .map(|i| {
                let (x, y) = (i % pw, i / pw);
                let v = r[i as usize];
                if v < 16 || (v as f32) <= mean(&sr, x, y, 4) * 3.0 || mean(&sa, x, y, 12) >= 10.0 {
                    0
                } else {
                    v
                }
            })
            .collect()
    };
    let steady: Vec<usize> = (0..n).filter(|&fi| !washed[fi]).collect();
    // (what stays: a px that's a thin light line in many of the frames is something there -
    // lettering, a lamp - not something falling through)
    let mut stays = vec![0u16; (pw * ph) as usize];
    if steady.len() >= 6 {
        for &fi in &steady {
            for (i, v) in thin_of(fi).into_iter().enumerate() {
                stays[i] += (v > 0) as u16;
            }
        }
    }
    let falling = |fi: usize| -> Vec<i32> {
        let mut t = thin_of(fi);
        for (i, v) in t.iter_mut().enumerate() {
            if stays[i] as usize * 10 > steady.len() * 3 {
                *v = 0;
            }
        }
        t
    };
    // (in most frames, and all over the screen: in most of its sixteenths)
    let mut rainy: Vec<usize> = Vec::new();
    if steady.len() >= 6 {
        for (k, &fi) in steady.iter().enumerate() {
            let t = falling(fi);
            let mut per = [0u32; 16];
            for (i, &v) in t.iter().enumerate() {
                if v > 0 {
                    per[((i as u32 / pw / TILE_H).min(3) * 4 + (i as u32 % pw / TILE_W).min(3)) as usize] += 1;
                }
            }
            if per.iter().filter(|&&c| c * 500 >= TILE_W * TILE_H).count() >= 10 && streaks(&t, pw, ph) {
                rainy.push(fi);
            }
            if rainy.len() * 10 + (steady.len() - k - 1) * 10 < steady.len() * 6 {
                break;
            }
        }
    }
    let mut sheets: Vec<RgbaImage> = Vec::new();
    if rainy.len() * 10 >= steady.len() * 6 {
        for s in 0..SHEETS {
            let fi = rainy[s * rainy.len() / SHEETS];
            let t = falling(fi);
            // (the sixteenth with the middle amount: a fair piece, not the busiest)
            let mut per: Vec<(u32, u32)> = (0..16u32)
                .map(|g| {
                    let (gx, gy) = (g % 4, g / 4);
                    let c = (0..TILE_H).flat_map(|y| (0..TILE_W).map(move |x| (x, y))).filter(|&(x, y)| t[((gy * TILE_H + y) * pw + gx * TILE_W + x) as usize] > 0).count() as u32;
                    (c, g)
                })
                .collect();
            per.sort();
            let (gx, gy) = (per[8].1 % 4, per[8].1 / 4);
            let mut img = RgbaImage::new(TILE_W, TILE_H);
            for y in 0..TILE_H {
                for x in 0..TILE_W {
                    let (sx, sy) = (gx * TILE_W + x, gy * TILE_H + y);
                    let v = t[(sy * pw + sx) as usize];
                    if v > 0 {
                        let p = big[fi].get_pixel(sx, sy);
                        img.put_pixel(x, y, image::Rgba([p[0], p[1], p[2], ((v - 8) * 255 / 40).clamp(0, 255) as u8]));
                    }
                }
            }
            sheets.push(img);
        }
    }
    let look_budget = if sheets.is_empty() { look_budget } else { look_budget.saturating_sub(SHEETS).max(2) };
    // rigged stretches: where a part turns and moves rather than being drawn again (a head
    // tilting, an arm swinging), a few pieces of one look carried step by step instead of a
    // look for each step; only where they match every step of the stretch, and only as many
    // pieces as the scene has pictures to spare
    let mut rigged: Vec<Vec<(usize, usize, crate::rig::Rig)>> = runs
        .iter()
        .map(|r| {
            if !RIG_PARTS {
                return Vec::new();
            }
            let big_enough = r.seen.iter().filter(|s| s.look.width() * s.look.height() >= RIG_LEAST).count() >= crate::rig::MIN_STEPS;
            // (a part that keeps its look is shown exactly by one picture moved about: rigging
            // it could only lose; only one whose look changes most of the time is tried)
            let changes = r.seen.iter().filter(|s| look_distance(&r.seen[0].look, &s.look).is_none_or(|d| d > 8.0)).count() * 2 >= r.seen.len();
            if !big_enough || !changes {
                return Vec::new();
            }
            let seen: Vec<crate::rig::Seen> = r.seen.iter().map(|s| crate::rig::Seen { frame: &big[s.fi], cx: s.cx, cy: s.cy, look: &s.look }).collect();
            crate::rig::stretches(&seen, cancel)
        })
        .collect();
    if cancel() {
        return Err("Stopped.".into());
    }
    // (too many pieces for the scene's pictures: the shortest stretches go back to looks)
    let pieces_in = |rg: &Vec<Vec<(usize, usize, crate::rig::Rig)>>| rg.iter().flatten().map(|s| s.2.pieces.len() + s.2.backdrop.is_some() as usize).sum::<usize>();
    // (the pieces may take up to `rig_room` pictures; the looks keep their budget less what
    // the pieces take beyond the extra room)
    while pieces_in(&rigged) + 2 > rig_room.max(look_budget) && pieces_in(&rigged) > 0 {
        let (ri, si) = rigged.iter().enumerate().flat_map(|(ri, v)| v.iter().enumerate().map(move |(si, s)| ((ri, si), s.1 - s.0))).min_by_key(|x| x.1).unwrap().0;
        rigged[ri].remove(si);
    }
    let rig_pictures = pieces_in(&rigged);
    let look_budget = look_budget.saturating_sub(rig_pictures.saturating_sub(rig_room.saturating_sub(look_budget))).max(2);
    let is_rigged = |ri: usize, k: usize| rigged[ri].iter().any(|s| k >= s.0 && k < s.1);
    // the looks: alike ones (any part, any frame) share one picture; when there'd be more than
    // the scene has room for, "alike" is taken more loosely until they fit, so a look is always
    // shown with one near it (never another way round or another pose picked by size alone)
    let all: Vec<(usize, usize)> = runs.iter().enumerate().flat_map(|(ri, r)| (0..r.seen.len()).map(move |k| (ri, k))).filter(|&(ri, k)| !is_rigged(ri, k)).collect();
    let look = |&(ri, k): &(usize, usize)| &runs[ri].seen[k].look;
    let mut order = all.clone();
    order.sort_by_key(|i| std::cmp::Reverse(look(i).width() * look(i).height()));
    let mut thr = 8.0f32;
    let (leaders, assign) = loop {
        let mut leaders: Vec<(usize, usize)> = Vec::new();
        let mut assign = std::collections::HashMap::new();
        for i in &order {
            let best = leaders
                .iter()
                .enumerate()
                .filter_map(|(li, l)| look_distance(look(l), look(i)).map(|d| (d, li)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match best {
                Some((d, li)) if d <= thr => {
                    assign.insert(*i, li);
                }
                _ => {
                    assign.insert(*i, leaders.len());
                    leaders.push(*i);
                }
            }
        }
        if leaders.len() <= look_budget || thr * 1.3 > LIKE_MOST {
            break (leaders, assign);
        }
        thr *= 1.3;
        if cancel() {
            return Err("Stopped.".into());
        }
    };
    // (still too many: the looks shown most keep a picture; the rest show their nearest kept one
    // of about their size, or not at all for that frame)
    let mut uses = vec![0u64; leaders.len()];
    for (i, &li) in &assign {
        let l = look(i);
        uses[li] += (l.width() * l.height()) as u64;
    }
    let mut rank: Vec<usize> = (0..leaders.len()).collect();
    rank.sort_by_key(|&li| std::cmp::Reverse(uses[li]));
    let kept: std::collections::HashSet<usize> = rank.iter().take(look_budget).copied().collect();
    let mut picture_of = std::collections::HashMap::new();
    for &li in rank.iter().take(look_budget) {
        pictures.push(look(&leaders[li]).clone());
        picture_of.insert(li, pictures.len() - 1);
    }
    progress(0.85);
    let mut parts = Vec::new();
    let mut part_run: Vec<usize> = Vec::new();
    for (ri, r) in runs.iter().enumerate() {
        let mut keys = Vec::new();
        for (k, s) in r.seen.iter().enumerate() {
            let Some(&li) = assign.get(&(ri, k)) else { continue };
            let li = if kept.contains(&li) {
                Some(li)
            } else {
                kept.iter()
                    .filter_map(|&o| look_distance(look(&leaders[o]), &s.look).map(|d| (d, o)))
                    .filter(|x| x.0 <= LIKE_MOST)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|x| x.1)
            };
            let Some(li) = li else { continue };
            let picture = picture_of[&li];
            // (shown at its own size round where the part is now: never stretched to this
            // frame's outline)
            let (lw, lh) = pictures[picture].dimensions();
            // (through the frames of a flash between: on its way from here to there, as it was)
            if let Some(prev) = keys.last().copied() {
                let PartKey { step: ps0, x: px0, y: py0, .. } = prev;
                let to = first + s.fi as u32;
                for st in ps0 + 1..to {
                    let f = (st - ps0) as f32 / (to - ps0) as f32;
                    keys.push(PartKey { step: st, x: px0 + (s.cx - px0) * f, y: py0 + (s.cy - py0) * f, ..prev });
                }
            }
            keys.push(PartKey { step: first + s.fi as u32, picture, x: s.cx, y: s.cy, w: lw as f32, h: lh as f32, angle: 0.0 });
        }
        // (a flash or a fade just before it's first seen, or just after it's last seen: it's
        // there through it too, going the way it was going)
        if let (Some(&k0), Some(&k1)) = (keys.first(), keys.last()) {
            let vel = |a: &PartKey, b: &PartKey| {
                let t = (b.step as f32 - a.step as f32).max(1.0);
                ((b.x - a.x) / t, (b.y - a.y) / t)
            };
            let (v0, v1) = match keys.len() {
                l if l >= 2 => (vel(&keys[0], &keys[1.min(l - 1)]), vel(&keys[l - 2], &keys[l - 1])),
                _ => ((0.0, 0.0), (0.0, 0.0)),
            };
            let mut before = Vec::new();
            let mut st = k0.step as i64 - first as i64 - 1;
            while st >= 0 && washed[st as usize] {
                let d = (st + first as i64 - k0.step as i64) as f32;
                before.push(PartKey { step: first + st as u32, x: k0.x + v0.0 * d, y: k0.y + v0.1 * d, ..k0 });
                st -= 1;
            }
            before.reverse();
            let mut st = (k1.step - first) as usize + 1;
            while st < n && washed[st] {
                let d = (st as u32 + first - k1.step) as f32;
                keys.push(PartKey { step: first + st as u32, x: k1.x + v1.0 * d, y: k1.y + v1.1 * d, ..k1 });
                st += 1;
            }
            if !before.is_empty() {
                before.extend(keys);
                keys = before;
            }
        }
        if !keys.is_empty() {
            parts.push(Part { keys, bend: None });
            part_run.push(ri);
        }
        // its rigged stretches: each piece a part of its own, turned and moved each step
        for (a, b, rig) in &rigged[ri] {
            if let Some((img, x, y, w, h)) = &rig.backdrop {
                pictures.push(img.clone());
                let picture = pictures.len() - 1;
                let keys = (*a..*b).map(|k| PartKey { step: first + r.seen[k].fi as u32, picture, x: *x, y: *y, w: *w, h: *h, angle: 0.0 }).collect();
                parts.push(Part { keys, bend: None });
            }
            for (pi, piece) in rig.pieces.iter().enumerate() {
                pictures.push(piece.picture.clone());
                let picture = pictures.len() - 1;
                let (pw0, ph0) = piece.picture.dimensions();
                let keys = (*a..*b)
                    .map(|k| {
                        let m = rig.at[k - a][pi];
                        let (x, y) = m.ap((piece.cx, piece.cy));
                        let sc = m.scale();
                        PartKey { step: first + r.seen[k].fi as u32, picture, x, y, w: pw0 as f32 * sc, h: ph0 as f32 * sc, angle: m.angle() }
                    })
                    .collect();
                parts.push(Part { keys, bend: None });
            }
        }
    }
    // the background on the screen at each frame: its middle and size
    let (sw, sh) = (cw as f32 * ps, ch as f32 * ps);
    let path: Vec<(f32, f32, f32, f32)> = cam.iter().map(|c| ((x0 + sw * 0.5 - c.tx) / c.s, (y0 + sh * 0.5 - c.ty) / c.s, sw / c.s, sh / c.s)).collect();
    pictures.push(plate);
    let plate = pictures.len() - 1;
    let fixed: Vec<(usize, i32, i32)> = fixed
        .and_then(crop_to_content)
        .map(|(img, x, y)| {
            pictures.push(img);
            (pictures.len() - 1, x as i32, y as i32)
        })
        .into_iter()
        .collect();
    // (each sixteenth of the screen shows one of them each step, a different one from the
    // sixteenths beside it)
    let first_sheet = pictures.len();
    let n_sheets = sheets.len();
    pictures.extend(sheets);
    let mut overlay = Vec::new();
    if n_sheets > 0 {
        let (bright, usual) = brightness(big.iter());
        for g in 0..16u32 {
            let (gx, gy) = (g % 4, g / 4);
            // (not through a bright flash: there it was hardly to be seen, and drawn dark over
            // the flash's light it would show; through a fade it was)
            let keys = (0..n)
                .filter(|&fi| bright[fi] - usual < 30)
                .map(|fi| PartKey {
                    step: first + fi as u32,
                    picture: first_sheet + (fi + gx as usize + 2 * gy as usize) % n_sheets,
                    x: (gx * TILE_W + TILE_W / 2) as f32,
                    y: (gy * TILE_H + TILE_H / 2) as f32,
                    w: TILE_W as f32,
                    h: TILE_H as f32,
                    angle: 0.0,
                })
                .collect();
            overlay.push(Part { keys, bend: None });
        }
    }
    if BEND_PARTS {
        bend_parts(&mut parts, &part_run, &runs, big, &pictures[..], first, 1 + fixed.len() + overlay.len(), cancel);
    }
    progress(1.0);
    for p in parts.iter_mut().chain(overlay.iter_mut()) {
        for k in p.keys.iter_mut() {
            k.step = steps[(k.step as usize).min(n - 1)];
        }
    }
    Ok(Taken::Shot(Shot { steps: steps.to_vec(), plate, path, fixed, parts, overlay, rigged: rig_pictures, turn: 0.0 }))
}

/// A part seen at one step of a scene: the frame, its centre and box, and its look there.
struct Seen {
    fi: usize,
    cx: f32,
    cy: f32,
    bw: f32,
    bh: f32,
    area: u32,
    look: RgbaImage,
}

/// A part followed from step to step.
struct Run {
    seen: Vec<Seen>,
}

/// Parts are bent (crate::bend) where that matches their looks better.
const BEND_PARTS: bool = true;
/// The least a picture covers (px) for its part to be bent: smaller ones gain nothing from it.
const BEND_LEAST: u32 = 64 * 64;
/// A step's bent grid is kept only when it's this much closer to the look than unbent.
const BEND_GAIN: f32 = 0.85;
/// ...and no 32 px block of the screen gets more than this much worse (mean colour difference).
const BEND_WORST: f32 = 1.0;
/// A part's pictures are fewer where another of them, bent, shows a step well enough instead.
const MERGE_PICTURES: bool = false;
/// Well enough: its mean cost against the frame (colour difference summed over r, g, b; 300
/// where the part shows and it doesn't)...
const MERGE_MEAN: f32 = 30.0;
/// ...and no 32 px block more than this much worse than the step's own picture.
const MERGE_WORST: f32 = 60.0;

/// Bends the parts that gain most from it, within the sprites the scene has left (each cell is
/// a sprite; `others` are what the scene shows besides its parts). Each real step of a part (one
/// it was seen at, not one carried through a flash) gets the grid that lays its picture best
/// over the frame, kept only where that's clearly closer to the part's look there; every other
/// key gets the grid flat over its box, as it's shown now.
#[allow(clippy::too_many_arguments)]
fn bend_parts(parts: &mut [Part], part_run: &[usize], runs: &[Run], big: &[RgbaImage], pictures: &[RgbaImage], first: u32, others: usize, cancel: &(dyn Fn() -> bool + Sync)) {
    use crate::bend::{judge, Bendable, Costs};
    use rayon::prelude::*;
    let mut free = crate::vtl::SPRITES.saturating_sub(others + parts.len()) as i64;
    if free < 1 {
        return;
    }
    // (a part's own sprite and the free ones: its tiles)
    let cap = free as usize + 1;
    let small: std::collections::HashMap<usize, RgbaImage> = {
        let fis: Vec<usize> = part_run.iter().flat_map(|&ri| runs[ri].seen.iter().map(|s| s.fi)).collect();
        { let mut fis = fis; fis.sort_unstable(); fis.dedup(); fis }.into_par_iter().map(|fi| (fi, image::imageops::resize(&big[fi], big[fi].width() / 2, big[fi].height() / 2, image::imageops::FilterType::Triangle))).collect()
    };
    let merge_mean: f32 = MERGE_MEAN;
    let merge_worst: f32 = MERGE_WORST;
    struct Tried {
        bend: PartBend,
        gain: f64,
        /// with other pictures bent in place of some: each key's picture, and the grids
        merged: Option<(Vec<usize>, PartBend)>,
    }
    let tried: Vec<Option<Tried>> = parts
        .par_iter()
        .enumerate()
        .map(|(pi, part)| {
            if cancel() {
                return None;
            }
            let r = &runs[*part_run.get(pi)?];
            let (bw, bh) = part.keys.iter().map(|k| pictures[k.picture].dimensions()).max_by_key(|d| d.0 * d.1)?;
            if bw * bh < BEND_LEAST {
                return None;
            }
            let (cols, rows) = crate::bend::grid_for(bw as f32, bh as f32, cap.min(1));
            if cols * rows < 2 {
                return None;
            }
            let by_step: std::collections::HashMap<u32, &Seen> = r.seen.iter().map(|s| (first + s.fi as u32, s)).collect();
            let mut prep: std::collections::HashMap<usize, Bendable> = std::collections::HashMap::new();
            for k in &part.keys {
                prep.entry(k.picture).or_insert_with(|| Bendable::new(&pictures[k.picture], cols, rows));
            }
            // (only a step it was seen at, shown where it was seen)
            let seen_at = |k: &PartKey| by_step.get(&k.step).copied().filter(|s| (s.cx - k.x).abs() < 0.01 && (s.cy - k.y).abs() < 0.01);
            let mut gain = 0f64;
            let mut own_cost: Vec<Option<Costs>> = vec![None; part.keys.len()];
            let points: Vec<Vec<(f32, f32)>> = part
                .keys
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let b = &prep[&k.picture];
                    let flat = b.flat(k.x, k.y, k.w, k.h);
                    let Some(s) = seen_at(k) else { return flat };
                    let g = b.fit(&small[&s.fi], &big[s.fi], &flat);
                    // (judged as the check of the whole clip does: against the frame, block by
                    // block, never worse anywhere)
                    let (m0, m1, worst) = b.compare(&flat, &g, &s.look, s.cx, s.cy, &big[s.fi]);
                    let keep = m1 < m0 * BEND_GAIN && worst < BEND_WORST;
                    let g = if keep { g } else { flat };
                    if keep {
                        gain += (m0 - m1) as f64 * (s.look.width() * s.look.height()) as f64;
                    }
                    own_cost[i] = Some(b.costs(&g, &s.look, s.cx, s.cy, &big[s.fi]));
                    g
                })
                .collect();
            let bend = PartBend { cols: cols as u8, rows: rows as u8, points };
            // fewer pictures: one whose every step another of the part's pictures, bent, shows
            // well enough goes (least used first); what that frees makes every picture sharper
            let mut pics: Vec<usize> = part.keys.iter().map(|k| k.picture).collect();
            let mut grids = bend.points.clone();
            let mut costs = own_cost.clone();
            let mut distinct: Vec<usize> = pics.clone();
            distinct.sort_unstable();
            distinct.dedup();
            let mut merged_any = false;
            if MERGE_PICTURES && distinct.len() > 1 {
                let uses = |pics: &[usize], p: usize| pics.iter().filter(|&&q| q == p).count();
                let mut order = distinct.clone();
                order.sort_by_key(|&p| (uses(&pics, p), p));
                for &p in &order {
                    let mine: Vec<usize> = (0..pics.len()).filter(|&i| pics[i] == p).collect();
                    if mine.is_empty() || mine.iter().any(|&i| costs[i].is_none()) {
                        continue;
                    }
                    let alive: Vec<usize> = distinct.iter().copied().filter(|&q| q != p && uses(&pics, q) > 0).collect();
                    // (each of its keys: the best other picture bent there, if good enough)
                    let mut swaps: Vec<(usize, usize, Vec<(f32, f32)>, Costs)> = Vec::new();
                    for &i in &mine {
                        let k = &part.keys[i];
                        let s = seen_at(k).unwrap();
                        let own = costs[i].as_ref().unwrap();
                        let (pw, ph) = pictures[p].dimensions();
                        let best = alive
                            .iter()
                            .filter_map(|&q| {
                                let b = &prep[&q];
                                let (qw, qh) = pictures[q].dimensions();
                                let flat = b.flat(k.x, k.y, k.w * qw as f32 / pw as f32, k.h * qh as f32 / ph as f32);
                                // (from its neighbour's grid when that shows q: the drawing moves on from there)
                                let start = [i.wrapping_sub(1), i + 1].into_iter().filter(|&j| j < pics.len() && pics[j] == q).map(|j| grids[j].clone()).next().unwrap_or(flat.clone());
                                let g = b.fit(&small[&s.fi], &big[s.fi], &start);
                                let c = b.costs(&g, &s.look, s.cx, s.cy, &big[s.fi]);
                                let (_, m, worst) = judge(own, &c);
                                (m <= merge_mean && worst <= merge_worst).then_some((m, q, g, c))
                            })
                            .min_by(|a, b| a.0.total_cmp(&b.0));
                        match best {
                            Some((_, q, g, c)) => swaps.push((i, q, g, c)),
                            None => break,
                        }
                    }
                    if swaps.len() == mine.len() {
                        for (i, q, g, c) in swaps {
                            pics[i] = q;
                            grids[i] = g;
                            costs[i] = Some(c);
                        }
                        merged_any = true;
                    }
                }
            }
            let merged = merged_any.then(|| (pics, PartBend { cols: cols as u8, rows: rows as u8, points: grids }));
            (gain > 0.0 || merged.is_some()).then_some(Tried { bend, gain, merged })
        })
        .collect();
    // (parts with fewer pictures first: they need their grids)
    let mut order: Vec<usize> = (0..parts.len()).filter(|&i| tried[i].is_some()).collect();
    let rank = |i: usize| {
        let t = tried[i].as_ref().unwrap();
        (t.merged.is_some(), t.gain)
    };
    order.sort_by(|&a, &b| {
        let (ma, ga) = rank(a);
        let (mb, gb) = rank(b);
        mb.cmp(&ma).then(gb.total_cmp(&ga)).then(a.cmp(&b))
    });
    for pi in order {
        let t = tried[pi].as_ref().unwrap();
        let extra = crate::vtl::sprites_for(t.bend.cols as usize, t.bend.rows as usize) as i64 - 1;
        if extra > free {
            continue;
        }
        free -= extra;
        if let Some((pics, bend)) = &t.merged {
            for (k, &p) in parts[pi].keys.iter_mut().zip(pics) {
                k.picture = p;
            }
            parts[pi].bend = Some(bend.clone());
        } else if t.gain > 0.0 {
            parts[pi].bend = Some(t.bend.clone());
        } else {
            free += extra;
        }
    }
}

/// Rigged parts (crate::rig) are taken apart only when this is on. Off for now: on hand-drawn
/// clips the pieces match each step's look only roughly (each frame is drawn again, not moved),
/// and on the test clips, guarded so nothing comes out worse, it gains little (a fire's flames
/// placed better, with a hard edge left by its glow).
const RIG_PARTS: bool = false;

/// The least a part's look covers (px) for it to be rigged: smaller things gain nothing from it.
const RIG_LEAST: u32 = 64 * 64;

/// The most pictures a layered video has: each is a picture object of the home screen's own
/// (about 1.3 KB of its memory besides the pixels), so hundreds would be too many.
pub const MAX_PICTURES: usize = 128;

/// The most two looks can differ (look_distance) and still be shown with one picture: looser,
/// another thing's picture showed in its place (a head where the ground was).
const LIKE_MOST: f32 = 24.0;

/// How different two looks of a part are, pixel for pixel (average, 0..255; None: their sizes
/// are too far apart to be the same).
fn look_distance(a: &RgbaImage, b: &RgbaImage) -> Option<f32> {
    let (aw, ah) = a.dimensions();
    let (bw, bh) = b.dimensions();
    if (aw as i32 - bw as i32).abs() > (aw.max(bw) / 5 + 2) as i32 || (ah as i32 - bh as i32).abs() > (ah.max(bh) / 5 + 2) as i32 {
        return None;
    }
    let (w, h) = (aw.min(bw).min(48), ah.min(bh).min(48));
    let sa = image::imageops::resize(a, w, h, image::imageops::FilterType::Triangle);
    let sb = image::imageops::resize(b, w, h, image::imageops::FilterType::Triangle);
    let d: u64 = sa.pixels().zip(sb.pixels()).map(|(p, q)| (0..4).map(|c| (p[c] as i32 - q[c] as i32).unsigned_abs() as u64).sum::<u64>()).sum();
    Some(d as f32 / (w * h * 4) as f32)
}

/// What stays the same on the screen while the scene behind moves (`None`: too little of it):
/// kept where at least four in five frames show (nearly) the same colour as their middle value
/// and the same place in the scene looks different where the camera has moved well away from it
/// (`elsewhere`: so a flat colour the camera passes over isn't taken), in pieces big enough to be
/// something.
fn screen_fixed(frames: &[RgbaImage], bright: &[i32], usual: i32, elsewhere: &dyn Fn(usize, u32, u32) -> Option<image::Rgba<u8>>) -> Option<RgbaImage> {
    let (w, h) = frames[0].dimensions();
    let mut out = RgbaImage::new(w, h);
    let mut mask = vec![false; (w * h) as usize];
    let mut med = vec![[0u8; 3]; (w * h) as usize];
    let mut vals: [Vec<u8>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    // (frames much lighter or darker than most, a flash or a fade, don't count: the HUD looks
    // different in them too)
    let steady: Vec<usize> = (0..frames.len()).filter(|&i| (bright[i] - usual).abs() <= 12).collect();
    if steady.len() < 4 {
        return None;
    }
    for y in 0..h {
        for x in 0..w {
            for v in &mut vals {
                v.clear();
            }
            for f in steady.iter().map(|&i| &frames[i]) {
                let p = f.get_pixel(x, y);
                for c in 0..3 {
                    vals[c].push(p[c]);
                }
            }
            let mut m = [0u8; 3];
            for c in 0..3 {
                let k = vals[c].len() / 2;
                m[c] = *vals[c].select_nth_unstable(k).1;
            }
            med[(y * w + x) as usize] = m;
            let same = steady.iter().map(|&i| &frames[i]).filter(|f| {
                let p = f.get_pixel(x, y);
                (0..3).map(|c| (p[c] as i32 - m[c] as i32).abs()).sum::<i32>() <= 24
            });
            let (mut asked, mut unlike) = (0usize, 0usize);
            for &fi in &steady {
                if let Some(q) = elsewhere(fi, x, y) {
                    asked += 1;
                    unlike += ((0..3).map(|c| (q[c] as i32 - m[c] as i32).abs()).sum::<i32>() > 60) as usize;
                }
            }
            let same = same.count();
            if same * 5 >= steady.len() * 4 && asked >= 3 && unlike * 2 >= asked {
                mask[(y * w + x) as usize] = true;
                out.put_pixel(x, y, image::Rgba([m[0], m[1], m[2], 255]));
            }
        }
    }
    // (only pieces of some size: a flat colour the camera passes over isn't a HUD)
    let mut keep = vec![false; mask.len()];
    for b in blobs(&mask, w, h, 320) {
        for y in b.1..=b.3 {
            for x in b.0..=b.2 {
                keep[(y * w + x) as usize] = true;
            }
        }
    }
    let mut on: Vec<bool> = (0..mask.len()).map(|i| keep[i] && mask[i]).collect();
    // (what a HUD encloses is the HUD too: a map turning inside its ring would otherwise be
    // taken for things moving in the scene and break into blotches; it shows as it mostly is)
    for i in enclosed(&on, w, h, 4, (w * h / 20) as usize) {
        on[i] = true;
        let m = med[i];
        out.put_pixel(i as u32 % w, i as u32 / w, image::Rgba([m[0], m[1], m[2], 255]));
    }
    let mut any = 0u32;
    for (i, p) in out.pixels_mut().enumerate() {
        if !on[i] {
            *p = image::Rgba([0, 0, 0, 0]);
        } else {
            any += 1;
        }
    }
    // (most of the screen staying put means the camera didn't really move)
    (any >= 320 && any < w * h / 3).then_some(out)
}

/// The px a mask (w x h) encloses: holes in it once its gaps up to `gap` px are closed, each at
/// most `most` px (a bigger one isn't inside something), with the closed gaps round them.
fn enclosed(mask: &[bool], w: u32, h: u32, gap: i32, most: usize) -> Vec<usize> {
    let (wi, hi) = (w as i32, h as i32);
    let near = |m: &[bool], x: i32, y: i32| -> bool {
        (-gap..=gap).any(|dy| (-gap..=gap).any(|dx| {
            let (u, v) = (x + dx, y + dy);
            u >= 0 && v >= 0 && u < wi && v < hi && m[(v * wi + u) as usize]
        }))
    };
    // (only round the mask's pieces: the rest of the screen can't be enclosed)
    let (mut x0, mut y0, mut x1, mut y1) = (wi, hi, -1, -1);
    for (i, _) in mask.iter().enumerate().filter(|(_, &m)| m) {
        let (x, y) = (i as i32 % wi, i as i32 / wi);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    if x1 < 0 {
        return Vec::new();
    }
    let mut closed = mask.to_vec();
    for y in (y0 - gap).max(0)..(y1 + gap + 1).min(hi) {
        for x in (x0 - gap).max(0)..(x1 + gap + 1).min(wi) {
            if !mask[(y * wi + x) as usize] && near(mask, x, y) {
                closed[(y * wi + x) as usize] = true;
            }
        }
    }
    // what can't be reached from the screen's edge without crossing the closed mask, a piece at a time
    let mut seen = closed.clone();
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut piece = Vec::new();
    for start in 0..mask.len() {
        if seen[start] {
            continue;
        }
        let mut edge = false;
        piece.clear();
        stack.push(start);
        seen[start] = true;
        while let Some(i) = stack.pop() {
            piece.push(i);
            let (x, y) = (i as i32 % wi, i as i32 / wi);
            edge |= x == 0 || y == 0 || x == wi - 1 || y == hi - 1;
            for (u, v) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if u >= 0 && v >= 0 && u < wi && v < hi && !seen[(v * wi + u) as usize] {
                    seen[(v * wi + u) as usize] = true;
                    stack.push((v * wi + u) as usize);
                }
            }
        }
        if !edge && piece.len() <= most {
            out.extend_from_slice(&piece);
        }
    }
    // (and the gaps closed next to a hole)
    let mut hole = vec![false; mask.len()];
    for &i in &out {
        hole[i] = true;
    }
    for i in 0..mask.len() {
        if closed[i] && !mask[i] && near(&hole, i as i32 % wi, i as i32 / wi) {
            out.push(i);
        }
    }
    out
}

/// Each frame's place in the scene moved by up to 8 px (scene px) to where it best matches the
/// frame before (already set), judged on the nine tenths that match best.
fn chain_cams(big: &[RgbaImage], greys: &[Vec<u8>], cam: &mut [Cam]) {
    let (fw, fh) = big[0].dimensions();
    let pts: Vec<(u32, u32)> = (8..fh - 8).step_by(4).flat_map(|y| (8..fw - 8).step_by(4).map(move |x| (x, y))).collect();
    for i in 1..big.len() {
        let (prev, cur) = (&greys[i - 1], &greys[i]);
        let (a, b) = (cam[i - 1], cam[i]);
        let mut best = (0.0f32, 0.0f32, f32::MAX);
        for dy in -8..=8i32 {
            for dx in -8..=8i32 {
                let mut hist = [0u32; 256];
                let mut n = 0u32;
                for &(x, y) in &pts {
                    {
                        let wx = b.s * (x as f32 + 0.5) + b.tx + dx as f32;
                        let wy = b.s * (y as f32 + 0.5) + b.ty + dy as f32;
                        let (px, py) = ((wx - a.tx) / a.s, (wy - a.ty) / a.s);
                        if px < 0.0 || py < 0.0 || px >= fw as f32 || py >= fh as f32 {
                            continue;
                        }
                        let q = prev[(py as u32 * fw + px as u32) as usize];
                        let g = cur[(y * fw + x) as usize];
                        hist[(g as i32 - q as i32).unsigned_abs() as usize] += 1;
                        n += 1;
                    }
                }
                if n < 200 {
                    continue;
                }
                let fit = trimmed_mean(&hist, n) + 0.01 * (dx.abs() + dy.abs()) as f32;
                if fit < best.2 {
                    best = (dx as f32, dy as f32, fit);
                }
            }
        }
        // (the rest of the frames move with it: what was found between them stays)
        for c in cam[i..].iter_mut() {
            c.tx += best.0;
            c.ty += best.1;
        }
    }
}

/// Each frame's place in the scene moved by up to 4 px (scene px) to where it best matches the
/// background `plate` (made from `cam`; a px of it is `ps` scene px, its corner at x0, y0),
/// judged on the nine tenths that match best (what moves isn't in the background).
fn refine_cams(big: &[RgbaImage], greys: &[Vec<u8>], cam: &mut [Cam], plate: &RgbaImage, x0: f32, y0: f32, ps: f32) {
    let (pw, ph) = (plate.width() as i32, plate.height() as i32);
    let pg = grey_of(plate);
    let (fw, fh) = big[0].dimensions();
    // (every 4th px of the frame, its grey)
    let all: Vec<(u32, u32)> = (8..fh - 8).step_by(4).flat_map(|y| (8..fw - 8).step_by(4).map(move |x| (x, y))).collect();
    for (g, c) in greys.iter().zip(cam.iter_mut()) {
        let pts: Vec<(f32, f32, u8)> = all.iter().map(|&(x, y)| (x as f32 + 0.5, y as f32 + 0.5, g[(y * fw + x) as usize])).collect();
        let mut best = (0.0f32, 0.0f32, f32::MAX);
        for dy in -4..=4i32 {
            for dx in -4..=4i32 {
                let mut hist = [0u32; 256];
                let mut n = 0u32;
                for &(x, y, g) in &pts {
                    let px = ((c.s * x + c.tx + dx as f32 - x0) / ps) as i32;
                    let py = ((c.s * y + c.ty + dy as f32 - y0) / ps) as i32;
                    if px < 0 || py < 0 || px >= pw || py >= ph {
                        continue;
                    }
                    let q = pg[(py * pw + px) as usize];
                    if plate.get_pixel(px as u32, py as u32)[3] == 0 {
                        continue;
                    }
                    hist[(g as i32 - q as i32).unsigned_abs() as usize] += 1;
                    n += 1;
                }
                if n < 200 {
                    continue;
                }
                let fit = trimmed_mean(&hist, n) + 0.01 * (dx.abs() + dy.abs()) as f32;
                if fit < best.2 {
                    best = (dx as f32, dy as f32, fit);
                }
            }
        }
        c.tx += best.0;
        c.ty += best.1;
    }
}

/// Where in each frame something the camera follows is (see `followed`).
struct Followed {
    gw: u32,
    masks: Vec<Vec<bool>>,
}

/// The side of the squares `followed` judges (px).
const FOLLOW_CELL: u32 = 4;

impl Followed {
    fn at(&self, k: usize, x: u32, y: u32) -> bool {
        self.masks[k].get(((y / FOLLOW_CELL) * self.gw + x / FOLLOW_CELL) as usize).copied().unwrap_or(false)
    }
}

/// What the camera follows, frame by frame (full-size greys, each frame's camera and
/// brightness; w x h px): it stays where it was on the screen while the scenery moves by, so
/// a square of a frame that a nearby frame the camera has moved well from shows alike at the
/// same place on the screen, and not where the camera took the scene, is on it. Plain squares
/// (alike both ways) and moving things (alike neither way) aren't. None if nothing is.
fn followed(greys: &[Vec<u8>], cam: &[Cam], bright: &[i32], usual: i32, w: u32, h: u32) -> Option<Followed> {
    let n = greys.len();
    let (gw, gh) = (w / FOLLOW_CELL, h / FOLLOW_CELL);
    let (wi, hi, c) = (w as i32, h as i32, FOLLOW_CELL as i32);
    let steady = |k: usize| (bright[k] - usual).abs() <= 12;
    // (how unalike a square of one frame and one of another are, per px; None off the screen)
    let unlike = |a: &[u8], ax: i32, ay: i32, b: &[u8], bx: i32, by: i32| -> Option<u32> {
        if bx < 0 || by < 0 || bx + c > wi || by + c > hi {
            return None;
        }
        let mut sum = 0u32;
        for y in 0..c {
            for x in 0..c {
                sum += (a[((ay + y) * wi + ax + x) as usize] as i32 - b[((by + y) * wi + bx + x) as usize] as i32).unsigned_abs();
            }
        }
        Some(sum / (c * c) as u32)
    };
    // (each a few px either way: the camera's path and what it follows are both a little off)
    let best = |a: &[u8], ax: i32, ay: i32, b: &[u8], bx: i32, by: i32| -> Option<u32> {
        (-1..=1).flat_map(|oy| (-1..=1).map(move |ox| (ox * 3, oy * 3))).filter_map(|(ox, oy)| unlike(a, ax, ay, b, bx + ox, by + oy)).min()
    };
    let mid = |k: usize, j: usize| {
        let (a, b) = (cam[k], cam[j]);
        let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
        let (sx, sy) = ((a.s * cx + a.tx - b.tx) / b.s, (a.s * cy + a.ty - b.ty) / b.s);
        (sx - cx).abs().max((sy - cy).abs())
    };
    let mut any = false;
    let mut judged = vec![false; n];
    let mut masks: Vec<Vec<bool>> = (0..n)
        .map(|k| {
            let mut m = vec![false; (gw * gh) as usize];
            // (the nearest steady frame the camera has moved well from)
            let partner = (1..=12).flat_map(|d| [k.checked_sub(d), Some(k + d)]).flatten().find(|&j| j < n && steady(j) && mid(k, j) >= 12.0);
            let Some(j) = partner.filter(|_| steady(k)) else { return m };
            judged[k] = true;
            let (a, b) = (cam[k], cam[j]);
            for gy in 0..gh {
                for gx in 0..gw {
                    let (x0, y0) = ((gx * FOLLOW_CELL) as i32, (gy * FOLLOW_CELL) as i32);
                    let (cx, cy) = (x0 as f32 + c as f32 * 0.5, y0 as f32 + c as f32 * 0.5);
                    let (sx, sy) = ((a.s * cx + a.tx - b.tx) / b.s, (a.s * cy + a.ty - b.ty) / b.s);
                    let (dx, dy) = ((sx - cx).round() as i32, (sy - cy).round() as i32);
                    if dx.abs().max(dy.abs()) < 10 {
                        continue;
                    }
                    let (Some(on_screen), Some(in_scene)) = (best(&greys[k], x0, y0, &greys[j], x0, y0), best(&greys[k], x0, y0, &greys[j], x0 + dx, y0 + dy)) else { continue };
                    m[(gy * gw + gx) as usize] = in_scene >= 12 && on_screen * 3 + 3 < in_scene;
                }
            }
            // (only its detailed bits can be told - hair, hands, edges - and a plain body can't:
            // bits near each other, enough of them, are one thing, all of what they're round;
            // a lone bit is the scenery looking like it by chance)
            let mut whole = vec![false; m.len()];
            for b in blobs(&grow_mask(&m, gw, gh, 3), gw, gh, 1) {
                let (set, fill) = hull_of(&m, gw, &b);
                if set >= 6 {
                    for i in fill {
                        whole[i] = true;
                    }
                }
            }
            // (a little round it, its soft edge)
            let m = grow_mask(&whole, gw, gh, 1);
            // (most of the screen isn't one: the camera's path was off there, or the scenery
            // too plain to tell)
            if m.iter().filter(|&&b| b).count() * 4 > m.len() {
                judged[k] = false;
                return vec![false; m.len()];
            }
            any |= m.iter().any(|&b| b);
            m
        })
        .collect();
    // (followed through the scene: in the same part of the screen in a good share of the frames
    // judged - something crossing the screen while the camera goes the same way for a moment
    // is a thing moving, found as such)
    let count = judged.iter().filter(|&&j| j).count();
    if count == 0 {
        return None;
    }
    let mut heat = vec![0usize; (gw * gh) as usize];
    for k in (0..n).filter(|&k| judged[k]) {
        for (h, &b) in heat.iter_mut().zip(&masks[k]) {
            *h += b as usize;
        }
    }
    let kept = grow_mask(&heat.iter().map(|&h| h * 5 >= count * 2).collect::<Vec<bool>>(), gw, gh, 2);
    any = false;
    for m in masks.iter_mut() {
        for (b, &k) in m.iter_mut().zip(&kept) {
            *b &= k;
        }
        any |= m.iter().any(|&b| b);
    }
    // (a frame that couldn't be judged - the camera hardly moved, a flash - has it where the
    // nearest judged frame does: it stays near the same place on the screen)
    for k in 0..n {
        if !judged[k] {
            if let Some(j) = (1..n).flat_map(|d| [k.checked_sub(d), Some(k + d)]).flatten().find(|&j| j < n && judged[j]) {
                masks[k] = masks[j].clone();
            }
        }
    }
    any.then_some(Followed { gw, masks })
}

/// Clear px next to solid ones take the average of those, `passes` times over (a hole that
/// wide fills in).
fn fill_holes(img: &mut RgbaImage, passes: u32) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let mut holes: Vec<(i32, i32)> = img.enumerate_pixels().filter(|p| p.2[3] == 0).map(|p| (p.0 as i32, p.1 as i32)).collect();
    for _ in 0..passes {
        let mut done = Vec::new();
        for &(x, y) in &holes {
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < w && ny < h {
                    let q = img.get_pixel(nx as u32, ny as u32);
                    if q[3] > 0 {
                        (0..3).for_each(|c| sum[c] += q[c] as u32);
                        n += 1;
                    }
                }
            }
            if n > 0 {
                done.push((x, y, image::Rgba([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255])));
            }
        }
        if done.is_empty() {
            break;
        }
        for &(x, y, p) in &done {
            img.put_pixel(x as u32, y as u32, p);
        }
        holes.retain(|&(x, y)| img.get_pixel(x as u32, y as u32)[3] == 0);
    }
}

/// The mask with what's thinner than 2r+1 px taken off (shrunk by r, then grown back).
fn open_mask(m: &[bool], w: u32, h: u32, r: u32) -> Vec<bool> {
    let (w, h, r) = (w as usize, h as usize, r as usize);
    // (sums over a square: everything set inside it, anything set inside it)
    let pass = |src: &[bool], all: bool| -> Vec<bool> {
        let mut sum = vec![0u32; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0u32;
            for x in 0..w {
                row += src[y * w + x] as u32;
                sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + row;
            }
        }
        let mut out = vec![false; w * h];
        for y in 0..h {
            let (ya, yb) = (y.saturating_sub(r), (y + r + 1).min(h));
            for x in 0..w {
                let (xa, xb) = (x.saturating_sub(r), (x + r + 1).min(w));
                let n = sum[yb * (w + 1) + xb] + sum[ya * (w + 1) + xa] - sum[ya * (w + 1) + xb] - sum[yb * (w + 1) + xa];
                out[y * w + x] = if all { n == ((yb - ya) * (xb - xa)) as u32 } else { n > 0 };
            }
        }
        out
    };
    pass(&pass(m, true), false)
}

/// `img`'s shown pixels and everything within `r` px of them (as a mask: alpha 255).
fn grow(img: &RgbaImage, r: i32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] == 0 {
            continue;
        }
        for dy in -r..=r {
            for dx in -r..=r {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx >= 0 && ny >= 0 && (nx as u32) < w && (ny as u32) < h {
                    out.put_pixel(nx as u32, ny as u32, image::Rgba([0, 0, 0, 255]));
                }
            }
        }
    }
    out
}

/// The part of `img` that isn't see-through, and where it starts.
fn crop_to_content(img: RgbaImage) -> Option<(RgbaImage, u32, u32)> {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 0 {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    (x1 >= x0 && y1 >= y0).then(|| (image::imageops::crop_imm(&img, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image(), x0, y0))
}

/// How many of the `2 r + 1` px round each one along a line are set (rows when `step` is 1,
/// columns when it's the width): a sliding count, so any r costs the same.
fn box_counts(src: &[u32], w: u32, h: u32, r: i32, rows: bool) -> Vec<u32> {
    let (w, h) = (w as i32, h as i32);
    let (len, lines) = if rows { (w, h) } else { (h, w) };
    let at = |line: i32, i: i32| -> usize { if rows { (line * w + i) as usize } else { (i * w + line) as usize } };
    let mut out = vec![0u32; src.len()];
    for line in 0..lines {
        let mut sum = 0u32;
        for i in 0..=r.min(len - 1) {
            sum += src[at(line, i)];
        }
        for i in 0..len {
            out[at(line, i)] = sum;
            let add = i + r + 1;
            if add < len {
                sum += src[at(line, add)];
            }
            let sub = i - r;
            if sub >= 0 {
                sum -= src[at(line, sub)];
            }
        }
    }
    out
}

/// `mask` grown by r px (a square round each set px).
fn grow_mask(mask: &[bool], w: u32, h: u32, r: i32) -> Vec<bool> {
    let a: Vec<u32> = mask.iter().map(|&b| b as u32).collect();
    let rows = box_counts(&a, w, h, r, true);
    let both = box_counts(&rows, w, h, r, false);
    both.iter().map(|&c| c > 0).collect()
}

/// `mask` shrunk by r px (set only where the whole square round it is; the edge of the picture
/// counts as set).
fn shrink_mask(mask: &[bool], w: u32, h: u32, r: i32) -> Vec<bool> {
    let not: Vec<bool> = mask.iter().map(|&b| !b).collect();
    grow_mask(&not, w, h, r).iter().map(|&b| !b).collect()
}

/// Each thing in `mask` whole: gaps up to 2 r px across closed, and what it encloses filled.
fn solid_mask(mask: &[bool], w: u32, h: u32, r: i32) -> Vec<bool> {
    let closed = shrink_mask(&grow_mask(mask, w, h, r), w, h, r);
    // (what can't be reached from the picture's edge without crossing it is inside it)
    let (wi, hi) = (w as i32, h as i32);
    let mut out_side = vec![false; closed.len()];
    let mut stack: Vec<usize> = Vec::new();
    for i in 0..closed.len() {
        let (x, y) = (i as i32 % wi, i as i32 / wi);
        if (x == 0 || y == 0 || x == wi - 1 || y == hi - 1) && !closed[i] {
            out_side[i] = true;
            stack.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        let (x, y) = (i as i32 % wi, i as i32 / wi);
        for (u, v) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
            if u >= 0 && v >= 0 && u < wi && v < hi {
                let j = (v * wi + u) as usize;
                if !closed[j] && !out_side[j] {
                    out_side[j] = true;
                    stack.push(j);
                }
            }
        }
    }
    out_side.iter().map(|&o| !o).collect()
}

/// Joined areas of `mask` at least `min` px big: (x0, y0, x1, y1, area).
fn blobs(mask: &[bool], w: u32, h: u32, min: u32) -> Vec<(u32, u32, u32, u32, u32)> {
    labelled(mask, w, h).1.into_iter().filter(|b| b.4 >= min).collect()
}

/// Joined areas of `mask`: which each px is in (0: none, else its place in the list + 1) and
/// each one's (x0, y0, x1, y1, area).
/// Whether the lit px of `t` (w x h) are streaks all going one way - rain - and not specks or
/// bits of edges: many long thin pieces, most of them at about the same angle.
fn streaks(t: &[i32], w: u32, h: u32) -> bool {
    let mut seen = vec![false; t.len()];
    let mut stack = Vec::new();
    let mut angles = Vec::new();
    for start in 0..t.len() {
        if t[start] <= 0 || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut n, mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
        while let Some(i) = stack.pop() {
            let (x, y) = ((i as u32 % w) as i32, (i as u32 / w) as i32);
            let (fx, fy) = (x as f64, y as f64);
            n += 1.0;
            (sx, sy, sxx, syy, sxy) = (sx + fx, sy + fy, sxx + fx * fx, syy + fy * fy, sxy + fx * fy);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (u, v) = (x + dx, y + dy);
                    if u >= 0 && v >= 0 && u < w as i32 && v < h as i32 {
                        let j = (v as u32 * w + u as u32) as usize;
                        if t[j] > 0 && !seen[j] {
                            seen[j] = true;
                            stack.push(j);
                        }
                    }
                }
            }
        }
        if n < 6.0 {
            continue;
        }
        // (its long way and short way: a streak is at least 3 times as long as it's wide)
        let (vx, vy, cxy) = (sxx / n - (sx / n).powi(2), syy / n - (sy / n).powi(2), sxy / n - sx * sy / (n * n));
        let tr = vx + vy;
        let det = vx * vy - cxy * cxy;
        let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
        let (l1, l2) = (tr / 2.0 + disc, (tr / 2.0 - disc).max(1e-6));
        if l1 / l2 >= 9.0 {
            angles.push((0.5 * (2.0 * cxy).atan2(vx - vy)).to_degrees().rem_euclid(180.0));
        }
    }
    if angles.len() < 30 {
        return false;
    }
    // (most within 15 degrees of the commonest way)
    let best = (0..180)
        .map(|a| angles.iter().filter(|&&b| { let d = (b - a as f64).rem_euclid(180.0); d.min(180.0 - d) <= 15.0 }).count())
        .max()
        .unwrap_or(0);
    best * 10 >= angles.len() * 6
}

fn labelled(mask: &[bool], w: u32, h: u32) -> (Vec<u32>, Vec<(u32, u32, u32, u32, u32)>) {
    let mut label = vec![0u32; mask.len()];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || label[start] != 0 {
            continue;
        }
        let id = out.len() as u32 + 1;
        label[start] = id;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1, mut area) = (w, h, 0, 0, 0u32);
        while let Some(i) = stack.pop() {
            let (x, y) = ((i as u32) % w, (i as u32) / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            area += 1;
            let mut push = |j: usize| {
                if mask[j] && label[j] == 0 {
                    label[j] = id;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w as usize);
            }
            if y + 1 < h {
                push(i + w as usize);
            }
        }
        out.push((x0, y0, x1, y1, area));
    }
    (label, out)
}

/// A picture's `n` main colours (most used first).
pub fn main_colours(img: &RgbaImage, n: usize) -> Vec<[u8; 3]> {
    let mut counts: std::collections::HashMap<[u8; 3], u32> = Default::default();
    for p in img.pixels().step_by(7) {
        *counts.entry([p[0] & 0xE0, p[1] & 0xE0, p[2] & 0xE0]).or_default() += 1;
    }
    let mut v: Vec<([u8; 3], u32)> = counts.into_iter().collect();
    v.sort_by_key(|c| std::cmp::Reverse(c.1));
    v.into_iter().take(n).map(|(c, _)| [c[0] | 0x10, c[1] | 0x10, c[2] | 0x10]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GIF of a dot crossing a still background, made here.
    fn test_gif(path: &Path) {
        let f = std::fs::File::create(path).unwrap();
        let mut enc = image::codecs::gif::GifEncoder::new(f);
        enc.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
        for k in 0..24u32 {
            let img = RgbaImage::from_fn(160, 90, |x, y| {
                let (cx, cy) = (20 + k * 5, 45);
                if (x as i32 - cx as i32).pow(2) + (y as i32 - cy as i32).pow(2) < 64 {
                    image::Rgba([255, 230, 40, 255])
                } else {
                    image::Rgba([20, 30 + (y / 3) as u8, 90, 255])
                }
            });
            enc.encode_frame(image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(100, 1))).unwrap();
        }
    }

    #[test]
    fn a_gif_becomes_a_video_and_comes_apart() {
        let dir = std::env::temp_dir().join(format!("vi_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gif = dir.join("dot.gif");
        test_gif(&gif);
        let info = probe(&gif).unwrap();
        assert_eq!((info.w, info.h, info.frames), (160, 90, 24));
        assert!((info.seconds - 2.4).abs() < 0.05, "{info:?}");
        let o = VideoOptions { w: 96, h: 64, fps: 10.0, start: 0.0, end: 2.4, length: 2.4, loop_at: 0.0, key: None, pieces: Vec::new(), song: None };
        let out = dir.join("dot.vtv");
        let made = convert(&gif, &out, &o, &|_| {}, &|| false).unwrap();
        assert_eq!(made.count, 24);
        let r = rebuild(&gif, 0.0, 2.4, &|_| {}, &|| false).unwrap();
        assert_eq!(r.shots.len(), 1, "one scene");
        let s = &r.shots[0];
        assert!(!s.parts.is_empty(), "the dot is found");
        let p = &s.parts[0];
        assert!(p.keys.last().unwrap().x > p.keys[0].x + 400.0, "it moves right: {:?}", p.keys);
        // as a layered video: saved, read back, and drawn with the dot where the clip has it
        let mut v = crate::vtl::Layered::from_rebuilt(&r);
        v.fit_pictures();
        let file = dir.join("dot.vtl");
        crate::vtl::write(&file, &v).unwrap();
        let back = crate::vtl::read(&file).unwrap();
        assert_eq!((back.count, back.layers.len(), back.pictures.len()), (v.count, v.layers.len(), v.pictures.len()));
        let k = p.keys[p.keys.len() / 2];
        let img = back.draw(k.step as f32);
        let px = img.get_pixel(k.x as u32, k.y as u32);
        assert!(px[0] > 200 && px[1] > 180 && px[2] < 120, "the dot shows at {k:?}: {px:?}");
        // and the reader plays it like a video
        let mut rd = crate::vtv::Reader::open(&file).unwrap();
        assert!(rd.is_layered() && rd.info.count == v.count && rd.frame(0).is_some());
        // new song timing keeps the rest as it was
        let t = crate::vtv::SongTiming { bgm: [30.0, 0.0, 30.0], sections: vec![crate::vtv::VSection { song: [0.0, 5.0], frames: [0, v.count] }], own: false };
        crate::vtv::set_timing(&file, Some(&t)).unwrap();
        let timed = crate::vtl::read(&file).unwrap();
        assert_eq!(timed.timing.as_ref().map(|t| t.sections.len()), Some(1));
        assert_eq!(timed.layers, back.layers);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sections_share_and_join_pieces() {
        // two sections on the same part, one overlapping it, one later
        let (pieces, parts) = plan_pieces(&[[10.0, 12.0], [10.0, 12.0], [11.0, 13.0], [20.0, 21.0]]);
        assert_eq!(pieces, vec![[10.0, 13.0], [20.0, 21.0]]);
        assert_eq!(parts, vec![[0.0, 2.0], [0.0, 2.0], [1.0, 3.0], [3.0, 4.0]]);
        let o = VideoOptions { w: 16, h: 16, fps: 10.0, start: 0.0, end: 0.0, length: 4.0, loop_at: 0.0, key: None, pieces, song: None };
        assert_eq!(o.frame_count(), 40);
        assert!((o.source_time(5) - 10.5).abs() < 1e-4);
        assert!((o.source_time(35) - 20.5).abs() < 1e-4);
        // the plugin's frame for 3.2 s into the third section: its part 1..3 s at 10 a second
        let plan = SongPlan { bgm: [60.0, 0.0, 60.0], sections: vec![([0.0, 9.0], parts[2])], gaps: vec![[9.0, 12.0]], own: false };
        let t = plan.timing(10.0, 40);
        assert_eq!(t.sections[0].frames, [10, 30]);
        // the gap: an empty section
        assert_eq!(t.sections[1], crate::vtv::VSection { song: [9.0, 12.0], frames: [0, 0] });
        assert!(t.sections[1].is_empty());
        assert_eq!(crate::vtv::SongTiming::frame_in(&t.sections[0], 10.0, 3.2), 10 + 12);
    }

    #[test]
    fn a_green_screen_goes_clear() {
        // green behind, a red-brown figure with a shadow on the green
        let mut img = RgbaImage::from_fn(64, 64, |x, y| {
            if (20..44).contains(&x) && (16..56).contains(&y) {
                image::Rgba([170, 90, 60, 255])
            } else if x >= 44 && x < 52 {
                image::Rgba([20, 110, 30, 255]) // the figure's shadow on the screen
            } else {
                image::Rgba([30, 200, 50, 255])
            }
        });
        let key = edge_colour(&img);
        assert!(key[1] > 150, "{key:?}");
        chroma_key(&mut img, &ChromaKey { rgb: key, tolerance: 0.25, softness: 0.15, strength: 1.0 });
        assert_eq!(img.get_pixel(2, 2)[3], 0, "the screen goes");
        assert_eq!(img.get_pixel(30, 30)[3], 255, "the figure stays");
        assert!(img.get_pixel(47, 30)[3] < 128, "the shadow mostly goes: {:?}", img.get_pixel(47, 30));
        // and a video of it keeps the clear part clear
        let dir = std::env::temp_dir().join(format!("vk_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("k.vtv");
        let frame = image::imageops::resize(&img, 64, 64, image::imageops::FilterType::Nearest).into_raw();
        let mut pal = crate::vtv::Palette::new(&[&frame]);
        crate::vtv::write(&path, 64, 64, 10.0, 0, &mut std::iter::once(frame.clone()), 1, &mut pal, None, &mut |_, _| {}).unwrap();
        let back = crate::vtv::Reader::open(&path).unwrap().frame(0).unwrap();
        assert_eq!(back[(2 * 64 + 2) * 4 + 3], 0);
        assert_eq!(back[(30 * 64 + 30) * 4 + 3], 255);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A real clip (VTA_VI_CLIP) made into a video in VTA_VI_OUT, and taken apart.
    #[test]
    #[ignore]
    fn a_real_clip() {
        let clip = std::path::PathBuf::from(std::env::var("VTA_VI_CLIP").unwrap());
        set_codec_dir(std::env::temp_dir().join("vi_codec_test"));
        if !h264_ready() {
            download_h264(&|_, _| {}).unwrap();
        }
        let out = std::path::PathBuf::from(std::env::var("VTA_VI_OUT").unwrap());
        let t = std::time::Instant::now();
        let info = probe(&clip).unwrap();
        println!("{info:?} in {:?}", t.elapsed());
        let o = VideoOptions { w: 480, h: 272, fps: 15.0, start: 0.0, end: info.seconds.min(8.0), length: info.seconds.min(8.0), loop_at: 0.0, key: None, pieces: Vec::new(), song: None };
        let made = convert(&clip, &out.join("clip.vtv"), &o, &|_| {}, &|| false).unwrap();
        println!("made {made:?} in {:?}, {} bytes", t.elapsed(), std::fs::metadata(out.join("clip.vtv")).unwrap().len());
        let r = rebuild(&clip, 0.0, info.seconds.min(8.0), &|_| {}, &|| false).unwrap();
        let mut v = crate::vtl::Layered::from_rebuilt(&r);
        v.fit_pictures();
        crate::vtl::write(&out.join("clip.vtl"), &v).unwrap();
        println!("{} scenes, {} pictures ({} KB on the Vita) in {:?}", r.shots.len(), v.pictures.len(), v.picture_bytes() / 1024, t.elapsed());
    }
}
