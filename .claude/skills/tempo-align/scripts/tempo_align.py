#!/usr/bin/env python3
"""Tempo analysis and alignment for multitrack recordings.

Subcommands:
  analyze  detect beats on the summed tracks, report tempo drift, save beats JSON
  compare  test whether a reference file (e.g. a mixdown) is the same take at a wrong sample rate
  warp     stretch all tracks to a constant tempo with one shared time map (needs rubberband)
  midi     write a MIDI tempo map + click track that follows the performance (for Cubase import)
  verify   measure how well files sit on a constant-tempo grid

Run with the Python environment that scripts/setup.sh creates in this skill's folder (.venv).
"""
import argparse, json, os, shutil, struct, subprocess, sys, tempfile, warnings

import numpy as np

warnings.filterwarnings("ignore")
import librosa  # noqa: E402
import soundfile as sf  # noqa: E402
from scipy.interpolate import UnivariateSpline  # noqa: E402
from scipy.signal import correlate  # noqa: E402

HOP = 256


def load_sum(paths):
    """Load files and sum them to one mono signal (all must share a sample rate)."""
    total, sr0 = None, None
    for p in paths:
        y, sr = librosa.load(p, sr=None, mono=True)
        if sr0 is None:
            sr0 = sr
        elif sr != sr0:
            sys.exit("sample rates differ: %s is %d, expected %d" % (p, sr, sr0))
        if total is None:
            total = y
        else:
            n = min(len(total), len(y))
            total = total[:n] + y[:n]
    return total, sr0


def track_beats(y, sr, bpm_hint=None, tightness=300):
    oenv = librosa.onset.onset_strength(y=y, sr=sr, hop_length=HOP, aggregate=np.median)
    est = float(librosa.feature.tempo(onset_envelope=oenv, sr=sr, hop_length=HOP)[0])
    _, frames = librosa.beat.beat_track(onset_envelope=oenv, sr=sr, hop_length=HOP,
                                        start_bpm=bpm_hint or est, tightness=tightness)
    return librosa.frames_to_time(frames, sr=sr, hop_length=HOP), est


def smooth_beats(bt, jitter=0.012):
    """Smooth curve through the beats: keeps slow tempo drift, drops per-beat tracker jitter."""
    k = np.arange(len(bt))
    return UnivariateSpline(k, bt, k=3, s=len(bt) * jitter ** 2)(k)


def window_tempo(bt, n=16):
    ibi = np.diff(bt)
    return [(bt[i], 60 / ibi[i:i + n].mean()) for i in range(0, len(ibi) - n + 1, n)]


def grid_offsets(bt, bpm):
    per = 60.0 / bpm
    return ((bt - bt[0] + per / 2) % per - per / 2) * 1e3


def db(x):
    return 20 * np.log10(x + 1e-9)


def cmd_analyze(a):
    print("tracks:")
    for p in a.files:
        x, sr = librosa.load(p, sr=None, mono=True)
        rms = librosa.feature.rms(y=x, frame_length=4096, hop_length=2048)[0]
        on = np.where(db(rms) > db(rms).max() - 30)[0]
        print("  %-28s %6d Hz %8.2fs  peak %6.1f dBFS  rms %6.1f dB  active %.1f-%.1fs" % (
            os.path.basename(p), sr, len(x) / sr, db(np.abs(x).max()), db(np.sqrt(np.mean(x ** 2))),
            on[0] * 2048 / sr, on[-1] * 2048 / sr))
    y, sr = load_sum(a.files)
    bt, est = track_beats(y, sr, a.bpm_hint)
    ibi = np.diff(bt)
    med = np.median(ibi)
    bad = np.where(np.abs(ibi - med) > 0.12 * med)[0]
    wt = window_tempo(bt)
    print("\ntempo: median %.2f BPM (raw estimate %.1f), %d beats, %.2f-%.2fs" % (60 / med, est, len(bt), bt[0], bt[-1]))
    print("16-beat windows: %.1f..%.1f BPM" % (min(t for _, t in wt), max(t for _, t in wt)))
    print("tempo curve:", " ".join("%.0f" % t for _, t in wt))
    grid = bt[0] + med * np.arange(len(bt))
    print("drift vs constant %.2f BPM grid: max %.0f ms" % (60 / med, np.abs(bt - grid).max() * 1e3))
    print("suspect beat intervals (tracker errors or fills): %d" % len(bad))
    for i in bad[:20]:
        print("   beat %d at %.2fs: %.1f BPM" % (i, bt[i], 60 / ibi[i]))
    json.dump({"files": a.files, "sample_rate": sr, "duration": len(y) / sr,
               "median_bpm": 60 / med, "beats": [round(float(t), 5) for t in bt]}, open(a.out, "w"))
    print("beats saved to", a.out)


