"""Waveform viewer API: peaks, onsets, beat-indexed regions and region export."""

from __future__ import annotations

import contextlib
import json
import math
import mimetypes
import re
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, Literal
from urllib.parse import urlencode

import numpy as np
from fastapi import APIRouter, HTTPException
from fastapi.responses import FileResponse
from pydantic import BaseModel, Field, ValidationError
from soundfile import LibsndfileError

from infamous_audio.application.ports import WavMetadata
from infamous_audio.domain.loudness import (
    LoudnessStats,
    NormalizeMethod,
    finalize_mix_bus,
    normalization_gain,
)
from infamous_audio.domain.markers import Marker, region_markers
from infamous_audio.domain.projects import LOCAL_USER
from infamous_audio.domain.regions import (
    BEATS_PER_BAR,
    bar_beat_label,
    beat_position_seconds,
    beat_span_seconds,
    beats_fingerprint,
    format_timecode,
    seconds_to_beat_position,
    seconds_to_sample,
    suspect_intervals,
    timecode_token,
    warped_beat_times,
)
from infamous_audio.domain.signal import apply_pan
from infamous_audio.ui import container as ui_container
from infamous_audio.ui.container import ContainerDep, UiContainer
from infamous_audio.ui.locator import LocatorStore
from infamous_audio.ui.projects import Project, ProjectStore, _safe_child
from infamous_audio.ui.regions import Anchor, Region, RegionInput, RegionStore, slugify
from infamous_audio.ui.settings import UserSettings

router = APIRouter()

SourceKind = Literal["original", "warped"]
Quality = Literal["preview", "full"]
PEAKS_PER_SECOND = 100
LOUDNESS_VERSION = 1  # bump (or a cache file lacking it) forces peaks + loudness to recompute
_UNDECODABLE = frozenset({".aif", ".aiff", ".mp2", ".caf", ".aifc"})
_WARPED_NAME = re.compile(r"^(?P<stem>.+)_(?P<bpm>\d+(?:\.\d+)?)bpm$")
_SOURCE_TEXT = re.compile(
    r"^(?:(?P<original>original)|(?P<warped>warped)(?:@(?P<bpm>\d+(?:\.\d+)?))?)$"
)
_BPM_TOLERANCE = 1e-6
MAX_NAME_BYTES = 200


@dataclass(frozen=True)
class ParsedSource:
    kind: SourceKind
    bpm: float | None
    legacy: bool = False

    @property
    def id(self) -> str:
        if self.kind == "original" or self.bpm is None:
            return self.kind
        return f"warped@{self.bpm:g}"

    @property
    def token(self) -> str:
        if self.kind == "original" or self.bpm is None:
            return self.kind
        return f"warped-{self.bpm:g}bpm"


def parse_source(text: str) -> ParsedSource:
    match = _SOURCE_TEXT.match(text)
    if match is None:
        raise HTTPException(status_code=422, detail=f"Invalid source '{text}'.")
    if match.group("original"):
        return ParsedSource(kind="original", bpm=None)
    raw = match.group("bpm")
    if raw is None:
        return ParsedSource(kind="warped", bpm=None, legacy=True)
    bpm = float(raw)
    if bpm <= 0:
        raise HTTPException(status_code=422, detail=f"Invalid source '{text}'.")
    return ParsedSource(kind="warped", bpm=bpm)


class Lane(BaseModel):
    stem: str
    file: str
    peaks_per_second: int
    peaks: list[float]
    audio_url: str
    audio_quality: Quality
    peak_db: float | None
    lufs: float | None
    normalize_gain_db: float
    normalize_method: NormalizeMethod
    normalize_limited: bool
    channels: int = 1


class SourceOption(BaseModel):
    id: str
    label: str
    kind: SourceKind
    bpm: float | None


class WaveformData(BaseModel):
    source: str
    available_sources: list[str]
    source_options: list[SourceOption]
    playback_quality: Quality
    duration: float
    bpm: float | None
    beats: list[float]
    beats_per_bar: int = BEATS_PER_BAR
    suspects: list[tuple[int, int]]
    lanes: list[Lane]
    normalize_target_lufs: float = -23.0
    normalize_peak_ceiling_db: float = -1.0
    mono_pan_compensation: bool = True


class LocatorBody(BaseModel):
    beat: float | None = None


class OnsetsData(BaseModel):
    stem: str
    onsets: list[float]


class OkResponse(BaseModel):
    ok: bool = True


class ExportRequest(BaseModel):
    source: str = "original"
    stems: list[str] = Field(default_factory=list)
    embed_markers: bool = True
    loop_count: int = Field(1, ge=1, le=32)


class StemMix(BaseModel):
    stem: str
    gain: float = 1.0
    pan: float = Field(0.0, ge=-1, le=1)


class RegionMixRequest(BaseModel):
    source: str = "original"
    mix: list[StemMix] = Field(default_factory=list)
    embed_markers: bool = True
    loop_count: int = Field(1, ge=1, le=32)


class BounceRequest(BaseModel):
    source: str = "original"
    mix: list[StemMix] = Field(default_factory=list)


class BounceResult(BaseModel):
    name: str
    url: str
    directory: str
    version: int = 0
    source_label: str = ""
    bpm: float | None = None


class ExportedFile(BaseModel):
    name: str
    url: str


class ExportResult(BaseModel):
    files: list[ExportedFile]
    manifests: list[ExportedFile]
    directory: str
    warnings: list[str] = Field(default_factory=list)


class ManifestMarker(BaseModel):
    offset: int
    label: str
    kind: str


class RegionTimeline(BaseModel):
    source: str
    bpm: float | None
    start_seconds: float
    end_seconds: float
    duration_seconds: float
    start_sample: int
    end_sample: int
    sample_rate: int
    start_timecode: str
    end_timecode: str
    start_bar_beat: str
    end_bar_beat: str


class RegionView(Region):
    analysis_changed: bool = False
    timeline: list[RegionTimeline] = Field(default_factory=list)


class ResolveRequest(BaseModel):
    mode: Literal["resnap", "keep"]


class RegionManifest(BaseModel):
    region_id: str
    region_name: str
    color: str
    source: str
    source_token: str = ""
    stem: str
    file: str
    filename: str = ""
    bpm: float | None
    sample_rate: int
    start_beat: float
    end_beat: float
    start_bar_beat: str
    end_bar_beat: str
    start_seconds: float
    end_seconds: float
    duration_seconds: float
    start_sample: int
    end_sample: int
    start_timecode: str
    end_timecode: str
    beats_fingerprint: str
    exported_at: str
    markers_embedded: bool = False
    markers: list[ManifestMarker] = Field(default_factory=list)
    time_reference_samples: int = 0
    loop_count: int = 1


