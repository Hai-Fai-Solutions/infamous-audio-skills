#!/usr/bin/env python3
"""Mono bass track -> MIDI at a constant tempo (one note at a time, sounding pitch: low E = MIDI 28).

Pitch comes from pYIN, note starts from pitch changes plus re-attacks on the same pitch.
The audio must already be at a constant tempo (see the tempo-align skill).
"""
import argparse, collections, struct, warnings
import numpy as np
warnings.filterwarnings("ignore")
import librosa  # noqa: E402
from scipy.ndimage import median_filter  # noqa: E402

ap = argparse.ArgumentParser(description=__doc__)
ap.add_argument("bass")
ap.add_argument("--bpm", type=float, required=True)
ap.add_argument("--out", required=True)
ap.add_argument("--first-beat", type=float, help="time of a beat in seconds; use the anchor printed by drums2midi so bass and drums share a grid")
ap.add_argument("--quantize", action="store_true", help="snap note starts and ends to 16ths (needs --first-beat)")
ap.add_argument("--fmin", type=float, default=40.0, help="lowest pitch in Hz; 40 fits a 4-string in standard tuning (low E = 41 Hz), use 36 for Eb/drop D, 28 for a 5-string")
ap.add_argument("--fmax", type=float, default=260.0)
ap.add_argument("--attack", type=float, default=0.05, help="re-attack sensitivity; lower finds more repeated notes")
a = ap.parse_args()
NAMES = "C C# D D# E F F# G G# A A# B".split()
nm = lambda n: "%s%d" % (NAMES[n % 12], n // 12 - 1)   # MIDI 60 = C4 (Cubase shows it as C3)

sr, hop = 11025, 128
y, _ = librosa.load(a.bass, sr=sr, mono=True)
f0, voiced, prob = librosa.pyin(y, fmin=a.fmin, fmax=a.fmax, sr=sr, frame_length=2048, hop_length=hop)
tf = librosa.frames_to_time(np.arange(len(f0)), sr=sr, hop_length=hop); dt = hop / sr
midi_f = 69 + 12 * np.log2(np.where(voiced, f0, np.nan) / 440.0)
cents = (midi_f - np.round(midi_f))[voiced] * 100
tune = float(np.median(cents))                         # how far the band sits from A=440
lab = np.where(voiced, np.round(midi_f - tune / 100), -1).astype(int)
lab = median_filter(lab, size=7, mode="nearest")       # drop blips shorter than ~40 ms
# runs of equal label = raw notes
edges = np.flatnonzero(np.diff(lab)) + 1
runs = [(s, e_, lab[s]) for s, e_ in zip(np.r_[0, edges], np.r_[edges, len(lab)]) if lab[s] >= 0 and (e_ - s) * dt >= 0.05]
# re-attacks: onsets inside a held pitch split it into repeated notes
# (a distorted or compressed bass barely changes level between strokes, so the attack is taken from
# spectral change in the bass's own range, with a low threshold)
oenv = librosa.onset.onset_strength(y=y, sr=sr, hop_length=hop, fmin=30, fmax=400, n_mels=40)
on = librosa.onset.onset_detect(onset_envelope=oenv, sr=sr, hop_length=hop, backtrack=True, units="frames", delta=a.attack, wait=int(0.07 / dt))
rms = librosa.feature.rms(y=y, frame_length=1024, hop_length=hop)[0]
notes = []
for s, e_, n in runs:
    cuts = [s] + [int(o) for o in on if s + int(0.06 / dt) < o < e_ - int(0.05 / dt)] + [e_]
    for c0, c1 in zip(cuts[:-1], cuts[1:]):
        notes.append([tf[c0], tf[min(c1, len(tf) - 1)], int(n), float(rms[c0:c0 + max(1, int(0.05 / dt))].max())])
if not notes:
    raise SystemExit("no pitched notes found")
lv = 20 * np.log10(np.array([x[3] for x in notes]) + 1e-9)
lo, hi = np.percentile(lv, 5), np.percentile(lv, 95)
vel = np.clip(50 + (lv - lo) / (hi - lo + 1e-9) * 65, 35, 127).astype(int)

per = 60.0 / a.bpm; ppq = 480
pc = collections.Counter(n for _, _, n, _ in notes)
dur = np.array([x[1] - x[0] for x in notes])
print("%s: %d notes, range %s-%s, voiced %.0f%% of the track" % (a.out.split("/")[-1], len(notes), nm(min(pc)), nm(max(pc)), 100 * voiced.mean()))
print("tuning: %+.0f cents from A=440 (spread %.0f cents)" % (tune, np.percentile(np.abs(cents - tune), 75)))
print("most used notes: " + ", ".join("%s x%d" % (nm(n), c) for n, c in pc.most_common(8)))
print("note length: median %.0f ms (an eighth is %.0f ms); notes split by a re-attack: %d" % (np.median(dur) * 1e3, per / 2 * 1e3, len(notes) - len(runs)))

if a.quantize:
    if a.first_beat is None:
        raise SystemExit("--quantize needs --first-beat")
    s16 = per / 4; items = {}
    dev = []
    for (t0, t1, n, _), v in zip(notes, vel):
        g0 = int(round((t0 - a.first_beat) / s16)); g1 = max(g0 + 1, int(round((t1 - a.first_beat) / s16)))
        dev.append(abs(t0 - a.first_beat - g0 * s16) * 1e3)
        k0 = ppq + g0 * (ppq // 4)
        if k0 >= 0 and (k0 not in items or items[k0][2] < v):
            items[k0] = (ppq + g1 * (ppq // 4), n, int(v))
    ks = sorted(items); ev_notes = []
    for i, k0 in enumerate(ks):                       # one note at a time: end before the next start
        k1, n, v = items[k0]
        if i + 1 < len(ks): k1 = min(k1, ks[i + 1])
        ev_notes.append((k0, k1, n, v))
    print("quantized to 16ths: %d notes; starts moved median %.0f ms, 90%% < %.0f ms; audio must move later by %.1f ms" % (len(ev_notes), np.median(dev), np.percentile(dev, 90), (per - a.first_beat) * 1e3))
else:
    ev_notes = [(int(round(t0 / per * ppq)), max(int(round(t0 / per * ppq)) + 10, int(round(t1 / per * ppq)) - 5), n, int(v)) for (t0, t1, n, _), v in zip(notes, vel)]

def vlq(n):
    b = [n & 0x7F]; n >>= 7
    while n: b.append((n & 0x7F) | 0x80); n >>= 7
    return bytes(reversed(b))
def track(ev):
    data, last = b"", 0
    for tick, _, msg in sorted(ev, key=lambda x: (x[0], x[1])): data += vlq(tick - last) + msg; last = tick
    data += b"\x00\xFF\x2F\x00"
    return b"MTrk" + struct.pack(">I", len(data)) + data
name = lambda s: b"\xFF\x03" + vlq(len(s)) + s.encode()
t0 = track([(0, 0, name("Tempo")), (0, 0, b"\xFF\x58\x04\x04\x02\x18\x08"), (0, 0, b"\xFF\x51\x03" + struct.pack(">I", int(round(6e7 / a.bpm)))[1:])])
ev = [(0, 0, name("Bass")), (0, 0, bytes([0xC0, 34]))]   # GM program 35, Electric Bass (pick)
for k0, k1, n, v in ev_notes:
    ev += [(k0, 1, bytes([0x90, n, v])), (k1, 0, bytes([0x80, n, 0]))]
open(a.out, "wb").write(b"MThd" + struct.pack(">IHHH", 6, 1, 2, ppq) + t0 + track(ev))
