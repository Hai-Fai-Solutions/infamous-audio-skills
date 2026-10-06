"""Warp records stored as a JSON sidecar next to each warped file."""

from __future__ import annotations

import json
from datetime import datetime
from pathlib import Path
from typing import TypedDict

from infamous_audio.application.ports import WarpRecord
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.pitch import Pitch


class _Document(TypedDict):
    source_stem: str
    target_bpm: float | None
    semitones: int
    cents: int
    created: str


def sidecar_path(audio_path: Path) -> Path:
    return audio_path.with_name(audio_path.name + ".json")


class JsonWarpRecordStore:
    def save(self, record: WarpRecord, audio_path: Path) -> None:
        document: _Document = {
            "source_stem": record.source_stem,
            "target_bpm": record.target_bpm,
            "semitones": record.pitch.semitones,
            "cents": record.pitch.cents,
            "created": record.created.isoformat(),
        }
        sidecar_path(audio_path).write_text(json.dumps(document))

    def load(self, audio_path: Path) -> WarpRecord | None:
        try:
            document: _Document = json.loads(sidecar_path(audio_path).read_text())
            return WarpRecord(
                source_stem=document["source_stem"],
                target_bpm=document["target_bpm"],
                pitch=Pitch(document["semitones"], document["cents"]),
                created=datetime.fromisoformat(document["created"]),
            )
        except (OSError, KeyError, ValueError, TypeError, AudioWorkflowError):
            return None