class _PeaksCache(BaseModel):
    mtime_ns: int
    size: int
    duration: float
    sample_rate: int
    peaks_per_second: int
    peaks: list[float]
    loudness_version: int = 0
    peak_db: float | None = None
    rms_db: float | None = None
    lufs: float | None = None


class _OnsetsCache(BaseModel):
    mtime_ns: int
    size: int
    onsets: list[float]


@dataclass(frozen=True)
class SourceFile:
    stem: Path
    file: Path
    bpm: float | None


def parse_warped_name(path: Path) -> tuple[str, float] | None:
    """Warped file `<stem>_<bpm>bpm.<ext>` -> (original stem name without extension, bpm)."""
    match = _WARPED_NAME.match(path.stem)
    if match is None:
        return None
    return match.group("stem"), float(match.group("bpm"))


def warped_file_for(stem: Path, warped: list[Path]) -> tuple[Path, float] | None:
    pattern = re.compile(rf"^{re.escape(stem.stem)}_(\d+(?:\.\d+)?)bpm$")
    candidates = [(p, float(m.group(1))) for p in warped if (m := pattern.match(p.stem))]
    if not candidates:
        return None
    return max(candidates, key=lambda item: item[0].stat().st_mtime)


@dataclass(frozen=True)
class TempoGroup:
    bpm: float
    files: list[SourceFile]
    newest_mtime: float


def tempo_groups(project: Project) -> list[TempoGroup]:
    originals = {s.stem: s for s in project.stems()}
    found: list[tuple[float, Path, Path]] = []
    for path in project.warped_stems():
        parsed = parse_warped_name(path)
        if parsed is not None and parsed[0] in originals:
            found.append((parsed[1], originals[parsed[0]], path))
    bpms: list[float] = []
    for bpm in sorted(b for b, _, _ in found):
        if not bpms or bpm - bpms[-1] > _BPM_TOLERANCE:
            bpms.append(bpm)
    groups: list[TempoGroup] = []
    for bpm in bpms:
        newest: dict[Path, Path] = {}
        for b, stem, path in found:
            current = newest.get(stem)
            if abs(b - bpm) <= _BPM_TOLERANCE and (
                current is None or path.stat().st_mtime > current.stat().st_mtime
            ):
                newest[stem] = path
        files = [SourceFile(stem=st, file=f, bpm=bpm) for st, f in sorted(newest.items())]
        mtime = max(f.file.stat().st_mtime for f in files)
        groups.append(TempoGroup(bpm=bpm, files=files, newest_mtime=mtime))
    return groups


def _find_group(groups: list[TempoGroup], bpm: float) -> TempoGroup | None:
    return next((g for g in groups if abs(g.bpm - bpm) <= _BPM_TOLERANCE), None)


def source_files(project: Project, source: str) -> list[SourceFile]:
    parsed = parse_source(source)
    if parsed.kind == "original":
        return [SourceFile(stem=s, file=s, bpm=None) for s in project.stems()]
    groups = tempo_groups(project)
    if parsed.bpm is None:
        return max(groups, key=lambda g: g.newest_mtime).files if groups else []
    group = _find_group(groups, parsed.bpm)
    return group.files if group else []


def available_sources(project: Project) -> list[str]:
    return [o.id for o in source_options(project)]


def source_options(project: Project) -> list[SourceOption]:
    options: list[SourceOption] = []
    if project.stems():
        options.append(SourceOption(id="original", label="Original", kind="original", bpm=None))
    for group in tempo_groups(project):
        options.append(
            SourceOption(
                id=f"warped@{group.bpm:g}",
                label=f"Warped \u00b7 {group.bpm:g} BPM",
                kind="warped",
                bpm=group.bpm,
            )
        )
    return options


def _project(container: UiContainer, name: str) -> Project:
    project = ProjectStore(container.storage).get(name)
    if project is None:
        raise HTTPException(status_code=404, detail=f"Project '{name}' not found.")
    return project


def _beats(project: Project) -> np.ndarray:
    if not project.analyze_done:
        raise HTTPException(status_code=409, detail="Run Tempo Analyze first.")
    try:
        raw = json.loads(project.beats_path.read_text())
        beats = np.asarray(raw["beats"], dtype=np.float64)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        raise HTTPException(status_code=409, detail="Run Tempo Analyze first.") from exc
    if beats.size < 2:
        raise HTTPException(status_code=409, detail="Run Tempo Analyze first.")
    return beats


def _source_beats(beats: np.ndarray, files: list[SourceFile]) -> np.ndarray:
    bpm = files[0].bpm if files else None
    if bpm is None:
        return beats
    result: np.ndarray = warped_beat_times(beats, bpm)
    return result


def _resolve_source(project: Project, source: str) -> tuple[ParsedSource, list[SourceFile]]:
    parsed = parse_source(source)
    files = source_files(project, source)
    if not files:
        raise HTTPException(status_code=400, detail=f"No {source} audio available.")
    if parsed.kind == "warped" and parsed.bpm is None:
        parsed = ParsedSource(kind="warped", bpm=files[0].bpm)
    return parsed, files


def _stamp(path: Path) -> tuple[int, int]:
    info = path.stat()
    return info.st_mtime_ns, info.st_size


def _cache_path(project: Project, kind: str, token: str, file: Path) -> Path:
    return project.path / "cache" / kind / f"{token}__{file.name}.json"


def _write_cache(path: Path, payload: BaseModel) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(payload.model_dump_json())


class OutputPeaks(BaseModel):
    duration: float
    peaks: list[float]  # flat [min, max] pairs


OUTPUT_PEAK_BINS = 1000


