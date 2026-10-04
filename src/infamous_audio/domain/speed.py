"""Recognising a take that is being played back at the wrong sample rate."""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
from scipy.signal import correlate

PROFILE_FRAMES_PER_SECOND = 100
SAME_TAKE_CORRELATION = 0.5


@dataclass(frozen=True)
class SpeedCandidate:
    label: str
    assumed_sample_rate: int


@dataclass(frozen=True)
class SpeedMatch:
    label: str
    speed_factor: float
    correlation: float
    offset_seconds: float

    @property
    def is_same_take(self) -> bool:
        return self.correlation > SAME_TAKE_CORRELATION


def speed_candidates(sample_rate: int) -> list[SpeedCandidate]:
    """True speed plus the usual ways a project plays files at the wrong rate."""
    candidates = [SpeedCandidate("true speed", sample_rate)]
    for rate, label in ((44100, "44.1 kHz"), (48000, "48 kHz"), (96000, "96 kHz")):
        if rate != sample_rate:
            candidates.append(SpeedCandidate(f"tracks played as {label}", rate))
    return candidates


def match_onset_profiles(reference: np.ndarray, candidate: np.ndarray) -> tuple[float, float]:
    """Best normalised cross-correlation of two onset profiles and the offset where it occurs."""
    ref = (reference - reference.mean()) / reference.std()
    cand = (candidate - candidate.mean()) / candidate.std()
    correlation = correlate(ref, cand, mode="full") / min(len(ref), len(cand))
    best = correlation.argmax()
    offset = (best - (len(cand) - 1)) / PROFILE_FRAMES_PER_SECOND
    return float(correlation[best]), float(offset)
