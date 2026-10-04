"""A tempo track that makes a DAW grid follow the performance."""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

from infamous_audio.domain.beats import smooth_beats
from infamous_audio.domain.midi import (
    DRUM_CHANNEL,
    PULSES_PER_QUARTER,
    Note,
    Song,
    TempoChange,
    Track,
)

CLICK_PITCH = 37  # side stick
CLICK_VELOCITY = 100
CLICK_TICKS = 60


@dataclass(frozen=True)
class TempoMap:
    song: Song
    first_beat: float
    pickup_quarters: int

    @property
    def tempos(self) -> list[float]:
        """Tempo of each change after the pickup."""
        return [change.bpm for change in self.song.tempo_changes[1:]]


def build_tempo_map(
    beat_times: np.ndarray, pickup_quarters: int = 1, beats_per_change: int = 4
) -> TempoMap:
    """One tempo change per group of beats, plus a click on every detected beat.

    Quarter 0 is the start of the audio; the first detected beat lands on `pickup_quarters`.
    Each tempo is derived from the time still to be covered, so rounding never accumulates.
    """
    smooth = smooth_beats(beat_times)
    group_starts = list(range(0, len(smooth), beats_per_change))
    if group_starts[-1] != len(smooth) - 1:
        group_starts.append(len(smooth) - 1)
    segments = [(0, pickup_quarters, smooth[0])]
    segments += [
        (pickup_quarters + start, end - start, smooth[end])
        for start, end in zip(group_starts[:-1], group_starts[1:], strict=True)
    ]

    changes = []
    elapsed = 0.0
    for first_quarter, quarters, end_time in segments:
        microseconds = int(round((end_time - elapsed) / quarters * 1e6))
        elapsed += quarters * microseconds / 1e6
        changes.append(TempoChange(first_quarter * PULSES_PER_QUARTER, microseconds))

    clicks = tuple(
        Note(tick, tick + CLICK_TICKS, CLICK_PITCH, CLICK_VELOCITY)
        for tick in ((pickup_quarters + beat) * PULSES_PER_QUARTER for beat in range(len(smooth)))
    )
    song = Song(
        "Tempo map", tuple(changes), (Track("Click (detected beats)", DRUM_CHANNEL, clicks),)
    )
    return TempoMap(song, float(smooth[0]), pickup_quarters)
