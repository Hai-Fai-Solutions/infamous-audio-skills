"""Tests for the transcode core."""

import shutil
import subprocess
from pathlib import Path

import pytest

from infamous_audio.adapters.audio.transcode import transcode_to_wav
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
