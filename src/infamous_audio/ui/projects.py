"""Project store — named working directories under ~/.infamous-audio/projects/."""

from __future__ import annotations

import json
import os
import re
import shutil
from dataclasses import dataclass
from itertools import groupby
from pathlib import Path
from typing import Literal

PROJECTS_ROOT = Path.home() / ".infamous-audio" / "projects"
_AUDIO_EXTS = frozenset({".wav", ".mp3", ".flac", ".aiff", ".aif", ".ogg", ".m4a"})

_WARPED_STEM_RE = re.compile(r"^.+_(?P<bpm>\d+(?:\.\d+)?)bpm$")
_WARPED_TOKEN_RE = re.compile(r"^warped-(?P<bpm>\d+(?:\.\d+)?)bpm$")

VALID_NAME_CHARS = frozenset("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_ ")
MAX_NAME_LENGTH = 100


def is_valid_project_name(name: str) -> bool:
    """Strict whitelist: safe characters only, no leading/trailing space or dot, 1-100 chars."""
    return (
        0 < len(name) <= MAX_NAME_LENGTH
        and all(c in VALID_NAME_CHARS for c in name)
        and name == name.strip(" ")
        and name not in (".", "..")
    )


def _direct_child(base: Path, name: str) -> Path | None:
    base_s = os.path.abspath(os.path.normpath(str(base)))
    candidate = os.path.normpath(os.path.join(base_s, name))
    # Must stay strictly inside base and be exactly one level below it.
    if not candidate.startswith(base_s.rstrip(os.sep) + os.sep):
        return None
    if os.path.dirname(candidate) != base_s:
        return None
    return Path(candidate)


def _project_dir(root: Path, name: str) -> Path | None:
    """Resolve a project directory under root, or None for any unsafe name."""
    if not is_valid_project_name(name):
        return None
    return _direct_child(root, name)


def _safe_child(base: Path, filename: str) -> Path | None:
    """Resolve a plain file name directly inside base, or None if it could escape."""
    if not filename or "\x00" in filename or "/" in filename or "\\" in filename:
        return None
    if filename in (".", ".."):
        return None
    return _direct_child(base, filename)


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


def _warped_bpm(artifact: Artifact) -> float | None:
    match = _WARPED_STEM_RE.match(artifact.path.stem)
    return float(match.group("bpm")) if match else None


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
        return self.warped_dir.exists() and any(self.warped_dir.iterdir())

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
        return sorted(p for p in self.warped_dir.iterdir() if p.is_file())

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
        matched = sorted(
            ((b, a) for a in files if (b := _warped_bpm(a)) is not None), key=lambda t: t[0]
        )
        groups = [
            TempoGroup(bpm=bpm, label=f"{bpm:g} BPM", files=tuple(a for _, a in items))
            for bpm, items in groupby(matched, key=lambda t: t[0])
        ]
        other = tuple(a for a in files if _warped_bpm(a) is None)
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
    def __init__(self, root: Path = PROJECTS_ROOT) -> None:
        self._root = root

    @property
    def root(self) -> Path:
        return self._root

    @root.setter
    def root(self, value: Path) -> None:
        self._root = value

    def list_all(self) -> list[Project]:
        if not self._root.exists():
            return []
        return sorted(
            [
                Project(name=d.name, path=d)
                for d in self._root.iterdir()
                if d.is_dir() and is_valid_project_name(d.name)
            ],
            key=lambda p: p.name,
        )

    def get(self, name: str) -> Project | None:
        path = _project_dir(self._root, name)
        if path is None or not path.is_dir():
            return None
        return Project(name=name, path=path)

    def create(self, name: str) -> Project:
        path = _project_dir(self._root, name)
        if path is None:
            raise ValueError(f"Invalid project name: {name!r}")
        path.mkdir(parents=True, exist_ok=True)
        return Project(name=name, path=path)

    def delete(self, name: str) -> None:
        path = _project_dir(self._root, name)
        if path is not None and path.is_dir() and not path.is_symlink():
            shutil.rmtree(path)
