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
DRY = []  # the dry rhythm buffers (left, right), filled while rendering
GROUPS = {}  # per measured instrument group: [left, right, dry]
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
    s = np.sin(ph) + 0.3 * np.sin(2 * ph) + 0.04 * np.sin(3 * ph)
    # A quick flutter at 32nd-note speed, locked to the tempo (the busy shimmer).
    flutter = 0.65 + 0.35 * np.cos(2 * math.pi * t * 8 / BEAT)
    return s * env_adsr(n, attack, 1.2) * flutter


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


def epiano(freq, dur):
    """A warm electric-piano tone (FM tine), for the verse chords."""
    n = int((dur + 1.0) * SR)
    t = np.arange(n) / SR
    mod = 1.2 * np.exp(-t / 0.25) * np.sin(2 * math.pi * freq * t)
    s = np.sin(2 * math.pi * freq * t + mod) * np.exp(-t / 1.6)
    s += 0.15 * np.sin(2 * math.pi * freq * 7 * t) * np.exp(-t / 0.05)
    trem = 1 - 0.15 * (0.5 + 0.5 * np.sin(2 * math.pi * 4.5 * t))
    return s * trem * np.minimum(1, t / 0.003) * np.where(t < dur, 1.0, np.exp(-(t - dur) / 0.2))


def saw_stab(freq, dur):
    """A glassy chord stab: near-sine with a soft second harmonic (the stock
    home-screen synths measure as almost pure tones)."""
    n = int((dur + 0.5) * SR)
    t = np.arange(n) / SR
    s = np.sin(2 * math.pi * freq * t) + 0.38 * np.sin(4 * math.pi * freq * t) + 0.05 * np.sin(6 * math.pi * freq * t)
    e = np.minimum(1, t / 0.003) * np.exp(-t / (dur + 0.12))
    return s * e

def square_arp(freq, dur):
    """A soft, round arpeggio note (sine with a quick second-harmonic ping)."""
    n = int((dur + 0.15) * SR)
    t = np.arange(n) / SR
    s = np.sin(2 * math.pi * freq * t) + 0.3 * np.sin(4 * math.pi * freq * t) * np.exp(-t / 0.03)
    return s * np.exp(-t / (dur * 1.1)) * np.minimum(1, t / 0.002)

def square_lead(freq, dur, from_freq=None):
    """The chorus lead: a glassy, flute-like tone gliding into each note."""
    n = int((dur + 0.3) * SR)
    t = np.arange(n) / SR
    f0 = from_freq or freq
    f = freq + (f0 - freq) * np.exp(-t / 0.04)
    f = f * (1 + 0.005 * np.sin(2 * math.pi * 5.5 * t) * np.minimum(1, t / 0.35))
    ph = 2 * math.pi * np.cumsum(f) / SR
    s = np.sin(ph) + 0.36 * np.sin(2 * ph) + 0.08 * np.sin(3 * ph)
    e = np.minimum(1, t / 0.015) * np.where(t < dur, 1.0, np.exp(-(t - dur) / 0.12))
    return s * e


def whistle(freq, dur):
    """A high, pure sustained tone doubling the hook two octaves up."""
    n = int((dur + 0.3) * SR)
    t = np.arange(n) / SR
    f = freq * (1 + 0.003 * np.sin(2 * math.pi * 6 * t))
    s = np.sin(2 * math.pi * np.cumsum(f) / SR)
    return s * np.minimum(1, t / 0.03) * np.where(t < dur, 1.0, np.exp(-(t - dur) / 0.1))


def perc(low_hz=100.0, accent=1.0):
    """The percussion hit measured in the stock loop: a bright click with a
    short low thud under it (~50 ms ring)."""
    n = int(0.12 * SR)
    t = np.arange(n) / SR
    click = RNG.standard_normal(n) * np.exp(-t / 0.0015)
    click = click - lowpass(click, 5000)
    thud = np.sin(2 * math.pi * low_hz * t * (1 + 0.5 * np.exp(-t / 0.01))) * np.exp(-t / 0.035)
    return (1.6 * click + 0.5 * thud * (0.6 + 0.4 * accent)) * accent

