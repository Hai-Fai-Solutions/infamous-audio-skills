"""Transcode audio files to WAV via ffmpeg."""

from __future__ import annotations

import shutil
import subprocess
import tempfile
from collections.abc import Callable
from pathlib import Path

from infamous_audio.domain.errors import AudioWorkflowError

# Module-level cache: (mtime_ns, size) -> decoded path.
# Files live in a temp directory cleaned at exit.
_cache: dict[tuple[int, int], Path] = {}
_cache_dir: Path | None = None
_on_exit: Callable[[], None] | None = None


def _ensure_cache_dir() -> Path:
    global _cache_dir, _on_exit  # noqa: PLW0603
    if _cache_dir is None:
        _cache_dir = Path(tempfile.mkdtemp(prefix="infamous-decode-"))
        import atexit

        _on_exit = lambda: shutil.rmtree(_cache_dir, ignore_errors=True)  # noqa: E731
        atexit.register(_on_exit)
    return _cache_dir


def transcode_available() -> bool:
    """Whether ffmpeg is installed and discoverable."""
    return shutil.which("ffmpeg") is not None


def transcode_to_wav(source: Path, dest: Path, timeout: float = 60.0) -> Path:
    """Transcode *source* to 16-bit PCM WAV via ffmpeg.

    Raises :exc:`AudioWorkflowError` when ffmpeg is missing, the command
    exits non-zero, times out, or the output is not audio.
    """
    if not shutil.which("ffmpeg"):
        raise AudioWorkflowError(
            "ffmpeg is not installed. Install it to decode this format: "
            "brew install ffmpeg (macOS) or apt install ffmpeg (Debian/Ubuntu)."
        )

    cache_key = (
        int(source.resolve().stat().st_mtime_ns),
        source.resolve().stat().st_size,
    )
    cached = _cache.get(cache_key)
    if cached is not None and cached.exists():
        return cached

    cmd = ["ffmpeg", "-y", "-v", "error", "-i", str(source), "-c:a", "pcm_s16le", str(dest)]
    try:
        subprocess.run(cmd, check=True, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        raise AudioWorkflowError(f"Transcoding {source.name} timed out after {timeout}s.") from None
    except subprocess.CalledProcessError as exc:
        stderr = (exc.stderr or b"").decode(errors="replace")
        raise AudioWorkflowError(
            f"ffmpeg failed to transcode {source.name}: {stderr.strip()}"
        ) from exc

    if not dest.exists() or dest.stat().st_size == 0:
        raise AudioWorkflowError(f"Transcoded output {dest.name} is empty — not an audio file?")

    _ensure_cache_dir()
    _cache[cache_key] = dest
    return dest
