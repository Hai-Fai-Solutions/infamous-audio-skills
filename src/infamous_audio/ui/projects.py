"""Project store — named working directories under ~/.infamous-audio/projects/."""

from __future__ import annotations

import json
import re
from dataclasses import dataclass
from itertools import groupby
from pathlib import Path
from typing import Literal

from infamous_audio.adapters.audio.warp_records_json import JsonWarpRecordStore
from infamous_audio.adapters.storage.safe_paths import safe_child
from infamous_audio.application.ports import ProjectStorage
from infamous_audio.domain.errors import ProjectNotFound
from infamous_audio.domain.pitch import WarpedName
from infamous_audio.domain.projects import (
    LOCAL_ORG,
    MAX_NAME_LENGTH,
    VALID_NAME_CHARS,
    OrgId,
    ProjectId,
    ProjectRef,
    is_valid_project_name,
)
from infamous_audio.ui.workspace_scope import current_scope

_AUDIO_EXTS = frozenset({".wav", ".mp3", ".flac", ".aiff", ".aif", ".ogg", ".m4a"})

_WARPED_TOKEN_RE = re.compile(r"^warped-(?P<bpm>\d+(?:\.\d+)?)bpm$")

# Re-export for backward compatibility
__all__ = ["VALID_NAME_CHARS", "MAX_NAME_LENGTH", "is_valid_project_name"]


_safe_child = safe_child


StepState = Literal["done", "ready", "locked", "stale"]
ArtifactGroup = Literal["tempo", "drums", "bass", "regions", "mixdowns"]


@dataclass(frozen=True)
class Artifact:
    path: Path
    group: ArtifactGroup
    label: str
    stale: bool
    url: str

    @property
    def name(self) -> str:
        return self.path.name

    @property
    def is_mixdown(self) -> bool:
        """Bounces and `<region>__mix__...` region exports are mixes, not single stems."""
        if self.group == "mixdowns":
            return True
        parts = self.path.stem.split("__")
        return self.group == "regions" and len(parts) > 1 and parts[1] == "mix"


@dataclass(frozen=True)
class TempoGroup:
    bpm: float | None
    label: str
    files: tuple[Artifact, ...]


@dataclass(frozen=True)
class RegionSourceGroup:
    source_token: str
    label: str
    files: tuple[Artifact, ...]

    @property
    def mixdowns(self) -> tuple[Artifact, ...]:
        return tuple(a for a in self.files if a.is_mixdown)

    @property
    def stems(self) -> tuple[Artifact, ...]:
        return tuple(a for a in self.files if not a.is_mixdown)


@dataclass(frozen=True)
class RegionExportGroup:
    region: str
    sources: tuple[RegionSourceGroup, ...]

    @property
    def file_count(self) -> int:
        return sum(len(s.files) for s in self.sources)


def _source_sort_key(token: str) -> tuple[int, float]:
    if token == "original":
        return (0, 0.0)
    match = _WARPED_TOKEN_RE.match(token)
    if match:
        return (1, float(match.group("bpm")))
    return (2, 0.0)


def _source_label(token: str) -> str:
    if token == "original":
        return "Original"
    match = _WARPED_TOKEN_RE.match(token)
    if match:
        return f"Warped · {float(match.group('bpm')):g} BPM"
    return "Other"


def _parse_region_name(stem: str) -> tuple[str, str]:
    parts = stem.split("__")
    if len(parts) >= 3 and parts[0] and _source_label(parts[2]) != "Other":
        return parts[0], parts[2]
    return "other", "other"


def _warped_name(artifact: Artifact) -> WarpedName | None:
    """The sidecar knows what the file is; the name only guesses (a stem may end in `_120bpm`)."""
    record = JsonWarpRecordStore().load(artifact.path)
    if record is not None:
        return WarpedName(record.source_stem, record.target_bpm, record.pitch)
    return WarpedName.parse(artifact.path.stem)


def _warped_label(name: WarpedName) -> str:
    tempo = "Original tempo" if name.bpm is None else f"{name.bpm:g} BPM"
    return tempo if name.pitch.is_zero else f"{tempo} · {name.pitch.label}"


@dataclass(frozen=True)
class StepStatus:
    id: str
    label: str
    page: str
    url: str
    state: StepState
    summary: str


@dataclass(frozen=True)
class BeatsInfo:
    bpm: float
    first_beat: float


