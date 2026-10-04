"""Beats of a performance and what they say about its tempo."""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
from scipy.interpolate import UnivariateSpline

SUSPECT_INTERVAL_TOLERANCE = 0.12
TRACKER_JITTER_SECONDS = 0.012


@dataclass(frozen=True)
class DetectedBeats:
    """Beat times of one take, as found by a beat tracker."""

    files: tuple[str, ...]
    sample_rate: int
    duration: float
    times: np.ndarray

    @property
    def median_bpm(self) -> float:
        return median_bpm(self.times)


@dataclass(frozen=True)
class SuspectInterval:
    beat_index: int
    time: float
    bpm: float


@dataclass(frozen=True)
class GridFit:
    """How well a set of beats sits on a constant-tempo grid."""

    lowest_window_bpm: float
    highest_window_bpm: float
    median_offset_ms: float
    spread_ms: float
    first_beat: float


def median_bpm(times: np.ndarray) -> float:
    return float(60 / np.median(np.diff(times)))


def smooth_beats(times: np.ndarray, jitter: float = TRACKER_JITTER_SECONDS) -> np.ndarray:
    """A smooth curve through the beats: keeps slow tempo drift, drops per-beat tracker jitter."""
    index = np.arange(len(times))
    result: np.ndarray = UnivariateSpline(index, times, k=3, s=len(times) * jitter**2)(index)
    return result


def window_tempos(times: np.ndarray, beats_per_window: int = 16) -> list[tuple[float, float]]:
    """Average tempo of consecutive windows, as (window start time, bpm)."""
    intervals = np.diff(times)
    starts = range(0, len(intervals) - beats_per_window + 1, beats_per_window)
    return [
        (float(times[i]), float(60 / intervals[i : i + beats_per_window].mean())) for i in starts
    ]


def suspect_intervals(times: np.ndarray) -> list[SuspectInterval]:
    """Beat intervals far from the median: tracker slips, fills or real tempo jumps."""
    intervals = np.diff(times)
    median = np.median(intervals)
    off = np.where(np.abs(intervals - median) > SUSPECT_INTERVAL_TOLERANCE * median)[0]
    return [SuspectInterval(int(i), float(times[i]), float(60 / intervals[i])) for i in off]


def max_drift_ms(times: np.ndarray) -> float:
    """Largest distance between a beat and a rigid grid at the median tempo."""
    period = np.median(np.diff(times))
    grid = times[0] + period * np.arange(len(times))
    return float(np.abs(times - grid).max() * 1e3)


def grid_offsets_ms(times: np.ndarray, bpm: float) -> np.ndarray:
    """Signed distance of each beat to a grid anchored on the first beat."""
    period = 60.0 / bpm
    result: np.ndarray = ((times - times[0] + period / 2) % period - period / 2) * 1e3
    return result


def fit_to_grid(times: np.ndarray, bpm: float) -> GridFit:
    tempos = [tempo for _, tempo in window_tempos(times)]
    offsets = grid_offsets_ms(times, bpm)
    median_offset = float(np.median(offsets))
    return GridFit(
        lowest_window_bpm=min(tempos),
        highest_window_bpm=max(tempos),
        median_offset_ms=median_offset,
        spread_ms=float(np.percentile(np.abs(offsets - median_offset), 95)),
        first_beat=float(times[0]),
    )