@router.get("/projects/{name}/artifacts/{group}/{filename}/peaks", response_model=OutputPeaks)
def output_peaks(container: ContainerDep, name: str, group: str, filename: str) -> OutputPeaks:
    """Condensed peaks of an output wav, for the read-only viewer under each output row."""
    project = _project(container, name)
    for artifact in project.artifacts():
        if artifact.group == group and artifact.name == filename and artifact.path.is_file():
            if artifact.path.suffix.lower() != ".wav":
                break
            try:
                cached = _peaks_for(project, f"output-{group}", artifact.path)
            except (OSError, LibsndfileError):
                if artifact.path.is_file():
                    raise
                break  # deleted between listing and reading: gone (404), not a server error
            pairs: np.ndarray = np.asarray(cached.peaks, dtype=np.float64).reshape(-1, 2)
            if len(pairs) > OUTPUT_PEAK_BINS:
                edges = np.linspace(0, len(pairs), OUTPUT_PEAK_BINS + 1).astype(np.int64)
                pairs = np.array(
                    [
                        [pairs[a:b, 0].min(), pairs[a:b, 1].max()]
                        for a, b in zip(edges[:-1], edges[1:], strict=True)
                        if b > a
                    ]
                )
            flat: list[float] = np.round(pairs, 3).reshape(-1).tolist()
            return OutputPeaks(duration=cached.duration, peaks=flat)
    raise HTTPException(status_code=404, detail="Output not found.")


def _peaks_for(project: Project, token: str, file: Path) -> _PeaksCache:
    mtime_ns, size = _stamp(file)
    cache_file = _cache_path(project, "waveforms", token, file)
    if cache_file.exists():
        try:
            cached = _PeaksCache.model_validate_json(cache_file.read_text())
            if (cached.mtime_ns, cached.size) == (
                mtime_ns,
                size,
            ) and cached.loudness_version >= LOUDNESS_VERSION:
                return cached
        except (ValidationError, OSError):
            pass
    wave = ui_container.compute_waveform().execute(file, PEAKS_PER_SECOND)
    flat: list[float] = np.round(np.asarray(wave.peaks, dtype=np.float64), 3).reshape(-1).tolist()
    loudness = wave.loudness
    fresh = _PeaksCache(
        mtime_ns=mtime_ns,
        size=size,
        duration=float(wave.duration),
        sample_rate=int(wave.sample_rate),
        peaks_per_second=int(wave.peaks_per_second),
        peaks=flat,
        loudness_version=LOUDNESS_VERSION,
        peak_db=loudness.peak_db if loudness else None,
        rms_db=loudness.rms_db if loudness else None,
        lufs=loudness.lufs if loudness else None,
    )
    _write_cache(cache_file, fresh)
    return fresh


def _onsets_for(project: Project, token: str, file: Path) -> list[float]:
    mtime_ns, size = _stamp(file)
    cache_file = _cache_path(project, "onsets", token, file)
    if cache_file.exists():
        try:
            cached = _OnsetsCache.model_validate_json(cache_file.read_text())
            if (cached.mtime_ns, cached.size) == (mtime_ns, size):
                return cached.onsets
        except (ValidationError, OSError):
            pass
    found = ui_container.detect_onsets().execute(file)
    onsets: list[float] = np.asarray(found, dtype=np.float64).tolist()
    _write_cache(cache_file, _OnsetsCache(mtime_ns=mtime_ns, size=size, onsets=onsets))
    return onsets


def _playback_quality(settings: UserSettings) -> Quality:
    quality: Quality = settings.playback_quality
    return quality


def _normalize_for(
    peaks: _PeaksCache, current: UserSettings
) -> tuple[float | None, float, NormalizeMethod, bool]:
    """(peak_db, gain_db, method, limited) from cached stats and the current settings."""
    if peaks.peak_db is None:
        return None, 0.0, "none", False
    stats = LoudnessStats(peaks.peak_db, peaks.rms_db or peaks.peak_db, peaks.lufs)
    result = normalization_gain(
        stats,
        target_lufs=current.normalize_target_lufs,
        peak_ceiling_db=current.normalize_peak_ceiling_db,
    )
    return peaks.peak_db, result.gain_db, result.method, result.limited_by_peak


def _media_type(file: Path) -> str:
    ext = file.suffix.lower()
    known: dict[str, str] = {
        ".wav": "audio/wav",
        ".mp3": "audio/mpeg",
        ".flac": "audio/flac",
        ".ogg": "audio/ogg",
        ".m4a": "audio/mp4",
        ".mpeg": "audio/mpeg",
        ".mpg": "audio/mpeg",
        ".mpga": "audio/mpeg",
        ".mp2": "audio/mpeg",
        ".wave": "audio/wav",
        ".aac": "audio/aac",
        ".wma": "audio/mpeg",
        ".ra": "audio/x-pn-realaudio",
        ".opus": "audio/opus",
        ".webm": "audio/webm",
        ".amr": "audio/amr",
    }
    return known.get(ext) or mimetypes.guess_type(file.name)[0] or "application/octet-stream"


def _lane_quality(setting: Quality, file: Path) -> Quality:
    if setting == "full" and file.suffix.lower() in _UNDECODABLE:
        return "preview"
    return setting


def _audio_url(project: Project, source: str, stem: str) -> str:
    return f"/projects/{project.name}/waveforms/audio?{urlencode({'source': source, 'stem': stem})}"


@router.get("/projects/{name}/waveforms/data", response_model=WaveformData)
def waveform_data(container: ContainerDep, name: str, source: str = "original") -> WaveformData:
    import soundfile

    project = _project(container, name)
    beats = _beats(project)
    parsed, files = _resolve_source(project, source)
    lanes: list[Lane] = []
    _current_settings = container.user_settings.load(LOCAL_USER)
    setting = _playback_quality(_current_settings)
    duration = 0.0
    for item in files:
        peaks = _peaks_for(project, parsed.token, item.file)
        duration = max(duration, peaks.duration)
        peak_db, gain_db, method, limited = _normalize_for(peaks, _current_settings)
        channels = 1
        try:
            channels = soundfile.info(str(item.file)).channels
        except Exception:
            channels = 1
        lanes.append(
            Lane(
                stem=item.stem.name,
                file=item.file.name,
                peaks_per_second=peaks.peaks_per_second,
                peaks=peaks.peaks,
                audio_url=_audio_url(project, parsed.id, item.stem.name),
                audio_quality=_lane_quality(setting, item.file),
                peak_db=peak_db,
                lufs=peaks.lufs,
                normalize_gain_db=gain_db,
                normalize_method=method,
                normalize_limited=limited,
                channels=channels,
            )
        )
    timeline = _source_beats(beats, files)
    return WaveformData(
        source=parsed.id,
        available_sources=available_sources(project),
        source_options=source_options(project),
        playback_quality=setting,
        duration=duration,
        bpm=files[0].bpm if files else None,
        beats=[float(b) for b in timeline],
        suspects=suspect_intervals(timeline),
        lanes=lanes,
        normalize_target_lufs=_current_settings.normalize_target_lufs,
        normalize_peak_ceiling_db=_current_settings.normalize_peak_ceiling_db,
        mono_pan_compensation=_current_settings.mono_pan_compensation,
    )


