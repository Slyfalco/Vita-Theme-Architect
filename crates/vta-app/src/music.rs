//! The previews follow the music as the plugin does on the Vita: what the sim's BGM player sends
//! out is analysed the plugin's way (1024-point FFT, 16 bars 40 Hz..16 kHz with a gain from the
//! song's own peak, bass/mid/treble/level from the bars, a beat when the bass jumps), so a theme's
//! music settings (MusicUI, effects, wave renders, custom waves) can be seen with its own song.

use std::f32::consts::PI;
use std::sync::Mutex;
use std::time::Instant;

pub const BARS: usize = 16;
const RING: usize = 8192;
const N: usize = 1024;

/// The music as what changes size follows it (the plugin's `music_smooth`): rises over ~55 ms,
/// settles over ~140 ms, so pulsing things swell with the beat instead of jittering.
#[derive(Clone, Copy, Debug)]
pub struct Smooth {
    v: [f32; 6 + BARS],
}

impl Default for Smooth {
    fn default() -> Smooth {
        Smooth { v: [0.0; 6 + BARS] }
    }
}

impl Smooth {
    /// Once a frame: follows `b` (None: no music, it settles to 0).
    pub fn update(&mut self, b: Option<&Bands>, dt: f32) {
        for (i, c) in self.v.iter_mut().enumerate() {
            let v = b.map_or(0.0, |b| b.band(i));
            let k = if v > *c { 18.0 } else { 7.0 };
            *c += (v - *c) * (dt * k).clamp(0.0, 1.0);
        }
    }

    pub fn band(&self, i: usize) -> f32 {
        self.v.get(i).copied().unwrap_or(0.0)
    }
}

/// The bands (the plugin's `vta_music`).
#[derive(Clone, Copy, Default, Debug)]
pub struct Bands {
    pub playing: bool,
    pub level: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub beat: f32,
    /// On any loud hit in the music: as loud as the music is then, then falls away quickly.
    pub peak: f32,
    pub bars: [f32; BARS],
}

impl Bands {
    /// A band by the plugin's number (`MB_*`: level bass mid treble beat peak, then bar0..bar15).
    pub fn band(&self, b: usize) -> f32 {
        match b {
            0 => self.level,
            1 => self.bass,
            2 => self.mid,
            3 => self.treble,
            4 => self.beat,
            5 => self.peak,
            _ => self.bars.get(b - 6).copied().unwrap_or(0.0),
        }
    }

    /// A band by name (`bass`, `bar3`, `bar03`...); None if unknown (the setting is off).
    pub fn index(name: &str) -> Option<usize> {
        let n = name.trim();
        if let Some(i) = ["level", "bass", "mid", "treble", "beat", "peak"].iter().position(|b| *b == n) {
            return Some(i);
        }
        n.strip_prefix("bar").and_then(|k| k.parse::<usize>().ok()).filter(|&k| k < BARS).map(|k| k + 6)
    }
}

struct Tap {
    ring: Vec<f32>,
    total: usize,
    rate: u32,
    at: Option<Instant>,
}

static TAP: Mutex<Tap> = Mutex::new(Tap { ring: Vec::new(), total: 0, rate: 48000, at: None });

/// A mono sample the player sent out (from the audio thread).
pub fn push(v: f32) {
    if let Ok(mut t) = TAP.try_lock() {
        if t.ring.len() < RING {
            t.ring.resize(RING, 0.0);
        }
        let i = t.total % RING;
        t.ring[i] = v;
        t.total += 1;
    }
}

/// The end of one output buffer (from the audio thread).
pub fn played(rate: u32) {
    if let Ok(mut t) = TAP.try_lock() {
        t.rate = rate.max(1);
        t.at = Some(Instant::now());
    }
}

struct Analyser {
    bands: Bands,
    peak_db: f32,
    bass_avg: f32,
    bass_prev: f32,
    /// When the last beat and peak were (seconds on `clock`).
    last_beat: f32,
    all_avg: f32,
    all_prev: f32,
    last_peak: f32,
    clock: f32,
    last: Option<Instant>,
}

impl Analyser {
    const NEW: Analyser = Analyser {
        bands: Bands { playing: false, level: 0.0, bass: 0.0, mid: 0.0, treble: 0.0, beat: 0.0, peak: 0.0, bars: [0.0; BARS] },
        peak_db: -60.0,
        bass_avg: 0.0,
        bass_prev: 0.0,
        last_beat: -9.0,
        all_avg: 0.0,
        all_prev: 0.0,
        last_peak: -9.0,
        clock: 0.0,
        last: None,
    };
}

thread_local! {
    static AN: std::cell::RefCell<Analyser> = const {
        std::cell::RefCell::new(Analyser::NEW)
    };
}

