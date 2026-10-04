"""Drum recording -> GM drum MIDI at a constant tempo. Every detected hit gets a note.

Input is one file (mono or stereo) or the two mono files of a stereo pair. The audio must
already be at a constant tempo. Notes are written on channel 10 with GM numbers; --map moves
notes for samplers or kits that are laid out differently.
"""
import argparse, struct, collections, numpy as np, librosa, soundfile as sf, warnings
warnings.filterwarnings("ignore")
from scipy.signal import find_peaks
GM = {36: "kick", 38: "snare", 43: "floor tom", 47: "mid tom", 50: "high tom", 42: "closed hat", 46: "open hat", 49: "crash", 44: "pedal hat (faint/uncertain)"}
ap = argparse.ArgumentParser(description=__doc__)
ap.add_argument("files", nargs="+", help="one drum file (mono or stereo) or the two mono files of a stereo pair")
ap.add_argument("--bpm", type=float, required=True, help="constant tempo of the audio")
ap.add_argument("--first-beat", type=float, required=True, help="approximate time in seconds of any beat (refined from the kick/snare hits)")
ap.add_argument("--out", required=True)
ap.add_argument("--quantize", action="store_true", help="snap to 16ths, with the first beat on bar 1 beat 2")
ap.add_argument("--map", default="", help="GM note remaps applied to the output, e.g. 47=48,50=48 (one rack tom) or 42=51,46=51 (ride instead of hi-hat)")
args = ap.parse_args()
bpm, out = args.bpm, args.out
chans = []
for fp in args.files:
    x, sr = sf.read(fp, dtype="float32", always_2d=True); chans.append(x.mean(axis=1))
y = np.mean([c[:min(map(len, chans))] for c in chans], axis=0); hop = 128; nfft = 2048; per = 60/bpm
Sm = np.abs(librosa.stft(y, n_fft=nfft, hop_length=hop)); f = librosa.fft_frequencies(sr=sr, n_fft=nfft)
d = np.diff(np.log1p(100*Sm), axis=1); d[d < 0] = 0
fl = np.concatenate([[0], d[(f >= 35) & (f < 16000)].mean(axis=0)])
med = np.median(fl); mad = np.median(np.abs(fl-med))
pk, _ = find_peaks(fl, height=med+5*mad, distance=int(0.05*sr/hop), prominence=4*mad)
band = lambda a, b: 10*np.log10((Sm[(f >= a) & (f < b)]**2).sum(axis=0)+1e-10)
E = np.stack([band(40, 100), band(150, 400), band(2000, 5000), band(8000, 16000)])
hf = band(6000, 16000)
pre, post = int(0.03*sr/hop), int(0.04*sr/hop)
rise = np.array([E[:, p:p+post].max(axis=1) - E[:, max(0, p-pre-2):max(1, p-2)].mean(axis=1) for p in pk])
lev = np.array([E[:, p:p+post].max(axis=1) for p in pk])
sus = np.array([hf[p+int(0.15*sr/hop):p+int(0.5*sr/hop)].mean() if p+int(0.5*sr/hop) < len(hf) else hf[p:].mean() for p in pk])
t = pk*hop/sr
# pitch of the drum body: strongest peak 65-450 Hz in the 120 ms after the hit (below 65 Hz is kick / mains hum)
N = 8192; ff = np.fft.rfftfreq(N, 1/sr); sel = (ff >= 65) & (ff <= 450)
pkf = np.zeros(len(pk)); body = np.zeros(len(pk))
for i, p in enumerate(pk):
    seg = y[p*hop:p*hop+int(0.12*sr)]
    if len(seg) < 256: continue
    X = np.abs(np.fft.rfft(seg*np.hanning(len(seg)), N)); j = np.argmax(X[sel])
    pkf[i] = ff[sel][j]; body[i] = 20*np.log10(X[sel][j]/(np.median(X[sel])+1e-9))