@router.get("/projects/{name}/waveforms/onsets", response_model=OnsetsData)
def waveform_onsets(
    container: ContainerDep, name: str, stem: str, source: str = "original"
) -> OnsetsData:
    project = _project(container, name)
    parsed, files = _resolve_source(project, source)
    match = next((f for f in files if f.stem.name == stem), None)
    if match is None:
        raise HTTPException(status_code=404, detail=f"No {source} file for stem '{stem}'.")
    return OnsetsData(stem=stem, onsets=_onsets_for(project, parsed.token, match.file))


def _preview_for(project: Project, token: str, file: Path) -> Path:
    target = project.path / "cache" / "preview" / f"{token}__{file.name}.wav"
    if not target.exists() or target.stat().st_mtime_ns < file.stat().st_mtime_ns:
        try:
            ui_container.render_preview().execute(file, target)
        except Exception as exc:
            raise HTTPException(status_code=500, detail=f"Preview failed: {exc}") from exc
    return target


@router.get("/projects/{name}/waveforms/audio")
def waveform_audio(
    container: ContainerDep, name: str, stem: str, source: str = "original"
) -> FileResponse:
    project = _project(container, name)
    parsed, files = _resolve_source(project, source)
    match = next((f for f in files if f.stem.name == stem), None)
    if match is None:
        raise HTTPException(status_code=404, detail=f"No {source} file for stem '{stem}'.")
    quality = _lane_quality(_playback_quality(container.user_settings.load(LOCAL_USER)), match.file)
    headers = {"Cache-Control": "no-cache", "X-Audio-Quality": quality}
    if quality == "full":
        return FileResponse(str(match.file), media_type=_media_type(match.file), headers=headers)
    preview = _preview_for(project, parsed.token, match.file)
    return FileResponse(str(preview), media_type="audio/wav", headers=headers)


@router.get("/projects/{name}/locator", response_model=LocatorBody)
def get_locator(container: ContainerDep, name: str) -> LocatorBody:
    return LocatorBody(beat=LocatorStore(_project(container, name).locator_path).get())


@router.put("/projects/{name}/locator", response_model=LocatorBody)
def put_locator(container: ContainerDep, name: str, body: LocatorBody) -> LocatorBody:
    project = _project(container, name)
    beat = body.beat
    if beat is not None:
        if not math.isfinite(beat) or beat < 0:
            raise HTTPException(status_code=422, detail="Locator beat must be finite and >= 0.")
        if project.analyze_done:
            with contextlib.suppress(HTTPException):
                beat = min(beat, float(len(_beats(project)) - 1))
    LocatorStore(project.locator_path).set(beat)
    return LocatorBody(beat=beat)


MIN_SPAN_BEATS = 0.01


def _validated(project: Project, data: RegionInput) -> Anchor:
    beats = _beats(project)
    if not 0 <= data.start_beat < data.end_beat <= len(beats) - 1:
        raise HTTPException(
            status_code=422,
            detail=f"Beats must satisfy 0 <= start < end <= {len(beats) - 1}.",
        )
    known = {s.name for s in project.stems()}
    unknown = [s for s in data.stems if s not in known]
    if unknown:
        raise HTTPException(status_code=422, detail=f"Unknown stems: {', '.join(unknown)}.")
    return _anchor_for(beats, data.start_beat, data.end_beat)


def _anchor_for(beats: np.ndarray, start: float, end: float) -> Anchor:
    start_s, end_s = beat_span_seconds(beats, start, end)
    return Anchor(start_seconds=start_s, end_seconds=end_s, fingerprint=beats_fingerprint(beats))


def _store(project: Project) -> RegionStore:
    return RegionStore(project.regions_path)


def _plugin_store(project: Project) -> Any:
    from infamous_audio.ui.plugins import PluginStore

    return PluginStore(project.path / "plugins.json")


def _sample_rate(project: Project, token: str, files: list[SourceFile]) -> int | None:
    if not files:
        return None
    try:
        return _peaks_for(project, token, files[0].file).sample_rate
    except Exception:
        return None


def _clamp_position(beats: np.ndarray, position: float) -> float:
    return min(max(position, 0.0), float(len(beats) - 1))


def _timeline_entry(
    source: str, bpm: float | None, rate: int, beats: np.ndarray, region: Region
) -> RegionTimeline:
    start_pos = _clamp_position(beats, region.start_beat)
    end_pos = _clamp_position(beats, region.end_beat)
    start = beat_position_seconds(beats, start_pos)
    end = beat_position_seconds(beats, end_pos)
    return RegionTimeline(
        source=source,
        bpm=bpm,
        start_seconds=start,
        end_seconds=end,
        duration_seconds=end - start,
        start_sample=seconds_to_sample(start, rate),
        end_sample=seconds_to_sample(end, rate),
        sample_rate=rate,
        start_timecode=format_timecode(start),
        end_timecode=format_timecode(end),
        start_bar_beat=bar_beat_label(region.start_beat),
        end_bar_beat=bar_beat_label(region.end_beat),
    )


@dataclass(frozen=True)
class _Timelines:
    beats: np.ndarray
    fingerprint: str
    sources: list[tuple[str, float | None, int, np.ndarray]]


def _timelines(project: Project) -> _Timelines | None:
    try:
        beats = _beats(project)
    except HTTPException:
        return None
    sources: list[tuple[str, float | None, int, np.ndarray]] = []
    for option in source_options(project):
        parsed = parse_source(option.id)
        files = source_files(project, option.id)
        rate = _sample_rate(project, parsed.token, files)
        if rate is None:
            continue
        sources.append((option.id, files[0].bpm, rate, _source_beats(beats, files)))
    return _Timelines(beats=beats, fingerprint=beats_fingerprint(beats), sources=sources)


def _view(region: Region, lines: _Timelines | None) -> RegionView:
    if lines is None:
        return RegionView(**region.model_dump())
    changed = bool(region.beats_fingerprint) and region.beats_fingerprint != lines.fingerprint
    timeline = [_timeline_entry(s, b, r, bt, region) for s, b, r, bt in lines.sources]
    return RegionView(**region.model_dump(), analysis_changed=changed, timeline=timeline)


@router.get("/projects/{name}/regions", response_model=list[RegionView])
def list_regions(container: ContainerDep, name: str) -> list[RegionView]:
    project = _project(container, name)
    regions = _store(project).list()
    lines = _timelines(project) if regions else None
    return [_view(r, lines) for r in regions]


