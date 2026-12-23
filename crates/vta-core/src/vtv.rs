//! `.vtv`: the plugin's video file (vtatheme `video.c`), streamed from the memory card a frame at
//! a time. Little endian:
//!
//! ```text
//!   0  "VTV1"          4  u16 width, u16 height     8  u32 frame count
//!   12 u32 fps x 1000  16 u32 flags                  20 u32 loop start frame
//!   24 u32 reserved x2
//!   32 u32 offsets[count + 1]   (file offset of each frame; the last = end of file)
//!   flags & 1 (frames share data: a picture used again is stored once): u32 sizes[count]
//!   flags & 2 (song timing, `SongTiming`): f32 x 3 the music it was timed to (length, loop
//!     start, loop end), u32 n, n x {f32 song from, f32 song to, u32 first frame, u32 end frame}
//!     (first = end = 0: an empty section, nothing shows)
//!   frame: u32 kind (0 raw, 1 zlib), u32 stored bytes, then (unpacked) 256 x RGBA + w*h indices
//! ```
//!
//! The width must be a multiple of 16 (16..960), the height 16..544, 1..9000 frames at 1..60 fps.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

pub const MAX_W: u32 = 960;
pub const MAX_H: u32 = 544;
pub const MAX_FRAMES: u32 = 9000;

/// A video's header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Info {
    pub w: u32,
    pub h: u32,
    pub count: u32,
    pub fps: f32,
    pub loop_start: u32,
}

impl Info {
    pub fn seconds(&self) -> f32 {
        self.count as f32 / self.fps.max(0.001)
    }
}

