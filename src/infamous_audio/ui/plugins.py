"""Per-project plugin settings persisted in plugins.json."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any


class PluginStore:
    """Reads/writes compressor settings per stem in a JSON file."""

    def __init__(self, plugins_path: Path) -> None:
        self._path = plugins_path

    def _load(self) -> dict[str, Any]:
        if not self._path.exists():
            return {}
        try:
            result = json.loads(self._path.read_text())
            return result if isinstance(result, dict) else {}
        except (ValueError, TypeError):
            return {}

    def _save(self, data: dict[str, Any]) -> None:
        self._path.parent.mkdir(parents=True, exist_ok=True)
        self._path.write_text(json.dumps(data, indent=2))

    def get_compressor(self, stem_name: str) -> dict[str, Any] | None:
        """Return compressor params for a stem, or None."""
        data = self._load()
        stem_data = data.get(stem_name, {})
        result = stem_data.get("current")
        return None if not isinstance(result, dict) else result

    def set_compressor(self, stem_name: str, params: dict[str, Any]) -> None:
        """Save compressor params for a stem."""
        data = self._load()
        stem_data = data.get(stem_name)
        if stem_data is None:
            stem_data = {"current": {}, "history": []}
            data[stem_name] = stem_data
        stem_data["current"] = params
        self._save(data)

    def set_history(self, stem_name: str, history: list[dict[str, Any]]) -> None:
        """Save history entries for a stem."""
        data = self._load()
        stem_data = data.get(stem_name)
        if stem_data is None:
            stem_data = {"current": {}, "history": []}
            data[stem_name] = stem_data
        stem_data["history"] = history
        self._save(data)

    def get_history(self, stem_name: str) -> list[dict[str, Any]]:
        """Return history entries for a stem."""
        data = self._load()
        stem_data = data.get(stem_name, {})
        result = stem_data.get("history", [])
        return [] if not isinstance(result, list) else result

    def remove_compressor(self, stem_name: str) -> None:
        """Remove compressor settings for a stem."""
        data = self._load()
        if stem_name in data:
            del data[stem_name]
            self._save(data)

    def list_stems(self) -> list[str]:
        """Return stem names that have compressor settings."""
        return list(self._load().keys())
