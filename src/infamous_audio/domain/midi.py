"""A MIDI song as plain data. How it becomes bytes is an infrastructure concern."""

from __future__ import annotations

from dataclasses import dataclass

PULSES_PER_QUARTER = 480
DRUM_CHANNEL = 9


@dataclass(frozen=True)
class Note:
    start_tick: int
    end_tick: int
    pitch: int
    velocity: int


@dataclass(frozen=True)
class TempoChange:
    tick: int
    microseconds_per_quarter: int

    @property
    def bpm(self) -> float:
        return 6e7 / self.microseconds_per_quarter


@dataclass(frozen=True)
class Track:
    name: str
    channel: int
    notes: tuple[Note, ...]
    program: int | None = None


@dataclass(frozen=True)
class Song:
    tempo_track_name: str
    tempo_changes: tuple[TempoChange, ...]
    tracks: tuple[Track, ...]
    pulses_per_quarter: int = PULSES_PER_QUARTER


def constant_tempo(bpm: float) -> TempoChange:
    return TempoChange(0, int(round(6e7 / bpm)))


def seconds_to_tick(
    seconds: float, bpm: float, pulses_per_quarter: int = PULSES_PER_QUARTER
) -> int:
    return int(round(seconds / (60.0 / bpm) * pulses_per_quarter))