def cmd_compare(a):
    ref, rsr = librosa.load(a.reference, sr=None, mono=True)
    y, sr = load_sum(a.files)
    er = librosa.onset.onset_strength(y=ref, sr=rsr, hop_length=int(round(rsr / 100)))
    er = (er - er.mean()) / er.std()
    print("onset-pattern match between reference and tracks (near 0 = unrelated, >0.5 = same take):")
    for label, rate in (("true speed", sr), ("tracks played as 44.1 kHz", 44100), ("tracks played as 48 kHz", 48000),
                        ("tracks played as 96 kHz", 96000)):
        if label != "true speed" and rate == sr:
            continue
        e = librosa.onset.onset_strength(y=y, sr=rate, hop_length=int(round(rate / 100)))
        e = (e - e.mean()) / e.std()
        c = correlate(er, e, mode="full") / min(len(er), len(e))
        i = c.argmax()
        print("  %-28s corr %.3f  (speed x%.4f, offset %+.2fs)" % (label, c[i], rate / sr, (i - (len(e) - 1)) / 100))


def build_timemap(bt, bpm, sr, nframes, step):
    sm = smooth_beats(bt)
    idx = np.arange(0, len(sm), step)
    if idx[-1] != len(sm) - 1:
        idx = np.append(idx, len(sm) - 1)
    src = sm[idx]
    dst = src[0] + idx * 60.0 / bpm
    ratios = np.diff(dst) / np.diff(src)
    end = dst[-1] + (nframes / sr - src[-1]) * ratios[-1]
    lines = ["%d %d" % (round(s * sr), round(d * sr)) for s, d in zip(src, dst)]
    return lines, end, ratios, src[0]


def rubberband(src, dst, mapfile, dur, stereo=False):
    exe = shutil.which("rubberband-r3") or sys.exit("rubberband-r3 not found: brew install rubberband")
    cmd = [exe, "-q", "--timemap", mapfile, "-D", "%.6f" % dur]
    if stereo:
        cmd.append("--centre-focus")
    subprocess.run(cmd + [src, dst], check=True, capture_output=True)


def cmd_warp(a):
    beats = json.load(open(a.beats))
    bt = np.array(beats["beats"])
    bpm = a.bpm or round(beats["median_bpm"])
    pairs = [tuple(p.split(",")) for p in a.stereo or []]
    paired = {f for p in pairs for f in p}
    info = sf.info(a.files[0])
    sr, n = info.samplerate, info.frames
    for f in a.files:
        i = sf.info(f)
        if (i.samplerate, i.frames) != (sr, n):
            sys.exit("%s differs in length or sample rate; tracks must be sample-locked to share a time map" % f)
    lines, dur, ratios, first = build_timemap(bt, bpm, sr, n, a.step)
    os.makedirs(a.outdir, exist_ok=True)
    tmp = tempfile.mkdtemp()
    mapfile = os.path.join(tmp, "timemap.txt")
    open(mapfile, "w").write("\n".join(lines) + "\n")
    print("target %.2f BPM, stretch ratio %.3f..%.3f, first beat stays at %.4fs" % (bpm, ratios.min(), ratios.max(), first))
    name = lambda f: os.path.join(a.outdir, "%s_%gbpm%s" % (os.path.splitext(os.path.basename(f))[0], bpm, os.path.splitext(f)[1]))
    outs = []
    for f in a.files:
        if f in paired:
            continue
        rubberband(f, name(f), mapfile, dur)
        outs.append(name(f))
    for l, r in pairs:
        # A stereo pair must go through the stretcher as one linked file, otherwise the image smears.
        L, R = sf.read(l)[0], sf.read(r)[0]
        st_in, st_out = os.path.join(tmp, "st.wav"), os.path.join(tmp, "st_out.wav")
        sf.write(st_in, np.stack([L, R], axis=1), sr, subtype=info.subtype)
        rubberband(st_in, st_out, mapfile, dur, stereo=True)
        d = sf.read(st_out)[0]
        sf.write(name(l), d[:, 0], sr, subtype=info.subtype)
        sf.write(name(r), d[:, 1], sr, subtype=info.subtype)
        outs += [name(l), name(r)]
        print("stereo pair %s/%s: L/R correlation %.3f -> %.3f" % (os.path.basename(l), os.path.basename(r),
              np.corrcoef(L, R)[0, 1], np.corrcoef(d[:, 0], d[:, 1])[0, 1]))
    shutil.rmtree(tmp)
    lens = {sf.info(o).frames for o in outs}
    print("wrote %d files to %s, lengths %s" % (len(outs), a.outdir, "identical" if len(lens) == 1 else "DIFFER: %s" % lens))
    report_grid(outs, bpm)


