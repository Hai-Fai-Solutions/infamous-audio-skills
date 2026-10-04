"""General MIDI drum map: the standard note layout that DrumPiece values already encode."""

from __future__ import annotations

from infamous_audio.domain.drums.kit import DrumPiece


class GmDrumMapper:
    """Identity mapper — DrumPiece integer values are GM note numbers by design."""

    @property
    def name(self) -> str:
        return "gm"

    def note(self, piece: DrumPiece) -> int:
        return int(piece)
