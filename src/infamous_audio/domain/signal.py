"""Value objects for audio signals and small helpers for combining them."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass

import numpy as np
import numpy.typing as npt
from scipy.signal import resample_poly

from infamous_audio.domain.errors import AudioWorkflowError


@dataclass(frozen=True)
class AudioInfo:
    sample_rate: int
    frames: int
    encoding: str

    @property
    def duration(self) -> float:
        return self.frames / self.sample_rate


@dataclass(frozen=True)
class AudioClip:
    """Samples shaped (frames, channels) together with how they are stored on disk."""

    samples: np.ndarray
    sample_rate: int
    encoding: str


@dataclass(frozen=True)
class MonoSignal:
    samples: np.ndarray
    sample_rate: int

    @property
    def duration(self) -> float:
        return len(self.samples) / self.sample_rate


def to_db(amplitude: npt.ArrayLike) -> np.ndarray:
    result: np.ndarray = 20 * np.log10(np.asarray(amplitude) + 1e-9)
    return result


def _common_sample_rate(signals: Sequence[MonoSignal]) -> int:
    rates = {signal.sample_rate for signal in signals}
    if len(rates) != 1:
        raise AudioWorkflowError(f"sample rates differ between the files: {sorted(rates)}")
    return rates.pop()


def sum_signals(signals: Sequence[MonoSignal]) -> MonoSignal:
    """Mix tracks of one take by adding them, trimmed to the shortest."""
    sample_rate = _common_sample_rate(signals)
    total = signals[0].samples
    for signal in signals[1:]:
        length = min(len(total), len(signal.samples))
        total = total[:length] + signal.samples[:length]
    return MonoSignal(total, sample_rate)


def apply_pan(samples: np.ndarray, pan: float, *, compensate_mono: bool = False) -> np.ndarray:
    """Pan a (frames, channels) buffer following W3C Web Audio 1.1 §6.3.3 StereoPannerNode.

    Mono widens to stereo with equal-power gains (times sqrt(2) when `compensate_mono` keeps
    center pan at unity gain); input with two or more channels follows the spec's balance
    curve on its first two channels and passes the rest through untouched. Arithmetic happens
    in float64 and the result is always float32.
    """
    position = float(np.clip(pan, -1.0, 1.0))
    channels = samples.shape[1]
    if position == 0.0:
        if channels == 1 and not compensate_mono:
            return (samples.astype(np.float64) * float(1 / np.sqrt(2))).astype(np.float32)
        return samples.astype(np.float32, copy=False)
    work = samples.astype(np.float64)
    if channels == 1:
        x = (position + 1.0) / 2.0
        gain_l = np.cos(x * np.pi / 2)
        gain_r = np.sin(x * np.pi / 2)
        if compensate_mono:
            gain_l *= np.sqrt(2)
            gain_r *= np.sqrt(2)
        return np.column_stack([work[:, 0] * gain_l, work[:, 0] * gain_r]).astype(np.float32)
    left, right = work[:, 0], work[:, 1]
    if position <= 0.0:
        x = position + 1.0
        out_l = left + right * np.cos(x * np.pi / 2)
        out_r = right * np.sin(x * np.pi / 2)
    else:
        x = position
        out_l = left * np.cos(x * np.pi / 2)
        out_r = right + left * np.sin(x * np.pi / 2)
    return np.column_stack([out_l, out_r, work[:, 2:]]).astype(np.float32)


def average_signals(signals: Sequence[MonoSignal]) -> MonoSignal:
    """Fold the channels of one instrument into a single signal."""
    sample_rate = _common_sample_rate(signals)
    length = min(len(signal.samples) for signal in signals)
    return MonoSignal(np.mean([signal.samples[:length] for signal in signals], axis=0), sample_rate)


def true_peak(samples: np.ndarray) -> float:
    """Inter-sample peak: max |x| over a 4x oversampled copy (all channels). 0.0 when empty."""
    if samples.size == 0:
        return 0.0
    up = resample_poly(samples.astype(np.float32), 4, 1, axis=0, padtype="edge")
    return float(np.max(np.abs(up)))
