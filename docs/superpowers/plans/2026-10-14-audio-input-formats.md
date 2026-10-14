# Audio Input Formats Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Let the web UI and the CLI accept audio files beyond today's hardcoded allow-list, decoding formats libsndfile cannot read through ffmpeg.

**Architecture:** New port (`AudioImporter`) and use case for upload-time import (probe-and-copy, else transcode to WAV). A second adapter decorates the existing `AudioFiles` port so CLI and UI reads gain the same capability. Accepted extensions and encodable extensions live in the domain as pure constants.

**Tech Stack:** Python 3.11, soundfile, FastAPI + Jinja2, Typer, pytest, mypy --strict, ruff.

**Spec:** `docs/superpowers/specs/2026-10-14-audio-input-formats-design.md`

## Global Constraints

- Architecture direction: `domain` <- `application` <- `adapters` <- `cli`/`ui`. Domain has no I/O; application has no soundfile/subprocess/json/tempfile (enforced by `tests/test_architecture.py`).
- Branch `feat/audio-input-formats`; commit messages follow Conventional Commits (`feat(ui):`, `feat(cli):`, `docs:`).
- No new runtime Python dependencies; ffmpeg is an optional external binary (`shutil.which` guarded).
- All work is TDD: failing test -> watch it fail -> minimal implementation -> green -> commit. Run `uv run pytest --no-cov` scoped to the task's tests, then the full suite before marking a task complete.

## Review Focus

- A wrong-extension file that is actually MP3 (`video.mp3`): must decode, not be rejected by content.
- An undecodable file with an accepted extension (`.mp4` video-only): must reject with an FFmpeg hint, not silently write.
- `tempo warp` on an undecodable source: output must be named `.wav`, not `.wma`/`.mp4`.
- `.mpeg` served to the browser with `Content-Type: audio/mpeg`, not `video/mpeg`.
- `WRITE_SUFFIXES` excludes `.caf`/`.aifc` although soundfile can decode them.
- ffmpeg must degrade gracefully (reject) when missing, never crash or block decodable formats.
- Security: transcoding must not execute user-controlled input (only `shutil.which`-resolved binary + safe args list).

---

### Task 1: Domain — accepted and writable input suffixes

**Files:**
- Create: `src/infamous_audio/domain/audio_formats.py`
- Test: `tests/test_domain_audio_formats.py`

**Interfaces:**
- Consumes: nothing
- Produces:
  - `INPUT_SUFFIXES: frozenset[str]` — lowercase suffixes incl. the dot.
  - `WRITABLE_SUFFIXES: frozenset[str]`
  - `def is_accepted_suffix(suffix: str) -> bool`

- [x] **Step 1: Write the failing test**

```python
from infamous_audio.domain.audio_formats import (
    INPUT_SUFFIXES,
    WRITABLE_SUFFIXES,
    is_accepted_suffix,
)


def test_accepted_suffixes_covers_current_and_new_formats() -> None:
    for suffix in (
        ".wav",
        ".mp3",
        ".flac",
        ".aiff",
        ".aif",
        ".ogg",
        ".m4a",
        ".mpeg",
        ".mpg",
        ".mpga",
        ".mp2",
        ".wave",
        ".aifc",
        ".mp4",
        ".aac",
        ".wma",
        ".ra",
        ".opus",
        ".webm",
        ".amr",
    ):
        assert suffix in INPUT_SUFFIXES


def test_accepted_suffixes_excludes_unknown() -> None:
    assert ".txt" not in INPUT_SUFFIXES
    assert ".exe" not in INPUT_SUFFIXES


def test_writable_suffixes_excludes_undecodable_but_decodable_by_soundfile() -> None:
    assert ".caf" not in WRITABLE_SUFFIXES
    assert ".aifc" not in WRITABLE_SUFFIXES


def test_is_accepted_suffix_is_case_insensitive() -> None:
    assert is_accepted_suffix(".MPEG")
    assert not is_accepted_suffix(".txt")
```

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_domain_audio_formats.py -v`
Expected: FAIL with `ModuleNotFoundError: infamous_audio.domain.audio_formats`

- [x] **Step 3: Implement `src/infamous_audio/domain/audio_formats.py`**

Two frozensets and one helper. Exact contents of `INPUT_SUFFIXES` per the test; `WRITABLE_SUFFIXES` = the subset of `INPUT_SUFFIXES` that soundfile/libsndfile can encode.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_domain_audio_formats.py -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/domain/audio_formats.py tests/test_domain_audio_formats.py
git commit -m "feat(domain): add accepted and writable audio suffixes"
```

