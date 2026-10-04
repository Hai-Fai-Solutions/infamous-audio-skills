"""From a pitch track of a bass line to notes, and from notes to a MIDI track."""

from __future__ import annotations

from collections import Counter
from dataclasses import dataclass

import numpy as np
from scipy.ndimage import median_filter

from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.grid import BeatGrid, QuantizeReport, quantize_report
from infamous_audio.domain.midi import Note, Song, Track, constant_tempo, seconds_to_tick
from infamous_audio.domain.signal import to_db

PICKED_BASS_PROGRAM = 34  # General MIDI "Electric Bass (pick)", counted from zero
BASS_CHANNEL = 0
MIN_NOTE_SECONDS = 0.05
BLIP_FILTER_FRAMES = 7  # about 40 ms at the tracker's frame rate
_UNVOICED = -1
_NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]


@dataclass(frozen=True)
class PitchTrack:
    """Fundamental frequency per analysis frame; `voiced` marks frames that hold a pitch."""

    frequency: np.ndarray
    voiced: np.ndarray
    sample_rate: int
    hop: int

    @property
    def seconds_per_frame(self) -> float:
        return self.hop / self.sample_rate

    def frames(self, seconds: float) -> int:
        return int(seconds / self.seconds_per_frame)

    def time(self, frame: int) -> float:
        return float(frame * self.hop / self.sample_rate)


@dataclass(frozen=True)
class BassNote:
    start: float
    end: float
    pitch: int
    velocity: int

    @property
    def length(self) -> float:
        return self.end - self.start


@dataclass(frozen=True)
class BassTranscription:
    notes: list[BassNote]
    tuning_cents: float
    tuning_spread_cents: float
    voiced_share: float
    notes_from_reattacks: int

    def pitch_counts(self) -> Counter[int]:
        return Counter(note.pitch for note in self.notes)

    @property
    def median_note_seconds(self) -> float:
        return float(np.median([note.length for note in self.notes]))


def pitch_name(pitch: int) -> str:
    """Scientific pitch name, where MIDI 60 is C4."""
    return f"{_NOTE_NAMES[pitch % 12]}{pitch // 12 - 1}"


def transcribe_bass(
    track: PitchTrack, attack_frames: np.ndarray, loudness: np.ndarray
) -> BassTranscription:
    """Held pitches become notes; attacks inside a held pitch split it into repeated notes."""
    if not track.voiced.any():
        raise AudioWorkflowError("no pitched notes found in the bass track")
    semitones = 69 + 12 * np.log2(np.where(track.voiced, track.frequency, np.nan) / 440.0)
    cents = (semitones - np.round(semitones))[track.voiced] * 100
    tuning = float(np.median(cents))

    labels = np.where(track.voiced, np.round(semitones - tuning / 100), _UNVOICED).astype(int)
    labels = median_filter(labels, size=BLIP_FILTER_FRAMES, mode="nearest")
    held = _held_pitches(labels, track)

    spans = [span for run in held for span in _split_at_attacks(run, attack_frames, track)]
    if not spans:
        raise AudioWorkflowError("no pitched notes found in the bass track")
    velocities = _velocities(spans, loudness, track)
    last_frame = len(track.frequency) - 1
    notes = [
        BassNote(track.time(start), track.time(min(end, last_frame)), int(pitch), int(velocity))
        for (start, end, pitch), velocity in zip(spans, velocities, strict=True)
    ]
    return BassTranscription(
        notes=notes,
        tuning_cents=tuning,
        tuning_spread_cents=float(np.percentile(np.abs(cents - tuning), 75)),
        voiced_share=float(track.voiced.mean()),
        notes_from_reattacks=len(spans) - len(held),
    )


def _held_pitches(labels: np.ndarray, track: PitchTrack) -> list[tuple[int, int, int]]:
    """Runs of one pitch that last long enough to be a note, as (start frame, end frame, pitch)."""
    changes = np.flatnonzero(np.diff(labels)) + 1
    starts, ends = np.r_[0, changes], np.r_[changes, len(labels)]
    return [
        (start, end, labels[start])
        for start, end in zip(starts, ends, strict=True)
        if labels[start] != _UNVOICED
        and (end - start) * track.seconds_per_frame >= MIN_NOTE_SECONDS
    ]


def _split_at_attacks(
    run: tuple[int, int, int], attack_frames: np.ndarray, track: PitchTrack
) -> list[tuple[int, int, int]]:
    start, end, pitch = run
    earliest, latest = start + track.frames(0.06), end - track.frames(0.05)
    cuts = [start] + [int(frame) for frame in attack_frames if earliest < frame < latest] + [end]
    return [(a, b, pitch) for a, b in zip(cuts[:-1], cuts[1:], strict=True)]


def _velocities(
    spans: list[tuple[int, int, int]], loudness: np.ndarray, track: PitchTrack
) -> np.ndarray:
    """Velocity follows the level in the first 50 ms of each note."""
    attack = max(1, track.frames(0.05))
    level = to_db(
        np.array([float(loudness[start : start + attack].max()) for start, _, _ in spans])
    )
    quiet, loud = np.percentile(level, 5), np.percentile(level, 95)
    result: np.ndarray = np.clip(50 + (level - quiet) / (loud - quiet + 1e-9) * 65, 35, 127).astype(
        int
    )
    return result


def render_bass_song(
    transcription: BassTranscription, bpm: float, grid: BeatGrid | None
) -> tuple[Song, QuantizeReport | None]:
    """Write the notes at their played times, or snapped to sixteenths when a grid is given."""
    if grid is None:
        notes, report = _as_played(transcription.notes, bpm), None
    else:
        notes = _snap_to_sixteenths(transcription.notes, grid)
        report = quantize_report(grid, [note.start for note in transcription.notes], len(notes))
    track = Track("Bass", BASS_CHANNEL, tuple(notes), program=PICKED_BASS_PROGRAM)
    return Song("Tempo", (constant_tempo(bpm),), (track,)), report


def _as_played(notes: list[BassNote], bpm: float) -> list[Note]:
    rendered = []
    for note in notes:
        start = seconds_to_tick(note.start, bpm)
        end = max(start + 10, seconds_to_tick(note.end, bpm) - 5)
        rendered.append(Note(start, end, note.pitch, note.velocity))
    return rendered


def _snap_to_sixteenths(notes: list[BassNote], grid: BeatGrid) -> list[Note]:
    """One note at a time: the louder note wins a shared start, and notes end at the next start."""
    by_start: dict[int, Note] = {}
    for note in notes:
        first = grid.nearest_sixteenth(note.start)
        last = max(first + 1, grid.nearest_sixteenth(note.end))
        start = grid.sixteenth_tick(first)
        if start >= 0 and (start not in by_start or by_start[start].velocity < note.velocity):
            by_start[start] = Note(start, grid.sixteenth_tick(last), note.pitch, note.velocity)
    starts = sorted(by_start)
    snapped = []
    for position, start in enumerate(starts):
        placed = by_start[start]
        end = (
            min(placed.end_tick, starts[position + 1])
            if position + 1 < len(starts)
            else placed.end_tick
        )
        snapped.append(Note(start, end, placed.pitch, placed.velocity))
    return snapped