kick = (rise[:, 0] >= 8) & (lev[:, 0] >= np.percentile(lev[:, 0], 90) - 14)
snare = ~kick & (rise[:, 1] >= 15) & (lev[:, 1] >= np.percentile(lev[:, 1], 90) - 9)
snare_hz = np.median(pkf[snare])
note = np.zeros(len(pk), int); note[kick] = 36; note[snare] = 38
drum = (np.maximum(rise[:, 0], rise[:, 1]) >= 7) & (lev[:, 1] >= np.percentile(lev[:, 1], 90) - 16) & (body >= 20)
for i in range(len(pk)):
    hz = pkf[i]
    if note[i] == 36 and 75 <= hz < 130 and body[i] >= 25 and lev[i, 1] >= lev[i, 0] - 8: note[i] = 43   # tonal 75-130 Hz body: floor tom, not kick
    elif note[i] == 38 and 115 <= hz < snare_hz*0.85: note[i] = 47                                        # clearly below snare pitch: tom
    elif note[i] == 0 and drum[i]:
        note[i] = 43 if hz < 130 else 47 if hz < snare_hz*0.85 else 38 if hz < snare_hz*1.2 else 50
note[note == 0] = 44   # anything else: parked as faint/uncertain unless a hi-hat note covers it
def vel(x, m):
    lo, hi = np.percentile(x[m], 5), np.percentile(x[m], 95)
    return np.clip(45 + (x-lo)/(hi-lo+1e-9)*75, 30, 127).astype(int)
v = np.zeros(len(pk), int)
for grp, src in (((36, 43), lev[:, 0]), ((38, 47, 50), lev[:, 1])):
    m = np.isin(note, grp)
    if m.any(): v[m] = vel(src, m)[m]
v[note == 44] = 35
REMAP = {int(a): int(b) for a, b in (x.split("=") for x in args.map.split(",") if x)}
notes = [(tt, int(n), int(vv)) for tt, n, vv in zip(t, note, v)]
first = args.first_beat; quant = args.quantize
ks = t[np.isin(note, (36, 38))]; e = per/2
off = (np.angle(np.mean(np.exp(2j*np.pi*ks/e)))/(2*np.pi))*e % e
b0 = off + e*round((first-off)/e)          # a beat position, refined from the kick/snare hits
fps = sr/hop; kf = lambda x: int(x*fps)
# --- crashes: cymbal band (4-14 kHz) jumps by >= 8 dB and stays up for half a second
ce = band(4000, 14000); cs = np.concatenate([[0], np.cumsum(ce)]); ii = np.arange(len(ce))
cm = lambda a, b: (cs[np.clip(b, 0, len(ce))]-cs[np.clip(a, 0, len(ce))])/np.maximum(1, np.clip(b, 0, len(ce))-np.clip(a, 0, len(ce)))
after = cm(ii+kf(0.12), ii+kf(0.6)); step = after - cm(ii-kf(0.5), ii-kf(0.05))
cp, _ = find_peaks(step, height=8.0, distance=kf(0.7), prominence=2.0)
crashes = []
for q in [q for q in cp if after[q] >= np.percentile(ce, 50) + 2]:
    tq = q/fps; near = t[(t > tq-0.15) & (t < tq+0.15)]
    crashes.append((float(near[np.argmin(np.abs(near-tq))]) if len(near) else tq, 49, int(np.clip(70+3*step[q], 80, 127))))
# --- steady cymbal, written as hi-hat: a note on every eighth-note slot that shows a cymbal onset.
# Off-beat slots that coincide with a snare/tom are skipped, since the drum itself explains the onset.
dh = np.diff(np.log1p(100*Sm[(f >= 7000) & (f < 16000)]), axis=1); dh[dh < 0] = 0; hfl = np.concatenate([[0], dh.mean(axis=0)])
hlev = band(6000, 16000); thr = np.percentile(hfl, 90); w = kf(0.035)
n8 = int((len(y)/sr - b0)/e); k0 = -int(b0/e)
slots = []
for k in range(k0, n8):
    c = int((b0+k*e)*fps); lo_ = max(0, c-w); seg = hfl[lo_:c+w+1]
    if len(seg) == 0 or seg.max() <= thr: continue
    th = (lo_+int(np.argmax(seg)))/fps
    drum_here = any(abs(tt-th) < 0.06 and n in (38, 43, 47, 50) for tt, n, _ in notes)
    if k % 2 and drum_here: continue
    slots.append((k, th, seg.max(), hlev[c:c+kf(e)].mean()))