@dataclass(frozen=True)
class Project:
    name: str
    path: Path

    @property
    def beats_path(self) -> Path:
        return self.path / "beats.json"

    @property
    def warped_dir(self) -> Path:
        return self.path / "warped"

    @property
    def midi_dir(self) -> Path:
        return self.path / "midi"

    @property
    def mixdowns_dir(self) -> Path:
        return self.path / "mixdowns"

    @property
    def regions_dir(self) -> Path:
        return self.path / "regions"

    @property
    def regions_path(self) -> Path:
        return self.path / "regions.json"

    @property
    def locator_path(self) -> Path:
        return self.path / "locator.json"

    @property
    def analyze_done(self) -> bool:
        return self.beats_path.exists()

    @property
    def stretch_done(self) -> bool:
        return bool(self.warped_stems())

    @property
    def drums_done(self) -> bool:
        return bool(self.drums_midi_files())

    @property
    def bass_done(self) -> bool:
        return (self.midi_dir / "bass.mid").exists()

    def beats_info(self) -> BeatsInfo | None:
        if not self.beats_path.exists():
            return None
        try:
            doc = json.loads(self.beats_path.read_text())
            beats: list[float] = doc.get("beats", [])
            first_beat = beats[0] if beats else 0.0
            return BeatsInfo(bpm=float(doc["median_bpm"]), first_beat=float(first_beat))
        except (KeyError, ValueError, IndexError):
            return None

    @property
    def stems_dir(self) -> Path:
        return self.path / "stems"

    def stems(self) -> list[Path]:
        if not self.stems_dir.exists():
            return []
        return sorted(
            p for p in self.stems_dir.iterdir() if p.is_file() and p.suffix.lower() in _AUDIO_EXTS
        )

    def warped_stems(self) -> list[Path]:
        if not self.warped_dir.exists():
            return []
        return sorted(
            p for p in self.warped_dir.iterdir() if p.is_file() and p.suffix.lower() != ".json"
        )

    def drums_midi_files(self) -> list[Path]:
        if not self.midi_dir.exists():
            return []
        return sorted(self.midi_dir.glob("drums*.mid"))

    def midi_files(self) -> list[Path]:
        if not self.midi_dir.exists():
            return []
        return sorted(self.midi_dir.glob("*.mid"))

    def _is_stale(self, path: Path) -> bool:
        if not self.beats_path.exists():
            return False
        return path.stat().st_mtime < self.beats_path.stat().st_mtime

    def _make_artifact(self, path: Path, group: ArtifactGroup) -> Artifact:
        label = ""
        if group == "tempo":
            url = f"/projects/{self.name}/warped/{path.name}"
        elif group == "regions":
            url = f"/projects/{self.name}/regions-files/{path.name}"
            label = path.stem.split("__", 1)[0]
        elif group == "mixdowns":
            url = f"/projects/{self.name}/mixdowns/{path.name}"
            return Artifact(path=path, group=group, label="", stale=False, url=url)
        else:
            url = f"/projects/{self.name}/midi/{path.name}"
            if group == "drums" and path.stem.startswith("drums_"):
                label = path.stem[len("drums_") :]
        return Artifact(path=path, group=group, label=label, stale=self._is_stale(path), url=url)

    def artifacts(self, group: ArtifactGroup | None = None) -> list[Artifact]:
        groups: tuple[ArtifactGroup, ...] = (
            ("tempo", "drums", "bass", "regions", "mixdowns") if group is None else (group,)
        )
        result: list[Artifact] = []
        for g in groups:
            if g == "tempo":
                paths = self.warped_stems()
            elif g == "drums":
                paths = self.drums_midi_files()
            elif g == "regions":
                paths = sorted(self.regions_dir.glob("*.wav")) if self.regions_dir.exists() else []
            elif g == "mixdowns":
                paths = (
                    sorted(self.mixdowns_dir.glob("*.wav")) if self.mixdowns_dir.exists() else []
                )
            else:
                paths = sorted(self.midi_dir.glob("bass*.mid")) if self.midi_dir.exists() else []
            result.extend(self._make_artifact(p, g) for p in sorted(paths, key=lambda p: p.name))
        return result

    def warped_tree(self) -> list[TempoGroup]:
        files = self.artifacts("tempo")
        parsed = [(n, a) for a in files if (n := _warped_name(a)) is not None]
        parsed.sort(
            key=lambda t: (t[0].bpm is not None, t[0].bpm or 0.0, t[0].pitch.total_semitones)
        )
        groups: list[TempoGroup] = []
        for _, items in groupby(parsed, key=lambda t: (t[0].bpm, t[0].pitch)):
            members = list(items)
            head = members[0][0]
            groups.append(
                TempoGroup(
                    bpm=head.bpm, label=_warped_label(head), files=tuple(a for _, a in members)
                )
            )
        other = tuple(a for a in files if _warped_name(a) is None)
        if other:
            groups.append(TempoGroup(bpm=None, label="Other", files=other))
        return groups

    def region_tree(self) -> list[RegionExportGroup]:
        parsed = sorted(
            (
                (*_parse_region_name(a.path.stem), a)
                for a in self.artifacts("regions")
                if a.path.suffix.lower() == ".wav"
            ),
            key=lambda t: (
                t[0] == "other",
                t[0],
                _source_sort_key(t[1]),
                t[1],
                not t[2].is_mixdown,
                t[2].name,
            ),
        )
        result: list[RegionExportGroup] = []
        for region, region_items in groupby(parsed, key=lambda t: t[0]):
            sources = tuple(
                RegionSourceGroup(
                    source_token=token,
                    label="Other" if token == "other" else _source_label(token),
                    files=tuple(t[2] for t in items),
                )
                for token, items in groupby(region_items, key=lambda t: t[1])
            )
            result.append(RegionExportGroup(region=region, sources=sources))
        return result

    def page_url(self, page: str) -> str:
        base = f"/projects/{self.name}"
        if page == "overview":
            return base
        if page == "files":
            return f"{base}/files"
        if page == "tempo":
            return f"{base}/tempo"
        if page == "drums":
            return f"{base}/transcribe/drums"
        if page == "bass":
            return f"{base}/transcribe/bass"
        if page == "outputs":
            return f"{base}/outputs"
        if page == "waveforms":
            return f"{base}/waveforms"
        raise ValueError(f"Unknown page: {page}")

    def _artifact_step(
        self,
        step_id: str,
        label: str,
        page: str,
        group: ArtifactGroup,
        analyzed: bool,
    ) -> StepStatus:
        items = self.artifacts(group)
        state: StepState
        if not analyzed:
            state = "locked"
        elif any(a.stale for a in items):
            state = "stale"
        elif items:
            state = "done"
        else:
            state = "ready"
        if step_id == "stretch":
            n = len(items)
            summary = f"{n} warped stem{'' if n == 1 else 's'}" if n else ""
        elif step_id == "drums":
            n = len(items)
            names = ", ".join(a.label or a.name for a in items)
            summary = f"{n} kit{'' if n == 1 else 's'}: {names}" if n else ""
        else:
            summary = ", ".join(a.name for a in items)
        return StepStatus(
            id=step_id,
            label=label,
            page=page,
            url=self.page_url(page),
            state=state,
            summary=summary,
        )

    def steps(self) -> list[StepStatus]:
        stems = self.stems()
        analyzed = self.analyze_done
        beats = self.beats_info()
        n = len(stems)
        files_state: StepState = "done" if stems else "ready"
        analyze_state: StepState
        if analyzed:
            analyze_state = "done"
        elif stems:
            analyze_state = "ready"
        else:
            analyze_state = "locked"
        analyze_summary = (
            f"{beats.bpm:.2f} BPM, first beat {beats.first_beat:.3f}s" if beats else ""
        )
        return [
            StepStatus(
                id="files",
                label="Files",
                page="files",
                url=self.page_url("files"),
                state=files_state,
                summary=f"{n} stem{'' if n == 1 else 's'} uploaded" if n else "",
            ),
            StepStatus(
                id="analyze",
                label="Tempo Analyze",
                page="tempo",
                url=self.page_url("tempo"),
                state=analyze_state,
                summary=analyze_summary,
            ),
            self._artifact_step("stretch", "Tempo Stretch", "tempo", "tempo", analyzed),
            self._artifact_step("drums", "Drums → MIDI", "drums", "drums", analyzed),
            self._artifact_step("bass", "Bass → MIDI", "bass", "bass", analyzed),
        ]

    def next_step(self) -> StepStatus | None:
        for step in self.steps():
            if step.state in ("ready", "stale"):
                return step
        return None