---

### Task 2: Import audio use case

**Files:**
- Create: `src/infamous_audio/application/import_audio.py`
- Test: `tests/test_import_audio.py`

**Interfaces:**
- Consumes: `INPUT_SUFFIXES`, `is_accepted_suffix` (Task 1); `AudioWorkflowError` from `domain/errors.py`; `AudioFiles` type from `ports.py` (for context only)
- Produces:
  - `class ImportedFile: source: Path; stored: Path`
  - `class RejectedFile: source: Path; reason: str`
  - `class ImportResult: imported: tuple[ImportedFile, ...]; rejected: tuple[RejectedFile, ...]`
  - `class ImportAudio: __init__(self, importer: "AudioImporter")`; `execute(self, sources: Sequence[Path], dest_dir: Path) -> ImportResult`

- [x] **Step 1: Write the failing test**

```python
from pathlib import Path
from infamous_audio.application.import_audio import ImportAudio, ImportResult
from infamous_audio.domain.errors import AudioWorkflowError


class _StubImporter:
    def __init__(self, fail: set[str]):
        self.fail = fail
        self.calls: list[tuple[Path, Path]] = []

    def import_file(self, source: Path, dest_dir: Path) -> Path:
        self.calls.append((source, dest_dir))
        if source.name in self.fail:
            raise AudioWorkflowError("bad")
        return dest_dir / "x.wav"


def test_import_accepts_valid_and_reports_rejections(tmp_path: Path) -> None:
    importer = _StubImporter(fail={"skip.m4a"})
    result = ImportAudio(importer).execute([Path("a.wav"), Path("skip.m4a")], tmp_path)
    assert [f.source for f in result.imported] == [Path("a.wav")]
    assert [r.source for r in result.rejected] == [Path("skip.m4a")]
    assert result.rejected[0].reason == "bad"


def test_import_rejects_unknown_suffix_before_calling_importer(tmp_path: Path) -> None:
    importer = _StubImporter(fail=set())
    result = ImportAudio(importer).execute([Path("notes.txt")], tmp_path)
    assert result.imported == ()
    assert result.rejected[0].reason == "unsupported suffix: .txt"
    assert importer.calls == []
```

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_import_audio.py -v`
Expected: FAIL with `ModuleNotFoundError: infamous_audio.application.import_audio`

- [x] **Step 3: Implement `src/infamous_audio/application/import_audio.py`**

Three frozen dataclasses and `ImportAudio` storing the importer instance without importing the port type (the port is added in Task 3; the use case only stores the instance, so no import-time dependency). Suffix check via `is_accepted_suffix(Path(source).suffix)`; per-file `AudioWorkflowError` becomes `RejectedFile(source, str(exc))`; accepted files call `importer.import_file(source, dest_dir)`.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_import_audio.py -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/application/import_audio.py tests/test_import_audio.py
git commit -m "feat(application): add ImportAudio use case"
```

---

### Task 3: AudioImporter port and transcode core

**Files:**
- Modify: `src/infamous_audio/application/ports.py` (add `AudioImporter` Protocol near `AudioFiles`)
- Create: `src/infamous_audio/adapters/audio/transcode.py`
- Test: `tests/test_transcode.py`

**Interfaces:**
- Consumes: `AudioWorkflowError` from `domain/errors.py`
- Produces:
  - `class AudioImporter(Protocol): def import_file(self, source: Path, dest_dir: Path) -> Path`
  - `def transcode_available() -> bool`
  - `def transcode_to_wav(source: Path, dest: Path, timeout: float = 60.0) -> Path` — runs ffmpeg; raises `AudioWorkflowError` on missing ffmpeg, timeout, non-zero exit, or non-audio content

