"""EZDrummer / EZDrummer 2 drum map."""

from __future__ import annotations

from infamous_audio.domain.drums.kit import DrumPiece

# EZDrummer uses a slightly different tom layout compared to strict GM:
# high tom sits at 48 (GM: 50), mid tom at 45 (GM: 47), floor tom at 41 (GM: 43).
# All other pieces match GM.
_MAP: dict[DrumPiece, int] = {
    DrumPiece.KICK: 36,
    DrumPiece.SNARE: 38,
    DrumPiece.CLOSED_HAT: 42,
    DrumPiece.FLOOR_TOM: 41,
    DrumPiece.UNCERTAIN: 44,
    DrumPiece.OPEN_HAT: 46,
    DrumPiece.MID_TOM: 45,
    DrumPiece.CRASH: 49,
    DrumPiece.HIGH_TOM: 48,
}


class EzDrummerMapper:
    @property
    def name(self) -> str:
        return "ez"

    def note(self, piece: DrumPiece) -> int:
        return _MAP[piece]