@router.post("/projects/{name}/regions", response_model=RegionView)
def create_region(container: ContainerDep, name: str, body: RegionInput) -> RegionView:
    project = _project(container, name)
    region = _store(project).create(body, _validated(project, body))
    return _view(region, _timelines(project))


@router.put("/projects/{name}/regions/{region_id}", response_model=RegionView)
def update_region(
    container: ContainerDep, name: str, region_id: str, body: RegionInput
) -> RegionView:
    project = _project(container, name)
    updated = _store(project).update(region_id, body, _validated(project, body))
    if updated is None:
        raise HTTPException(status_code=404, detail="Region not found.")
    return _view(updated, _timelines(project))


@router.post("/projects/{name}/regions/{region_id}/resolve", response_model=RegionView)
def resolve_region(
    container: ContainerDep, name: str, region_id: str, body: ResolveRequest
) -> RegionView:
    project = _project(container, name)
    store = _store(project)
    region = store.get(region_id)
    if region is None:
        raise HTTPException(status_code=404, detail="Region not found.")
    beats = _beats(project)
    start, end = region.start_beat, region.end_beat
    if (
        body.mode == "resnap"
        and region.anchor_start_seconds is not None
        and region.anchor_end_seconds is not None
    ):
        start = round(seconds_to_beat_position(beats, region.anchor_start_seconds), 6)
        end = round(seconds_to_beat_position(beats, region.anchor_end_seconds), 6)
    if start < 0 or end - start < MIN_SPAN_BEATS or end > len(beats) - 1:
        raise HTTPException(status_code=422, detail="Region does not fit the current beat grid.")
    updated = store.reanchor(region_id, start, end, _anchor_for(beats, start, end))
    if updated is None:
        raise HTTPException(status_code=404, detail="Region not found.")
    return _view(updated, _timelines(project))


@router.delete("/projects/{name}/regions/{region_id}", response_model=OkResponse)
def delete_region(container: ContainerDep, name: str, region_id: str) -> OkResponse:
    if not _store(_project(container, name)).delete(region_id):
        raise HTTPException(status_code=404, detail="Region not found.")
    return OkResponse()


@dataclass(frozen=True)
class _ExportPlan:
    source_token: str
    tempo: str
    bar_a: str
    bar_b: str
    tc: str
    span: str


def _cap(text: str, limit: int) -> str:
    return text[:limit].rstrip("-_")


def _export_name(plan: _ExportPlan, slug: str, stem: str, rate: int, start: int, end: int) -> str:
    suffix = (
        plan.source_token,
        plan.tempo,
        f"bars{plan.bar_a}-{plan.bar_b}",
        plan.span,
        plan.tc,
        f"s{start}-{end}",
        f"{(end - start) / rate:.3f}s",
        f"{rate}hz",
    )
    for limit in (40, 24, 12):
        name = "__".join((_cap(slug, limit), _cap(stem, limit), *suffix))
        if len(f"{name}.json".encode()) <= MAX_NAME_BYTES:
            return f"{name}.wav"
    raise ValueError("Export file name too long.")


def _export_target(project: Project, file_name: str) -> Path:
    target = _safe_child(project.regions_dir, file_name)
    if target is None:
        raise ValueError("Unsafe export file name.")
    return target


def _ascii(text: str) -> str:
    return text.encode("ascii", "replace").decode("ascii").replace("?", "_")


def _bar_token(position: float) -> str:
    return bar_beat_label(position).replace("+", "p")


def _tile_wav(target: Path, count: int) -> None:
    """Repeat the audio in *target* *count* times in-place, preserving the original subtype."""
    import soundfile

    info = soundfile.info(str(target))
    data, rate = soundfile.read(str(target), dtype="float32", always_2d=True)
    tiled: np.ndarray = np.tile(data, (count, 1))
    soundfile.write(str(target), tiled, rate, format="WAV", subtype=info.subtype)


def _embed_markers(
    target: Path,
    region: Region,
    plan: _ExportPlan,
    slug: str,
    stem: str,
    source_beats: np.ndarray,
    rate: int,
    first: int,
    warped_bpm: float | None,
    created: datetime,
    loop_count: int = 1,
) -> tuple[list[Marker], str | None]:
    import soundfile

    frames = soundfile.info(str(target)).frames
    base = list(region_markers(source_beats, region.start_beat, region.end_beat, rate))
    if loop_count > 1 and base:
        frames_per_loop = frames // loop_count
        MarkerCls = type(base[0])
        all_markers: list[Marker] = [
            MarkerCls(offset=m.offset + k * frames_per_loop, label=m.label, kind=m.kind)
            for k in range(loop_count)
            for m in base
        ]
    else:
        all_markers = base
    description = _ascii(
        f"{slug} | {stem} | {plan.source_token} | bars {plan.bar_a}-{plan.bar_b} | {plan.tc}"
    )[:250]
    try:
        ui_container.wav_metadata_writer().embed(
            target,
            WavMetadata(
                title=region.name,
                description=description,
                created=created,
                time_reference_samples=first,
                markers=tuple(all_markers),
                loop=region.loop and loop_count == 1,
                tempo_bpm=warped_bpm,
                beats=None,
            ),
        )
        if soundfile.info(str(target)).frames != frames:
            raise ValueError("Embedding changed the frame count.")
    except Exception as exc:
        return [], f"{target.name}: markers not embedded ({exc})"
    return all_markers, None


