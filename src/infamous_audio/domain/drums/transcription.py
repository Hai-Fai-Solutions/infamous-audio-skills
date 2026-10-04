"""From a kit recording to drum strokes, and from strokes to a MIDI track."""

from __future__ import annotations

from collections import Counter
from collections.abc import Mapping, Sequence
from dataclasses import dataclass

import numpy as np

from infamous_audio.domain.drums.classify import classify_hits, hit_velocities
from infamous_audio.domain.drums.cymbals import (
    SAME_HIT_SECONDS,
    ClosedPassage,
    closed_passages,
    find_crashes,
    find_hat_strokes,
)
from infamous_audio.domain.drums.hits import detect_hits, measure_hits
from infamous_audio.domain.drums.kit import DrumPiece, Stroke
from infamous_audio.domain.grid import BeatGrid, QuantizeReport, quantize_report, refine_anchor
from infamous_audio.domain.midi import (
    DRUM_CHANNEL,
    Note,
    Song,
    Track,
    constant_tempo,
    seconds_to_tick,
)
from infamous_audio.domain.signal import MonoSignal
from infamous_audio.domain.spectrum import Spectrogram

DRUM_NOTE_TICKS = 60


@dataclass(frozen=True)
class DrumTranscription:
    strokes: list[Stroke]
    grid: BeatGrid
    snare_hz: float
    crashes: list[Stroke]
    hat_on_beat_slots: int
    hat_off_beat_slots: int
    hat_decay_db: np.ndarray
    closed_hat_passages: list[ClosedPassage]

    def counts(self) -> Counter[DrumPiece]:
        return Counter(stroke.piece for stroke in self.strokes)


def transcribe_drums(
    spectrogram: Spectrogram, signal: MonoSignal, bpm: float, rough_first_beat: float
) -> DrumTranscription:
    hits = measure_hits(spectrogram, signal, detect_hits(spectrogram))
    pieces, snare_hz = classify_hits(hits)
    velocities = hit_velocities(hits, pieces)
    drum_strokes = [
        Stroke(float(time), DrumPiece(int(piece)), int(velocity))
        for time, piece, velocity in zip(hits.times, pieces, velocities, strict=True)
    ]

    backbone = hits.times[np.isin(pieces, (DrumPiece.KICK, DrumPiece.SNARE))]
    grid = BeatGrid(bpm, refine_anchor(backbone, bpm, rough_first_beat))
    crashes = find_crashes(spectrogram, hits.times)
    hats = find_hat_strokes(spectrogram, grid, signal.duration, drum_strokes, crashes)

    cymbals = hats.strokes + crashes
    kept = [stroke for stroke in drum_strokes if not _explained_by_cymbal(stroke, cymbals)]
    return DrumTranscription(
        strokes=kept + cymbals,
        grid=grid,
        snare_hz=snare_hz,
        crashes=crashes,
        hat_on_beat_slots=hats.on_beat_slots,
        hat_off_beat_slots=hats.off_beat_slots,
        hat_decay_db=hats.decay_db,
        closed_hat_passages=closed_passages(hats.strokes),
    )


def _explained_by_cymbal(stroke: Stroke, cymbals: Sequence[Stroke]) -> bool:
    """An unidentified hit right where a cymbal stroke was found is that cymbal."""
    if stroke.piece != DrumPiece.UNCERTAIN:
        return False
    return any(abs(stroke.time - cymbal.time) < SAME_HIT_SECONDS for cymbal in cymbals)


def render_drum_song(
    transcription: DrumTranscription, note_map: Mapping[int, int], quantize: bool
) -> tuple[Song, QuantizeReport | None]:
    """Write strokes as GM notes, moved through `note_map` for samplers laid out differently."""
    grid = transcription.grid
    hits = [
        (s.time, note_map.get(int(s.piece), int(s.piece)), s.velocity)
        for s in transcription.strokes
    ]
    if quantize:
        placed = _snap_to_sixteenths(hits, grid)
        report = quantize_report(grid, [time for time, _, _ in hits], len(placed))
    else:
        placed = [
            (seconds_to_tick(time, grid.bpm), pitch, velocity) for time, pitch, velocity in hits
        ]
        report = None
    notes = tuple(
        Note(tick, tick + DRUM_NOTE_TICKS, pitch, velocity) for tick, pitch, velocity in placed
    )
    song = Song("Tempo", (constant_tempo(grid.bpm),), (Track("Drums (GM)", DRUM_CHANNEL, notes),))
    return song, report


def _snap_to_sixteenths(
    hits: list[tuple[float, int, int]], grid: BeatGrid
) -> list[tuple[int, int, int]]:
    """When two hits of one piece land on the same sixteenth, the louder one stays."""
    loudest: dict[tuple[int, int], int] = {}
    for time, pitch, velocity in hits:
        tick = grid.sixteenth_tick(grid.nearest_sixteenth(time))
        if tick >= 0 and loudest.get((tick, pitch), 0) < velocity:
            loudest[(tick, pitch)] = velocity
    return [(tick, pitch, velocity) for (tick, pitch), velocity in loudest.items()]
