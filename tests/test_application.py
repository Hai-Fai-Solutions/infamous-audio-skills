"""Use-case tests using in-memory stub adapters — no audio files, no librosa."""

from __future__ import annotations

from pathlib import Path

import numpy as np
import pytest

from infamous_audio.application.ports import TrackedBeats
from infamous_audio.application.tempo import AnalyzeTake, CompareSpeed, ExportTempoMap, VerifyGrid
from infamous_audio.application.transcription import TranscribeBass, TranscribeDrums
from infamous_audio.domain.bass import PitchTrack
from infamous_audio.domain.beats import DetectedBeats
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.signal import AudioClip, AudioInfo, MonoSignal
from infamous_audio.domain.spectrum import Spectrogram

RATE = 44100
DURATION = 10  # seconds
N_BEATS = 20  # ~120 BPM


def _steady(bpm: float = 120.0, n: int = N_BEATS) -> np.ndarray:
    return 0.5 + np.arange(n) * 60.0 / bpm


def _mono(rate: int = RATE) -> MonoSignal:
    return MonoSignal(np.zeros(rate * DURATION), rate)


# ---------------------------------------------------------------------------
# Stubs
# ---------------------------------------------------------------------------


class _Audio:
    def __init__(self) -> None:
        self.written: dict[Path, AudioClip] = {}

    def info(self, path: Path) -> AudioInfo:
        return AudioInfo(RATE, RATE * DURATION, "PCM_16")

    def read_mono(self, path: Path, sample_rate: int | None = None) -> MonoSignal:
        return _mono(sample_rate or RATE)

    def read_clip(self, path: Path) -> AudioClip:
        return AudioClip(np.zeros((RATE * DURATION, 1)), RATE, "PCM_16")

    def write_clip(self, path: Path, clip: AudioClip) -> None:
        self.written[path] = clip


class _Tracker:
    def track(self, signal: MonoSignal, bpm_hint: float | None, tightness: float) -> TrackedBeats:
        return TrackedBeats(_steady(), 120.0)