@router.post("/projects/{name}/regions/{region_id}/export", response_model=ExportResult)
def export_region(
    container: ContainerDep, name: str, region_id: str, body: ExportRequest
) -> ExportResult:
    project = _project(container, name)
    region = _store(project).get(region_id)
    if region is None:
        raise HTTPException(status_code=404, detail="Region not found.")
    beats = _beats(project)
    parsed, files = _resolve_source(project, body.source)
    wanted = body.stems or region.stems
    chosen = [f for f in files if f.stem.name in wanted] if wanted else files
    missing = [s for s in wanted if s not in {f.stem.name for f in files}]
    if missing or not chosen:
        raise HTTPException(
            status_code=400,
            detail=f"No {parsed.id} audio for: {', '.join(missing) or 'selection'}.",
        )
    warnings: list[str] = []
    try:
        source_beats = _source_beats(beats, files)
        start, end = beat_span_seconds(source_beats, region.start_beat, region.end_beat)
        project.regions_dir.mkdir(parents=True, exist_ok=True)
        slug = _single_underscore(slugify(region.name))
        rates = [_peaks_for(project, parsed.token, item.file).sample_rate for item in chosen]
        group_bpm = chosen[0].bpm
        tempo_bpm = group_bpm if group_bpm is not None else _median_bpm(project)
        plan = _ExportPlan(
            source_token=parsed.token,
            tempo="nobpm" if tempo_bpm is None else f"{tempo_bpm:.2f}bpm",
            bar_a=_bar_token(region.start_beat),
            bar_b=_bar_token(region.end_beat),
            tc=f"{timecode_token(start)}-{timecode_token(end)}",
            span=f"b{region.start_beat:.3f}-{region.end_beat:.3f}",
        )
        samples = [(seconds_to_sample(start, r), seconds_to_sample(end, r)) for r in rates]
        stems = [_single_underscore(item.stem.stem) for item in chosen]
        targets = [
            _export_target(project, _export_name(plan, slug, stem, rate, a, b))
            for stem, rate, (a, b) in zip(stems, rates, samples, strict=True)
        ]
        loop_count = max(1, body.loop_count)
        ui_container.extract_region().execute([c.file for c in chosen], start, end, targets)
        if loop_count > 1:
            for target in targets:
                _tile_wav(target, loop_count)
        created = datetime.now(UTC).replace(microsecond=0)
        exported_at = created.isoformat()
        fingerprint = beats_fingerprint(beats)
        for item, target, rate, (first, last), stem in zip(
            chosen, targets, rates, samples, stems, strict=True
        ):
            markers: list[Marker] = []
            if body.embed_markers:
                markers, warning = _embed_markers(
                    target,
                    region,
                    plan,
                    slug,
                    stem,
                    source_beats,
                    rate,
                    first,
                    group_bpm,
                    created,
                    loop_count,
                )
                if warning:
                    warnings.append(warning)
            manifest = RegionManifest(
                region_id=region.id,
                region_name=region.name,
                color=region.color,
                source=parsed.id,
                source_token=parsed.token,
                stem=item.stem.name,
                file=target.name,
                filename=target.name,
                bpm=item.bpm if item.bpm is not None else _median_bpm(project),
                sample_rate=rate,
                start_beat=region.start_beat,
                end_beat=region.end_beat,
                start_bar_beat=bar_beat_label(region.start_beat),
                end_bar_beat=bar_beat_label(region.end_beat),
                start_seconds=start,
                end_seconds=end,
                duration_seconds=(end - start) * loop_count,
                start_sample=first,
                end_sample=last,
                start_timecode=format_timecode(start),
                end_timecode=format_timecode(end),
                beats_fingerprint=fingerprint,
                exported_at=exported_at,
                markers_embedded=bool(markers),
                markers=[
                    ManifestMarker(offset=m.offset, label=m.label, kind=m.kind) for m in markers
                ],
                time_reference_samples=first,
                loop_count=loop_count,
            )
            target.with_suffix(".json").write_text(manifest.model_dump_json(indent=2))
    except HTTPException:
        raise
    except Exception as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    base = f"/projects/{project.name}/regions-files"
    return ExportResult(
        files=[ExportedFile(name=t.name, url=f"{base}/{t.name}") for t in targets],
        manifests=[
            ExportedFile(
                name=t.with_suffix(".json").name, url=f"{base}/{t.with_suffix('.json').name}"
            )
            for t in targets
        ],
        directory=str(project.regions_dir),
        warnings=warnings,
    )


