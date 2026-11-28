"""Compose the simulator's default home-screen music (played when a theme has
no BGM of its own).

An original piece, written here from scratch: it only shares the general mood
of a handheld's home screen (D major, ~80 BPM, soft airy pads, sparse bell
notes, quiet and warm). Melody, chords and arrangement are its own.

It loops seamlessly from end to start: the piece is rendered twice in a row
and the second pass kept, so reverb and echo tails carry across the loop.

    python scripts/gen_sim_default_bgm.py <out.wav>

Then encode to AT9 with a whole-song loop (see crates/vta-core/examples/to_at9.rs):

    cargo run -p vta-core --example to_at9 --release -- <out.wav> Assets/Sounds/sim/default_bgm.at9
"""
import math
import sys
import wave

import numpy as np

SR = 48_000
# 48 bars in 134.15 s: the same length as a stock home-screen loop.
BPM = 48 * 4 * 60 / 134.15
BEAT = 60.0 / BPM
BAR = 4 * BEAT
BARS = 48
LOOP = BARS * BAR                     # 134.15 s
RNG = np.random.default_rng(80)


def midi(n):
    return 440.0 * 2 ** ((n - 69) / 12)


def env_adsr(n, a, r, sustain=1.0):
    t = np.arange(n) / SR
    e = np.minimum(1.0, t / max(a, 1e-4)) * sustain
    rel = int(r * SR)
    if rel and rel < n:
        e[-rel:] *= np.linspace(1, 0, rel) ** 1.5
    return e


def add(buf, start_s, sig):
    i = int(start_s * SR)
    j = min(len(buf), i + len(sig))
    if j > i:
        buf[i:j] += sig[: j - i]


def lowpass(x, f):
    """One-pole lowpass (gentle, warm)."""
    a = math.exp(-2 * math.pi * f / SR)
    y = np.empty_like(x)
    acc = 0.0
    for i, v in enumerate(x):
        acc = (1 - a) * v + a * acc
        y[i] = acc
    return y


def pad_voice(freq, dur, detune):
    """A soft pad note: sine plus a little odd-harmonic body, slowly swelling."""
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = freq * (1 + detune)
    wob = 1 + 0.0015 * np.sin(2 * math.pi * 0.21 * t + freq)
    ph = 2 * math.pi * np.cumsum(np.full(n, f) * wob) / SR
    s = np.sin(ph) + 0.18 * np.sin(3 * ph) + 0.06 * np.sin(5 * ph)
    return s * env_adsr(n, 1.4, 1.6)


def bell(freq, dur):
    """A small FM bell / electric-piano tone."""
    n = int((dur + 2.5) * SR)
    t = np.arange(n) / SR
    mod_env = np.exp(-t / 0.35)
    mod = 1.6 * mod_env * np.sin(2 * math.pi * freq * 3.5 * t)
    s = np.sin(2 * math.pi * freq * t + mod) * np.exp(-t / 1.4)
    s += 0.25 * np.sin(2 * math.pi * freq * 2 * t) * np.exp(-t / 0.6)
    return s * np.minimum(1.0, t / 0.004)


def bass(freq, dur):
    n = int(dur * SR)
    t = np.arange(n) / SR
    s = np.sin(2 * math.pi * freq * t) + 0.12 * np.sin(4 * math.pi * freq * t)
    return s * env_adsr(n, 0.25, 0.8)


# The chords: two bars each, eight chords, played twice (32 bars).
CHORDS = [
    ([50, 57, 61, 64, 66], 38),   # Dmaj9
    ([54, 57, 61, 64, 69], 42),   # F#m7
    ([55, 59, 62, 66, 69], 43),   # Gmaj7(9)
    ([52, 59, 62, 66, 67], 40),   # Em9
    ([47, 54, 57, 62, 66], 35),   # Bm7
    ([55, 59, 62, 66, 69], 43),   # Gmaj9
    ([57, 62, 64, 69], 45),       # Asus4 (resolving to A in its second bar)
    ([50, 57, 61, 66, 69], 38),   # Dmaj7
]

# Bell phrases: four bars each, (beat, note, beats).
PHRASES = [
    [(0, 81, 2), (2, 78, 1), (3, 76, 1), (4, 74, 3), (8, 83, 2), (10, 81, 2), (12, 78, 4)],
    [(0, 76, 1.5), (1.5, 78, 0.5), (2, 81, 2), (4, 86, 3), (8, 83, 1), (9, 81, 1), (10, 78, 2), (12, 81, 4)],
    [(0, 78, 2), (2, 76, 2), (4, 71, 3), (8, 74, 1), (9, 76, 1), (10, 78, 2), (12, 76, 4)],
    [(0, 81, 1), (1, 83, 1), (2, 86, 2), (4, 83, 2), (6, 81, 2), (8, 78, 3), (12, 74, 4)],
]


