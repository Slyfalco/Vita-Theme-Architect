"""Compose the simulator's default home-screen music (played when a theme has
no BGM of its own). Laid out like a stock home-screen loop (same length,
intro / verse / chorus / verse / chorus, a steady plucked pulse, a chorus
without bass); every melody and chord progression here is original.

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
# 67 bars in 134.15 s (~120 BPM): the same length as a stock home-screen loop,
# laid out like one: intro (2 bars), verse (16), chorus (16), verse (16),
# chorus (16), and a 1-bar turn back into the intro.
BARS = 67
LOOP = 134.15
BAR = LOOP / BARS
BEAT = BAR / 4
RNG = np.random.default_rng(80)
SECTIONS = [("intro", 0, 2), ("verse", 2, 16), ("chorus", 18, 16), ("verse2", 34, 16), ("chorus", 50, 16), ("turn", 66, 1)]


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


def pad_voice(freq, dur, detune, attack=1.0):
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = freq * (1 + detune)
    wob = 1 + 0.0015 * np.sin(2 * math.pi * 0.21 * t + freq)
    ph = 2 * math.pi * np.cumsum(np.full(n, f) * wob) / SR
    s = np.sin(ph) + 0.18 * np.sin(3 * ph) + 0.06 * np.sin(5 * ph)
    return s * env_adsr(n, attack, 1.2)


def pluck(freq, decay=0.45):
    """A soft mallet / kalimba pluck for the eighth-note pulse."""
    n = int((decay * 4) * SR)
    t = np.arange(n) / SR
    s = np.sin(2 * math.pi * freq * t) * np.exp(-t / decay)
    s += 0.35 * np.sin(2 * math.pi * freq * 4.0 * t) * np.exp(-t / (decay * 0.18))
    s += 0.12 * np.sin(2 * math.pi * freq * 2.0 * t) * np.exp(-t / (decay * 0.5))
    return s * np.minimum(1.0, t / 0.003)


def bell(freq, dur):
    n = int((dur + 2.0) * SR)
    t = np.arange(n) / SR
    mod = 1.4 * np.exp(-t / 0.3) * np.sin(2 * math.pi * freq * 3.5 * t)
    s = np.sin(2 * math.pi * freq * t + mod) * np.exp(-t / 1.2)
    s += 0.25 * np.sin(2 * math.pi * freq * 2 * t) * np.exp(-t / 0.5)
    return s * np.minimum(1.0, t / 0.004)


def lead(freq, dur):
    """A soft, breathy lead for the chorus melody (sine + gentle vibrato)."""
    n = int((dur + 0.6) * SR)
    t = np.arange(n) / SR
    vib = 1 + 0.012 * np.sin(2 * math.pi * 7.5 * t) * np.minimum(1, t / 0.15)
    ph = 2 * math.pi * np.cumsum(np.full(n, freq) * vib) / SR
    s = np.sin(ph) + 0.2 * np.sin(2 * ph)
    e = np.minimum(1.0, t / 0.05) * np.where(t < dur, 1.0, np.exp(-(t - dur) / 0.15))
    return s * e


def tick():
    """A tiny digital tick (the "tech" transients over the texture)."""
    n = int(0.012 * SR)
    t = np.arange(n) / SR
    x = RNG.standard_normal(n) * np.exp(-t / 0.0012)
    x = x - lowpass(x, 5000)
    return x


def blip(f0, f1, dur=0.07):
    """A short digital chirp: a soft square sliding in pitch."""
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = f0 * (f1 / f0) ** (t / dur)
    ph = 2 * math.pi * np.cumsum(f) / SR
    s = np.tanh(3 * np.sin(ph)) * np.exp(-t / (dur * 0.6))
    return lowpass(s * np.minimum(1, t / 0.002), 2500)


def thump(dur=0.35):
    """A soft, round sub thump."""
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = 50 + 40 * np.exp(-t / 0.04)
    return np.sin(2 * math.pi * np.cumsum(f) / SR) * np.exp(-t / 0.12)


def bass(freq, dur):
    n = int(dur * SR)
    t = np.arange(n) / SR
    s = np.sin(2 * math.pi * freq * t) + 0.12 * np.sin(4 * math.pi * freq * t)
    return s * env_adsr(n, 0.05, 0.4)


# Chords (voicing, bass root), two bars each.
VERSE = [
    ([62, 69, 73, 76, 78], 38),   # Dmaj9
    ([66, 69, 73, 76, 81], 42),   # F#m7
    ([67, 71, 74, 78, 81], 43),   # Gmaj7(9)
    ([64, 71, 74, 78, 79], 40),   # Em9
    ([59, 66, 69, 74, 78], 35),   # Bm7
    ([67, 71, 74, 78, 81], 43),   # Gmaj9
    ([69, 74, 76, 81], 45),       # Asus4
    ([62, 69, 73, 78, 81], 38),   # Dmaj7
]
CHORUS = [
    ([67, 71, 74, 78], 43),       # Gmaj7
    ([69, 73, 76, 81], 45),       # A
    ([66, 69, 73, 76], 42),       # F#m7
    ([59, 66, 69, 73, 74], 35),   # Bm9
    ([64, 67, 71, 74], 40),       # Em7
    ([69, 74, 76, 79], 45),       # A7sus4
    ([62, 66, 69, 73], 38),       # Dmaj7
    ([62, 69, 74, 76], 38),       # Dadd9
]

# Verse bells (sparse) and the chorus melody: four bars each, (beat, note, beats).
VERSE_BELLS = [
    [(0, 81, 2), (3, 78, 1), (4, 76, 2), (8, 83, 2), (11, 81, 1), (12, 78, 4)],
    [(0, 76, 1), (1, 78, 1), (2, 81, 2), (6, 86, 2), (8, 83, 2), (12, 81, 4)],
    [(0, 78, 2), (2, 76, 2), (4, 71, 4), (10, 74, 1), (11, 76, 1), (12, 78, 4)],
    [(0, 81, 1), (1, 83, 1), (2, 86, 2), (6, 83, 2), (8, 78, 4), (12, 74, 4)],
]
CHORUS_TUNE = [
    [(0, 74, 1), (1, 76, 1), (2, 78, 2), (4, 81, 3), (7, 78, 1), (8, 76, 2), (10, 74, 2), (12, 76, 4)],
    [(0, 78, 1), (1, 81, 1), (2, 83, 2), (4, 81, 2), (6, 78, 2), (8, 83, 3), (11, 81, 1), (12, 78, 4)],
    [(0, 74, 1), (1, 76, 1), (2, 78, 2), (4, 81, 3), (7, 83, 1), (8, 86, 2), (10, 83, 2), (12, 81, 4)],
    [(0, 83, 1), (1, 81, 1), (2, 78, 2), (4, 76, 2), (6, 78, 2), (8, 74, 6), (14, 76, 1), (15, 78, 1)],
]


def render_once(L, R, offset):
    def stereo(t, sig, pan=0.5, gain=1.0):
        add(L, t, sig * gain * (1 - pan) * 1.4)
        add(R, t, sig * gain * pan * 1.4)

    for name, first, length in SECTIONS:
        t0 = offset + first * BAR
        loud = {"intro": 0.8, "verse": 0.85, "verse2": 1.0, "chorus": 1.15, "turn": 0.7}[name]
        prog = CHORUS if name == "chorus" else VERSE
        for b in range(length):
            bar_t = t0 + b * BAR
            # Intro and the turn use the first / last verse chords.
            idx = (b // 2) % 8 if name not in ("intro", "turn") else (0 if name == "intro" else 7)
            notes, root = prog[idx]
            if prog is VERSE and idx == 6 and b % 2 == 1:
                notes = [69, 73, 76, 81]  # Asus4 resolves to A
            # Pads (a new swell every two bars).
            if b % 2 == 0 or name in ("intro", "turn"):
                dur = (2 if name not in ("intro", "turn") else length) * BAR + 1.2
                for i, n in enumerate(notes):
                    up = 12 if name == "chorus" and i >= len(notes) - 2 else 0
                    for side, det in ((0.15, -0.0025), (0.85, 0.0025)):
                        stereo(bar_t, pad_voice(midi(n + up), dur, det * (1 + 0.15 * i)), side, 0.075 * loud)
            # Bass: verse only (the chorus floats without it, as the reference does).
            if name in ("intro", "verse", "verse2", "turn") and b % 2 == 0:
                for k in range(2 if name != "turn" else 1):
                    for beat in (0, 2.5):
                        stereo(bar_t + k * BAR + beat * BEAT, bass(midi(root), 1.4 * BEAT), 0.5, 0.2 * loud)
            # The eighth-note pulse (not in the intro): chord tones up and down.
            if name != "intro":
                tones = sorted(notes)
                pattern = [0, 2, 1, 3, 2, 1, 3, 2]
                for e in range(8):
                    n = tones[pattern[e] % len(tones)]
                    vel = (1.0 if e % 2 == 0 else 0.7) * (0.9 + 0.1 * math.sin(b + e))
                    stereo(bar_t + e * BEAT / 2, pluck(midi(n)), 0.35 + 0.3 * (e % 2), 0.05 * vel * loud)
        # The "tech" layer, bar by bar.
        for b in range(length):
            bar_t = t0 + b * BAR
            idx = (b // 2) % 8 if name not in ("intro", "turn") else 0
            notes = sorted(prog[idx][0])
            if name in ("verse", "verse2"):
                # A fast, quiet 16th-note shimmer high up, and a tick on each beat.
                for st in range(16):
                    n = notes[(st * 3) % len(notes)] + 12
                    stereo(bar_t + st * BEAT / 4, pluck(midi(n), 0.12), 0.2 + 0.6 * (st % 2), 0.018 * loud)
                for beat in range(4):
                    stereo(bar_t + beat * BEAT, tick(), 0.5 + 0.3 * (1 if beat % 2 else -1), 0.05 * loud)
            if name == "chorus":
                # Soft sub thumps on beats 1 and 3, a chirp every two bars.
                for beat in (0, 2):
                    stereo(bar_t + beat * BEAT, thump(), 0.5, 0.28 * loud)
                if b % 2 == 1:
                    up = midi(notes[-1])
                    stereo(bar_t + 3.5 * BEAT, blip(up, up * 2), 0.7, 0.05 * loud)
                if b % 4 == 3:
                    down = midi(notes[0] + 12)
                    stereo(bar_t + 1.75 * BEAT, blip(down * 1.5, down * 0.75, 0.09), 0.3, 0.04 * loud)
        # Melodies, four bars at a time.
        if name in ("verse", "verse2", "chorus"):
            tunes = CHORUS_TUNE if name == "chorus" else VERSE_BELLS
            for ph in range(length // 4):
                base = t0 + ph * 4 * BAR
                for beat, note, beats in tunes[ph % 4]:
                    if name == "chorus":
                        stereo(base + beat * BEAT, lead(midi(note - 12), beats * BEAT * 0.95), 0.5, 0.075 * loud)
                        stereo(base + beat * BEAT, bell(midi(note), beats * BEAT), 0.6, 0.025 * loud)
                    else:
                        stereo(base + beat * BEAT, bell(midi(note), beats * BEAT), 0.5 + 0.25 * math.sin(note), 0.09 * loud)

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
    L2 = echo(L, 1.5, 0.35, 0.3) + 0.12 * echo(R, 0.75, 0.35, 0.25)
    R2 = echo(R, 1.5, 0.35, 0.3) + 0.12 * echo(L, 0.75, 0.35, 0.25)
    L3 = L2 * 0.8 + 0.4 * reverb(L2)
    R3 = R2 * 0.8 + 0.4 * reverb(R2)
    # The chorus stutters: the whole sound cuts out on a rhythmic pattern.
    gate = np.ones(len(L3))
    patterns = [[1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 0, 1], [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 1, 1, 1, 0]]
    ramp = int(0.003 * SR)
    for pass_ in range(2):
        for name, first, length in SECTIONS:
            if name != "chorus":
                continue
            for b in range(length):
                for st, on in enumerate(patterns[b % 2]):
                    if on:
                        continue
                    i = int((pass_ * LOOP + (first + b) * BAR + st * BEAT / 4) * SR)
                    j = min(len(gate), i + int(BEAT / 4 * SR))
                    gate[i:j] = 0.0
                    gate[i:i + ramp] = np.minimum(gate[i:i + ramp], np.linspace(1, 0, len(gate[i:i + ramp])))
                    k = min(len(gate), j + ramp)
                    gate[j:k] = np.minimum(gate[j:k], np.linspace(0, 1, k - j))
    L3 *= gate
    R3 *= gate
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