- [x] **Step 1: Write the failing test**

```python
import shutil
import subprocess
from pathlib import Path
import pytest
from infamous_audio.adapters.audio.transcode import transcode_available, transcode_to_wav
from infamous_audio.domain.errors import AudioWorkflowError


@pytest.mark.skipif(not shutil.which("ffmpeg"), reason="ffmpeg not installed")
def test_transcode_converts_real_wma(tmp_path: Path) -> None:
    src = tmp_path / "in.wma"
    subprocess.run(
        [
            "ffmpeg",
            "-y",
            "-v",
            "quiet",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:a",
            "wmav2",
            str(src),
        ],
        check=True,
    )
    dest = tmp_path / "out.wav"
    result = transcode_to_wav(src, dest)
    assert result == dest and dest.exists() and dest.stat().st_size > 0


def test_transcode_missing_ffmpeg(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    monkeypatch.setattr(shutil, "which", lambda _cmd: None)
    with pytest.raises(AudioWorkflowError, match="ffmpeg"):
        transcode_to_wav(tmp_path / "x.wma", tmp_path / "x.wav")


def test_transcode_rejects_non_audio(tmp_path: Path) -> None:
    bad = tmp_path / "bad.wma"
    bad.write_bytes(b"not audio at all")
    with pytest.raises(AudioWorkflowError):
        transcode_to_wav(bad, tmp_path / "out.wav")
```

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_transcode.py -v`
Expected: FAIL with `ModuleNotFoundError: infamous_audio.adapters.audio.transcode`

- [x] **Step 3: Add the port and implement `src/infamous_audio/adapters/audio/transcode.py`**

Add to `application/ports.py`:

```python
class AudioImporter(Protocol):
    def import_file(self, source: Path, dest_dir: Path) -> Path: ...
```

Implement `transcode.py` with `subprocess.run` (list argv: `["ffmpeg", "-y", "-v", "error", "-i", str(source), "-c:a", "pcm_s16le", str(dest)]`), timeout via `subprocess.TimeoutExpired`, `FileNotFoundError` -> ffmpeg-missing error, non-zero exit -> `AudioWorkflowError`. Use `shutil.which("ffmpeg")` in `transcode_available()`. Security: always pass argv as a list — never `shell=True` and never interpolate the filename into a command string, so a filename containing shell metacharacters cannot execute anything.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_transcode.py -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/application/ports.py src/infamous_audio/adapters/audio/transcode.py tests/test_transcode.py
git commit -m "feat(adapters): add AudioImporter port and transcode core"
```

---

### Task 4: AudioFileImporter adapter

**Files:**
- Create: `src/infamous_audio/adapters/audio/audio_importer.py`
- Test: `tests/test_audio_importer.py`

**Interfaces:**
- Consumes: `AudioImporter` port (Task 3); `transcode_to_wav`, `transcode_available` (Task 3)
- Produces:
  - `class AudioFileImporter: __init__(self) -> None`; `import_file(self, source: Path, dest_dir: Path) -> Path`

- [x] **Step 1: Write the failing test**

