"""Region markers: bar and beat positions inside an exported region, as sample offsets."""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import Literal

import numpy as np

from infamous_audio.domain.regions import (
    BEATS_PER_BAR,
    bar_beat_label,
    beat_position_seconds,
    seconds_to_sample,
)

_EPS = 1e-9


@dataclass(frozen=True)
class Marker:
    offset: int
    label: str
    kind: Literal["start", "end", "bar", "beat"]


def region_markers(
    source_beat_times: np.ndarray,
    start_position: float,
    end_position: float,
    sample_rate: int,
    beats_per_bar: int = BEATS_PER_BAR,
) -> list[Marker]:
    """Start, end, and every whole beat strictly between, as offsets from the cut start.

    ValueError if start >= end or either position is outside the beat grid.
    """
    if start_position >= end_position:
        raise ValueError(f"start {start_position} must be before end {end_position}")
    start_sample = seconds_to_sample(
        beat_position_seconds(source_beat_times, start_position), sample_rate
    )
    end_sample = seconds_to_sample(
        beat_position_seconds(source_beat_times, end_position), sample_rate
    )

    markers = [
        Marker(0, f"start {bar_beat_label(start_position, beats_per_bar)}", "start"),
        Marker(
            end_sample - start_sample, f"end {bar_beat_label(end_position, beats_per_bar)}", "end"
        ),
    ]
    taken = {m.offset for m in markers}

    first = math.floor(start_position + _EPS) + 1
    last = math.ceil(end_position - _EPS) - 1
    for k in range(first, last + 1):
        offset = (
            seconds_to_sample(beat_position_seconds(source_beat_times, float(k)), sample_rate)
            - start_sample
        )
        if offset in taken:
            continue
        taken.add(offset)
        if k % beats_per_bar == 0:
            markers.append(Marker(offset, f"Bar {k // beats_per_bar + 1}", "bar"))
        else:
            markers.append(Marker(offset, bar_beat_label(float(k), beats_per_bar), "beat"))

    return sorted(markers, key=lambda m: m.offset)
