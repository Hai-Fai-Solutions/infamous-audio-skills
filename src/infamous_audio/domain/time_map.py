"""Mapping a drifting performance onto a constant tempo."""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

from infamous_audio.domain.beats import smooth_beats


@dataclass(frozen=True)
class TimeMap:
    """Anchor points (source frame, target frame) that a time stretcher follows."""

    anchors: tuple[tuple[int, int], ...]
    target_duration: float
    slowest_ratio: float
    fastest_ratio: float
    first_beat: float


def identity_time_map(sample_rate: int, frames: int) -> TimeMap:
    """A map that leaves timing alone, for warps that only change pitch."""
    return TimeMap(((0, 0), (frames, frames)), frames / sample_rate, 1.0, 1.0, 0.0)


def build_time_map(
    beat_times: np.ndarray,
    target_bpm: float,
    sample_rate: int,
    frames: int,
    beats_per_anchor: int = 4,
) -> TimeMap:
    """Anchor every few beats of the smoothed beat curve to a rigid grid.

    Using the smoothed curve removes drift but leaves the feel inside the bar alone; anchoring
    raw beats would bake the tracker's jitter into the audio.
    """
    smooth = smooth_beats(beat_times)
    anchor_beats = np.arange(0, len(smooth), beats_per_anchor)
    if anchor_beats[-1] != len(smooth) - 1:
        anchor_beats = np.append(anchor_beats, len(smooth) - 1)
    source = smooth[anchor_beats]
    target = source[0] + anchor_beats * 60.0 / target_bpm
    ratios = np.diff(target) / np.diff(source)
    target_end = target[-1] + (frames / sample_rate - source[-1]) * ratios[-1]
    anchors = tuple(
        (round(s * sample_rate), round(t * sample_rate))
        for s, t in zip(source, target, strict=True)
    )
    return TimeMap(
        anchors, float(target_end), float(ratios.min()), float(ratios.max()), float(source[0])
    )
