"""Stem separation domain types."""

from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime
from enum import StrEnum

SEPARATION_PROTOCOL: int = 1


class StemKind(StrEnum):
    """Categories of audio stems that can be separated."""

    DRUMS = "drums"
    BASS = "bass"
    VOCALS = "vocals"
    OTHER = "other"


@dataclass(frozen=True)
class ModelRef:
    """Reference to a separation model by id and revision."""

    id: str
    revision: str


@dataclass(frozen=True)
class HelperVersion:
    """Version information for the separation helper executable."""

    version: str
    protocol: int

    @property
    def is_compatible(self) -> bool:
        """Check if this helper version is compatible with the app's protocol."""
        return self.protocol == SEPARATION_PROTOCOL


@dataclass(frozen=True)
class SeparateAll:
    """Instruction to separate all stems."""


@dataclass(frozen=True)
class RemoveKind:
    """Instruction to remove a specific stem kind."""

    kind: StemKind


SeparationMode = SeparateAll | RemoveKind


@dataclass(frozen=True)
class SeparationRecord:
    """Record of a separation operation."""

    source: str
    mode: SeparationMode
    helper: HelperVersion
    model: ModelRef
    created: datetime


def output_name(source_stem: str, model: ModelRef, kind: StemKind, removed: bool) -> str:
    """Generate output file name for a separated or removed stem.

    Args:
        source_stem: Name of the source file without extension
        model: Model reference
        kind: Stem kind
        removed: True if this is a removal output (no_<kind>), False for separation

    Returns:
        Output name without extension, e.g. "mix__htdemucs__bass" or "mix__htdemucs__no_bass"
    """
    kind_part = f"no_{kind.value}" if removed else kind.value
    return f"{source_stem}__{model.id}__{kind_part}"
