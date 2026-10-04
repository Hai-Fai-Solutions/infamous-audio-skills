"""The pieces of a drum kit, numbered as in General MIDI."""

from __future__ import annotations

from dataclasses import dataclass
from enum import IntEnum


class DrumPiece(IntEnum):
    KICK = 36
    SNARE = 38
    CLOSED_HAT = 42
    FLOOR_TOM = 43
    UNCERTAIN = 44  # written as pedal hi-hat: one pitch to select and clean up in the editor
    OPEN_HAT = 46
    MID_TOM = 47
    CRASH = 49
    HIGH_TOM = 50

    @property
    def label(self) -> str:
        return _LABELS[self]


_LABELS = {
    DrumPiece.KICK: "kick",
    DrumPiece.SNARE: "snare",
    DrumPiece.FLOOR_TOM: "floor tom",
    DrumPiece.MID_TOM: "mid tom",
    DrumPiece.HIGH_TOM: "high tom",
    DrumPiece.CLOSED_HAT: "closed hat",
    DrumPiece.OPEN_HAT: "open hat",
    DrumPiece.CRASH: "crash",
    DrumPiece.UNCERTAIN: "pedal hat (faint/uncertain)",
}

REPORT_ORDER = tuple(_LABELS)
TOMS = (DrumPiece.FLOOR_TOM, DrumPiece.MID_TOM, DrumPiece.HIGH_TOM)
PITCHED_DRUMS = (DrumPiece.SNARE, *TOMS)
HATS = (DrumPiece.CLOSED_HAT, DrumPiece.OPEN_HAT)


@dataclass(frozen=True)
class Stroke:
    time: float
    piece: DrumPiece
    velocity: int