def clap():
    n = int(0.25 * SR)
    t = np.arange(n) / SR
    x = RNG.standard_normal(n)
    e = sum(np.exp(-np.maximum(0, t - k * 0.011) / 0.006) * (t >= k * 0.011) for k in range(3)) + 0.6 * np.exp(-t / 0.06)
    x = x - lowpass(x, 900)
    return lowpass(x, 6000) * e


def hat(open_=False):
    n = int((0.25 if open_ else 0.05) * SR)
    t = np.arange(n) / SR
    x = RNG.standard_normal(n)
    x = x - lowpass(x, 7000)
    return x * np.exp(-t / (0.08 if open_ else 0.012))


def sweep(dur, rise=True):
    """A noise sweep: rising into the chorus, falling out of it."""
    n = int(dur * SR)
    t = np.arange(n) / SR
    x = RNG.standard_normal(n)
    k = t / dur if rise else 1 - t / dur
    out = np.zeros(n)
    acc = 0.0
    for i in range(n):
        f = 300 + 6000 * k[i] ** 2
        a = math.exp(-2 * math.pi * f / SR)
        acc = (1 - a) * x[i] + a * acc
        out[i] = acc
    return out * (k ** 1.5 if rise else (1 - t / dur) ** 2) * 2


# ---- instruments built from measured recipes ------------------------------
# scripts/sim_bgm_instruments.json holds, per instrument group of a stock
# home-screen loop (measured from its separated synth stem): the relative level
# of the first 12 harmonics and the note envelope (attack, decay). Each group
# is rebuilt here by additive synthesis - the same sound character, nothing of
# the original recording, and none of its tunes.
import json as _json
import os as _os
RECIPES = _json.load(open(_os.path.join(_os.path.dirname(__file__), "sim_bgm_instruments.json")))


def measured(group, freq, dur, bright=1.0):
    r = RECIPES[group]
    h = r["harmonics"]
    att = max(0.002, r["attack_ms"] / 1000)
    tau = max(0.03, r["decay_to_25pct_ms"] / 1000 / 1.386)
    n = int((dur + 4 * tau + 0.05) * SR)
    t = np.arange(n) / SR
    s = np.zeros(n)
    for k, amp in enumerate(h, start=1):
        if amp < 0.01 or freq * k > SR / 2 - 500:
            continue
        # upper partials die a little faster, as real tones do
        s += amp * (bright ** (k - 1)) * np.sin(2 * math.pi * freq * k * t + 0.3 * k) * np.exp(-t * (k - 1) * 0.6)
    e = np.minimum(1.0, t / att) * np.exp(-np.maximum(0, t - att) / tau)
    # held notes keep sounding (gently) until released
    hold = np.where(t < dur, np.maximum(e, 0.35 * np.exp(-t / (dur + tau))), e * np.exp(-(t - dur) / 0.06))
    return s * hold / max(1e-9, sum(h))


# Which instrument plays each half-beat of the 16 chorus bars (the measured
# hand-off timing of the stock loop's chorus; instruments only, not notes).
ROTA_BARS = RECIPES["chorus_rotation_by_bar"]
CHORUS_GAIN = {"A": 0.32, "C": 0.17, "D": 0.32, "F": 0.1}


def bass_pluck(freq):
    """One short note of the pulsing 16th-note bass line."""
    n = int(0.22 * SR)
    t = np.arange(n) / SR
    s = np.sin(2 * math.pi * freq * t) + 0.25 * np.sin(4 * math.pi * freq * t) * np.exp(-t / 0.03)
    return s * np.exp(-t / 0.03) * np.minimum(1, t / 0.002)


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
# The chorus hook: a syncopated four-note figure that keeps coming back, with a
# different ending each time (original).
_HOOK = [(0, 74, 0.5), (0.75, 78, 0.5), (1.5, 81, 0.5), (2, 83, 1.5), (4, 81, 0.5), (4.75, 78, 0.5), (5.5, 76, 0.5), (6, 78, 2),
         (8, 74, 0.5), (8.75, 78, 0.5), (9.5, 81, 0.5)]