```python
import shutil
import subprocess
from pathlib import Path
import pytest
from infamous_audio.adapters.audio.audio_importer import AudioFileImporter
from infamous_audio.domain.errors import AudioWorkflowError


@pytest.mark.skipif(not shutil.which("ffmpeg"), reason="ffmpeg not installed")
def test_copies_decodable_file_as_is(tmp_path: Path) -> None:
    src = tmp_path / "kick.wav"
    subprocess.run(
        [
            "ffmpeg",
            "-y",
            "-v",
            "quiet",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            str(src),
        ],
        check=True,
    )
    out = tmp_path / "stems"
    result = AudioFileImporter().import_file(src, out)
    assert (
        result == out / "kick.wav"
        and result.exists()
        and result.stat().st_size == src.stat().st_size
    )


@pytest.mark.skipif(not shutil.which("ffmpeg"), reason="ffmpeg not installed")
def test_transcodes_undecodable_file_to_wav(tmp_path: Path) -> None:
    src = tmp_path / "mix.wma"
    subprocess.run(
        [
            "ffmpeg",
            "-y",
            "-v",
            "quiet",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:a",
            "wmav2",
            str(src),
        ],
        check=True,
    )
    out = tmp_path / "stems"
    result = AudioFileImporter().import_file(src, out)
    assert result == out / "mix.wav" and result.exists()


def test_missing_ffmpeg_raises_with_hint(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    import shutil as _sh

    monkeypatch.setattr(_sh, "which", lambda _cmd: None)
    with pytest.raises(AudioWorkflowError, match="ffmpeg"):
        AudioFileImporter().import_file(tmp_path / "x.wma", tmp_path)
```

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_audio_importer.py -v`
Expected: FAIL with `ModuleNotFoundError: infamous_audio.adapters.audio.audio_importer`

- [x] **Step 3: Implement `src/infamous_audio/adapters/audio/audio_importer.py`**

`import_file`: if `soundfile.SoundFile` / `sf.info` probe raises -> if not `transcode_available()` raise `AudioWorkflowError` with install hint; else `transcode_to_wav(source, dest_dir / f"{source.stem}.wav")`. Otherwise copy bytes to `dest_dir / source.name`. Use `shutil.copy2` for the copy path.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_audio_importer.py -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/adapters/audio/audio_importer.py tests/test_audio_importer.py
git commit -m "feat(adapters): add AudioFileImporter"
```

---

### Task 5: DecodingAudioFiles decorator (CLI + UI read path)

**Files:**
- Create: `src/infamous_audio/adapters/audio/decoding_files.py`
- Test: `tests/test_decoding_files.py`

**Interfaces:**
- Consumes: `AudioFiles` port (info/read_mono/read_clip/write_clip); `transcode_to_wav`, `transcode_available` (Task 3)
- Produces:
  - `class DecodingAudioFiles: __init__(self, inner: AudioFiles) -> None`; delegates all methods; on `info`/`read_mono`/`read_clip` failure transcodes via module-level cache and delegates to inner

- [x] **Step 1: Write the failing test**

```python
from pathlib import Path
import numpy as np

import infamous_audio.adapters.audio.decoding_files as mod
from infamous_audio.application.ports import AudioInfo
from infamous_audio.domain.signal import AudioClip, MonoSignal


class _StubInner:
    def __init__(self) -> None:
        self.info_calls: list[Path] = []

    def info(self, path: Path) -> AudioInfo:
        self.info_calls.append(path)
        if path.name == "undecodable.wma":
            raise RuntimeError("not decodable")
        return AudioInfo(44100, 100, "PCM_16")

    def read_mono(self, path: Path, sample_rate: int | None = None) -> MonoSignal:
        if path.name == "undecodable.wma":
            raise RuntimeError("not decodable")
        return MonoSignal(np.zeros(10), 44100)

    def read_clip(self, path: Path) -> AudioClip:
        if path.name == "undecodable.wma":
            raise RuntimeError("not decodable")
        return AudioClip(np.zeros((10, 1)), 44100, "PCM_16")

    def write_clip(self, path: Path, clip: AudioClip) -> None:
        pass


def test_decoding_files_delegates_and_falls_back(monkeypatch, tmp_path: Path) -> None:
    calls: list[Path] = []
    monkeypatch.setattr(
        mod, "transcode_to_wav", lambda s, d, **kw: calls.append(s) or (tmp_path / "decoded.wav")
    )
    inner = _StubInner()
    outer = mod.DecodingAudioFiles(inner)
    outer.info(Path("a.wav"))
    assert inner.info_calls == [Path("a.wav")]
    assert calls == []
    # undecodable path triggers transcode then delegates on the decoded file
    outer.info(Path("undecodable.wma"))
    assert calls == [Path("undecodable.wma")]
    assert inner.info_calls[-1] == tmp_path / "decoded.wav"


def test_decoding_files_decodes_wrong_extension_mp3(monkeypatch) -> None:
    # "video.mp3" is MP3 content; soundfile sniffs content, so no transcode needed.
    calls: list[Path] = []
    monkeypatch.setattr(
        mod, "transcode_to_wav", lambda s, d, **kw: calls.append(s) or Path("decoded.wav")
    )

    class _SniffingInner(_StubInner):
        def info(self, path: Path) -> AudioInfo:
            return AudioInfo(44100, 100, "MPEG_LAYER_III")

    outer = mod.DecodingAudioFiles(_SniffingInner())
    outer.info(Path("video.mp3"))
    assert calls == []
```

