"""Play locator (fractional beat position) persisted per project in locator.json."""

from __future__ import annotations

import json
import math
from pathlib import Path

from pydantic import BaseModel


class LocatorState(BaseModel):
    beat: float | None = None


class LocatorStore:
    def __init__(self, path: Path) -> None:
        self._path = path

    def get(self) -> float | None:
        try:
            raw = json.loads(self._path.read_text())
            state = LocatorState.model_validate(raw)
        except (OSError, ValueError):
            return None
        if state.beat is None or not math.isfinite(state.beat) or state.beat < 0:
            return None
        return state.beat

    def set(self, beat: float | None) -> None:
        self._path.parent.mkdir(parents=True, exist_ok=True)
        self._path.write_text(LocatorState(beat=beat).model_dump_json())
