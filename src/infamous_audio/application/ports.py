"""What the use cases need from the outside world. Adapters implement these."""

from __future__ import annotations

from collections.abc import Callable
from contextlib import AbstractContextManager
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Protocol

import numpy as np

from infamous_audio.domain.bass import PitchTrack
from infamous_audio.domain.beats import DetectedBeats
from infamous_audio.domain.drums.kit import DrumPiece
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.markers import Marker
from infamous_audio.domain.midi import Song
from infamous_audio.domain.pitch import Pitch
from infamous_audio.domain.projects import OrgId, ProjectInfo, ProjectRef
from infamous_audio.domain.separation import (
    HelperVersion,
    ModelRef,
    SeparationMode,
    SeparationRecord,
    StemKind,
)
from infamous_audio.domain.separation_manifest import HelperBuild, ModelEntry
from infamous_audio.domain.signal import AudioClip, AudioInfo, MonoSignal
from infamous_audio.domain.skill import Skill
from infamous_audio.domain.spectrum import Spectrogram
from infamous_audio.domain.time_map import TimeMap


@dataclass(frozen=True)
class TrackedBeats:
    times: np.ndarray
    tempo_estimate: float


class AudioFiles(Protocol):
    def info(self, path: Path) -> AudioInfo: ...

    def read_mono(self, path: Path, sample_rate: int | None = None) -> MonoSignal:
        """All channels folded to one, optionally resampled."""

    def read_clip(self, path: Path) -> AudioClip: ...

    def write_clip(self, path: Path, clip: AudioClip) -> None: ...


class AudioImporter(Protocol):
    def import_file(self, source: Path, dest_dir: Path) -> Path:
        """Store *source* under *dest_dir* so every reader in the app can decode it.

        Raises :exc:`AudioWorkflowError` when the file cannot be imported.
        """


class BeatTracker(Protocol):
    def track(
        self, signal: MonoSignal, bpm_hint: float | None, tightness: float
    ) -> TrackedBeats: ...


class SignalAnalyzer(Protocol):
    def spectrogram(self, signal: MonoSignal, fft_size: int, hop: int) -> Spectrogram: ...

    def loudness(self, signal: MonoSignal, frame_length: int, hop: int) -> np.ndarray:
        """RMS level per frame."""

    def onset_profile(
        self, samples: np.ndarray, assumed_sample_rate: int, frames_per_second: int
    ) -> np.ndarray:
        """Onset strength over time, reading the samples as if recorded at `assumed_sample_rate`."""


class PitchTracker(Protocol):
    def track(
        self, signal: MonoSignal, lowest_hz: float, highest_hz: float, hop: int
    ) -> PitchTrack: ...


class AttackDetector(Protocol):
    def attacks(
        self, signal: MonoSignal, hop: int, sensitivity: float, min_gap_seconds: float
    ) -> np.ndarray:
        """Frames where a new note is struck, including repeats of the same pitch."""


class OnsetDetector(Protocol):
    def onsets(self, signal: MonoSignal, hop: int, sensitivity: float) -> np.ndarray:
        """Onset times in seconds (float64, ascending), full-band."""


class TimeStretcher(Protocol):
    def stretch(
        self,
        clip: AudioClip,
        time_map: TimeMap,
        linked_stereo: bool,
        pitch: Pitch = Pitch.NONE,
    ) -> AudioClip: ...


class MidiFiles(Protocol):
    def write(self, song: Song, path: Path) -> None: ...


class BeatsRepository(Protocol):
    def save(self, beats: DetectedBeats, path: Path) -> None: ...

    def load(self, path: Path) -> DetectedBeats: ...


class DrumMapper(Protocol):
    """Maps a kit piece to its MIDI note number in a specific sampler's layout."""

    @property
    def name(self) -> str:
        """Human-readable name shown in reports (e.g. 'gm', 'bfd3')."""
        ...

    def note(self, piece: DrumPiece) -> int:
        """Return the MIDI note number for the given drum piece."""
        ...


class SkillSource(Protocol):
    def skills(self) -> list[Skill]: ...


class SkillInstaller(Protocol):
    @property
    def harness(self) -> str: ...

    def install(self, skill: Skill, base_dir: Path) -> Path: ...


@dataclass(frozen=True)
class WavMetadata:
    title: str
    description: str
    created: datetime
    time_reference_samples: int
    markers: tuple[Marker, ...]
    loop: bool = False
    tempo_bpm: float | None = None
    beats: int | None = None
    originator: str = "infamous-audio"
    software: str = "infamous-audio"


@dataclass(frozen=True)
class WarpRecord:
    """How a warped file was made. `target_bpm` is None when only the pitch changed."""

    source_stem: str
    target_bpm: float | None
    pitch: Pitch
    created: datetime


class WarpRecordStore(Protocol):
    def save(self, record: WarpRecord, audio_path: Path) -> None: ...

    def load(self, audio_path: Path) -> WarpRecord | None: ...


@dataclass(frozen=True)
class SeparationOutput:
    """One file a separator produced; `removed` marks a mix with `kind` taken out."""

    kind: StemKind
    removed: bool
    path: Path


@dataclass(frozen=True)
class SeparationResult:
    helper: HelperVersion
    outputs: tuple[SeparationOutput, ...]


class StemSeparator(Protocol):
    def separate(
        self,
        source: Path,
        out_dir: Path,
        model: ModelRef,
        mode: SeparationMode,
        on_progress: Callable[[float], None],
        cancel: CancelToken,
    ) -> SeparationResult: ...


class SeparationRecordStore(Protocol):
    def save(self, record: SeparationRecord, audio_path: Path) -> None: ...

    def load(self, audio_path: Path) -> SeparationRecord | None: ...


class WavMetadataWriter(Protocol):
    def embed(self, path: Path, metadata: WavMetadata) -> None: ...


class Workspace(Protocol):
    """A local folder holding one project's files while a use case works on it."""

    @property
    def path(self) -> Path: ...

    def commit(self) -> None:
        """Persist changes made under `path` back to the storage backend."""


class ProjectStorage(Protocol):
    def list_projects(self, org: OrgId) -> list[ProjectInfo]: ...

    def get_project(self, ref: ProjectRef) -> ProjectInfo | None: ...

    def create_project(self, org: OrgId, name: str) -> ProjectInfo: ...

    def delete_project(self, ref: ProjectRef) -> None: ...

    def open_workspace(self, ref: ProjectRef) -> AbstractContextManager[Workspace]: ...


@dataclass(frozen=True)
class InstalledHelper:
    version: str
    protocol: int
    path: Path
    active: bool


@dataclass(frozen=True)
class UpdateStatus:
    """Result of a manifest check. `helper` is a newer compatible build, if any."""

    helper: HelperBuild | None
    models: tuple[ModelEntry, ...]
    reachable: bool
    message: str
    up_to_date: bool = False  # an active helper is already the best one published


class SeparationInstaller(Protocol):
    def installed(self) -> tuple[InstalledHelper, ...]: ...

    def active(self) -> InstalledHelper | None: ...

    def check(self, manifest_url: str) -> UpdateStatus: ...

    def install_helper(
        self, build: HelperBuild, on_progress: Callable[[float], None], cancel: CancelToken
    ) -> None: ...

    def install_model(
        self, entry: ModelEntry, on_progress: Callable[[float], None], cancel: CancelToken
    ) -> None: ...

    def activate(self, version: str) -> None: ...

    def remove(self, version: str) -> None: ...

    def installed_models(self) -> tuple[ModelEntry, ...]: ...

    def prune_candidates(self) -> tuple[InstalledHelper, ...]: ...

    def remove_old(self) -> int: ...