Note: Task 7 covers the ffmpeg path end-to-end in the route tests; these unit tests prove delegation and fallback wiring with the transcode function patched.

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_decoding_files.py -v`
Expected: FAIL with `ModuleNotFoundError: infamous_audio.adapters.audio.decoding_files`

- [x] **Step 3: Implement `src/infamous_audio/adapters/audio/decoding_files.py`**

`_DecodingAudioFiles(inner: AudioFiles)`. Each read method (`info`, `read_mono`, `read_clip`) wraps `inner.<method>`; on exception calls `self._decode(path)` then retries `inner.<method>` on the decoded path. `_decode` uses a module-level dict cache keyed by `(resolved_path, mtime_ns, size)` -> decoded path in `tempfile.mkdtemp(prefix="infamous-decode-")` cleaned at exit. `write_clip` and all other methods delegate unchanged.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_decoding_files.py -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/adapters/audio/decoding_files.py tests/test_decoding_files.py
git commit -m "feat(adapters): add DecodingAudioFiles decorator"
```

---

### Task 6: CLI wiring and WarpTake suffix

**Files:**
- Modify: `src/infamous_audio/cli/container.py`
- Modify: `src/infamous_audio/application/tempo.py` (`WarpTake.target`)
- Test: `tests/test_application.py` (append warp suffix tests)

**Interfaces:**
- Consumes: `AudioFiles` port; `WRITABLE_SUFFIXES` (Task 1); `transcode_to_wav` (Task 3, inside `DecodingAudioFiles`)
- Produces:
  - `def audio_files() -> AudioFiles` in `cli/container.py` — all ten `SoundfileAudioFiles()` call sites replaced with `audio_files()`
  - `WarpTake` output suffix: `.wav` when source suffix not in `WRITABLE_SUFFIXES`

- [x] **Step 1: Write the failing test**

Append to `tests/test_application.py`:

```python
def test_warp_output_suffix_is_wav_for_unwritable_source(tmp_path: Path) -> None:
    stretcher, records = _Stretcher(), _Records()
    result = _warp_take(stretcher, records).execute(
        BEATS, [Path("kick.wma")], tmp_path, 120.0, [], 4
    )
    assert result.outputs == [tmp_path / "kick_120bpm.wav"]


def test_warp_output_suffix_keeps_mp3(tmp_path: Path) -> None:
    stretcher, records = _Stretcher(), _Records()
    result = _warp_take(stretcher, records).execute(
        BEATS, [Path("kick.mp3")], tmp_path, 120.0, [], 4
    )
    assert result.outputs == [tmp_path / "kick_120bpm.mp3"]
```

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_application.py -k "warp_output_suffix" -v`
Expected: FAIL — `kick.wma` produces `kick_120bpm.wma`, test wants `kick_120bpm.wav`

- [x] **Step 3: Implement `src/infamous_audio/cli/container.py` change**

Add `def audio_files() -> AudioFiles:` returning `DecodingAudioFiles(SoundfileAudioFiles())`. Replace the ten `SoundfileAudioFiles()` constructor calls at lines 39, 47, 54, 64, 102, 131, 142, 149, 155, 161 with `audio_files()`.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_application.py -k "warp_output_suffix" -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/cli/container.py tests/test_application.py
git commit -m "feat(cli): wire DecodingAudioFiles and fix WarpTake output suffix"
```

---

### Task 7: Web UI upload route

**Files:**
- Modify: `src/infamous_audio/ui/app.py` (upload route and `project_files` route)
- Modify: `src/infamous_audio/ui/container.py` (`UiContainer.importer` field)
- Test: `tests/test_ui_upload.py`

