# Spike: can a torch + demucs helper ship as a PyInstaller --onefile binary?

Date: 2026-10-06. Machine: macOS 15 (Darwin 24.6.0), arm64, Python 3.11 (uv venv, throwaway).

## Verdict: GO (with one licensing concern to resolve before shipping model downloads)

- The helper builds, runs, and separates offline once weights are cached.
- Size (166 MiB) and cold start (6-7.5 s) are acceptable for a downloaded helper.
- Open concern: the htdemucs weights carry no license statement anywhere (see Licenses).

## Setup

- `uv venv --python 3.11`, then `uv pip install demucs pyinstaller soundfile numpy`.
- Resolved: demucs 4.1.0, torch 2.14.1, pyinstaller 6.22.3,
  pyinstaller-hooks-contrib 2026.8, numpy 2.4.6.
- The helper (`main.py`) lazy-imports torch and `demucs.api`, uses
  `demucs.api.Separator(model="htdemucs", device="cpu")`, and prints one JSON line.
- `--version` returns before importing torch.
- Fixture: 10 s synthetic stereo 44.1 kHz WAV (sines plus noise).

## Measurements

| Item | Result |
| --- | --- |
| Build time (`pyinstaller --onefile`) | 84 s (with `--collect-all demucs`), 82 s (plain) |
| Binary size | 174,165,472 bytes (166 MiB) with `--collect-all`; 174,056,720 plain |
| Cold start `--version` | 6.0 s and 7.5 s wall (two runs, low CPU use; onefile unpack dominates) |
| Separation, 10 s fixture, CPU, from source venv | 17.8 s internal, 18.1 s wall |
| Separation via binary, first run incl. weight download (86 MB) | 18.6 s internal, 24.7 s wall |
| Separation via binary, offline, weights cached | 11.9 s internal / 19.3 s wall (plain build); 21.6 s internal / 40.3 s wall in a clean directory (noisy, machine was busy) |
| Weights cache size | 86 MB |

Timings are single runs on one machine, so treat them as order of magnitude.
Extrapolation (from one 10 s run, not measured): about 1.9-4x audio length on CPU, so
roughly 8-16 min for a 4-minute song.

Deviations from the brief: a plain venv plus `uv pip install` was used instead of
`uv run --with pyinstaller pyinstaller --onefile`; weights are cached via `HF_HOME`
instead of `TORCH_HOME` (see below).
MPS was not tested; `device="cpu"` was forced.

## What worked: flags and hidden imports

- Plain `pyinstaller --onefile --name <n> main.py` worked. No `--hidden-import` and no
  `--collect-*` were needed for `htdemucs`; `pyinstaller-hooks-contrib` covers torch.
- `--collect-all demucs` also works and adds only 108 KB. Recommendation: start plain; add
  `--collect-submodules demucs` only if other models fail.
  `htdemucs_ft` was NOT tested.
- The build logs showed no hidden-import errors.

## Weights location (differs from the brief)

- demucs 4.1.0 (adefossez fork, on PyPI) downloads weights from the Hugging Face Hub
  (`adefossez/HTDemucs`: `htdemucs.yaml` + `955717e8.safetensors`) via
  `huggingface_hub.hf_hub_download`. It does NOT use `TORCH_HOME`.
- The cache dir is controlled by `HF_HOME` (or `HF_HUB_CACHE`); `HF_HUB_OFFLINE=1` forces
  offline. Offline separation with a custom `HF_HOME` worked from a clean directory.
- Implication for the spec: the manifest should point at HF URLs, or the helper should
  be pointed at `~/.infamous-audio/models` via `HF_HOME`. `--download-only` can call
  `hf_hub_download` for the two files. HF warnings (unauthenticated, missing `hf_xet`)
  go to stderr; stdout stayed clean JSON. Bundling `hf_xet` would speed downloads.
- My first source-venv run also wrote 86 MB to the default `~/.cache/huggingface`; it was not deleted.

## Licenses

- Demucs code: MIT, copyright Meta Platforms, Inc. and affiliates. Sources: the
  installed wheel's `demucs-4.1.0.dist-info/licenses/LICENSE`, the PyPI classifier
  "License :: OSI Approved :: MIT License", and https://github.com/facebookresearch/demucs
  ("Demucs is released under the MIT license as found in the LICENSE file"). That repo is
  archived (2025-01-01); the maintained fork is https://github.com/adefossez/demucs,
  which is what PyPI 4.1.0 comes from.
- htdemucs weights: NO license stated. https://huggingface.co/adefossez/HTDemucs has no
  license field (tags only: audio, music-source-separation, demucs) and no license text;
  the HF API (`/api/models/adefossez/HTDemucs`) shows the same. The upstream GitHub README
  gives no separate weights license either. Treat as unconfirmed.
  Action before shipping: ask the author to state a license; until then the manifest
  `license` field cannot be filled honestly. This does not block the technical GO.
- torch's bundled third-party notices must ship with the helper. Not audited here.

## Gatekeeper / quarantine

- A binary fetched with `curl` and one fetched with Python `urllib.request.urlretrieve`
  (from a local HTTP server) both had NO `com.apple.quarantine` xattr (`xattr -l` empty).
  Both ran immediately without a prompt.
