"""Signal analysis backed by librosa: beats, spectra, loudness, pitch and note attacks."""

from __future__ import annotations

import warnings
from pathlib import Path

import librosa
import numpy as np

from infamous_audio.application.ports import TrackedBeats
from infamous_audio.domain.bass import PitchTrack
from infamous_audio.domain.signal import MonoSignal
from infamous_audio.domain.spectrum import Spectrogram

BEAT_HOP = 256
PITCH_FRAME_LENGTH = 2048
BASS_ATTACK_BAND_HZ = (30, 400)

# librosa warns about benign things (short FFT tails, audioread fallbacks) that bury the report.
warnings.filterwarnings("ignore", module="librosa")
warnings.filterwarnings("ignore", category=FutureWarning)
warnings.filterwarnings("ignore", category=RuntimeWarning)


def load_mono(path: Path, sample_rate: int | None) -> MonoSignal:
    samples, rate = librosa.load(str(path), sr=sample_rate, mono=True)
    return MonoSignal(samples, int(rate))


class LibrosaBeatTracker:
    def track(self, signal: MonoSignal, bpm_hint: float | None, tightness: float) -> TrackedBeats:
        envelope = librosa.onset.onset_strength(
            y=signal.samples, sr=signal.sample_rate, hop_length=BEAT_HOP, aggregate=np.median
        )
        estimate = float(
            librosa.feature.tempo(
                onset_envelope=envelope, sr=signal.sample_rate, hop_length=BEAT_HOP
            )[0]
        )
        _, frames = librosa.beat.beat_track(
            onset_envelope=envelope,
            sr=signal.sample_rate,
            hop_length=BEAT_HOP,
            start_bpm=bpm_hint or estimate,
            tightness=tightness,
        )
        times = librosa.frames_to_time(frames, sr=signal.sample_rate, hop_length=BEAT_HOP)
        return TrackedBeats(times, estimate)


class LibrosaSignalAnalyzer:
    def spectrogram(self, signal: MonoSignal, fft_size: int, hop: int) -> Spectrogram:
        magnitude = np.abs(librosa.stft(signal.samples, n_fft=fft_size, hop_length=hop))
        frequencies = librosa.fft_frequencies(sr=signal.sample_rate, n_fft=fft_size)
        return Spectrogram(magnitude, frequencies, signal.sample_rate, hop)

    def loudness(self, signal: MonoSignal, frame_length: int, hop: int) -> np.ndarray:
        result: np.ndarray = librosa.feature.rms(
            y=signal.samples, frame_length=frame_length, hop_length=hop
        )[0]
        return result

    def onset_profile(
        self, samples: np.ndarray, assumed_sample_rate: int, frames_per_second: int
    ) -> np.ndarray:
        hop = int(round(assumed_sample_rate / frames_per_second))
        return librosa.onset.onset_strength(y=samples, sr=assumed_sample_rate, hop_length=hop)


class LibrosaPitchTracker:
    def track(
        self, signal: MonoSignal, lowest_hz: float, highest_hz: float, hop: int
    ) -> PitchTrack:
        frequency, voiced, _ = librosa.pyin(
            signal.samples,
            fmin=lowest_hz,
            fmax=highest_hz,
            sr=signal.sample_rate,
            frame_length=PITCH_FRAME_LENGTH,
            hop_length=hop,
        )
        return PitchTrack(frequency, voiced, signal.sample_rate, hop)


class LibrosaAttackDetector:
    """Finds re-attacks from spectral change in the bass's own range.

    A distorted or compressed bass barely changes level between strokes, so loudness is no use.
    """

    def attacks(
        self, signal: MonoSignal, hop: int, sensitivity: float, min_gap_seconds: float
    ) -> np.ndarray:
        low, high = BASS_ATTACK_BAND_HZ
        envelope = librosa.onset.onset_strength(
            y=signal.samples, sr=signal.sample_rate, hop_length=hop, fmin=low, fmax=high, n_mels=40
        )
        return librosa.onset.onset_detect(
            onset_envelope=envelope,
            sr=signal.sample_rate,
            hop_length=hop,
            backtrack=True,
            units="frames",
            delta=sensitivity,
            wait=int(min_gap_seconds / (hop / signal.sample_rate)),
        )


class LibrosaOnsetDetector:
    def onsets(self, signal: MonoSignal, hop: int, sensitivity: float) -> np.ndarray:
        envelope = librosa.onset.onset_strength(
            y=signal.samples, sr=signal.sample_rate, hop_length=hop
        )
        times: np.ndarray = librosa.onset.onset_detect(
            onset_envelope=envelope,
            sr=signal.sample_rate,
            hop_length=hop,
            backtrack=False,
            units="time",
            delta=sensitivity,
        )
        return np.asarray(times, dtype=np.float64)
