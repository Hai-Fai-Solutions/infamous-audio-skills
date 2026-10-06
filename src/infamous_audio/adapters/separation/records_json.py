"""Separation records stored as a JSON sidecar next to each output file."""

from __future__ import annotations

import json
from datetime import datetime
from pathlib import Path
from typing import TypedDict

from infamous_audio.application.separation import RECORD_SUFFIX
from infamous_audio.domain.separation import (
    HelperVersion,
    ModelRef,
    RemoveKind,
    SeparateAll,
    SeparationMode,
    SeparationRecord,
    StemKind,
)


class _Document(TypedDict):
    source: str
    mode: str
    removed_kind: str | None
    helper_version: str
    helper_protocol: int
    model_id: str
    model_revision: str
    created: str


def separation_sidecar_path(audio_path: Path) -> Path:
    return audio_path.with_name(audio_path.name + RECORD_SUFFIX)


class JsonSeparationRecordStore:
    def save(self, record: SeparationRecord, audio_path: Path) -> None:
        mode = record.mode
        document: _Document = {
            "source": record.source,
            "mode": "remove" if isinstance(mode, RemoveKind) else "all",
            "removed_kind": mode.kind.value if isinstance(mode, RemoveKind) else None,
            "helper_version": record.helper.version,
            "helper_protocol": record.helper.protocol,
            "model_id": record.model.id,
            "model_revision": record.model.revision,
            "created": record.created.isoformat(),
        }
        target = separation_sidecar_path(audio_path)
        temp = target.with_name(target.name + ".tmp")
        try:
            temp.write_text(json.dumps(document))
            temp.replace(target)
        except OSError:
            temp.unlink(missing_ok=True)
            raise

    def load(self, audio_path: Path) -> SeparationRecord | None:
        try:
            document: _Document = json.loads(separation_sidecar_path(audio_path).read_text())
            mode: SeparationMode
            if document["mode"] == "remove":
                removed = document["removed_kind"]
                if removed is None:
                    return None
                mode = RemoveKind(StemKind(removed))
            elif document["mode"] == "all":
                mode = SeparateAll()
            else:
                return None
            return SeparationRecord(
                source=document["source"],
                mode=mode,
                helper=HelperVersion(document["helper_version"], document["helper_protocol"]),
                model=ModelRef(document["model_id"], document["model_revision"]),
                created=datetime.fromisoformat(document["created"]),
            )
        except (OSError, KeyError, ValueError, TypeError):
            return None
