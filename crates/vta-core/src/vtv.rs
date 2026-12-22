//! `.vtv`: the plugin's video file (vtatheme `video.c`), streamed from the memory card a frame at
//! a time. Little endian:
//!
//! ```text
//!   0  "VTV1"          4  u16 width, u16 height     8  u32 frame count
//!   12 u32 fps x 1000  16 u32 flags                  20 u32 loop start frame
//!   24 u32 reserved x2
//!   32 u32 offsets[count + 1]   (file offset of each frame; the last = end of file)
//!   flags & 1 (frames share data: a picture used again is stored once): u32 sizes[count]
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

/// An open video, read a frame at a time.
pub struct Reader {
    file: File,
    pub info: Info,
    offsets: Vec<u32>,
    /// (frames that share data) each frame's size
    sizes: Option<Vec<u32>>,
}

impl Reader {
    pub fn open(path: &Path) -> Option<Reader> {
        let mut file = File::open(path).ok()?;
        let mut hd = [0u8; 32];
        file.read_exact(&mut hd).ok()?;
        let info = parse_info(&hd)?;
        let shared = u32_at(&hd, 16) & 1 != 0;
        let n = info.count as usize + 1 + if shared { info.count as usize } else { 0 };
        let mut raw = vec![0u8; n * 4];
        file.read_exact(&mut raw).ok()?;
        let all: Vec<u32> = raw.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let (offsets, sizes) = all.split_at(info.count as usize + 1);
        Some(Reader { file, info, offsets: offsets.to_vec(), sizes: shared.then(|| sizes.to_vec()) })
    }

    /// Frame `f` as straight RGBA (w x h). None if it can't be read.
    pub fn frame(&mut self, f: u32) -> Option<Vec<u8>> {
        let at = *self.offsets.get(f as usize)?;
        let n = match &self.sizes {
            Some(sz) => *sz.get(f as usize)? as usize,
            None => self.offsets.get(f as usize + 1)?.checked_sub(at)? as usize,
        };
        if n < 8 || n > 8 + 1024 + (MAX_W * MAX_H) as usize + 65536 {
            return None;
        }
        self.file.seek(SeekFrom::Start(at as u64)).ok()?;
        let mut packed = vec![0u8; n];
        self.file.read_exact(&mut packed).ok()?;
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
const CLEAR: u8 = 8;

/// One palette for a whole clip, from up to `samples` of its frames (straight RGBA).
pub struct Palette {
    nq: color_quant::NeuQuant,
    rgba: Vec<u8>,
    cache: std::collections::HashMap<u32, u8>,
}

impl Palette {
    pub fn new(frames: &[&[u8]]) -> Palette {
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
        let nq = color_quant::NeuQuant::new(10, 255, &px);
        let mut rgba = vec![0u8; 4];
        rgba.extend(nq.color_map_rgba());
        rgba.resize(1024, 0);
        Palette { nq, rgba, cache: Default::default() }
    }

    fn index(&mut self, p: &[u8]) -> u8 {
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
        let head = 32 + (done as u64 + 1) * 4 + if shared { done as u64 * 4 } else { 0 };
        if head + at > u32::MAX as u64 {
            return Err("The video is too big.".into());
        }
        let mut hd = Vec::with_capacity(head as usize);
        hd.extend_from_slice(b"VTV1");
        hd.extend_from_slice(&(w as u16).to_le_bytes());
        hd.extend_from_slice(&(h as u16).to_le_bytes());
        hd.extend_from_slice(&done.to_le_bytes());
        hd.extend_from_slice(&((fps * 1000.0).round() as u32).to_le_bytes());
        hd.extend_from_slice(&(shared as u32).to_le_bytes()); // flags: 1 frames share data
        let ls = if loop_start < done { loop_start } else { 0 };
        hd.extend_from_slice(&ls.to_le_bytes());
        hd.extend_from_slice(&[0u8; 8]);
        for &(o, _) in &frames_at {
            hd.extend_from_slice(&((head + o) as u32).to_le_bytes());
        }
        hd.extend_from_slice(&((head + at) as u32).to_le_bytes());
        if shared {
            for &(_, n) in &frames_at {
                hd.extend_from_slice(&n.to_le_bytes());
            }
        }
        let mut out = std::io::BufWriter::new(File::create(&tmp).map_err(|e| e.to_string())?);
        out.write_all(&hd).map_err(|e| e.to_string())?;
        std::io::copy(&mut File::open(&body_path).map_err(|e| e.to_string())?, &mut out).map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
        drop(out);
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        Ok(Info { w, h, count: done, fps, loop_start: ls })
    });
    let _ = std::fs::remove_file(&body_path);
    if finish.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    finish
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
        let info = write(&p, w, h, 15.0, 2, &mut frames.clone().into_iter(), 6, &mut pal, &mut |_, _| {}).unwrap();
        assert_eq!(info.count, 5);
        let mut r = Reader::open(&p).unwrap();
        assert_eq!(r.info, Info { w, h, count: 5, fps: 15.0, loop_start: 2 });
        let f = r.frame(3).unwrap();
        let err: i32 = f.iter().zip(&frames[3]).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        assert!(err < 48, "{err}");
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
        write(&shared, w, h, 10.0, 0, &mut frames.clone().into_iter(), 6, &mut pal, &mut |_, _| {}).unwrap();
        let distinct = dir.join("d.vtv");
        let three = vec![pic(1), pic(2), pic(3)];
        write(&distinct, w, h, 10.0, 0, &mut three.into_iter(), 3, &mut pal, &mut |_, _| {}).unwrap();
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