fn u16_at(b: &[u8], i: usize) -> u32 {
    u16::from_le_bytes([b[i], b[i + 1]]) as u32
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// The header from a file's first 32 bytes, if the plugin would play it.
pub fn parse_info(hd: &[u8]) -> Option<Info> {
    if hd.len() < 32 || &hd[0..4] != b"VTV1" {
        return None;
    }
    let i = Info { w: u16_at(hd, 4), h: u16_at(hd, 6), count: u32_at(hd, 8), fps: u32_at(hd, 12) as f32 / 1000.0, loop_start: u32_at(hd, 20) };
    let ok = (16..=MAX_W).contains(&i.w) && i.w % 16 == 0 && (16..=MAX_H).contains(&i.h) && (1..=MAX_FRAMES).contains(&i.count) && (1.0..=60.0).contains(&i.fps);
    ok.then_some(i)
}

/// An open video, read a frame at a time. A layered video (`.vtl`) opens too: its frames are
/// drawn from its layers.
pub struct Reader {
    file: Option<File>,
    layered: Option<crate::vtl::Layered>,
    pub info: Info,
    offsets: Vec<u32>,
    /// (frames that share data) each frame's size
    sizes: Option<Vec<u32>>,
    /// Its own song timing, if it has any.
    pub timing: Option<SongTiming>,
}

impl Reader {
    pub fn open(path: &Path) -> Option<Reader> {
        let mut file = File::open(path).ok()?;
        let mut hd = [0u8; 32];
        file.read_exact(&mut hd).ok()?;
        if &hd[0..4] == b"VTL1" {
            let v = crate::vtl::read(path)?;
            let info = Info { w: v.w, h: v.h, count: v.count, fps: v.fps, loop_start: v.loop_start };
            return Some(Reader { file: None, timing: v.timing.clone(), layered: Some(v), info, offsets: Vec::new(), sizes: None });
        }
        let info = parse_info(&hd)?;
        let shared = u32_at(&hd, 16) & 1 != 0;
        let n = info.count as usize + 1 + if shared { info.count as usize } else { 0 };
        let mut raw = vec![0u8; n * 4];
        file.read_exact(&mut raw).ok()?;
        let all: Vec<u32> = raw.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let (offsets, sizes) = all.split_at(info.count as usize + 1);
        let mut timing = None;
        if u32_at(&hd, 16) & 2 != 0 {
            let mut top = [0u8; 16];
            file.read_exact(&mut top).ok()?;
            let n = (u32_at(&top, 12) as usize).min(MAX_SECTIONS);
            let mut rest = vec![0u8; n * 16];
            file.read_exact(&mut rest).ok()?;
            let mut b = top.to_vec();
            b.extend(rest);
            timing = SongTiming::parse(&b, info.count).map(|t| SongTiming { own: u32_at(&hd, 16) & 4 != 0, ..t });
        }
        Some(Reader { file: Some(file), layered: None, info, offsets: offsets.to_vec(), sizes: shared.then(|| sizes.to_vec()), timing })
    }

    /// A layered video (its frames are drawn).
    pub fn is_layered(&self) -> bool {
        self.layered.is_some()
    }

    /// Frame `f` as straight RGBA (w x h). None if it can't be read.
    pub fn frame(&mut self, f: u32) -> Option<Vec<u8>> {
        if let Some(v) = &self.layered {
            return (f < v.count).then(|| v.draw(f as f32).into_raw());
        }
        let at = *self.offsets.get(f as usize)?;
        let n = match &self.sizes {
            Some(sz) => *sz.get(f as usize)? as usize,
            None => self.offsets.get(f as usize + 1)?.checked_sub(at)? as usize,
        };
        if n < 8 || n > 8 + 1024 + (MAX_W * MAX_H) as usize + 65536 {
            return None;
        }
        let file = self.file.as_mut()?;
        file.seek(SeekFrom::Start(at as u64)).ok()?;
        let mut packed = vec![0u8; n];
        file.read_exact(&mut packed).ok()?;
        let (kind, bytes) = (u32_at(&packed, 0) & 0xFFFF, u32_at(&packed, 4) & 0xFF_FFFF);
        if bytes as usize != n - 8 {
            return None;
        }
        let px = (self.info.w * self.info.h) as usize;
        let mut un = vec![0u8; 1024 + px];
        match kind {
            0 if bytes as usize == un.len() => un.copy_from_slice(&packed[8..]),
            1 => {
                let mut z = flate2::read::ZlibDecoder::new(&packed[8..]);
                z.read_exact(&mut un).ok()?;
            }
            _ => return None,
        }
        let (pal, idx) = un.split_at(1024);
        let mut out = vec![0u8; px * 4];
        for (o, &i) in out.chunks_exact_mut(4).zip(idx) {
            o.copy_from_slice(&pal[i as usize * 4..i as usize * 4 + 4]);
        }
        Some(out)
    }
}

/// Pixels less opaque than this are drawn fully clear (palette colour 0).
pub const CLEAR: u8 = 8;

/// One palette for a whole clip, from up to `samples` of its frames (straight RGBA).
pub struct Palette {
    nq: color_quant::NeuQuant,
    rgba: Vec<u8>,
    cache: std::collections::HashMap<u32, u8>,
}

impl Palette {
    pub fn new(frames: &[&[u8]]) -> Palette {
        Palette::with(frames, 255)
    }

    /// `new` with `colours` (1..=255) besides the clear one, as colours 1..=`colours`.
    pub fn with(frames: &[&[u8]], colours: usize) -> Palette {
        // (every frame, thinned so NeuQuant sees about 1M pixels)
        let total: usize = frames.iter().map(|f| f.len() / 4).sum();
        let step = (total / 1_000_000).max(1);
        let mut px = Vec::with_capacity(total / step * 4 + 4);
        for f in frames {
            for p in f.chunks_exact(4).step_by(step) {
                px.extend_from_slice(p);
            }
        }
        // (colour 0 is fully clear, exactly: see-through parts stay see-through; the other 255
        // are made from the pixels that show)
        px = px.chunks_exact(4).filter(|p| p[3] >= CLEAR).flatten().copied().collect();
        if px.is_empty() {
            px.extend_from_slice(&[0, 0, 0, 255]);
        }
        let nq = color_quant::NeuQuant::new(10, colours.clamp(1, 255), &px);
        let mut rgba = vec![0u8; 4];
        rgba.extend(nq.color_map_rgba());
        rgba.resize(1024, 0);
        Palette { nq, rgba, cache: Default::default() }
    }

    /// Its colours (256 x RGBA, colour 0 clear).
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn index(&mut self, p: &[u8]) -> u8 {
        if p[3] < CLEAR {
            return 0;
        }
        let key = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        if let Some(&i) = self.cache.get(&key) {
            return i;
        }
        let i = (self.nq.index_of(p) + 1).min(255) as u8;
        if self.cache.len() < 1 << 20 {
            self.cache.insert(key, i);
        }
        i
    }
}

/// Writes frames (straight RGBA, `w` x `h`, `w` a multiple of 16) as a `.vtv`, every frame with
/// `pal` and zlib compressed. `progress(done, total)` after each frame.
pub fn write(
    path: &Path,
    w: u32,
    h: u32,
    fps: f32,
    loop_start: u32,
    frames: &mut dyn Iterator<Item = Vec<u8>>,
    count: u32,
    pal: &mut Palette,
    timing: Option<&SongTiming>,
    progress: &mut dyn FnMut(u32, u32),
) -> Result<Info, String> {
    if w % 16 != 0 || !(16..=MAX_W).contains(&w) || !(16..=MAX_H).contains(&h) || !(1..=MAX_FRAMES).contains(&count) {
        return Err("That video size can't be played on the Vita.".into());
    }
    let fps = fps.clamp(1.0, 60.0);
    let tmp = path.with_extension("vtv.part");
    let body_path = path.with_extension("vtv.body");
    let mut body = std::io::BufWriter::new(File::create(&body_path).map_err(|e| e.to_string())?);
    // (each frame: where it is in the body and its size; a picture seen before points at the
    // first copy: one palette for the whole video, so the same indices are the same picture)
    let mut frames_at: Vec<(u64, u32)> = Vec::with_capacity(count as usize);
    let mut seen: std::collections::HashMap<(u64, u64), (u64, u32)> = Default::default();
    let mut at = 0u64;
    let px = (w * h) as usize;
    let mut done = 0u32;
    let result = (|| -> Result<(), String> {
        for rgba in frames.take(count as usize) {
            if rgba.len() != px * 4 {
                return Err("A frame has the wrong size.".into());
            }
            let mut un = Vec::with_capacity(1024 + px);
            un.extend_from_slice(&pal.rgba);
            for p in rgba.chunks_exact(4) {
                let i = pal.index(p);
                un.push(i);
            }
            let key = picture_key(&un[1024..]);
            if let Some(&same) = seen.get(&key) {
                frames_at.push(same);
            } else {
                let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
                z.write_all(&un).map_err(|e| e.to_string())?;
                let packed = z.finish().map_err(|e| e.to_string())?;
                body.write_all(&1u32.to_le_bytes()).and_then(|_| body.write_all(&(packed.len() as u32).to_le_bytes())).and_then(|_| body.write_all(&packed)).map_err(|e| e.to_string())?;
                let me = (at, 8 + packed.len() as u32);
                seen.insert(key, me);
                frames_at.push(me);
                at += me.1 as u64;
            }
            done += 1;
            progress(done, count);
        }
        body.flush().map_err(|e| e.to_string())
    })();
    drop(body);
    let finish = result.and_then(|_| {
        if done == 0 {
            return Err("The video has no frames.".to_string());
        }
        let shared = seen.len() < done as usize;
        let ls = if loop_start < done { loop_start } else { 0 };
        let info = Info { w, h, count: done, fps, loop_start: ls };
        let hd = head(&info, &frames_at, at, shared, timing)?;
        let mut out = std::io::BufWriter::new(File::create(&tmp).map_err(|e| e.to_string())?);
        out.write_all(&hd).map_err(|e| e.to_string())?;
        std::io::copy(&mut File::open(&body_path).map_err(|e| e.to_string())?, &mut out).map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
        drop(out);
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        Ok(info)
    });
    let _ = std::fs::remove_file(&body_path);
    if finish.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    finish
}

/// The header and tables for frames at `frames` (offset into the body, size), the body `end`
/// bytes long.
fn head(info: &Info, frames: &[(u64, u32)], end: u64, shared: bool, timing: Option<&SongTiming>) -> Result<Vec<u8>, String> {
    let count = frames.len() as u64;
    let block = timing.map(|t| t.bytes()).unwrap_or_default();
    let head = 32 + (count + 1) * 4 + if shared { count * 4 } else { 0 } + block.len() as u64;
    if head + end > u32::MAX as u64 {
        return Err("The video is too big.".into());
    }
    let mut hd = Vec::with_capacity(head as usize);
    hd.extend_from_slice(b"VTV1");
    hd.extend_from_slice(&(info.w as u16).to_le_bytes());
    hd.extend_from_slice(&(info.h as u16).to_le_bytes());
    hd.extend_from_slice(&(count as u32).to_le_bytes());
    hd.extend_from_slice(&((info.fps * 1000.0).round() as u32).to_le_bytes());
    // flags: 1 frames share data, 2 song timing
    let flags = shared as u32 | if timing.is_some() { 2 } else { 0 } | if timing.is_some_and(|t| t.own) { 4 } else { 0 };
    hd.extend_from_slice(&flags.to_le_bytes());
    hd.extend_from_slice(&info.loop_start.to_le_bytes());
    hd.extend_from_slice(&[0u8; 8]);
    for &(o, _) in frames {
        hd.extend_from_slice(&((head + o) as u32).to_le_bytes());
    }
    hd.extend_from_slice(&((head + end) as u32).to_le_bytes());
    if shared {
        for &(_, n) in frames {
            hd.extend_from_slice(&n.to_le_bytes());
        }
    }
    hd.extend_from_slice(&block);
    Ok(hd)
}

/// Gives an existing video new song timing (None: none), keeping its frames.
pub fn set_timing(path: &Path, timing: Option<&SongTiming>) -> Result<(), String> {
    let all = std::fs::read(path).map_err(|e| e.to_string())?;
    if all.get(0..4) == Some(b"VTL1".as_slice()) {
        return crate::vtl::set_timing(path, timing);
    }
    let info = parse_info(&all).ok_or("Not a video the plugin plays.")?;
    let n = info.count as usize;
    let flags = u32_at(&all, 16);
    let shared = flags & 1 != 0;
    let mut at = 32 + (n + 1) * 4;
    let table = |i: usize| -> Option<u32> { all.get(i..i + 4).map(|_| u32_at(&all, i)) };
    let offsets: Vec<u32> = (0..=n).map(|i| table(32 + i * 4)).collect::<Option<_>>().ok_or("The video is cut short.")?;
    let sizes: Option<Vec<u32>> = if shared {
        let v = (0..n).map(|i| table(at + i * 4)).collect::<Option<_>>().ok_or("The video is cut short.")?;
        at += n * 4;
        Some(v)
    } else {
        None
    };
    if flags & 2 != 0 {
        let k = table(at + 12).ok_or("The video is cut short.")? as usize;
        at += 16 + k.min(MAX_SECTIONS) * 16;
    }
    let body = all.get(at..).ok_or("The video is cut short.")?;
    let base = at as u64;
    let frames: Vec<(u64, u32)> = (0..n)
        .map(|i| {
            let o = offsets[i] as u64;
            let size = sizes.as_ref().map_or(offsets[i + 1].saturating_sub(offsets[i]), |s| s[i]);
            (o.saturating_sub(base), size)
        })
        .collect();
    let hd = head(&info, &frames, body.len() as u64, shared, timing)?;
    let tmp = path.with_extension("vtv.part");
    let mut out = hd;
    out.extend_from_slice(body);
    std::fs::write(&tmp, out).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The most song sections a video has (the plugin's VID_SECTIONS).
pub const MAX_SECTIONS: usize = 64;

/// A video's own song timing (flags & 2): while the theme music is in a section, the video
/// loops that section's frames; between sections nothing shows. `bgm` is the music it was timed
/// to (length, loop start, loop end, seconds): when the theme's music changes, the app sees it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongTiming {
    pub bgm: [f32; 3],
    pub sections: Vec<VSection>,
    /// Timed on its own clock, not the music's (flags & 4): the sections are on the video's own
    /// time, which goes round every `bgm[0]` seconds.
    pub own: bool,
}

/// A song section: song time `song` (seconds) loops frames `frames[0]..frames[1]`; no frames
/// (`[0, 0]`): an empty section, nothing shows (and nothing is read).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VSection {
    pub song: [f32; 2],
    pub frames: [u32; 2],
}

impl VSection {
    pub fn is_empty(&self) -> bool {
        self.frames[1] <= self.frames[0]
    }
}

impl SongTiming {
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        for v in self.bgm {
            b.extend_from_slice(&v.to_le_bytes());
        }
        let list = &self.sections[..self.sections.len().min(MAX_SECTIONS)];
        b.extend_from_slice(&(list.len() as u32).to_le_bytes());
        for s in list {
            b.extend_from_slice(&s.song[0].to_le_bytes());
            b.extend_from_slice(&s.song[1].to_le_bytes());
            b.extend_from_slice(&s.frames[0].to_le_bytes());
            b.extend_from_slice(&s.frames[1].to_le_bytes());
        }
        b
    }

    pub(crate) fn parse(b: &[u8], count: u32) -> Option<SongTiming> {
        let f = |i: usize| -> Option<f32> { b.get(i..i + 4).map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]])) };
        let bgm = [f(0)?, f(4)?, f(8)?];
        let n = (b.get(12..16).map(|_| u32_at(b, 12))? as usize).min(MAX_SECTIONS);
        let mut sections = Vec::new();
        for k in 0..n {
            let at = 16 + k * 16;
            let s = VSection { song: [f(at)?, f(at + 4)?], frames: [b.get(at + 8..at + 16).map(|_| u32_at(b, at + 8))?, u32_at(b, at + 12)] };
            // (as the plugin keeps them)
            let frames_ok = (s.frames[1] > s.frames[0] && s.frames[1] <= count) || s.frames == [0, 0];
            if s.song[0] >= 0.0 && s.song[1] > s.song[0] && s.song[1] <= 3600.0 && frames_ok {
                sections.push(s);
            }
        }
        Some(SongTiming { bgm, sections, own: false })
    }

    /// The section playing at song time `song` (None: no music, so the first), as the plugin's
    /// `vta_video_section_at`.
    pub fn section_at(&self, song: Option<f32>) -> Option<&VSection> {
        match song {
            None => self.sections.iter().find(|s| !s.is_empty()),
            Some(p) => self.sections.iter().rev().find(|s| p >= s.song[0] && p < s.song[1]),
        }
    }

    /// The frame `t` seconds into section `s` at `fps` (its frames round and round), as the
    /// plugin's `vta_video_frame_in`.
    pub fn frame_in(s: &VSection, fps: f32, t: f32) -> u32 {
        let (a, b) = (s.frames[0], s.frames[1].max(s.frames[0] + 1));
        a + ((t.max(0.0) * fps) as u32) % (b - a)
    }
}

