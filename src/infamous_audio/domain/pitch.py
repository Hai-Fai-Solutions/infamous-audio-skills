"""A pitch shift in semitones plus cents, and the file names warped outputs carry."""

from __future__ import annotations

import re
from dataclasses import dataclass
from typing import ClassVar

from infamous_audio.domain.errors import AudioWorkflowError

MAX_SEMITONES = 12
MAX_CENTS = 50

_PITCH_SUFFIX = re.compile(r"_(?P<st>[+-]\d+)st(?P<c>[+-]\d+)c$")
_BPM_SUFFIX = re.compile(r"_(?P<bpm>\d+(?:\.\d+)?)bpm$")


@dataclass(frozen=True)
class Pitch:
    semitones: int = 0
    cents: int = 0

    NONE: ClassVar[Pitch]

    def __post_init__(self) -> None:
        if abs(self.semitones) > MAX_SEMITONES:
            raise AudioWorkflowError(
                f"semitones must be within ±{MAX_SEMITONES}, got {self.semitones}"
            )
        if abs(self.cents) > MAX_CENTS:
            raise AudioWorkflowError(f"cents must be within ±{MAX_CENTS}, got {self.cents}")

    @property
    def total_semitones(self) -> float:
        return self.semitones + self.cents / 100

    @property
    def is_zero(self) -> bool:
        return self.semitones == 0 and self.cents == 0

    @property
    def label(self) -> str:
        if self.is_zero:
            return ""
        return f"{self.semitones:+d}st{self.cents:+d}c"


Pitch.NONE = Pitch()


@dataclass(frozen=True)
class WarpedName:
    """`<stem>[_<bpm>bpm][_<pitch label>]` — the name of a warped file without its extension."""

    stem: str
    bpm: float | None
    pitch: Pitch

    def format(self) -> str:
        parts = [self.stem]
        if self.bpm is not None:
            parts.append(f"{self.bpm:g}bpm")
        if not self.pitch.is_zero:
            parts.append(self.pitch.label)
        return "_".join(parts)

    @staticmethod
    def parse(name: str) -> WarpedName | None:
        """The parts of a warped name, or None when it carries neither a tempo nor a pitch."""
        pitch = Pitch.NONE
        rest = name
        pitch_match = _PITCH_SUFFIX.search(rest)
        if pitch_match is not None:
            try:
                pitch = Pitch(int(pitch_match.group("st")), int(pitch_match.group("c")))
            except AudioWorkflowError:
                return None
            rest = rest[: pitch_match.start()]
        bpm: float | None = None
        bpm_match = _BPM_SUFFIX.search(rest)
        if bpm_match is not None:
            bpm = float(bpm_match.group("bpm"))
            rest = rest[: bpm_match.start()]
        if bpm is None and pitch.is_zero:
            return None
        return WarpedName(rest, bpm, pitch)