def render_once(L, R, offset):
    for rep in range(3):
        for k, (notes, root) in enumerate(CHORDS):
            start = offset + (rep * 8 + k) * 2 * BAR
            notes = [n + 12 if i else n for i, n in enumerate(notes)]  # warm mid register
            dur = 2 * BAR + 1.6
            if k == 6:  # Asus4, then A
                for half, voicing in ((0, notes), (1, [57, 73, 76, 81])):
                    for i, n in enumerate(voicing):
                        add(L, start + half * BAR, 0.10 * pad_voice(midi(n), BAR + 1.6, -0.0025 - 0.0004 * i))
                        add(R, start + half * BAR, 0.10 * pad_voice(midi(n), BAR + 1.6, 0.0025 + 0.0004 * i))
            else:
                for i, n in enumerate(notes):
                    add(L, start, 0.10 * pad_voice(midi(n), dur, -0.0025 - 0.0004 * i))
                    add(R, start, 0.10 * pad_voice(midi(n), dur, 0.0025 + 0.0004 * i))
            b = 0.08 * bass(midi(root), 2 * BAR + 0.6)
            add(L, start, b)
            add(R, start, b)
    # Bells: twelve phrases over the 48 bars; the middle third a touch brighter.
    order = [0, 1, 2, 3, 2, 3, 0, 1, 0, 1, 2, 3]
    for p, idx in enumerate(order):
        base = offset + p * 4 * BAR
        for beat, note, beats in PHRASES[idx]:
            lift = 12 if (4 <= p < 8 and beat >= 8) else 0
            s = 0.16 * bell(midi(note + lift - 12), beats * BEAT)
            pan = 0.5 + 0.3 * math.sin(note)
            add(L, base + beat * BEAT, s * (1 - pan) * 1.4)
            add(R, base + beat * BEAT, s * pan * 1.4)
    # A quiet high sparkle on the off-beats of every other bar.
    for bar in range(0, BARS, 2):
        notes, _ = CHORDS[(bar // 2) % 8]
        for i, beat in enumerate((1.5, 2.5, 3.5)):
            n = notes[-1 - i] + 24
            s = 0.025 * bell(midi(n), 0.4)
            add(L if i % 2 else R, offset + bar * BAR + beat * BEAT, s)


def reverb(x):
    """A soft hall: convolution with ~3 s of decaying, smoothed noise."""
    n = int(3.0 * SR)
    t = np.arange(n) / SR
    ir = RNG.standard_normal(n) * np.exp(-t / 0.9)
    ir = lowpass(ir, 3500)
    ir /= np.sqrt(np.sum(ir ** 2))
    size = 1 << int(np.ceil(np.log2(len(x) + n)))
    y = np.fft.irfft(np.fft.rfft(x, size) * np.fft.rfft(ir, size), size)[: len(x)]
    return y


def echo(x, delay_beats, feedback, mix):
    d = int(delay_beats * BEAT * SR)
    y = x.copy()
    for k in range(1, 6):
        if k * d >= len(x):
            break
        y[k * d:] += x[: len(x) - k * d] * (feedback ** k) * mix
    return y


def main():
    out = sys.argv[1]
    total = int((2 * LOOP + 4) * SR)
    L = np.zeros(total)
    R = np.zeros(total)
    for pass_ in range(2):
        render_once(L, R, pass_ * LOOP)
    # Ping-pong echo on the whole mix (subtle), then the hall.
    L2 = echo(L, 1.5, 0.45, 0.35) + 0.15 * echo(R, 0.75, 0.4, 0.3)
    R2 = echo(R, 1.5, 0.45, 0.35) + 0.15 * echo(L, 0.75, 0.4, 0.3)
    L3 = L2 * 0.75 + 0.55 * reverb(L2)
    R3 = R2 * 0.75 + 0.55 * reverb(R2)
    # Warmth: keep it mostly below ~2.5 kHz, like the reference mood.
    L3 = lowpass(L3, 3600)
    R3 = lowpass(R3, 3600)
    # The second pass: everything from the first pass's tail is already in it.
    a, b = int(LOOP * SR), int(2 * LOOP * SR)
    st = np.stack([L3[a:b], R3[a:b]], axis=1)
    # Loudness: about -35 dBFS RMS as mono (a quiet home-screen bed).
    rms = np.sqrt(np.mean(st ** 2))
    st *= 10 ** (-32.5 / 20) / max(rms, 1e-9)
    st = np.clip(st, -0.98, 0.98)
    with wave.open(out, "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes((st * 32767).astype("<i2").tobytes())
    print("wrote", out, f"{LOOP:.1f} s")


if __name__ == "__main__":
    main()
