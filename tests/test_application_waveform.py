from __future__ import annotations

from pathlib import Path

import numpy as np
import pytest
import soundfile as sf

from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles
from infamous_audio.application.waveform import (
    ComputeWaveform,
    DetectOnsets,
    ExtractRegion,
    RenderPreview,
)
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.signal import AudioClip, AudioInfo, MonoSignal

RATE = 100


class FakeAudio:
    def __init__(self, samples: np.ndarray, encoding: str = "PCM_16"):
        self.samples = samples
        self.encoding = encoding
        self.written: list[tuple[Path, AudioClip]] = []

    def info(self, path: Path) -> AudioInfo:
        return AudioInfo(RATE, len(self.samples), self.encoding)

    def read_mono(self, path: Path, sample_rate: int | None = None) -> MonoSignal:
        mono = self.samples if self.samples.ndim == 1 else self.samples.mean(axis=1)
        return MonoSignal(mono.astype(np.float32), RATE)

    def read_clip(self, path: Path) -> AudioClip:
        samples = self.samples if self.samples.ndim == 2 else self.samples[:, None]
        return AudioClip(samples, RATE, self.encoding)

    def write_clip(self, path: Path, clip: AudioClip) -> None:
        self.written.append((path, clip))


class FakeDetector:
    def __init__(self) -> None:
        self.calls: list[tuple[int, float]] = []

    def onsets(self, signal: MonoSignal, hop: int, sensitivity: float) -> np.ndarray:
        self.calls.append((hop, sensitivity))
        return np.array([0.5, 1.0], dtype=np.float32)


def test_compute_waveform_reports_duration_and_peaks() -> None:
    audio = FakeAudio(np.linspace(-1, 1, 200, dtype=np.float32))
    waveform = ComputeWaveform(audio).execute(Path("a.wav"), peaks_per_second=10)
    assert waveform.duration == pytest.approx(2.0)
    assert waveform.sample_rate == RATE
    assert waveform.peaks_per_second == 10
    assert waveform.peaks.shape == (20, 2)
    assert waveform.peaks[:, 0].min() == pytest.approx(-1.0, abs=1e-3)
    assert waveform.peaks[:, 1].max() == pytest.approx(1.0, abs=1e-3)


def test_detect_onsets_passes_settings_and_returns_float64() -> None:
    detector = FakeDetector()
    times = DetectOnsets(FakeAudio(np.zeros(100)), detector).execute(
        Path("a.wav"), sensitivity=0.2, hop=256
    )
    assert detector.calls == [(256, 0.2)]
    assert times.dtype == np.float64
    assert times.tolist() == [0.5, 1.0]


def test_extract_region_slices_and_keeps_format() -> None:
    audio = FakeAudio(np.arange(300, dtype=np.float64).reshape(150, 2), "PCM_24")
    out = Path("out.wav")
    result = ExtractRegion(audio).execute([Path("in.wav")], 0.5, 1.0, [out])
    assert result == [out]
    path, clip = audio.written[0]
    assert path == out
    assert clip.samples.shape == (50, 2)
    assert clip.samples[0, 0] == 100
    assert clip.sample_rate == RATE
    assert clip.encoding == "PCM_24"


def test_extract_region_clamps_to_clip_end() -> None:
    audio = FakeAudio(np.zeros(150))
    ExtractRegion(audio).execute([Path("in.wav")], 1.0, 5.0, [Path("o.wav")])
    assert audio.written[0][1].samples.shape == (50, 1)


@pytest.mark.parametrize(("start", "end"), [(1.0, 1.0), (2.0, 1.0), (5.0, 6.0)])
def test_extract_region_rejects_empty_spans(start: float, end: float) -> None:
    audio = FakeAudio(np.zeros(150))
    with pytest.raises(AudioWorkflowError):
        ExtractRegion(audio).execute([Path("in.wav")], start, end, [Path("o.wav")])
    assert audio.written == []


def test_extract_region_requires_matching_lengths() -> None:
    with pytest.raises(AudioWorkflowError):
        ExtractRegion(FakeAudio(np.zeros(150))).execute(
            [Path("a.wav"), Path("b.wav")], 0.0, 1.0, [Path("o.wav")]
        )