fn fft(re: &mut [f32; N], im: &mut [f32; N]) {
    let mut j = 0;
    for i in 1..N {
        let mut bit = N >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= N {
        let half = size / 2;
        for k in 0..half {
            let a = -2.0 * PI * k as f32 / size as f32;
            let (wr, wi) = (a.cos(), a.sin());
            for i in (0..N).step_by(size) {
                let (x, y) = (i + k, i + k + half);
                let xr = re[y] * wr - im[y] * wi;
                let xi = re[y] * wi + im[y] * wr;
                re[y] = re[x] - xr;
                im[y] = im[x] - xi;
                re[x] += xr;
                im[x] += xi;
            }
        }
        size <<= 1;
    }
}

/// The music now. Every caller in a frame gets the same values: it moves on by the real time
/// passed, at most once every 10 ms.
pub fn bands() -> Bands {
    AN.with(|a| {
        let mut a = a.borrow_mut();
        let now = Instant::now();
        let dt = a.last.map(|l| now.duration_since(l).as_secs_f32()).unwrap_or(0.016);
        if dt < 0.01 {
            return a.bands;
        }
        let dt = dt.min(0.1);
        a.last = Some(now);
        let (samples, rate, playing) = {
            let t = TAP.lock().unwrap_or_else(|e| e.into_inner());
            let playing = t.at.is_some_and(|at| now.duration_since(at).as_secs_f32() < 0.25) && t.total >= N;
            let mut v = [0f32; N];
            if playing {
                for (n, s) in v.iter_mut().enumerate() {
                    *s = t.ring[(t.total - N + n) % RING];
                }
            }
            (v, t.rate as f32, playing)
        };
        a.step(playing.then_some((&samples, rate)), dt);
        a.bands
    })
}

/// The bands over a whole song, `rate` samples a second (mono, from `read`, which fills its
/// buffer and gives false at the end): 50 values a second of level bass mid treble beat peak,
/// smoothed as what grows with the music follows them.
pub fn envelope(rate: u32, read: &mut dyn FnMut(&mut Vec<f32>) -> bool) -> Vec<[f32; 6]> {
    let hop = (rate as usize / 50).max(1);
    let mut a = Analyser::NEW;
    let mut smooth = Smooth::default();
    let mut ring = [0f32; N];
    let (mut filled, mut since) = (0usize, 0usize);
    let mut out = Vec::new();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let more = read(&mut buf);
        for &v in &buf {
            ring[filled % N] = v;
            filled += 1;
            since += 1;
            if since >= hop {
                since = 0;
                // (the last N samples, oldest first)
                let win: [f32; N] = std::array::from_fn(|n| ring[(filled + n) % N]);
                a.step((filled >= N).then_some((&win, rate as f32)), 0.02);
                smooth.update(Some(&a.bands), 0.02);
                out.push(std::array::from_fn(|i| if i >= 4 { a.bands.band(i) } else { smooth.band(i) }));
            }
        }
        if !more {
            return out;
        }
    }
}

