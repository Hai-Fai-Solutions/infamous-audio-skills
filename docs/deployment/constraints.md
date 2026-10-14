# Constraints

What the web UI assumes today. Each item is a reason a hosted deployment is more than "put it in a
container". File references are to `src/infamous_audio/ui/`.

## It is a single-user desktop app

| Assumption | Where | Why it breaks when hosted |
|---|---|---|
| No authentication | `app.py` | Anyone who can reach the URL can upload, delete projects and export |
| State under `~/.infamous-audio/` | `ServerConfig.data_dir` (`config.py`), `LocalProjectStorage` behind the `ProjectStorage` port (`adapters/storage/local.py`), `settings.py` | Serverless filesystems are ephemeral or in-memory; the home directory is shared by every user |
| Native folder picker and "open folder" | `folder_picker.py`, `app.py` (`/open-folder`, `/pick-folder`) | Meaningless on a server; `open-folder` runs a local subprocess |
| Export to an arbitrary destination path | `app.py` (`/outputs/export`), `export_roots.py` | Writes to the server's disk, not the user's |
| Host guard accepts loopback and IP literals only | `guard.py` | Needs `INFAMOUS_AUDIO_ALLOWED_HOSTS` set for a real domain, and an IP-literal Host is always accepted |

## Uploads are large

Stems are whole WAV files. A 5-minute stereo 24-bit/48 kHz stem is about 86 MB, so 8–24 stems per
project is roughly 0.7–2 GB. The upload route reads each file fully into memory and writes it to
local disk (`upload_stems` in `app.py`).

| Limit | Value | Source |
|---|---|---|
| Cloud Run request body, HTTP/1 | 32 MB, not configurable | [Cloud Run 32 MB workaround](references.md#google-cloud) |
| Lambda synchronous payload | 6 MB | [Lambda limits](references.md#aws) |
| API Gateway response | 10 MB | [Lambda streaming](references.md#aws) |

Every serverless option therefore needs **direct-to-bucket uploads via signed URLs**.

## Compute is CPU-only but shells out

- Dependencies are `numpy`, `scipy`, `librosa` and `soundfile`. There is no GPU and no ML
  framework, so no special hardware is needed.
- Stem separation does not change that. PyTorch and Demucs live only in the optional
  `infamous-audio-separate` helper (`separator/`), a separate program that the app downloads
  on demand and runs as a subprocess behind the `StemSeparator` port. The base app and its
  binaries stay ML-free; a hosted deployment that wants separation must either run the helper
  on suitable (ideally GPU) workers or supply a different `StemSeparator` adapter. See
  [Stem separation](../separation.md).
- Time-stretching runs the external `rubberband-r3` binary
  (`adapters/stretching/rubberband.py`). A hosted image must install `rubberband-cli`; ZIP-based
  function packages cannot.
- Transcoding undecodable audio formats (WMA, M4A, AAC, RA, WebM, AMR) runs `ffmpeg`. A hosted
  image must install `ffmpeg`; ZIP-based function packages cannot. Formats that libsndfile already
  decodes work without it.
- Analysis and stretching run **synchronously inside the HTTP request** (`tempo_analyze`,
  `tempo_stretch`). On a platform with a short request timeout this must become a background job.

!!! note "Not yet measured"
    How long analysis and stretching take for a realistic 16-stem project has not been
    benchmarked. The cost model assumes about 10 minutes of 2 vCPU per session.

## Distribution today

The release workflow builds PyInstaller `--onefile` binaries for Linux, macOS (arm64 only) and
Windows (`.github/workflows/release.yml`). There is no `.app` bundle, signing or notarization, so
double-clicking the UI binary on macOS does not work well. Hosting the UI would sidestep this, at
the price of everything above.