@router.post("/projects/{name}/regions/{region_id}/mixdown", response_model=ExportResult)
def mixdown_region(
    container: ContainerDep, name: str, region_id: str, body: RegionMixRequest
) -> ExportResult:
    """Mix audible stems with their gains, trimmed to the region span, as a single WAV."""
    import soundfile

    project = _project(container, name)
    region = _store(project).get(region_id)
    if region is None:
        raise HTTPException(status_code=404, detail="Region not found.")
    beats = _beats(project)
    parsed, files = _resolve_source(project, body.source)
    _current_settings = container.user_settings.load(LOCAL_USER)

    mix_map = {m.stem: m for m in body.mix if m.gain != 0.0}
    chosen = [f for f in files if f.stem.name in mix_map]
    if not chosen:
        raise HTTPException(status_code=400, detail="No audible stems in mix.")

    source_beats = _source_beats(beats, files)
    start_s, end_s = beat_span_seconds(source_beats, region.start_beat, region.end_beat)
    rates = [_peaks_for(project, parsed.token, item.file).sample_rate for item in chosen]
    if len(set(rates)) > 1:
        raise HTTPException(status_code=400, detail="Sample-rate mismatch between stems.")
    rate = rates[0]
    first = seconds_to_sample(start_s, rate)
    last = seconds_to_sample(end_s, rate)
    n_frames = last - first

    arrays: list[np.ndarray] = []
    for item in chosen:
        try:
            data = np.asarray(
                soundfile.read(
                    str(item.file), dtype="float32", always_2d=True, start=first, stop=last
                )[0],
                dtype=np.float32,
            )
        except Exception as exc:
            raise HTTPException(
                status_code=400, detail=f"Cannot read {item.file.name}: {exc}"
            ) from exc
        if data.shape[0] < n_frames:
            data = np.vstack(
                [data, np.zeros((n_frames - data.shape[0], data.shape[1]), dtype=np.float32)]
            )

        # Apply compressor if present for this stem
        from infamous_audio.domain.compressor import apply_compressor
        from infamous_audio.ui.plugins import PluginStore

        _ps = PluginStore(project.path / "plugins.json")
        comp = _ps.get_compressor(item.stem.name)
        if comp is not None:
            data = apply_compressor(
                data,
                rate,
                comp.get("threshold_db", -24.0),
                comp.get("ratio", 2.0),
                comp.get("attack_ms", 10.0),
                comp.get("release_ms", 100.0),
                comp.get("makeup_db", 0.0),
                comp.get("wet_pct", 0.0),
            )

        mix = mix_map[item.stem.name]
        arrays.append(
            apply_pan(data, mix.pan, compensate_mono=_current_settings.mono_pan_compensation)
            * np.float32(mix.gain)
        )

    out_ch = max(a.shape[1] for a in arrays)
    mixed: np.ndarray = arrays[0].copy()
    if mixed.shape[1] < out_ch:
        mixed = np.repeat(mixed, out_ch, axis=1)
    for a in arrays[1:]:
        if a.shape[1] < out_ch:
            a = np.repeat(a, out_ch, axis=1)
        mixed = mixed + a

    loop_count = max(1, body.loop_count)
    if loop_count > 1:
        mixed = np.tile(mixed, (loop_count, 1))

    mixed = finalize_mix_bus(
        mixed,
        int(rate),
        mode=_current_settings.mix_render_mode,
        target_lufs=_current_settings.normalize_target_lufs,
        ceiling_db=_current_settings.normalize_peak_ceiling_db,
    )

    warnings: list[str] = []
    slug = _single_underscore(slugify(region.name))
    group_bpm = chosen[0].bpm
    tempo_bpm = group_bpm if group_bpm is not None else _median_bpm(project)
    plan = _ExportPlan(
        source_token=parsed.token,
        tempo="nobpm" if tempo_bpm is None else f"{tempo_bpm:.2f}bpm",
        bar_a=_bar_token(region.start_beat),
        bar_b=_bar_token(region.end_beat),
        tc=f"{timecode_token(start_s)}-{timecode_token(end_s)}",
        span=f"b{region.start_beat:.3f}-{region.end_beat:.3f}",
    )
    try:
        target_name = _export_name(plan, slug, "mix", rate, first, last)
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    target = _export_target(project, target_name)
    if target is None:
        raise HTTPException(status_code=400, detail="Unsafe export file name.")
    project.regions_dir.mkdir(parents=True, exist_ok=True)
    soundfile.write(str(target), mixed, rate, format="WAV", subtype="PCM_24")

    created = datetime.now(UTC).replace(microsecond=0)
    fingerprint = beats_fingerprint(beats)
    markers: list[Marker] = []
    if body.embed_markers:
        markers, warning = _embed_markers(
            target,
            region,
            plan,
            slug,
            "mix",
            source_beats,
            rate,
            first,
            group_bpm,
            created,
            loop_count,
        )
        if warning:
            warnings.append(warning)

    manifest = RegionManifest(
        region_id=region.id,
        region_name=region.name,
        color=region.color,
        source=parsed.id,
        source_token=parsed.token,
        stem="mix",
        file=target.name,
        filename=target.name,
        bpm=tempo_bpm,
        sample_rate=rate,
        start_beat=region.start_beat,
        end_beat=region.end_beat,
        start_bar_beat=bar_beat_label(region.start_beat),
        end_bar_beat=bar_beat_label(region.end_beat),
        start_seconds=start_s,
        end_seconds=end_s,
        duration_seconds=(end_s - start_s) * loop_count,
        start_sample=first,
        end_sample=last,
        start_timecode=format_timecode(start_s),
        end_timecode=format_timecode(end_s),
        beats_fingerprint=fingerprint,
        exported_at=created.isoformat(),
        markers_embedded=bool(markers),
        markers=[ManifestMarker(offset=m.offset, label=m.label, kind=m.kind) for m in markers],
        time_reference_samples=first,
        loop_count=loop_count,
    )
    target.with_suffix(".json").write_text(manifest.model_dump_json(indent=2))

    url_base = f"/projects/{project.name}/regions-files"
    return ExportResult(
        files=[ExportedFile(name=target.name, url=f"{url_base}/{target.name}")],
        manifests=[
            ExportedFile(
                name=target.with_suffix(".json").name,
                url=f"{url_base}/{target.with_suffix('.json').name}",
            )
        ],
        directory=str(project.regions_dir),
        warnings=warnings,
    )


def _single_underscore(text: str) -> str:
    return re.sub(r"_{2,}", "_", text)


def _median_bpm(project: Project) -> float | None:
    try:
        value = json.loads(project.beats_path.read_text()).get("median_bpm")
    except (OSError, ValueError, AttributeError):
        return None
    return float(value) if isinstance(value, int | float) else None


_BOUNCE_RE = re.compile(r"^(?:.+__)?bounce_(\d+)\.wav$")


def _next_bounce_version(mixdowns_dir: Path) -> int:
    nums: list[int] = []
    if mixdowns_dir.exists():
        for p in mixdowns_dir.iterdir():
            m = _BOUNCE_RE.match(p.name)
            if m:
                nums.append(int(m.group(1)))
    return max(nums, default=0) + 1


_BOUNCE_SOURCE_RE = re.compile(r"^warped-(\d+(?:\.\d+)?)bpm$")


def _source_label_from_token(token: str) -> str:
    if token == "original":
        return "Original"
    m = _BOUNCE_SOURCE_RE.match(token)
    if m:
        return f"Warped · {float(m.group(1)):g} BPM"
    return token


def _bounce_filename(
    project_slug: str, source_token: str, tempo_bpm: float | None, version: int
) -> str:
    tempo = "nobpm" if tempo_bpm is None else f"{tempo_bpm:.2f}bpm"
    return f"{project_slug}__{source_token}__{tempo}__bounce_{version:03d}.wav"


# new format: {slug}__{source}__{tempo}__bounce_{NNN}.wav
_BOUNCE_META_RE = re.compile(r"^.+__(.+?)__(?:nobpm|(\d+(?:\.\d+)?)bpm)__bounce_(\d+)\.wav$")


def _bounce_meta(name: str) -> tuple[int, str, float | None]:
    """Return (version, source_label, bpm) from a bounce filename."""
    m = _BOUNCE_META_RE.match(name)
    if m:
        token, bpm_str, ver_str = m.group(1), m.group(2), m.group(3)
        bpm = float(bpm_str) if bpm_str else None
        return int(ver_str), _source_label_from_token(token), bpm
    old = re.match(r"^bounce_(\d+)\.wav$", name)
    if old:
        return int(old.group(1)), "Original", None
    return 0, "", None


