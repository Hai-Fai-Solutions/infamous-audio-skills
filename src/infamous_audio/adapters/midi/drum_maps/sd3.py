"""Superior Drummer 3 drum map: GM-compatible for standard hit articulations."""

from __future__ import annotations

from infamous_audio.domain.drums.kit import DrumPiece

# SD3's default MIDI map follows GM for standard hits; extended articulations
# (cross-stick, rim shot, bell, bow) live on adjacent notes not generated here.
_MAP: dict[DrumPiece, int] = {
    DrumPiece.KICK: 36,
    DrumPiece.SNARE: 38,
    DrumPiece.CLOSED_HAT: 42,
    DrumPiece.FLOOR_TOM: 43,
    DrumPiece.UNCERTAIN: 44,
    DrumPiece.OPEN_HAT: 46,
    DrumPiece.MID_TOM: 47,
    DrumPiece.CRASH: 49,
    DrumPiece.HIGH_TOM: 50,
}


class Sd3DrumMapper:
    @property
    def name(self) -> str:
        return "sd3"

    def note(self, piece: DrumPiece) -> int:
        return _MAP[piece]