- `spctl --assess` says "rejected" (ad-hoc PyInstaller signature, not notarized), but
  Gatekeeper only evaluates quarantined files, so it did not matter on these paths.
- Not measured: download through a browser (which does set quarantine), notarization, and
  behaviour when the host app is a signed or notarized bundle. If quarantine is ever set,
  the helper would be blocked until signed and notarized, or the app can strip it with
  `xattr -d com.apple.quarantine`. Plan to sign with a Developer ID regardless.

## Reasons for GO

1. Builds with stock PyInstaller in about 85 s, no hidden-import tuning.
2. Offline separation works with weights in a custom cache dir.
3. 166 MiB binary; `--version` avoids importing torch (6-7.5 s is onefile unpack).
4. A CLI process (curl, Python urllib) fetching from a local HTTP server produced no quarantine
   attribute. A signed `.app` host (LSFileQuarantineEnabled) is untested.

## Risks and notes for later tasks

- Weights license unconfirmed.
- 6-7.5 s on every launch for `--version`. Consider an onedir build, or cache the version
  result per helper file hash.
- Only arm64 macOS and `htdemucs` were measured. On Intel macOS demucs 4.1.0 metadata
  declares `torch<2.3,>=2.1` and `numpy<2` (from the installed wheel's METADATA
  `Requires-Dist` markers for darwin/x86_64); whether such a build works was not tested. Windows and Linux were not tested.
- The env var is `HF_HOME`, not `TORCH_HOME`; update the spec accordingly.

## Consequences for the design (controller's rulings)

- The helper loads weights from `<models-dir>/<id>/<revision>/` (flags `--models-dir`
  and `--revision`) instead of relying on the Hugging Face cache.
- No `--download-only` mode. The app installer downloads the model files itself.
- A model is 2 files: `htdemucs.yaml` and `955717e8.safetensors`, fetched from
  commit-pinned Hugging Face URLs with pinned sha256 values in the manifest.
- The `--version` cost of about 7 s is accepted and cached per helper file.
- The weights license is unspecified; the owner will ask the author.

## Reproduce

Setup (all under `separator/spike/`, git-ignored):

```bash
uv venv --python 3.11 .venv
uv pip install --python .venv/bin/python demucs pyinstaller soundfile numpy
```

`main.py`:

```python
import json
import os
import sys
import time


def main() -> int:
    if "--version" in sys.argv:
        print(json.dumps({"version": "0.0.1", "protocol": 1}))
        return 0
    args = sys.argv[1:]
    inp = args[args.index("--input") + 1]
    out = args[args.index("--out") + 1]
    t0 = time.time()
    import torch
    import demucs.api

    sep = demucs.api.Separator(model="htdemucs", device="cpu", progress=False)
    _, stems = sep.separate_audio_file(inp)
    os.makedirs(out, exist_ok=True)
    files = []
    for name, wav in stems.items():
        p = os.path.join(out, name + ".wav")
        demucs.api.save_audio(wav, p, samplerate=sep.samplerate)
        files.append(p)
    print(
        json.dumps(
            {
                "event": "done",
                "files": files,
                "seconds": round(time.time() - t0, 2),
                "torch": torch.__version__,
            }
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
```

Fixture (10 s, stereo, 44.1 kHz):

```python
import numpy as np, soundfile as sf

sr = 44100
t = np.arange(sr * 10) / sr
rng = np.random.default_rng(0)
l = (
    0.3 * np.sin(2 * np.pi * 110 * t)
    + 0.2 * np.sin(2 * np.pi * 440 * t) * (np.sin(2 * np.pi * 2 * t) > 0)
    + 0.05 * rng.standard_normal(t.size)
)
r = (
    0.3 * np.sin(2 * np.pi * 110 * t)
    + 0.2 * np.sin(2 * np.pi * 660 * t)
    + 0.05 * rng.standard_normal(t.size)
)
sf.write("fixture.wav", np.stack([l, r], 1).astype("float32"), sr)
```

Build (plain; the first build also had `--collect-all demucs`):

```bash
time .venv/bin/pyinstaller --onefile --name infamous-audio-separate --noconfirm main.py
```

Timings: shell `time` gives wall time; the "internal" figure is the `seconds` field in the
helper's JSON line (import torch through writing the stems, excluding interpreter and
onefile unpack).

Run (first run downloads weights into `HF_HOME`; second run is offline):

```bash
HF_HOME=$PWD/hfhome ./dist/infamous-audio-separate --input fixture.wav --out out_bin1
HF_HOME=$PWD/hfhome HF_HUB_OFFLINE=1 ./infamous-audio-separate --input fixture.wav --out out_off
time ./dist/infamous-audio-separate --version
```

Quarantine test (local HTTP server, then a CLI fetch each way):

```bash
.venv/bin/python -m http.server 8765 --directory dist2 &
curl -s -o dl/curl_bin http://127.0.0.1:8765/sep-plain
.venv/bin/python -c "import urllib.request as u; u.urlretrieve('http://127.0.0.1:8765/sep-plain', 'dl/urllib_bin')"
chmod +x dl/*; xattr -l dl/curl_bin dl/urllib_bin   # empty output
spctl --assess -v dl/curl_bin                       # rejected (ad-hoc, not notarized)
dl/curl_bin --version                               # ran without prompt
```