/// Two different hashes of a picture's indices: the same picture again.
fn picture_key(idx: &[u8]) -> (u64, u64) {
    use std::hash::{Hash, Hasher};
    let mut a = std::collections::hash_map::DefaultHasher::new();
    idx.hash(&mut a);
    let mut b: u64 = 0xcbf2_9ce4_8422_2325;
    for c in idx.chunks(8) {
        let mut v = [0u8; 8];
        v[..c.len()].copy_from_slice(c);
        b = (b ^ u64::from_le_bytes(v)).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(23);
    }
    (a.finish(), b ^ idx.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_what_it_reads() {
        let dir = std::env::temp_dir().join(format!("vtv_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.vtv");
        let (w, h) = (32u32, 16u32);
        let frames: Vec<Vec<u8>> = (0..5u8)
            .map(|k| (0..w * h).flat_map(|i| [(i as u8).wrapping_mul(7), k * 40, 200, 255]).collect())
            .collect();
        let refs: Vec<&[u8]> = frames.iter().map(|f| f.as_slice()).collect();
        let mut pal = Palette::new(&refs);
        // asked for 6, the clip has 5: the table shrinks
        let info = write(&p, w, h, 15.0, 2, &mut frames.clone().into_iter(), 6, &mut pal, None, &mut |_, _| {}).unwrap();
        assert_eq!(info.count, 5);
        let mut r = Reader::open(&p).unwrap();
        assert_eq!(r.info, Info { w, h, count: 5, fps: 15.0, loop_start: 2 });
        let f = r.frame(3).unwrap();
        let err: i32 = f.iter().zip(&frames[3]).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        assert!(err < 48, "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn timing_lives_in_the_file_and_can_be_changed() {
        let dir = std::env::temp_dir().join(format!("vtv_timing_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (32u32, 16u32);
        let pic = |k: u8| -> Vec<u8> { (0..w * h).flat_map(|i| [(i as u8).wrapping_mul(k), k * 40, 200, 255]).collect() };
        let frames = vec![pic(1), pic(2), pic(1), pic(3)];
        let refs: Vec<&[u8]> = frames.iter().map(|f| f.as_slice()).collect();
        let mut pal = Palette::new(&refs);
        let p = dir.join("t.vtv");
        let t = SongTiming { bgm: [194.9, 31.8, 194.9], sections: vec![VSection { song: [0.0, 31.8], frames: [0, 2] }, VSection { song: [31.8, 194.9], frames: [2, 4] }], own: false };
        write(&p, w, h, 10.0, 0, &mut frames.clone().into_iter(), 4, &mut pal, Some(&t), &mut |_, _| {}).unwrap();
        let mut r = Reader::open(&p).unwrap();
        assert_eq!(r.timing.as_ref(), Some(&t));
        let before: Vec<Vec<u8>> = (0..4).map(|f| r.frame(f).unwrap()).collect();
        assert_eq!(r.timing.as_ref().unwrap().section_at(Some(40.0)).unwrap().frames, [2, 4]);
        // the music changed: new timing, the same frames
        let t2 = SongTiming { bgm: [12.0, 0.0, 12.0], sections: vec![VSection { song: [5.0, 10.0], frames: [1, 4] }], own: true };
        set_timing(&p, Some(&t2)).unwrap();
        let mut r = Reader::open(&p).unwrap();
        assert_eq!(r.timing.as_ref(), Some(&t2));
        assert_eq!((0..4).map(|f| r.frame(f).unwrap()).collect::<Vec<_>>(), before);
        // and none
        set_timing(&p, None).unwrap();
        let mut r = Reader::open(&p).unwrap();
        assert!(r.timing.is_none());
        assert_eq!(r.frame(3).unwrap(), before[3]);
        assert_eq!(SongTiming::frame_in(&t.sections[1], 10.0, 0.35), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_same_picture_is_stored_once() {
        let dir = std::env::temp_dir().join(format!("vtv_share_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (32u32, 16u32);
        let pic = |k: u8| -> Vec<u8> { (0..w * h).flat_map(|i| [(i as u8).wrapping_mul(k), k * 40, 200, 255]).collect() };
        // a b a a b c: three pictures
        let frames = vec![pic(1), pic(2), pic(1), pic(1), pic(2), pic(3)];
        let refs: Vec<&[u8]> = frames.iter().map(|f| f.as_slice()).collect();
        let mut pal = Palette::new(&refs);
        let shared = dir.join("s.vtv");
        write(&shared, w, h, 10.0, 0, &mut frames.clone().into_iter(), 6, &mut pal, None, &mut |_, _| {}).unwrap();
        let distinct = dir.join("d.vtv");
        let three = vec![pic(1), pic(2), pic(3)];
        write(&distinct, w, h, 10.0, 0, &mut three.into_iter(), 3, &mut pal, None, &mut |_, _| {}).unwrap();
        let (a, b) = (std::fs::metadata(&shared).unwrap().len(), std::fs::metadata(&distinct).unwrap().len());
        // (six frames: only the bigger table, 3 x 4 offsets + 6 x 4 sizes, more than three)
        assert_eq!(a, b + 3 * 4 + 6 * 4, "{a} {b}");
        let hd = std::fs::read(&distinct).unwrap();
        assert_eq!(u32_at(&hd, 16), 0, "nothing shared: no flag (older plugins read it)");
        let mut r = Reader::open(&shared).unwrap();
        let mut d = Reader::open(&distinct).unwrap();
        assert_eq!(r.frame(3).unwrap(), d.frame(0).unwrap());
        assert_eq!(r.frame(4).unwrap(), d.frame(1).unwrap());
        assert_eq!(r.frame(5).unwrap(), d.frame(2).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
