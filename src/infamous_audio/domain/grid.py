"""The constant-tempo grid that transcribed notes are measured against."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass

import numpy as np

from infamous_audio.domain.midi import PULSES_PER_QUARTER

TICKS_PER_SIXTEENTH = PULSES_PER_QUARTER // 4


@dataclass(frozen=True)
class BeatGrid:
    """A tempo plus the time of one beat. That beat is written as bar 1, beat 2."""

    bpm: float
    anchor: float

    @property
    def beat(self) -> float:
        return 60.0 / self.bpm

    @property
    def eighth(self) -> float:
        return self.beat / 2

    @property
    def sixteenth(self) -> float:
        return self.beat / 4

    @property
    def audio_shift_ms(self) -> float:
        """How much later the audio must start for its beats to land on the written grid."""
        return (self.beat - self.anchor) * 1e3

    def nearest_sixteenth(self, time: float) -> int:
        return int(round((time - self.anchor) / self.sixteenth))

    def sixteenth_tick(self, index: int) -> int:
        return PULSES_PER_QUARTER + index * TICKS_PER_SIXTEENTH

    def distance_to_sixteenth_ms(self, time: float) -> float:
        return (time - self.anchor - self.nearest_sixteenth(time) * self.sixteenth) * 1e3


def refine_anchor(hit_times: np.ndarray, bpm: float, rough_beat: float) -> float:
    """Move a roughly known beat time onto the eighth-note pulse that the hits actually follow."""
    eighth = 60.0 / bpm / 2
    phase = np.angle(np.mean(np.exp(2j * np.pi * hit_times / eighth))) / (2 * np.pi)
    pulse = phase * eighth % eighth
    return float(pulse + eighth * round((rough_beat - pulse) / eighth))


@dataclass(frozen=True)
class QuantizeReport:
    notes: int
    median_move_ms: float
    move_within_ms_for_90_percent: float
    audio_shift_ms: float


def quantize_report(
    grid: BeatGrid, start_times: Sequence[float], note_count: int
) -> QuantizeReport:
    moves = np.abs(np.array([grid.distance_to_sixteenth_ms(time) for time in start_times]))
    return QuantizeReport(
        notes=note_count,
        median_move_ms=float(np.median(moves)),
        move_within_ms_for_90_percent=float(np.percentile(moves, 90)),
        audio_shift_ms=grid.audio_shift_ms,
    )
