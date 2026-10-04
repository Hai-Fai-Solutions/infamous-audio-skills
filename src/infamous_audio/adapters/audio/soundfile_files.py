"""Reading and writing audio files with soundfile; resampling via scipy (no librosa dependency)."""

from __future__ import annotations

from fractions import Fraction
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

from infamous_audio.domain.signal import AudioClip, AudioInfo, MonoSignal


class SoundfileAudioFiles:
    def info(self, path: Path) -> AudioInfo:
        info = sf.info(str(path))
        return AudioInfo(info.samplerate, info.frames, info.subtype)

    def read_mono(self, path: Path, sample_rate: int | None = None) -> MonoSignal:
        """All channels folded to one, optionally resampled with a polyphase filter."""
        data, native_rate = sf.read(str(path), always_2d=True, dtype="float32")
        samples: np.ndarray = data.mean(axis=1) if data.shape[1] > 1 else data[:, 0]
        if sample_rate is not None and sample_rate != native_rate:
            frac = Fraction(sample_rate, native_rate).limit_denominator(1000)
            resampled: np.ndarray = np.asarray(
                resample_poly(samples, frac.numerator, frac.denominator), dtype=np.float32
            )
            return MonoSignal(resampled, sample_rate)
        return MonoSignal(samples, int(native_rate))

    def read_clip(self, path: Path) -> AudioClip:
        samples, sample_rate = sf.read(str(path), always_2d=True)
        return AudioClip(samples, sample_rate, sf.info(str(path)).subtype)

    def write_clip(self, path: Path, clip: AudioClip) -> None:
        sf.write(str(path), clip.samples, clip.sample_rate, subtype=clip.encoding)