**Interfaces:**
- Consumes: `ImportAudio` (Task 2); `AudioFileImporter` (Task 4); `UiContainer` dataclass
- Produces:
  - Upload route: on reject, redirect to `/projects/{name}/files?notice=<urlencoded reason>`
  - `project_files` route: read `?notice=` and pass `accepted_suffixes` to template
  - `UiContainer.importer: AudioFileImporter` (default factory)

- [x] **Step 1: Write the failing test**

```python
from pathlib import Path
import numpy as np
import soundfile as sf

from tests.helpers import UiEnv


def test_upload_decodable_file_succeeds(ui_env: UiEnv) -> None:
    client, root = ui_env.client, ui_env.projects_root
    (root / "p" / "stems").mkdir(parents=True)
    wav_path = root / "kick.wav"
    sf.write(str(wav_path), np.zeros((4410, 2), dtype="float32"), 44100)
    resp = client.post(
        "/projects/p/upload",
        files={"files": ("kick.wav", wav_path.read_bytes(), "audio/wav")},
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert resp.headers["location"].startswith("/projects/p/files")
    assert (root / "p" / "stems" / "kick.wav").exists()


def test_upload_rejects_unknown_suffix_with_notice(ui_env: UiEnv) -> None:
    client, root = ui_env.client, ui_env.projects_root
    (root / "p" / "stems").mkdir(parents=True)
    resp = client.post(
        "/projects/p/upload",
        files={"files": ("notes.txt", b"hello", "text/plain")},
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert "notice=" in resp.headers["location"]
```

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_ui_upload.py -v`
Expected: FAIL — `.txt` uploaded silently, no notice, file appears in stems

- [x] **Step 3: Implement upload route and `UiContainer.importer` in `src/infamous_audio/ui/app.py` and `ui/container.py`**

Add `importer: AudioFileImporter = field(default_factory=AudioFileImporter)` to `UiContainer`; wire in `local_container`. Upload route: loop files, collect `(source_path, rejected_reason)` pairs, call `ImportAudio(container.importer).execute(...)`, redirect with `?notice=` listing rejected files when any.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_ui_upload.py -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/ui/app.py src/infamous_audio/ui/container.py tests/test_ui_upload.py
git commit -m "feat(ui): route uploads through ImportAudio with rejection notices"
```

---

### Task 8: Web UI template and stem listing

**Files:**
- Modify: `src/infamous_audio/ui/templates/project_files.html` (accept attribute and hint)
- Modify: `src/infamous_audio/ui/projects.py` (`_AUDIO_EXTS` -> `INPUT_SUFFIXES`)
- Modify: `src/infamous_audio/ui/app.py` (`project_files` route passes `accepted_suffixes`)
- Test: `tests/test_ui_upload.py` (append picker test)

**Interfaces:**
- Consumes: `INPUT_SUFFIXES` (Task 1)
- Produces:
  - File input `accept=` rendered from the template context variable `accepted_suffixes`
  - `_AUDIO_EXTS` replaced by imported `INPUT_SUFFIXES` in `Project.stems()`

- [x] **Step 1: Write the failing test**

```python
def test_files_page_picker_accepts_mpeg(ui_env: UiEnv) -> None:
    client, root = ui_env.client, ui_env.projects_root
    (root / "p").mkdir(parents=True)
    resp = client.get("/projects/p/files")
    assert resp.status_code == 200
    assert ".mpeg," in resp.text
    assert ".wma," in resp.text
```

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_ui_upload.py -k "picker_accepts_mpeg" -v`
Expected: FAIL — `.mpeg` not in `accept` attribute

- [x] **Step 3: Implement template and listing changes**

- Replace `accept="..."` with `accept="{{ accepted_suffixes|sort|join(',') }}"` and the hint line accordingly.
- In `ui/projects.py`, replace the `_AUDIO_EXTS` frozenset definition with `from infamous_audio.domain.audio_formats import INPUT_SUFFIXES as _AUDIO_EXTS`.
- In `ui/app.py` `project_files` route, pass `accepted_suffixes=",".join(sorted(INPUT_SUFFIXES))` to `_render_page`.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_ui_upload.py -k "picker_accepts_mpeg" -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/ui/templates/project_files.html src/infamous_audio/ui/projects.py src/infamous_audio/ui/app.py tests/test_ui_upload.py
git commit -m "feat(ui): render file picker from INPUT_SUFFIXES"
```