class _Analyzer:
    def spectrogram(self, signal: MonoSignal, fft_size: int, hop: int) -> Spectrogram:
        n_frames = max(20, len(signal.samples) // hop)
        n_bins = fft_size // 2 + 1
        rng = np.random.default_rng(42)
        mag = rng.random((n_bins, n_frames)) * 0.005
        # inject loud hits every 8 frames so detect_hits always finds them
        for f in range(4, n_frames, 8):
            mag[:, f] = 10.0
        freqs = np.linspace(0, signal.sample_rate / 2, n_bins)
        return Spectrogram(mag, freqs, signal.sample_rate, hop)

    def loudness(self, signal: MonoSignal, frame_length: int, hop: int) -> np.ndarray:
        return np.full(max(1, len(signal.samples) // hop), 0.5)

    def onset_profile(
        self, samples: np.ndarray, assumed_sample_rate: int, frames_per_second: int
    ) -> np.ndarray:
        return np.ones(100)


class _Repo:
    def __init__(self, preload: dict[Path, DetectedBeats] | None = None) -> None:
        self._store: dict[Path, DetectedBeats] = dict(preload or {})

    def save(self, beats: DetectedBeats, path: Path) -> None:
        self._store[path] = beats

    def load(self, path: Path) -> DetectedBeats:
        return self._store[path]

    def has(self, path: Path) -> bool:
        return path in self._store


class _Midi:
    def __init__(self) -> None:
        self.written: set[Path] = set()

    def write(self, song: object, path: Path) -> None:
        self.written.add(path)


class _Stretcher:
    def stretch(
        self, clip: AudioClip, time_map: object, linked_stereo: bool, pitch: object = None
    ) -> AudioClip:
        return clip


class _Pitch:
    def track(
        self, signal: MonoSignal, lowest_hz: float, highest_hz: float, hop: int
    ) -> PitchTrack:
        n = max(1, len(signal.samples) // hop)
        return PitchTrack(np.full(n, 110.0), np.ones(n, dtype=bool), signal.sample_rate, hop)


class _Attacks:
    def attacks(
        self, signal: MonoSignal, hop: int, sensitivity: float, min_gap_seconds: float
    ) -> np.ndarray:
        return np.array([0])


class _GmMapper:
    @property
    def name(self) -> str:
        return "gm"

    def note(self, piece: object) -> int:
        return int(piece)  # type: ignore[call-overload]


# ---------------------------------------------------------------------------
# AnalyzeTake
# ---------------------------------------------------------------------------


def test_analyze_take_saves_beats(tmp_path: Path) -> None:
    repo = _Repo()
    beats_path = tmp_path / "beats.json"
    result = AnalyzeTake(_Audio(), _Analyzer(), _Tracker(), repo).execute(
        [Path("bass.wav"), Path("drums.wav")], beats_path, None
    )
    assert repo.has(beats_path)
    assert len(result.tracks) == 2
    assert result.tempo_estimate == pytest.approx(120.0)


def test_analyze_take_with_bpm_hint(tmp_path: Path) -> None:
    repo = _Repo()
    result = AnalyzeTake(_Audio(), _Analyzer(), _Tracker(), repo).execute(
        [Path("bass.wav")], tmp_path / "beats.json", bpm_hint=120.0
    )
    assert result.beats.median_bpm == pytest.approx(120.0, rel=0.05)


# ---------------------------------------------------------------------------
# CompareSpeed
# ---------------------------------------------------------------------------


def test_compare_speed_returns_one_match_per_candidate() -> None:
    matches = CompareSpeed(_Audio(), _Analyzer()).execute(Path("mix.mp3"), [Path("bass.wav")])
    assert len(matches) >= 2


def test_compare_speed_first_match_is_true_speed() -> None:
    matches = CompareSpeed(_Audio(), _Analyzer()).execute(Path("mix.mp3"), [Path("bass.wav")])
    assert matches[0].label == "true speed"


# ---------------------------------------------------------------------------
# VerifyGrid
# ---------------------------------------------------------------------------


def test_verify_grid_steady_beats_have_small_spread() -> None:
    fit = VerifyGrid(_Audio(), _Tracker()).execute([Path("bass.wav")], 120.0)
    assert fit.spread_ms < 50


# ---------------------------------------------------------------------------
# ExportTempoMap
# ---------------------------------------------------------------------------


def test_export_tempo_map_writes_midi(tmp_path: Path) -> None:
    beats = DetectedBeats(("bass.wav",), RATE, DURATION, _steady())
    repo = _Repo({Path("beats.json"): beats})
    midi = _Midi()
    out = tmp_path / "tempo.mid"
    result = ExportTempoMap(repo, midi).execute(Path("beats.json"), out, 1, 4)
    assert out in midi.written
    assert len(result.tempos) > 0


# ---------------------------------------------------------------------------
# TranscribeDrums
# ---------------------------------------------------------------------------


def test_transcribe_drums_writes_midi(tmp_path: Path) -> None:
    midi = _Midi()
    out = tmp_path / "drums.mid"
    TranscribeDrums(_Audio(), _Analyzer(), midi).execute(
        [Path("drums.wav")], 120.0, 0.5, out, False, _GmMapper()
    )
    assert out in midi.written


def test_transcribe_drums_quantized(tmp_path: Path) -> None:
    midi = _Midi()
    out = tmp_path / "drums.mid"
    TranscribeDrums(_Audio(), _Analyzer(), midi).execute(
        [Path("drums.wav")], 120.0, 0.5, out, quantize=True, mapper=_GmMapper()
    )
    assert out in midi.written


# ---------------------------------------------------------------------------
# TranscribeBass
# ---------------------------------------------------------------------------


def test_transcribe_bass_writes_midi(tmp_path: Path) -> None:
    midi = _Midi()
    out = tmp_path / "bass.mid"
    TranscribeBass(_Audio(), _Analyzer(), _Pitch(), _Attacks(), midi).execute(
        Path("bass.wav"), 120.0, out, None, False, 40.0, 260.0, 0.05
    )
    assert out in midi.written


def test_transcribe_bass_quantize_without_first_beat_raises(tmp_path: Path) -> None:
    midi = _Midi()
    with pytest.raises(AudioWorkflowError, match="first-beat"):
        TranscribeBass(_Audio(), _Analyzer(), _Pitch(), _Attacks(), midi).execute(
            Path("bass.wav"), 120.0, tmp_path / "bass.mid", None, True, 40.0, 260.0, 0.05
        )
