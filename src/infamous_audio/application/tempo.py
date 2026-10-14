"""Use cases around the tempo of a take: analyze, compare, warp, tempo map, verify."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

import numpy as np

from infamous_audio.application.ports import (
    AudioFiles,
    BeatsRepository,
    BeatTracker,
    MidiFiles,
    SignalAnalyzer,
    TimeStretcher,
    WarpRecord,
    WarpRecordStore,
)
from infamous_audio.domain import beats as beat_rules
from infamous_audio.domain.audio_formats import WRITABLE_SUFFIXES
from infamous_audio.domain.beats import DetectedBeats, GridFit, SuspectInterval
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.pitch import Pitch, WarpedName
from infamous_audio.domain.signal import AudioClip, AudioInfo, MonoSignal, sum_signals, to_db
from infamous_audio.domain.speed import (
    PROFILE_FRAMES_PER_SECOND,
    SpeedMatch,
    match_onset_profiles,
    speed_candidates,
)
from infamous_audio.domain.tempo_map import TempoMap, build_tempo_map
from infamous_audio.domain.time_map import TimeMap, build_time_map, identity_time_map

ANALYSIS_TIGHTNESS = 300  # hold the tempo steady through fills when mapping a take
VERIFY_TIGHTNESS = 100  # follow the audio closely when checking a result
ACTIVE_WITHIN_DB_OF_PEAK = 30


def _mix(audio: AudioFiles, files: Sequence[Path]) -> MonoSignal:
    return sum_signals([audio.read_mono(path) for path in files])


# --- analyze -------------------------------------------------------------------------------


@dataclass(frozen=True)
class TrackSummary:
    name: str
    sample_rate: int
    duration: float
    peak_db: float
    rms_db: float
    active_from: float
    active_to: float


@dataclass(frozen=True)
class TakeAnalysis:
    tracks: list[TrackSummary]
    beats: DetectedBeats
    tempo_estimate: float
    window_tempos: list[tuple[float, float]]
    max_drift_ms: float
    suspects: list[SuspectInterval]


class AnalyzeTake:
    def __init__(
        self,
        audio: AudioFiles,
        analyzer: SignalAnalyzer,
        tracker: BeatTracker,
        repository: BeatsRepository,
    ):
        self._audio, self._analyzer, self._tracker, self._repository = (
            audio,
            analyzer,
            tracker,
            repository,
        )

    def execute(
        self, files: Sequence[Path], beats_path: Path, bpm_hint: float | None
    ) -> TakeAnalysis:
        signals = [self._audio.read_mono(path) for path in files]
        tracks = [
            self._summarize(path, signal) for path, signal in zip(files, signals, strict=True)
        ]
        mix = sum_signals(signals)
        tracked = self._tracker.track(mix, bpm_hint, ANALYSIS_TIGHTNESS)
        beats = DetectedBeats(
            tuple(str(path) for path in files), mix.sample_rate, mix.duration, tracked.times
        )
        self._repository.save(beats, beats_path)
        return TakeAnalysis(
            tracks=tracks,
            beats=beats,
            tempo_estimate=tracked.tempo_estimate,
            window_tempos=beat_rules.window_tempos(beats.times),
            max_drift_ms=beat_rules.max_drift_ms(beats.times),
            suspects=beat_rules.suspect_intervals(beats.times),
        )

    def _summarize(self, path: Path, signal: MonoSignal) -> TrackSummary:
        hop = 2048
        level = to_db(self._analyzer.loudness(signal, frame_length=4096, hop=hop))
        active = np.where(level > level.max() - ACTIVE_WITHIN_DB_OF_PEAK)[0]
        return TrackSummary(
            name=path.name,
            sample_rate=signal.sample_rate,
            duration=signal.duration,
            peak_db=float(to_db(np.abs(signal.samples).max())),
            rms_db=float(to_db(np.sqrt(np.mean(signal.samples**2)))),
            active_from=float(active[0] * hop / signal.sample_rate),
            active_to=float(active[-1] * hop / signal.sample_rate),
        )


# --- compare -------------------------------------------------------------------------------


class CompareSpeed:
    """Is a reference (say, a mixdown) the same take, played at the wrong sample rate?"""

    def __init__(self, audio: AudioFiles, analyzer: SignalAnalyzer):
        self._audio, self._analyzer = audio, analyzer

    def execute(self, reference: Path, files: Sequence[Path]) -> list[SpeedMatch]:
        ref = self._audio.read_mono(reference)
        ref_profile = self._analyzer.onset_profile(
            ref.samples, ref.sample_rate, PROFILE_FRAMES_PER_SECOND
        )
        take = _mix(self._audio, files)
        matches = []
        for candidate in speed_candidates(take.sample_rate):
            profile = self._analyzer.onset_profile(
                take.samples, candidate.assumed_sample_rate, PROFILE_FRAMES_PER_SECOND
            )
            correlation, offset = match_onset_profiles(ref_profile, profile)
            speed = candidate.assumed_sample_rate / take.sample_rate
            matches.append(SpeedMatch(candidate.label, speed, correlation, offset))
        return matches


# --- verify --------------------------------------------------------------------------------


class VerifyGrid:
    def __init__(self, audio: AudioFiles, tracker: BeatTracker):
        self._audio, self._tracker = audio, tracker

    def execute(self, files: Sequence[Path], bpm: float) -> GridFit:
        tracked = self._tracker.track(_mix(self._audio, files), bpm, VERIFY_TIGHTNESS)
        return beat_rules.fit_to_grid(tracked.times, bpm)


# --- warp ----------------------------------------------------------------------------------


@dataclass(frozen=True)
class StereoPairCheck:
    left: str
    right: str
    correlation_before: float
    correlation_after: float


@dataclass(frozen=True)
class WarpResult:
    target_bpm: float | None
    time_map: TimeMap
    outputs: list[Path]
    lengths_identical: bool
    stereo_pairs: list[StereoPairCheck]
    grid_fit: GridFit | None
    pitch: Pitch = Pitch.NONE


class WarpTake:
    """Stretch every track of a take to one tempo, all following the same time map."""

    def __init__(
        self,
        audio: AudioFiles,
        stretcher: TimeStretcher,
        repository: BeatsRepository,
        verify: VerifyGrid,
        records: WarpRecordStore,
    ):
        self._audio, self._stretcher, self._repository, self._verify, self._records = (
            audio,
            stretcher,
            repository,
            verify,
            records,
        )

    def execute(
        self,
        beats_path: Path,
        files: Sequence[Path],
        output_dir: Path,
        target_bpm: float | None,
        stereo_pairs: Sequence[tuple[Path, Path]],
        beats_per_anchor: int,
        pitch: Pitch = Pitch.NONE,
        keep_tempo: bool = False,
    ) -> WarpResult:
        if keep_tempo and target_bpm is not None:
            raise AudioWorkflowError("--keep-tempo cannot be combined with a target tempo")
        if keep_tempo and pitch.is_zero:
            raise AudioWorkflowError("--keep-tempo needs a pitch shift, or nothing would change")
        reference = self._require_sample_locked(files)
        bpm: float | None = None
        if keep_tempo:
            time_map = identity_time_map(reference.sample_rate, reference.frames)
        else:
            beats = self._repository.load(beats_path)
            bpm = target_bpm or round(beats.median_bpm)
            time_map = build_time_map(
                beats.times, bpm, reference.sample_rate, reference.frames, beats_per_anchor
            )
        output_dir.mkdir(parents=True, exist_ok=True)

        def target(path: Path) -> Path:
            suffix = path.suffix
            if suffix.lower() not in WRITABLE_SUFFIXES:
                suffix = ".wav"
            return output_dir / (WarpedName(path.stem, bpm, pitch).format() + suffix)

        def record(path: Path) -> None:
            self._records.save(WarpRecord(path.stem, bpm, pitch, datetime.now()), target(path))

        paired = {path for pair in stereo_pairs for path in pair}
        outputs = []
        for path in (p for p in files if p not in paired):
            stretched = self._stretcher.stretch(
                self._audio.read_clip(path), time_map, linked_stereo=False, pitch=pitch
            )
            self._audio.write_clip(target(path), stretched)
            record(path)
            outputs.append(target(path))
        checks = []
        for left, right in stereo_pairs:
            checks.append(
                self._warp_pair(left, right, target(left), target(right), time_map, pitch)
            )
            record(left)
            record(right)
            outputs += [target(left), target(right)]

        lengths = {self._audio.info(path).frames for path in outputs}
        grid_fit = None if bpm is None else self._verify.execute(outputs, bpm)
        return WarpResult(bpm, time_map, outputs, len(lengths) == 1, checks, grid_fit, pitch)

    def _require_sample_locked(self, files: Sequence[Path]) -> AudioInfo:
        reference = self._audio.info(files[0])
        for path in files[1:]:
            info = self._audio.info(path)
            if (info.sample_rate, info.frames) != (reference.sample_rate, reference.frames):
                raise AudioWorkflowError(
                    f"{path} differs in length or sample rate; tracks must be sample-locked "
                    "to share a time map"
                )
        return reference

    def _warp_pair(
        self,
        left: Path,
        right: Path,
        left_out: Path,
        right_out: Path,
        time_map: TimeMap,
        pitch: Pitch,
    ) -> StereoPairCheck:
        """A stereo pair goes through the stretcher as one linked clip, or its image smears."""
        left_clip, right_clip = self._audio.read_clip(left), self._audio.read_clip(right)
        l_in, r_in = left_clip.samples[:, 0], right_clip.samples[:, 0]
        pair = AudioClip(np.stack([l_in, r_in], axis=1), left_clip.sample_rate, left_clip.encoding)
        stretched = self._stretcher.stretch(pair, time_map, linked_stereo=True, pitch=pitch)
        l_out, r_out = stretched.samples[:, 0], stretched.samples[:, 1]
        self._audio.write_clip(left_out, AudioClip(l_out[:, None], pair.sample_rate, pair.encoding))
        self._audio.write_clip(
            right_out, AudioClip(r_out[:, None], pair.sample_rate, pair.encoding)
        )
        return StereoPairCheck(
            left.name,
            right.name,
            float(np.corrcoef(l_in, r_in)[0, 1]),
            float(np.corrcoef(l_out, r_out)[0, 1]),
        )


# --- tempo map -----------------------------------------------------------------------------


class ExportTempoMap:
    def __init__(self, repository: BeatsRepository, midi: MidiFiles):
        self._repository, self._midi = repository, midi

    def execute(
        self, beats_path: Path, output: Path, pickup_quarters: int, beats_per_change: int
    ) -> TempoMap:
        beats = self._repository.load(beats_path)
        tempo_map = build_tempo_map(beats.times, pickup_quarters, beats_per_change)
        self._midi.write(tempo_map.song, output)
        return tempo_map