def report_grid(files, bpm):
    y, sr = load_sum(files)
    bt, _ = track_beats(y, sr, bpm, tightness=100)
    wt = [t for _, t in window_tempo(bt)]
    off = grid_offsets(bt, bpm)
    print("check vs %.2f BPM grid: 16-beat tempo %.1f..%.1f BPM; beat offset median %+.0f ms, spread (95%%) %.0f ms" % (
        bpm, min(wt), max(wt), np.median(off), np.percentile(np.abs(off - np.median(off)), 95)))
    print("first beat at %.3fs" % bt[0])


def cmd_verify(a):
    report_grid(a.files, a.bpm)


def vlq(n):
    b = [n & 0x7F]
    n >>= 7
    while n:
        b.append((n & 0x7F) | 0x80)
        n >>= 7
    return bytes(reversed(b))


def midi_track(events):
    data, last = b"", 0
    for tick, msg in sorted(events, key=lambda e: e[0]):
        data += vlq(tick - last) + msg
        last = tick
    data += b"\x00\xFF\x2F\x00"
    return b"MTrk" + struct.pack(">I", len(data)) + data


def cmd_midi(a):
    bt = np.array(json.load(open(a.beats))["beats"])
    sm = smooth_beats(bt)
    ppq, pick = 480, a.pickup
    # Quarter 0 is the file start; the first detected beat lands on quarter `pickup`.
    segs = [(0, pick, sm[0])]
    idx = list(range(0, len(sm), a.step))
    if idx[-1] != len(sm) - 1:
        idx.append(len(sm) - 1)
    segs += [(pick + i, j - i, sm[j]) for i, j in zip(idx[:-1], idx[1:])]
    name = lambda s: b"\xFF\x03" + vlq(len(s)) + s.encode()
    ev, t, tempos = [(0, name("Tempo map")), (0, b"\xFF\x58\x04\x04\x02\x18\x08")], 0.0, []
    for q, n, tend in segs:
        us = int(round((tend - t) / n * 1e6))  # tempo from remaining time, so rounding never accumulates
        t += n * us / 1e6
        ev.append((q * ppq, b"\xFF\x51\x03" + struct.pack(">I", us)[1:]))
        tempos.append(6e7 / us)
    clicks = [(0, name("Click (detected beats)"))]
    for i in range(len(sm)):
        tk = (pick + i) * ppq
        clicks += [(tk, bytes([0x99, 37, 100])), (tk + 60, bytes([0x89, 37, 0]))]
    open(a.out, "wb").write(b"MThd" + struct.pack(">IHHH", 6, 1, 2, ppq) + midi_track(ev) + midi_track(clicks))
    print("wrote %s: %d tempo events (%.1f..%.1f BPM), %d click notes" % (a.out, len(tempos), min(tempos[1:]), max(tempos[1:]), len(sm)))
    print("first detected beat at %.4fs sits on quarter %d (bar 1 beat %d in 4/4)" % (sm[0], pick, pick + 1))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    s = p.add_subparsers(dest="cmd", required=True)
    x = s.add_parser("analyze"); x.add_argument("files", nargs="+"); x.add_argument("--out", default="beats.json")
    x.add_argument("--bpm-hint", type=float); x.set_defaults(fn=cmd_analyze)
    x = s.add_parser("compare"); x.add_argument("reference"); x.add_argument("files", nargs="+"); x.set_defaults(fn=cmd_compare)
    x = s.add_parser("warp"); x.add_argument("beats"); x.add_argument("files", nargs="+"); x.add_argument("--outdir", required=True)
    x.add_argument("--bpm", type=float, help="target tempo (default: rounded median)")
    x.add_argument("--stereo", action="append", metavar="L,R", help="two of the files that form a stereo pair; repeatable")
    x.add_argument("--step", type=int, default=4, help="beats between warp anchors"); x.set_defaults(fn=cmd_warp)
    x = s.add_parser("midi"); x.add_argument("beats"); x.add_argument("--out", required=True)
    x.add_argument("--pickup", type=int, default=1, help="quarters before the first detected beat")
    x.add_argument("--step", type=int, default=4, help="beats per tempo event"); x.set_defaults(fn=cmd_midi)
    x = s.add_parser("verify"); x.add_argument("files", nargs="+"); x.add_argument("--bpm", type=float, required=True); x.set_defaults(fn=cmd_verify)
    a = p.parse_args()
    a.fn(a)


if __name__ == "__main__":
    main()