class ProjectStore:
    """Project lookups on top of a ProjectStorage; each Project points at its workspace folder."""

    def __init__(self, storage: ProjectStorage, org: OrgId = LOCAL_ORG) -> None:
        self._storage = storage
        self._org = org

    def _project(self, name: str, *, scoped: bool = True) -> Project | None:
        ref = ProjectRef(self._org, ProjectId(name))
        try:
            scope = current_scope.get() if scoped else None
            if scope is not None:
                workspace = scope.enter(self._storage.open_workspace(ref))
                return Project(name=name, path=workspace.path)
            with self._storage.open_workspace(ref) as workspace:
                return Project(name=name, path=workspace.path)
        except ProjectNotFound:
            return None

    def list_all(self) -> list[Project]:
        projects = (
            self._project(info.name, scoped=False)
            for info in self._storage.list_projects(self._org)
        )
        return [p for p in projects if p is not None]

    def get(self, name: str) -> Project | None:
        if not is_valid_project_name(name):
            return None
        return self._project(name)

    def create(self, name: str) -> Project:
        info = self._storage.create_project(self._org, name)
        project = self._project(info.name)
        if project is None:
            raise ProjectNotFound(name)
        return project

    def delete(self, name: str) -> None:
        if is_valid_project_name(name):
            self._storage.delete_project(ProjectRef(self._org, ProjectId(name)))