impl Analyser {
    /// Moves on `dt` seconds with the music's last `N` samples (None: none playing).
    fn step(&mut self, music: Option<(&[f32; N], f32)>, dt: f32) {
        let a = self;
        a.clock += dt;
        let now = a.clock;
        let playing = music.is_some();
        let (samples, rate) = music.map_or((&[0f32; N], 48000.0), |(s, r)| (s, r));
        let clamp01 = |x: f32| x.clamp(0.0, 1.0);
        let mut b = a.bands;
        if playing {
            let mut re = [0f32; N];
            let mut im = [0f32; N];
            for n in 0..N {
                re[n] = samples[n] * (0.5 - 0.5 * (2.0 * PI * n as f32 / N as f32).cos());
            }
            fft(&mut re, &mut im);
            // bars: 40 Hz .. 16 kHz, each 1.4542 x the last (400^(1/16)), at least one bin each
            let hz = rate / N as f32;
            let mut f = 40.0f32;
            let mut lo = ((f / hz + 0.5) as usize).max(1);
            let (mut db, mut top, mut bass_p, mut all_p, mut centre) = ([0f32; BARS], -120f32, 0f32, 0f32, [0f32; BARS]);
            for k in 0..BARS {
                let f2 = f * 1.454_215_4;
                let hi = ((f2 / hz + 0.5) as usize).max(lo + 1).min(N / 2);
                let p: f32 = (lo.min(hi)..hi).map(|i| re[i] * re[i] + im[i] * im[i]).sum();
                centre[k] = f * 1.2059;
                if centre[k] < 160.0 {
                    bass_p += p;
                }
                all_p += p;
                // a full-scale sine is about 0 dB
                db[k] = 10.0 * (p * (16.0 / (N * N) as f32) + 1e-12).log10();
                top = top.max(db[k]);
                lo = hi;
                f = f2;
            }
            // the gain from the song's own peak: rises at once, falls only 0.15 dB/s, so a light
            // part of the song stays lighter than a heavy one instead of being turned up to match it
            a.peak_db -= 0.15 * dt;
            a.peak_db = if top > a.peak_db { top } else { a.peak_db.max(-50.0) };
            let (rise, fall) = (clamp01(dt * 30.0), 1.8 * dt);
            for k in 0..BARS {
                let v = clamp01((db[k] - (a.peak_db - 42.0)) / 42.0).powi(2);
                let c = b.bars[k];
                b.bars[k] = if v > c { c + (v - c) * rise } else { (c - fall).max(v) };
            }
            // how loud the music is now (0..1, against the song's peak): beats and peaks hit that hard
            let n_bass = centre.iter().filter(|&&c| c < 250.0).count().max(1);
            let loud_bass = clamp01(2.0 * (0..BARS).filter(|&k| centre[k] < 250.0).map(|k| b.bars[k]).sum::<f32>() / n_bass as f32);
            let loud_all = clamp01(2.0 * b.bars.iter().sum::<f32>() / BARS as f32);
            // beat: the bass power jumping well over its recent average
            a.bass_avg += (bass_p - a.bass_avg) * clamp01(dt * 1.5);
            let gap = now - a.last_beat;
            if bass_p > a.bass_avg * 1.6 && bass_p > a.bass_prev && gap > 0.28 && bass_p > 1e-3 {
                b.beat = b.beat.max(loud_bass);
                a.last_beat = now;
            } else {
                b.beat -= b.beat * clamp01(dt * 8.0);
            }
            a.bass_prev = bass_p;
            // peak: the whole music's power jumping well over its recent average (any loud hit)
            a.all_avg += (all_p - a.all_avg) * clamp01(dt * 2.0);
            let gap = now - a.last_peak;
            if all_p > a.all_avg * 1.5 && all_p > a.all_prev && gap > 0.15 && all_p > 1e-3 {
                b.peak = b.peak.max(loud_all);
                a.last_peak = now;
            } else {
                b.peak -= b.peak * clamp01(dt * 10.0);
            }
            a.all_prev = all_p;
            let (mut sum, mut cnt) = ([0f32; 3], [0f32; 3]);
            for k in 0..BARS {
                let g = if centre[k] < 250.0 {
                    0
                } else if centre[k] < 2500.0 {
                    1
                } else {
                    2
                };
                sum[g] += b.bars[k];
                cnt[g] += 1.0;
            }
            b.bass = if cnt[0] > 0.0 { sum[0] / cnt[0] } else { 0.0 };
            b.mid = if cnt[1] > 0.0 { sum[1] / cnt[1] } else { 0.0 };
            b.treble = if cnt[2] > 0.0 { sum[2] / cnt[2] } else { 0.0 };
            b.level = (sum[0] + sum[1] + sum[2]) / BARS as f32;
        } else {
            for v in b.bars.iter_mut() {
                *v = (*v - 1.8 * dt).max(0.0);
            }
            b.beat -= b.beat * clamp01(dt * 8.0);
            b.peak -= b.peak * clamp01(dt * 10.0);
            for v in [&mut b.level, &mut b.bass, &mut b.mid, &mut b.treble] {
                *v = (*v - 1.8 * dt).max(0.0);
            }
        }
        b.playing = playing;
        a.bands = b;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bass_tone_lights_the_bass() {
        for i in 0..4096 {
            push((2.0 * PI * 80.0 * i as f32 / 48000.0).sin() * 0.8);
        }
        played(48000);
        let b = bands();
        assert!(b.playing);
        assert!(b.bass > 0.2, "{b:?}");
        assert!(b.bass > b.treble * 4.0, "{b:?}");
        assert_eq!(Bands::index("bar03"), Some(9));
        assert_eq!(Bands::index("peak"), Some(5));
        assert_eq!(Bands::index("bass"), Some(1));
        assert_eq!(Bands::index("bar16"), None);
    }

    #[test]
    fn a_whole_song_is_read_for_its_bands() {
        // 4 s: a bass note on for 0.25 s every 0.5 s
        let rate = 48000;
        let song: Vec<f32> = (0..rate * 4)
            .map(|i| {
                let t = i as f32 / rate as f32;
                if t % 0.5 < 0.25 { (2.0 * PI * 80.0 * t).sin() * 0.8 } else { 0.0 }
            })
            .collect();
        let mut at = 0;
        let env = envelope(rate as u32, &mut |out| {
            let end = (at + 8192).min(song.len());
            out.extend_from_slice(&song[at..end]);
            at = end;
            at < song.len()
        });
        assert_eq!(env.len(), 200); // 50 a second
        let bass: Vec<f32> = env.iter().map(|e| e[1]).collect();
        assert!(bass.iter().cloned().fold(0.0, f32::max) > 0.3, "{bass:?}");
        // the bass comes and goes with the note
        assert!(bass[110] > bass[124] + 0.1, "{} {}", bass[110], bass[124]);
        // and beats are found on the notes
        assert!(env.iter().filter(|e| e[4] > 0.3).count() >= 4);
    }
}