@router.post("/projects/{name}/waveforms/bounce", response_model=BounceResult)
def bounce_mix(container: ContainerDep, name: str, body: BounceRequest) -> BounceResult:
    """Mix audible stems with their gains, save to mixdowns/, and return the file info."""
    import soundfile

    project = _project(container, name)
    parsed, files = _resolve_source(project, body.source)
    _current_settings = container.user_settings.load(LOCAL_USER)

    mix_map = {m.stem: m for m in body.mix if m.gain != 0.0}
    if not mix_map:
        raise HTTPException(status_code=400, detail="No audible stems in mix.")

    arrays: list[np.ndarray] = []
    rate: int | None = None

    for item in files:
        mix = mix_map.get(item.stem.name)
        if mix is None:
            continue
        src = item.file
        try:
            read_result = soundfile.read(str(src), dtype="float32", always_2d=True)
        except Exception as exc:
            raise HTTPException(
                status_code=400, detail=f"Cannot read {item.file.name}: {exc}"
            ) from exc
        data: np.ndarray = np.asarray(read_result[0], dtype=np.float32)
        sr = int(read_result[1])
        if rate is None:
            rate = sr
        elif sr != rate:
            raise HTTPException(
                status_code=400,
                detail=f"Sample rate mismatch: {item.file.name} is {sr} Hz, expected {rate} Hz.",
            )

        # Apply compressor if present for this stem
        from infamous_audio.domain.compressor import apply_compressor
        from infamous_audio.ui.plugins import PluginStore

        _ps = PluginStore(project.path / "plugins.json")
        comp = _ps.get_compressor(item.stem.name)
        if comp is not None:
            data = apply_compressor(
                data,
                sr,
                comp.get("threshold_db", -24.0),
                comp.get("ratio", 2.0),
                comp.get("attack_ms", 10.0),
                comp.get("release_ms", 100.0),
                comp.get("makeup_db", 0.0),
                comp.get("wet_pct", 0.0),
            )

        arrays.append(
            apply_pan(data, mix.pan, compensate_mono=_current_settings.mono_pan_compensation)
            * np.float32(mix.gain)
        )

    if not arrays or rate is None:
        raise HTTPException(status_code=400, detail="No audio loaded for bounce.")

    out_ch = max(a.shape[1] for a in arrays)
    max_len = max(a.shape[0] for a in arrays)
    padded: list[np.ndarray] = []
    for a in arrays:
        if a.shape[1] < out_ch:
            a = np.repeat(a, out_ch, axis=1)
        if a.shape[0] < max_len:
            a = np.vstack([a, np.zeros((max_len - a.shape[0], out_ch), dtype=np.float32)])
        padded.append(a)

    mixed: np.ndarray = padded[0].copy()
    for a in padded[1:]:
        mixed = mixed + a

    mixed = finalize_mix_bus(
        mixed,
        int(rate),
        mode=_current_settings.mix_render_mode,
        target_lufs=_current_settings.normalize_target_lufs,
        ceiling_db=_current_settings.normalize_peak_ceiling_db,
    )

    project.mixdowns_dir.mkdir(parents=True, exist_ok=True)
    version = _next_bounce_version(project.mixdowns_dir)
    bpm = files[0].bpm if files else None
    if bpm is None:
        bpm = _median_bpm(project)
    project_slug = _single_underscore(slugify(project.name))
    filename = _bounce_filename(project_slug, parsed.token, bpm, version)
    target = project.mixdowns_dir / filename
    soundfile.write(str(target), mixed, rate, format="WAV", subtype="PCM_24")

    return BounceResult(
        name=filename,
        url=f"/projects/{project.name}/mixdowns/{filename}",
        directory=str(project.mixdowns_dir),
        version=version,
        source_label=_source_label_from_token(parsed.token),
        bpm=bpm,
    )


@router.get("/projects/{name}/mixdowns", response_model=list[BounceResult])
def list_mixdowns(container: ContainerDep, name: str) -> list[BounceResult]:
    project = _project(container, name)
    d = project.mixdowns_dir
    if not d.exists():
        return []
    files = sorted(
        (p for p in d.iterdir() if p.is_file() and _BOUNCE_RE.match(p.name)),
        key=lambda p: p.name,
        reverse=True,
    )
    results: list[BounceResult] = []
    for p in files:
        ver, src_label, bpm = _bounce_meta(p.name)
        results.append(
            BounceResult(
                name=p.name,
                url=f"/projects/{project.name}/mixdowns/{p.name}",
                directory=str(d),
                version=ver,
                source_label=src_label,
                bpm=bpm,
            )
        )
    return results


@router.get("/projects/{name}/mixdowns/{filename}")
def download_mixdown(container: ContainerDep, name: str, filename: str) -> FileResponse:
    project = _project(container, name)
    target = _safe_child(project.mixdowns_dir, filename)
    if target is None or not target.is_file():
        raise HTTPException(status_code=404, detail="File not found.")
    return FileResponse(str(target), media_type="audio/wav", filename=filename)


@router.get("/projects/{name}/regions-files/{filename}")
def download_region_file(container: ContainerDep, name: str, filename: str) -> FileResponse:
    project = _project(container, name)
    if _safe_child(project.regions_dir, filename) is None:
        raise HTTPException(status_code=404, detail="File not found.")
    sidecar = filename.endswith(".json")
    for artifact in project.artifacts("regions"):
        target = artifact.path.with_suffix(".json") if sidecar else artifact.path
        if target.name == filename and target.is_file():
            media = "application/json" if sidecar else "audio/wav"
            return FileResponse(str(target), media_type=media, filename=filename)
    raise HTTPException(status_code=404, detail="File not found.")


@router.get("/projects/{name}/waveforms/compressor/{stem}")
def get_compressor_settings(container: ContainerDep, name: str, stem: str) -> dict[str, Any]:
    """Return compressor settings and history for a stem."""
    project = _project(container, name)
    store = _plugin_store(project)
    current = store.get_compressor(stem)
    history = store.get_history(stem)
    return {"current": current, "history": history}


class CompressorSettings(BaseModel):
    model: str = "vca"
    threshold_db: float = Field(ge=-60.0, le=0.0)
    ratio: float = Field(ge=1.0, le=20.0)
    attack_ms: float = Field(ge=0.1, le=100.0)
    release_ms: float = Field(ge=10.0, le=1000.0)
    makeup_db: float = Field(ge=0.0, le=24.0)
    wet_pct: float = Field(ge=0.0, le=100.0)
    preset: str | None = None
    history: list[dict[str, Any]] | None = None


@router.post("/projects/{name}/waveforms/compressor/{stem}")
def set_compressor_settings(
    container: ContainerDep, name: str, stem: str, body: CompressorSettings
) -> dict[str, Any]:
    """Save compressor settings for a stem."""
    project = _project(container, name)
    store = _plugin_store(project)
    current = body.model_dump(exclude={"history"})
    store.set_compressor(stem, current)
    if body.history is not None:
        store.set_history(stem, body.history)
    return {"ok": True}


@router.delete("/projects/{name}/waveforms/compressor/{stem}")
def remove_compressor_settings(container: ContainerDep, name: str, stem: str) -> dict[str, Any]:
    """Remove compressor settings for a stem."""
    project = _project(container, name)
    store = _plugin_store(project)
    store.remove_compressor(stem)
    return {"ok": True}
