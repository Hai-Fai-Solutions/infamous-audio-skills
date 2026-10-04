"""A magnitude spectrogram and the two measurements the transcribers take from it."""

from __future__ import annotations

from dataclasses import dataclass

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
        return self.magnitude.shape[1]

    def frames(self, seconds: float) -> int:
        return int(seconds * self.frames_per_second)

    def _band(self, low_hz: float, high_hz: float) -> np.ndarray:
        return self.magnitude[(self.frequencies >= low_hz) & (self.frequencies < high_hz)]

    def band_level_db(self, low_hz: float, high_hz: float) -> np.ndarray:
        """Energy in a frequency band, per frame, in dB."""
        return 10 * np.log10((self._band(low_hz, high_hz) ** 2).sum(axis=0) + 1e-10)

    def flux(self, low_hz: float, high_hz: float) -> np.ndarray:
        """How much a band gets louder from one frame to the next; peaks mark onsets."""
        rise = np.diff(np.log1p(100 * self._band(low_hz, high_hz)), axis=1)
        rise[rise < 0] = 0
        return np.concatenate([[0], rise.mean(axis=0)])


def running_mean(values: np.ndarray):
    """Returns mean(start, stop) over frame ranges that may run past either end."""
    cumulative = np.concatenate([[0], np.cumsum(values)])
    size = len(values)

    def mean(start, stop):
        start, stop = np.clip(start, 0, size), np.clip(stop, 0, size)
        return (cumulative[stop] - cumulative[start]) / np.maximum(1, stop - start)

    return mean