# open vs closed, per stroke: a closed hat dies away before the next stroke, an open one rings through.
# Measured as the drop (8-16 kHz) from the stroke's peak to the level late in the gap before the next stroke.
h8 = band(8000, 16000); fmax = np.percentile([x[2] for x in slots], 90)
hats = []; drops = []
for j, (k, th, fx, lv_) in enumerate(slots):
    gap = min((slots[j+1][0]-k)*e, per) if j+1 < len(slots) else per
    p_ = kf(th); drop = h8[p_:p_+kf(0.03)].max() - h8[p_+kf(0.55*gap):p_+kf(0.9*gap)].mean()
    if any(abs(th-c[0]) < 0.09 for c in crashes): continue
    drops.append(drop)
    hats.append((th, 46 if drop < 11 else 42, int(np.clip(60+40*(fx-thr)/(fmax-thr+1e-9), 50, 110))))
print("hi-hat decay to next stroke, dB (2 dB bins from 0): %s  -> open below 11 dB" % np.histogram(drops, bins=np.arange(0, 26, 2))[0])
runs = []; start = None
for th, n, _ in hats + [(1e9, 46, 0)]:
    if n == 42 and start is None: start = [th, th, 1]
    elif n == 42: start[1] = th; start[2] += 1
    elif start is not None:
        if start[2] >= 3: runs.append(start)
        start = None
print("closed-hat passages (3+ strokes in a row): %s" % (" ".join("%.1f-%.1fs(%d)" % tuple(r) for r in runs) or "none"))
notes = [n for n in notes if not (n[1] == 44 and any(abs(n[0]-h[0]) < 0.06 for h in hats+crashes))] + hats + crashes
c = collections.Counter(n for _, n, _ in notes)
print("%s: %d notes -> %s" % (out.split("/")[-1], len(notes), ", ".join("%s (%d%s) x%d" % (GM[n], n, "->%d" % REMAP[n] if n in REMAP else "", c[n]) for n in GM if c[n])))
print("crashes at: %s" % " ".join("%.1fs" % x[0] for x in crashes))
notes = [(tt, REMAP.get(n, n), vv) for tt, n, vv in notes]
onb = sum(1 for k, *_ in slots if k % 2 == 0); print("hi-hat slots: %d on the beat, %d on off-beat eighths; beat anchor %.4fs" % (onb, len(slots)-onb, b0))
def vlq(n):
    b = [n & 0x7F]; n >>= 7
    while n: b.append((n & 0x7F) | 0x80); n >>= 7
    return bytes(reversed(b))
def track(ev):
    data, last = b"", 0
    for tick, _, msg in sorted(ev, key=lambda x: (x[0], x[1])): data += vlq(tick-last) + msg; last = tick
    return b"MTrk" + struct.pack(">I", len(data+b"\x00\xFF\x2F\x00")) + data + b"\x00\xFF\x2F\x00"
ppq = 480; name = lambda s: b"\xFF\x03" + vlq(len(s)) + s.encode()
t0 = track([(0, 0, name("Tempo")), (0, 0, b"\xFF\x58\x04\x04\x02\x18\x08"), (0, 0, b"\xFF\x51\x03" + struct.pack(">I", int(round(6e7/bpm)))[1:])])
ev = [(0, 0, name("Drums (GM)"))]
if quant:
    s16 = per/4; best = {}; devs = []
    for tt, n, vv in notes:
        g = int(round((tt-b0)/s16)); devs.append((tt-b0-g*s16)*1e3); tk = ppq + g*(ppq//4)
        if tk >= 0 and best.get((tk, n), 0) < vv: best[(tk, n)] = vv
    devs = np.abs(np.array(devs))
    print("quantized to 16ths: %d notes; moved median %.0f ms, 90%% < %.0f ms; audio must move later by %.1f ms" % (len(best), np.median(devs), np.percentile(devs, 90), (per-b0)*1e3))
    items = [(tk, n, vv) for (tk, n), vv in best.items()]
else:
    items = [(int(round(tt/per*ppq)), n, vv) for tt, n, vv in notes]
for tk, n, vv in items: ev += [(tk, 1, bytes([0x99, int(n), int(vv)])), (tk+60, 0, bytes([0x89, int(n), 0]))]
open(out, "wb").write(b"MThd" + struct.pack(">IHHH", 6, 1, 2, ppq) + t0 + track(ev))
