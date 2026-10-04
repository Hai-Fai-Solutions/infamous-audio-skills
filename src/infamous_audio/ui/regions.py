"""Beat-positioned regions persisted per project in regions.json."""

from __future__ import annotations

import json
import re
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import TypedDict

from pydantic import BaseModel, Field

PALETTE: tuple[str, ...] = (
    "#e57373",
    "#64b5f6",
    "#81c784",
    "#ffb74d",
    "#ba68c8",
    "#4db6ac",
    "#f06292",
    "#a1887f",
)


class RegionInput(BaseModel):
    name: str = ""
    color: str = ""
    start_beat: float
    end_beat: float
    loop: bool = False
    stems: list[str] = Field(default_factory=list)


class Region(BaseModel):
    id: str
    name: str
    color: str
    start_beat: float
    end_beat: float
    loop: bool
    stems: list[str]
    anchor_start_seconds: float | None = None
    anchor_end_seconds: float | None = None
    beats_fingerprint: str = ""


@dataclass(frozen=True)
class Anchor:
    start_seconds: float
    end_seconds: float
    fingerprint: str


def slugify(name: str) -> str:
    slug = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")
    return slug or "region"


RegionList = list[Region]


class _AnchorFields(TypedDict, total=False):
    anchor_start_seconds: float
    anchor_end_seconds: float
    beats_fingerprint: str


def _anchor_fields(anchor: Anchor | None) -> _AnchorFields:
    if anchor is None:
        return {}
    return {
        "anchor_start_seconds": anchor.start_seconds,
        "anchor_end_seconds": anchor.end_seconds,
        "beats_fingerprint": anchor.fingerprint,
    }


class RegionStore:
    def __init__(self, path: Path) -> None:
        self._path = path

    def list(self) -> RegionList:
        if not self._path.exists():
            return []
        try:
            raw = json.loads(self._path.read_text())
            return [Region.model_validate(item) for item in raw]
        except (ValueError, TypeError):
            return []

    def get(self, region_id: str) -> Region | None:
        return next((r for r in self.list() if r.id == region_id), None)

    def create(self, data: RegionInput, anchor: Anchor | None = None) -> Region:
        regions = self.list()
        region = Region(
            id=uuid.uuid4().hex[:8],
            name=data.name.strip() or f"Region {len(regions) + 1}",
            color=data.color or PALETTE[len(regions) % len(PALETTE)],
            start_beat=data.start_beat,
            end_beat=data.end_beat,
            loop=data.loop,
            stems=list(data.stems),
            **_anchor_fields(anchor),
        )
        self._save([*regions, region])
        return region

    def update(
        self, region_id: str, data: RegionInput, anchor: Anchor | None = None
    ) -> Region | None:
        regions = self.list()
        for index, existing in enumerate(regions):
            if existing.id == region_id:
                updated = existing.model_copy(
                    update={
                        "name": data.name.strip() or existing.name,
                        "color": data.color or existing.color,
                        "start_beat": data.start_beat,
                        "end_beat": data.end_beat,
                        "loop": data.loop,
                        "stems": list(data.stems),
                        **_anchor_fields(anchor),
                    }
                )
                regions[index] = updated
                self._save(regions)
                return updated
        return None

    def reanchor(
        self, region_id: str, start_beat: float, end_beat: float, anchor: Anchor
    ) -> Region | None:
        regions = self.list()
        for index, existing in enumerate(regions):
            if existing.id == region_id:
                updated = existing.model_copy(
                    update={
                        "start_beat": start_beat,
                        "end_beat": end_beat,
                        **_anchor_fields(anchor),
                    }
                )
                regions[index] = updated
                self._save(regions)
                return updated
        return None

    def delete(self, region_id: str) -> bool:
        regions = self.list()
        kept: RegionList = [r for r in regions if r.id != region_id]
        if len(kept) == len(regions):
            return False
        self._save(kept)
        return True

    def _save(self, regions: RegionList) -> None:
        self._path.parent.mkdir(parents=True, exist_ok=True)
        self._path.write_text(json.dumps([r.model_dump() for r in regions], indent=2))
