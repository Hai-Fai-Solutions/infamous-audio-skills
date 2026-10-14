"""DecodingAudioFiles: an AudioFiles decorator that transcodes on read."""

from __future__ import annotations

import atexit
import shutil
import tempfile
from collections.abc import Callable
from pathlib import Path
from typing import Any

from infamous_audio.adapters.audio.transcode import transcode_to_wav
from infamous_audio.application.ports import AudioFiles
from infamous_audio.domain.signal import AudioClip, MonoSignal


class DecodingAudioFiles:
    """Decorates an :class:`AudioFiles` implementation, transcoding on read failures.

    When *inner* cannot probe, read, or decode a file, this decorator transcodes
    it to a temporary WAV via ffmpeg and retries the operation on the decoded
    file.  The decoded file is cached so subsequent reads reuse it.
    """

    def __init__(self, inner: AudioFiles) -> None:
        self._inner = inner
        self._cache: dict[tuple[int, int], Path] = {}
        self._cache_dir: Path | None = None
        self._transcode: Callable[[Path, Path], Path] = transcode_to_wav

    # -- public port methods ------------------------------------------------

    def info(self, path: Path) -> Any:
        try:
            return self._inner.info(path)
        except Exception:  # noqa: BLE001
            return self._inner.info(self._decode(path))

    def read_mono(self, path: Path, sample_rate: int | None = None) -> MonoSignal:
        try:
            return self._inner.read_mono(path, sample_rate)
        except Exception:  # noqa: BLE001
            return self._inner.read_mono(self._decode(path), sample_rate)

    def read_clip(self, path: Path) -> AudioClip:
        try:
            return self._inner.read_clip(path)
        except Exception:  # noqa: BLE001
            return self._inner.read_clip(self._decode(path))

    def write_clip(self, path: Path, clip: AudioClip) -> None:
        self._inner.write_clip(path, clip)

    # -- decode helper ------------------------------------------------------

    def _decode(self, path: Path) -> Path:
        try:
            stat = path.resolve().stat()
            key: tuple[int, int] = (stat.st_mtime_ns, stat.st_size)
        except OSError:
            key = (0, 0)
        cached = self._cache.get(key)
        if cached is not None and cached.exists():
            return cached

        dest_dir = self._ensure_cache_dir()
        dest = dest_dir / f"{path.stem}.wav"
        result = self._transcode(path, dest)
        self._cache[key] = result
        return result

    def _ensure_cache_dir(self) -> Path:
        if self._cache_dir is None:
            self._cache_dir = Path(tempfile.mkdtemp(prefix="infamous-decode-"))
            cache_dir = self._cache_dir
            atexit.register(lambda: shutil.rmtree(cache_dir, ignore_errors=True))  # noqa: E731
        return self._cache_dir
