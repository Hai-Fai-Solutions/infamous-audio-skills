"""A magnitude spectrogram and the two measurements the transcribers take from it."""

from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass
from typing import Any

import numpy as np


@dataclass(frozen=True)
class Spectrogram:
    magnitude: np.ndarray  # (frequency bins, frames)
    frequencies: np.ndarray
    sample_rate: int
    hop: int

    @property
    def frames_per_second(self) -> float:
        return self.sample_rate / self.hop

    @property
    def frame_count(self) -> int:
        return int(self.magnitude.shape[1])

    def frames(self, seconds: float) -> int:
        return int(seconds * self.frames_per_second)

    def _band(self, low_hz: float, high_hz: float) -> np.ndarray:
        return self.magnitude[(self.frequencies >= low_hz) & (self.frequencies < high_hz)]

    def band_level_db(self, low_hz: float, high_hz: float) -> np.ndarray:
        """Energy in a frequency band, per frame, in dB."""
        result: np.ndarray = 10 * np.log10((self._band(low_hz, high_hz) ** 2).sum(axis=0) + 1e-10)
        return result

    def flux(self, low_hz: float, high_hz: float) -> np.ndarray:
        """How much a band gets louder from one frame to the next; peaks mark onsets."""
        rise = np.diff(np.log1p(100 * self._band(low_hz, high_hz)), axis=1)
        rise[rise < 0] = 0
        result: np.ndarray = np.concatenate([[0], rise.mean(axis=0)])
        return result


def running_mean(values: np.ndarray) -> Callable[[Any, Any], np.ndarray]:
    """Returns mean(start, stop) over frame ranges that may run past either end."""
    cumulative: np.ndarray = np.concatenate([[0], np.cumsum(values)])
    size = len(values)

    def mean(start: Any, stop: Any) -> np.ndarray:
        start, stop = np.clip(start, 0, size), np.clip(stop, 0, size)
        result: np.ndarray = (cumulative[stop] - cumulative[start]) / np.maximum(1, stop - start)
        return result

    return mean
