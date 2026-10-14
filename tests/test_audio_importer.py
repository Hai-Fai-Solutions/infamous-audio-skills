"""Tests for the AudioFileImporter adapter."""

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