---

### Task 9: Browser playback media types

**Files:**
- Modify: `src/infamous_audio/ui/waveform_routes.py` (`_media_type` and `_UNDECODABLE`)
- Test: `tests/test_waveform_routes.py` (append media type assertions)

**Interfaces:**
- Consumes: nothing new
- Produces:
  - `.mpeg/.mpg/.mpga/.mp2` -> `audio/mpeg` in `_media_type`
  - `.mp2`, `.caf`, `.aifc` added to `_UNDECODABLE`

- [x] **Step 1: Write the failing test**

```python
def test_media_type_for_mpeg_family() -> None:
    from infamous_audio.ui.waveform_routes import _media_type

    assert _media_type(Path("a.mpeg")) == "audio/mpeg"
    assert _media_type(Path("a.mpg")) == "audio/mpeg"
    assert _media_type(Path("a.mpga")) == "audio/mpeg"
    assert _media_type(Path("a.mp2")) == "audio/mpeg"
    assert _media_type(Path("a.wave")) == "audio/wav"


def test_undecodable_suffixes_for_preview() -> None:
    from infamous_audio.ui.waveform_routes import _UNDECODABLE

    assert ".mp2" in _UNDECODABLE
    assert ".caf" in _UNDECODABLE
    assert ".aifc" in _UNDECODABLE
```

- [x] **Step 2: Run test to verify it fails**

Run: `uv run pytest tests/test_waveform_routes.py -k "mpeg_family or undecodable" -v`
Expected: FAIL

- [x] **Step 3: Implement `src/infamous_audio/ui/waveform_routes.py` change**

Extend `_media_type` mapping; extend `_UNDECODABLE` with the three new suffixes.

- [x] **Step 4: Run test to verify it passes**

Run: `uv run pytest tests/test_waveform_routes.py -k "mpeg_family or undecodable" -v`
Expected: PASS

- [x] **Step 5: Commit**

```bash
git add src/infamous_audio/ui/waveform_routes.py tests/test_waveform_routes.py
git commit -m "fix(ui): serve mpeg as audio/mpeg and preview undecodable formats"
```

---

### Task 10: Documentation

**Files:**
- Modify: `README.md` (install line + Web UI section + CLI section)
- Modify: `CONTRIBUTING.md` (ffmpeg test prerequisites)
- Modify: `ARCHITECTURE.md` (ports and adapters tables)
- Modify: `docs/deployment/constraints.md`, `docs/deployment/recommendation.md`, `docs/deployment/platforms.md`
- Modify: `src/infamous_audio/skills/tempo-align/SKILL.md`, `drums-to-midi/SKILL.md`, `bass-to-midi/SKILL.md`

**Interfaces:**
- Consumes: all prior tasks
- Produces: documentation updated per spec section 6

- [x] **Step 1: Write the failing test**

No tests for docs. Skip to implementation.

- [x] **Step 2: N/A**

- [x] **Step 3: Implement documentation changes**

Add ffmpeg install instructions, supported formats list, `AudioImporter` rows in architecture tables, deployment constraints, and skill notes.

- [x] **Step 4: Run docs build**

Run: `uv run --group docs mkdocs build --strict`
Expected: no errors

- [x] **Step 5: Commit**

```bash
git add README.md CONTRIBUTING.md ARCHITECTURE.md docs/deployment/ src/infamous_audio/skills/
git commit -m "docs: document FFmpeg dependency and supported audio formats"
```

---

### Task 11: Final verification and full test suite

**Files:** none (verification only)

- [x] **Step 1: Run the full test suite**

Run: `uv run pytest --no-cov`
Expected: all pass (no new failures; e2e excluded by config)

- [x] **Step 2: Run the lint and typecheck gate**

Run: `uv run ruff check src tests scripts separator && uv run mypy src`
Expected: no errors

- [x] **Step 3: Commit (if any fixes were needed)**

```bash
git add -A
git commit -m "chore: fix lint/typecheck findings from audio format work"
```