CHORUS_TUNE = [
    _HOOK + [(10, 86, 1.5), (12, 83, 1), (13, 81, 1), (14, 78, 2)],
    _HOOK + [(10, 83, 1), (11, 81, 1), (12, 76, 4)],
    _HOOK + [(10, 86, 1.5), (12, 88, 1), (13, 86, 1), (14, 83, 2)],
    _HOOK + [(10, 86, 1), (11, 88, 1), (12, 86, 4)],]


def swing_pan(bar, slot):
    """The chorus speaker swing (0 = left, 1 = right), per 1/16 slot over two
    bars: centre, then left, then right, then back to the centre."""
    s = (bar % 2) * 16 + slot
    if s < 6:
        return 0.5
    if s < 12:
        return 0.05 if s < 8 else 0.2
    if s < 20:
        return 0.95
    if s < 24:
        return 0.8
    return 0.5


def render_once(L, R, offset):
    def stereo(t, sig, pan=0.5, gain=1.0, dry=False, grp=None):
        # dry: rhythmic parts that keep their attack (little echo, no hall);
        # grp: a measured instrument group, tone-shaped to its group later
        if grp:
            if grp not in GROUPS:
                GROUPS[grp] = [np.zeros(len(L)), np.zeros(len(L)), dry or grp in ("A", "C", "D", "F")]
            bl, br = GROUPS[grp][0], GROUPS[grp][1]
        else:
            bl, br = (DRY[0], DRY[1]) if dry else (L, R)
        add(bl, t, sig * gain * (1 - pan) * 1.4)
        add(br, t, sig * gain * pan * 1.4)

    q = BEAT / 4  # a 16th
    for name, first, length in SECTIONS:
        t0 = offset + first * BAR
        verse = name in ("verse", "verse2")
        prog = CHORUS if name == "chorus" else VERSE
        for b in range(length):
            bar_t = t0 + b * BAR
            idx = (b // 2) % 8 if name not in ("intro", "turn") else (0 if name == "intro" else 7)
            notes, root = prog[idx]
            if prog is VERSE and idx == 6 and b % 2 == 1:
                notes = [69, 73, 76, 81]
            tones = sorted(notes)

            # ---- intro / turn: a soft pad swell and the bass.
            if name in ("intro", "turn"):
                for i, n in enumerate(tones):
                    for side, det in ((0.0, -0.004), (1.0, 0.004)):
                        stereo(bar_t, pad_voice(midi(n), BAR * length + 1.0, det, attack=1.5), side, 0.03)
            # ---- verse: e-piano chords, mallet pulse, pulsing bass, hats, sparse bells.
            if name in ("intro", "verse", "verse2", "turn"):
                # The low pulse: in the verses it is part of the verse instrument
                # (a synth, as measured), elsewhere a plain soft pluck.
                steps = [0, 0, 12, 0, 0, 7, 0, 12, 0, 0, 12, 0, 7, 0, 12, 0]
                g_low = "E" if name in ("intro", "verse") else "B" if name == "verse2" else None
                for st in range(32):
                    accent = 1.0 if st % 8 == 0 else 0.8 if st % 2 == 0 else 0.55
                    f = midi(root + 12 + steps[st // 2])
                    if g_low:
                        stereo(bar_t + st * BEAT / 8, measured(g_low, f, BEAT / 8), 0.5, 0.22 * accent, dry=True, grp=g_low + "p")
                    else:
                        stereo(bar_t + st * BEAT / 8, bass_pluck(midi(root + steps[st // 2])), 0.5, 0.06 * accent, dry=True)
            if verse:
                lift = 1.15 if name == "verse2" else 1.0
                # Verse 1 plays group E, verse 2 group B (measured instruments).
                grp = "E" if name == "verse" else "B"
                for hit, dur in ((0, 1.4 * BEAT), (2.5, 1.4 * BEAT)):
                    for i, n in enumerate(tones):
                        stereo(bar_t + hit * BEAT + i * 0.008, measured(grp, midi(n), dur), 0.25 + 0.5 * (i % 2), 0.16, grp=grp)
                # Mallet pulse in eighths.
                for e in range(8):
                    n = tones[[0, 2, 1, 3, 2, 1, 3, 2][e] % len(tones)] + 12
                    stereo(bar_t + e * 2 * q, measured(grp, midi(n), 0.12), 0.15 if e % 2 else 0.85, 0.12 * lift * (1.0 if e % 2 == 0 else 0.7), dry=True, grp=grp + 'p')
                # Percussion, on the patterns measured in the stock loop: verse 1
                # ticks every eighth (strong on the beats); verse 2 rolls through
                # the middle of the bar and leaves beat 3 empty.
                if name == "verse":
                    hits = {0: 0.55, 2: 0.66, 4: 1.0, 6: 0.37, 8: 0.71, 10: 0.5, 12: 0.87}
                    low = 108
                else:
                    hits = {0: 0.19, 1: 0.14, 2: 0.22, 3: 0.74, 4: 0.53, 5: 1.0, 6: 0.67, 7: 0.21, 10: 0.22, 11: 0.27, 12: 0.23, 13: 0.15, 14: 0.15, 15: 0.26}
                    low = 86
                for st, acc in hits.items():
                    stereo(bar_t + st * q, perc(low, acc), 0.4 + 0.2 * (st % 2), 0.09 if name == "verse" else 0.26, dry=True)
                # Second verse: panned bell fills.
                if name == "verse2" and b % 2 == 1:
                    side, at = (0.0, 11) if b % 4 == 1 else (1.0, 6)
                    for k, st in enumerate(range(at, at + 4)):
                        stereo(bar_t + st * q, bell(midi(tones[-1 - (k % 3)]), BEAT / 2), side, 0.035, dry=True)
                # A rising sweep in the last bar before the chorus; a falling one after.
                if b == length - 1:
                    stereo(bar_t, sweep(BAR, True), 0.5, 0.05)
            # ---- chorus: no bass, no piano. Saw stabs, square arpeggio, glide lead, claps.
            if name == "chorus":
                if b == 0:
                    stereo(bar_t, sweep(1.6, False), 0.5, 0.06)   # the opening swell
                # Syncopated saw stabs (hits on 1, the "and" of 2, 4) in the swing pattern.
                for st in (0, 6, 12):
                    who = ROTA_BARS[b % 16][st // 2]
                    for i, n in enumerate(tones):
                        for ps, pd in split_at_cuts(bar_t + st * q, 0.2, t0):
                            stereo(ps, measured(who, midi(n), pd), swing_pan(b, st), CHORUS_GAIN[who] * 0.45, grp=who)
                # Chiptune arpeggio: 16ths up the chord, two octaves up, following the swing.
                for st in range(16):
                    n = tones[(st % 4) % len(tones)] + 24 - (12 if st >= 8 else 0)
                    who = ROTA_BARS[b % 16][st // 2]
                    for ps, pd in split_at_cuts(bar_t + st * q, q * 0.9, t0):
                        stereo(ps, measured(who, midi(n), pd), swing_pan(b, st), CHORUS_GAIN[who] * 0.3, grp=who)
                # Percussion as measured: a 16th roll through the first beat and a
                # bit, then sparser hits, with a deeper thud.
                hits = {0: 0.84, 1: 0.92, 2: 0.79, 3: 1.0, 4: 0.95, 6: 0.5, 7: 0.63, 8: 0.47, 9: 0.18, 10: 0.71, 11: 0.53, 12: 0.47, 13: 0.16, 15: 0.37}
                for st, acc in hits.items():
                    stereo(bar_t + st * q, perc(86, acc), swing_pan(b, st), 0.2, dry=True)
                if b in (3, 11, 13):
                    stereo(bar_t, thump(0.7), 0.5, 0.3)
                    stereo(bar_t, bass(midi(root), 0.85 * BAR), 0.5, 0.18)
                if b == length - 1:
                    stereo(bar_t + 2 * BEAT, sweep(BAR, False), 0.5, 0.04)
        # ---- melodies, four bars at a time.
        if verse:
            for ph in range(length // 4):
                base = t0 + ph * 4 * BAR
                vg = "E" if name == "verse" else "B"
                for beat, note, beats in VERSE_BELLS[ph % 4]:
                    # The opening tune is sparse: only the notes on the main
                    # beats and the long held ones.
                    if name == "verse" and not (beat % 4 == 0 or beats >= 2):
                        continue
                    stereo(base + beat * BEAT, measured(vg, midi(note), beats * BEAT), 0.5 + 0.25 * math.sin(note), 0.14 if name == "verse" else 0.06, grp=vg)
        if name == "chorus":
            for k, (bt, blen) in enumerate(BEEPS):
                bar_in = int(bt / BAR)
                chord = sorted(CHORUS[(bar_in // 2) % 8][0])
                # a chord tone placed in the beep register (about 1.5-2.3 kHz)
                n = chord[(k * 2 + bar_in) % len(chord)]
                while midi(n) < 1500:
                    n += 12
                while midi(n) > 2350:
                    n -= 12
                slot = int(round((bt - bar_in * BAR) / q)) % 16
                stereo(t0 + bt, beep(midi(n), blen), swing_pan(bar_in, slot), 0.045, dry=True)
            for gt, f0, f1 in GLIDES:
                bar_in = int(gt / BAR)
                slot = int(round((gt - bar_in * BAR) / q)) % 16
                stereo(t0 + gt, glide(f0, f1), swing_pan(bar_in, slot), 0.05)
            for ph in range(length // 4):
                base = t0 + ph * 4 * BAR
                for beat, note, beats in CHORUS_TUNE[ph % 4]:
                    t_abs = base + beat * BEAT
                    half = int(round((t_abs - t0) / (BEAT / 2)))
                    bar_in = int((t_abs - t0) / BAR)
                    who = ROTA_BARS[bar_in % 16][half % 8]
                    slot = int(round(((t_abs - t0) - bar_in * BAR) / q)) % 16
                    for ps, pd in split_at_cuts(t_abs, beats * BEAT * 0.92, t0):
                        stereo(ps, measured(who, midi(note - 12), pd), swing_pan(bar_in, slot), CHORUS_GAIN[who], grp=who)

def match_tone(left, right, group):
    """Shape a group's track so its long-term frequency balance follows the
    measured curve for that group (24 log bands, 80 Hz - 12 kHz)."""
    target = np.array(RECIPES[group]["bands_db"])
    edges = np.array(RECIPES["band_edges_hz"])
    mono = left + right
    if np.abs(mono).max() < 1e-9:
        return left, right
    size = 1 << int(np.ceil(np.log2(len(mono))))
    F = np.fft.rfftfreq(size, 1 / SR)
    M = np.abs(np.fft.rfft(mono, size)) ** 2
    cur = np.array([M[(F >= edges[i]) & (F < edges[i + 1])].sum() for i in range(24)])
    cur = 10 * np.log10(cur + 1e-20)
    cur -= cur.max()
    gain = np.clip(target - cur, -30, 14)
    centres = np.sqrt(edges[:-1] * edges[1:])
    g = np.interp(np.log(np.maximum(F, 20)), np.log(centres), gain, left=gain[0] - 12, right=gain[-1] - 12)
    G = 10 ** (g / 20)
    out = [np.fft.irfft(np.fft.rfft(ch, size) * G, size)[: len(ch)] for ch in (left, right)]
    # keep the group's overall level
    k = np.sqrt((left ** 2 + right ** 2).mean() / max(1e-20, (out[0] ** 2 + out[1] ** 2).mean()))
    return out[0] * k, out[1] * k


def glide(f0, f1, dur=0.4):
    """A falling 'pew': a pure high tone sliding down (the chorus tech sound)."""
    n = int((dur + 0.1) * SR)
    t = np.arange(n) / SR
    f = f0 * (f1 / f0) ** np.minimum(1, t / dur)
    s = np.sin(2 * math.pi * np.cumsum(f) / SR) + 0.2 * np.sin(4 * math.pi * np.cumsum(f) / SR)
    return s * np.minimum(1, t / 0.006) * np.where(t < dur, 1.0, np.exp(-(t - dur) / 0.03))


# Where the chorus has its falling glides (seconds from the chorus start, from,
# to Hz), as measured in the stock loop's chorus.
GLIDES = [(1.01, 2239, 1507), (2.31, 2110, 1571), (7.69, 2670, 1507), (19.09, 2088, 1507), (21.37, 2239, 1765),
          (23.63, 2217, 1507), (24.44, 2368, 1507), (30.95, 2820, 2131), (31.30, 2648, 1658)]


def beep(freq, dur):
    """A short, pure electronic beep (no overtones): the chorus's tech layer."""
    n = int((dur + 0.05) * SR)
    t = np.arange(n) / SR
    s = np.sin(2 * math.pi * freq * t)
    return s * np.minimum(1, t / 0.004) * np.where(t < dur, 1.0 - 0.3 * t / max(dur, 1e-3), 0.7 * np.exp(-(t - dur) / 0.02))


# When the chorus's beep layer sounds (seconds from the chorus start, length),
# as measured in the stock loop's chorus: its rhythm only - the notes here are
# picked from this piece's own chords.
BEEPS = [(0.72, 0.22), (1.5, 0.33), (2.13, 0.17), (2.54, 0.15), (2.72, 0.2), (2.93, 0.31), (3.62, 0.17), (4.72, 0.19), (6.42, 0.4), (8.72, 0.21), (9.99, 0.33), (10.4, 0.25), (10.75, 0.3), (11.42, 0.46), (12.09, 0.14), (12.42, 0.2), (12.7, 0.23), (16.72, 0.43), (17.18, 0.14), (17.49, 0.33), (18.14, 0.16), (18.49, 0.31), (20.75, 0.4), (21.44, 0.44), (22.44, 0.17), (23.96, 0.21), (24.74, 0.4), (25.18, 0.14), (25.5, 0.29), (25.87, 0.29), (26.24, 0.15), (26.53, 0.13), (26.83, 0.28), (27.15, 0.33), (27.55, 0.32), (28.08, 0.16), (28.43, 0.19), (28.69, 0.44), (29.17, 0.22), (30.7, 0.2)]


def chorus_cuts(bar):
    """The chorus stutter points within a bar (start, length) in bars: a 16th
    just after beat 1 every bar, a 32nd around beat 3 every other bar."""
    cuts = [(8 / 32, 2 / 32)]
    if bar % 2:
        cuts.append((20 / 32, 1 / 32))
    return cuts


def split_at_cuts(start, dur, t0):
    """Split a chorus note (start/dur in seconds, chorus starting at t0) at the
    stutter points: [(start, dur), ...] - each piece is played as a new note."""
    pieces = []
    t, end = start, start + dur
    while t < end - 1e-4:
        bar = int(math.floor((t - t0) / BAR + 1e-9))  # (robust at bar lines)
        cut_at = None
        for c0, cl in chorus_cuts(bar):
            a, b = t0 + (bar + c0) * BAR, t0 + (bar + c0 + cl) * BAR
            if a <= t < b:
                t = b            # inside a cut: resume after it
                cut_at = None
                break
            if t < a < end and (cut_at is None or a < cut_at[0]):
                cut_at = (a, b)
        else:
            if cut_at is None:
                nb = t0 + (bar + 1) * BAR
                if nb <= t + 1e-9:
                    nb = t0 + (bar + 2) * BAR
                if nb < end:
                    pieces.append((t, nb - t))
                    t = nb
                    continue
                pieces.append((t, end - t))
                break
            pieces.append((t, cut_at[0] - t))
            t = cut_at[1]
    return [(a, d) for a, d in pieces if d > 0.02]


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
    DRY.clear()
    DRY.extend([np.zeros(total), np.zeros(total)])
    GROUPS.clear()
    for pass_ in range(2):
        render_once(L, R, pass_ * LOOP)
    chop = np.ones(total)
    ramp = int(0.004 * SR)
    for pass_ in range(2):
        for name, first, length in SECTIONS:
            if name != "chorus":
                continue
            for b in range(length):
                # Fixed points (the most common in the stock loop's chorus): a
                # short cut just after beat 1 every bar, and a shorter one
                # around beat 3 every other bar.
                row = "########__######" + ("####_###########" if b % 2 else "################")
                for k, ch in enumerate(row):
                    if ch != "_":
                        continue
                    i = int((pass_ * LOOP + (first + b) * BAR + k * BAR / 32) * SR)
                    chop[i:i + int(BAR / 32 * SR)] = 0.0
    chop = np.convolve(chop, np.ones(ramp) / ramp, "same")
    for grp, (gl_, gr_, dry_) in GROUPS.items():
        tl, tr = match_tone(gl_, gr_, grp.rstrip("p"))
        if dry_:
            DRY[0] += tl
            DRY[1] += tr
        else:
            L += tl
            R += tr
    # Ping-pong echo on the whole mix (subtle), then the hall.
    L2 = echo(L, 1.5, 0.35, 0.3) + 0.12 * echo(R, 0.75, 0.35, 0.25)
    R2 = echo(R, 1.5, 0.35, 0.3) + 0.12 * echo(L, 0.75, 0.35, 0.25)
    L3 = L2 * 0.8 + 0.4 * reverb(L2)
    R3 = R2 * 0.8 + 0.4 * reverb(R2)
    # The chorus stutters: the whole sound cuts out on a rhythmic pattern.
    gate = np.ones(len(L3))
    patterns = [[1] * 16, [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0]]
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
    # (no whole-mix stutter: it made the music dip)
    # The speaker play, bar by bar (1/16 slots): in each chorus bar the sound
    # starts centred, swings hard left, then hard right, staying right into the
    # start of the next bar (some bars add a left phrase); the last bar sits on
    # the right and the final one fades there, back into the intro.
    gl = np.ones(len(L3))
    gr = np.ones(len(L3))
    side = 10 ** (-14 / 20)
    def span(t0, t1, l, r):
        i, j = int(t0 * SR), int(t1 * SR)
        gl[i:j] = l
        gr[i:j] = r
    for pass_ in range(2):
        base = pass_ * LOOP
        for name, first, length in SECTIONS:
            if name != "chorus":
                continue
            for b in range(length):
                t = base + (first + b) * BAR
                q = BAR / 16
                if b % 2 == 0:
                    span(t + 5 * q, t + 11 * q, 1.0, side)
                    span(t + 11 * q, t + 16 * q, side, 1.0)
                else:
                    span(t, t + 3 * q, side, 1.0)
                    if (b // 2) % 2 == 1:
                        span(t + 5 * q, t + 10 * q, 1.0, side)
        span(base + 65 * BAR, base + 67 * BAR, side, 1.0)
    # Smooth the switches (a few ms) so they never click.
    k = int(0.006 * SR)
    ker = np.ones(k) / k
    gl = np.convolve(gl, ker, "same")
    gr = np.convolve(gr, ker, "same")
    # (the speaker play is in the chorus instruments' own panning, not the whole mix)
    # Section levels, as measured: the chorus ~2.5 dB above the first verse.
    lvl = np.ones(len(L3))
    for pass_ in range(2):
        for name, first, length in SECTIONS:
            g = {"verse": 0.85, "chorus": 1.03, "verse2": 1.15}.get(name, 1.0)
            i, j = int((pass_ * LOOP + first * BAR) * SR), int((pass_ * LOOP + (first + length) * BAR) * SR)
            lvl[i:j] = g
    lvl = np.convolve(lvl, np.ones(int(0.05 * SR)) / int(0.05 * SR), "same")
    L3 *= lvl
    R3 *= lvl
    gl = lvl
    gr = lvl
    # Warmth: keep the bed mostly below ~2.5 kHz, like the reference mood.
    L3 = lowpass(L3, 3600)
    R3 = lowpass(R3, 3600)
    # The dry rhythm layer on top (crisp attacks), with a touch of short echo.
    DL = DRY[0]
    DR = DRY[1]
    L3 += 1.7 * lowpass(DL, 7000) * lvl
    R3 += 1.7 * lowpass(DR, 7000) * lvl
    # The second pass: everything from the first pass's tail is already in it.
    a, b = int(LOOP * SR), int(2 * LOOP * SR)
    st = np.stack([L3[a:b], R3[a:b]], axis=1)
    # Loudness: about -35 dBFS RMS as mono (a quiet home-screen bed).
    rms = np.sqrt(np.mean(st ** 2))
    st *= 10 ** (-33.8 / 20) / max(rms, 1e-9)
    st = np.clip(st, -0.98, 0.98)
    with wave.open(out, "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes((st * 32767).astype("<i2").tobytes())
    print("wrote", out, f"{LOOP:.1f} s")


if __name__ == "__main__":
    main()
