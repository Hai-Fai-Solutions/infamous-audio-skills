"""Use cases behind the waveform view: peaks, onsets, cutting regions, and rendering previews."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from infamous_audio.application.ports import AudioFiles, OnsetDetector
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.loudness import LoudnessStats, measure_loudness
from infamous_audio.domain.signal import AudioClip
from infamous_audio.domain.waveform import compute_peaks


@dataclass(frozen=True)
class Waveform:
    duration: float
    sample_rate: int
    peaks_per_second: int
    peaks: np.ndarray
    loudness: LoudnessStats | None = None


class ComputeWaveform:
    def __init__(self, audio: AudioFiles):
        self._audio = audio

    def execute(self, path: Path, peaks_per_second: int = 100) -> Waveform:
        signal = self._audio.read_mono(path)
        peaks = compute_peaks(signal.samples, signal.sample_rate, peaks_per_second)
        loudness = measure_loudness(signal.samples, signal.sample_rate)
        return Waveform(signal.duration, signal.sample_rate, peaks_per_second, peaks, loudness)


class DetectOnsets:
    def __init__(self, audio: AudioFiles, detector: OnsetDetector):
        self._audio, self._detector = audio, detector

    def execute(self, path: Path, sensitivity: float = 0.07, hop: int = 512) -> np.ndarray:
        signal = self._audio.read_mono(path)
        times: np.ndarray = np.asarray(
            self._detector.onsets(signal, hop, sensitivity), dtype=np.float64
        )
        return times


class ExtractRegion:
    def __init__(self, audio: AudioFiles):
        self._audio = audio

    def execute(
        self,
        sources: Sequence[Path],
        start_seconds: float,
        end_seconds: float,
        targets: Sequence[Path],
    ) -> list[Path]:
        if len(sources) != len(targets):
            raise AudioWorkflowError("each source needs exactly one target file")
        if end_seconds <= start_seconds:
            raise AudioWorkflowError("the region must end after it starts")
        for source, target in zip(sources, targets, strict=True):
            clip = self._audio.read_clip(source)
            first = max(0, round(start_seconds * clip.sample_rate))
            last = min(len(clip.samples), round(end_seconds * clip.sample_rate))
            if last <= first:
                raise AudioWorkflowError(f"{source.name} has no audio between those times")
            part = AudioClip(clip.samples[first:last], clip.sample_rate, clip.encoding)
            target.parent.mkdir(parents=True, exist_ok=True)
            self._audio.write_clip(target, part)
        return list(targets)


class RenderPreview:
    def __init__(self, audio: AudioFiles) -> None:
        self._audio = audio

    def execute(self, source: Path, target: Path, sample_rate: int = 22050) -> Path:
        signal = self._audio.read_mono(source, sample_rate)
        if len(signal.samples) == 0:
            raise AudioWorkflowError("cannot render preview from empty audio")
        clipped: np.ndarray = np.clip(signal.samples, -1.0, 1.0)
        mono_clip = clipped.reshape(-1, 1)
        clip = AudioClip(mono_clip, signal.sample_rate, "PCM_16")
        target.parent.mkdir(parents=True, exist_ok=True)
        self._audio.write_clip(target, clip)
        return target
