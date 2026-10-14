"""Tests for the DecodingAudioFiles decorator."""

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


def test_decoding_files_delegates_and_falls_back(tmp_path: Path) -> None:
    calls: list[Path] = []

    def fake_transcode(s: Path, d: Path, **kw: object) -> Path:
        calls.append(s)
        return tmp_path / "decoded.wav"

    inner = _StubInner()
    outer = mod.DecodingAudioFiles(inner)
    outer._transcode = fake_transcode  # type: ignore[assignment]
    outer.info(Path("a.wav"))
    assert inner.info_calls == [Path("a.wav")]
    assert calls == []
    # undecodable path triggers transcode then delegates on the decoded file
    outer.info(Path("undecodable.wma"))
    assert calls == [Path("undecodable.wma")]
    assert inner.info_calls[-1] == tmp_path / "decoded.wav"


def test_decoding_files_decodes_wrong_extension_mp3() -> None:
    # "video.mp3" is MP3 content; soundfile sniffs content, so no transcode needed.
    calls: list[Path] = []

    def fake_transcode(s: Path, d: Path, **kw: object) -> Path:
        calls.append(s)
        return Path("decoded.wav")

    class _SniffingInner(_StubInner):
        def info(self, path: Path) -> AudioInfo:
            return AudioInfo(44100, 100, "MPEG_LAYER_III")

    outer = mod.DecodingAudioFiles(_SniffingInner())
    outer._transcode = fake_transcode  # type: ignore[assignment]
    outer.info(Path("video.mp3"))
    assert calls == []