def test_extract_region_writes_real_wav(tmp_path: Path) -> None:
    source = tmp_path / "in.wav"
    data = np.stack([np.linspace(-0.5, 0.5, 1000), np.linspace(0.5, -0.5, 1000)], axis=1)
    sf.write(str(source), data, 1000, subtype="PCM_16")
    target = tmp_path / "regions" / "out.wav"
    files = SoundfileAudioFiles()
    ExtractRegion(files).execute([source], 0.25, 0.75, [target])
    info = files.info(target)
    assert (info.sample_rate, info.frames, info.encoding) == (1000, 500, "PCM_16")
    clip = files.read_clip(target)
    assert clip.samples.shape == (500, 2)
    np.testing.assert_allclose(clip.samples, data[250:750], atol=1e-3)


def test_render_preview_clips_samples_and_reshapes_to_mono() -> None:
    clipped_samples = np.array([-2.0, -1.0, 0.0, 1.0, 2.0], dtype=np.float32)
    audio = FakeAudio(clipped_samples)
    out = Path("preview.wav")
    RenderPreview(audio).execute(Path("in.wav"), out)
    path, clip = audio.written[0]
    assert path == out
    assert clip.samples.shape == (5, 1)
    assert clip.sample_rate == RATE
    assert clip.encoding == "PCM_16"
    np.testing.assert_array_equal(
        clip.samples[:, 0], np.array([-1.0, -1.0, 0.0, 1.0, 1.0], dtype=np.float32)
    )


def test_render_preview_creates_parent_directory() -> None:
    audio = FakeAudio(np.linspace(0, 1, 100, dtype=np.float32))
    out = Path("deep") / "nested" / "preview.wav"
    RenderPreview(audio).execute(Path("in.wav"), out)
    assert len(audio.written) == 1
    assert audio.written[0][0] == out


def test_render_preview_raises_for_empty_audio() -> None:
    audio = FakeAudio(np.array([], dtype=np.float32))
    with pytest.raises(AudioWorkflowError, match="cannot render preview from empty audio"):
        RenderPreview(audio).execute(Path("in.wav"), Path("out.wav"))


def test_render_preview_respects_sample_rate() -> None:
    samples = np.ones(1000, dtype=np.float32)
    audio = FakeAudio(samples)
    out = Path("preview.wav")
    result = RenderPreview(audio).execute(Path("in.wav"), out, sample_rate=8000)
    assert result == out
    path, clip = audio.written[0]
    assert clip.sample_rate == RATE


def test_render_preview_real_round_trip(tmp_path: Path) -> None:
    source = tmp_path / "in.wav"
    t = np.linspace(0, 1, int(44100 * 1), endpoint=False)
    sine = np.sin(2 * np.pi * 440 * t).astype(np.float32)
    stereo = np.stack([sine, sine], axis=1)
    sf.write(str(source), stereo, 44100, subtype="PCM_16")
    target = tmp_path / "cache" / "preview.wav"
    files = SoundfileAudioFiles()
    result = RenderPreview(files).execute(source, target, sample_rate=22050)
    assert result == target
    assert target.exists()
    info = files.info(target)
    assert info.sample_rate == 22050
    assert info.frames == 22050
    assert info.encoding == "PCM_16"
    clip = files.read_clip(target)
    assert clip.samples.shape == (22050, 1)
    assert clip.sample_rate == 22050
    assert clip.encoding == "PCM_16"
    assert np.abs(clip.samples).max() <= 1.0


def test_compute_waveform_fills_loudness() -> None:
    audio = FakeAudio(np.full(RATE * 2, 0.5, dtype=np.float32))
    waveform = ComputeWaveform(audio).execute(Path("a.wav"), peaks_per_second=10)
    assert waveform.loudness is not None
    assert waveform.loudness.peak_db == pytest.approx(-6.02, abs=0.01)
    assert waveform.loudness.rms_db == pytest.approx(-6.02, abs=0.01)


def test_waveform_loudness_defaults_to_none() -> None:
    from infamous_audio.application.waveform import Waveform

    assert Waveform(1.0, RATE, 10, np.zeros((0, 2))).loudness is None
