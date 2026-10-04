"""Value objects for audio signals and small helpers for combining them."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass

import numpy as np
import numpy.typing as npt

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


def average_signals(signals: Sequence[MonoSignal]) -> MonoSignal:
    """Fold the channels of one instrument into a single signal."""
    sample_rate = _common_sample_rate(signals)
    length = min(len(signal.samples) for signal in signals)
    return MonoSignal(np.mean([signal.samples[:length] for signal in signals], axis=0), sample_rate)
