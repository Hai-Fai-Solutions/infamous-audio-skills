"""Cymbals: crashes from sustained level jumps, hi-hat strokes from the eighth-note grid."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass

import numpy as np
from scipy.signal import find_peaks

from infamous_audio.domain.drums.kit import PITCHED_DRUMS, DrumPiece, Stroke
from infamous_audio.domain.grid import BeatGrid
from infamous_audio.domain.spectrum import Spectrogram, running_mean

CRASH_STEP_DB = 8.0
OPEN_HAT_MAX_DECAY_DB = 11.0
SAME_HIT_SECONDS = 0.06
CLOSED_PASSAGE_MIN_STROKES = 3


@dataclass(frozen=True)
class ClosedPassage:
    start: float
    end: float
    strokes: int


@dataclass(frozen=True)
class HatPart:
    strokes: list[Stroke]
    on_beat_slots: int
    off_beat_slots: int
    decay_db: np.ndarray  # per stroke: how far the hat has died away before the next one


def find_crashes(spectrogram: Spectrogram, hit_times: np.ndarray) -> list[Stroke]:
    """A crash makes the cymbal band jump and stay up for half a second; a hat does not."""
    level = spectrogram.band_level_db(4000, 14000)
    mean = running_mean(level)
    frame = np.arange(len(level))
    frames = spectrogram.frames
    after = mean(frame + frames(0.12), frame + frames(0.6))
    step = after - mean(frame - frames(0.5), frame - frames(0.05))
    peaks, _ = find_peaks(step, height=CRASH_STEP_DB, distance=frames(0.7), prominence=2.0)
    loud_enough = np.percentile(level, 50) + 2
    crashes = []
    for peak in (p for p in peaks if after[p] >= loud_enough):
        time: float = float(peak) / spectrogram.frames_per_second
        nearby = hit_times[(hit_times > time - 0.15) & (hit_times < time + 0.15)]
        if len(nearby):
            time = float(nearby[np.argmin(np.abs(nearby - time))])
        crashes.append(Stroke(time, DrumPiece.CRASH, int(np.clip(70 + 3 * step[peak], 80, 127))))
    return crashes


def find_hat_strokes(
    spectrogram: Spectrogram,
    grid: BeatGrid,
    duration: float,
    drum_strokes: Sequence[Stroke],
    crashes: Sequence[Stroke],
) -> HatPart:
    """A stroke on every eighth-note slot that shows a cymbal onset.

    Off-beat slots that coincide with a snare or tom are skipped, since the drum itself
    explains the onset. Each stroke is open if it still rings just before the next one.
    """
    flux = spectrogram.flux(7000, 16000)
    threshold = np.percentile(flux, 90)
    slots = _slots_with_onset(spectrogram, grid, duration, flux, threshold, drum_strokes)
    if not slots:
        return HatPart([], 0, 0, np.array([]))

    air = spectrogram.band_level_db(8000, 16000)
    strong_onset = np.percentile([strength for _, _, strength in slots], 90)
    frames = spectrogram.frames
    strokes, decays = [], []
    for position, (slot, time, strength) in enumerate(slots):
        is_last = position + 1 == len(slots)
        gap = (
            grid.beat if is_last else min((slots[position + 1][0] - slot) * grid.eighth, grid.beat)
        )
        start = frames(time)
        peak = air[start : start + frames(0.03)].max()
        decay = peak - air[start + frames(0.55 * gap) : start + frames(0.9 * gap)].mean()
        if any(abs(time - crash.time) < 0.09 for crash in crashes):
            continue
        decays.append(decay)
        piece = DrumPiece.OPEN_HAT if decay < OPEN_HAT_MAX_DECAY_DB else DrumPiece.CLOSED_HAT
        velocity = np.clip(
            60 + 40 * (strength - threshold) / (strong_onset - threshold + 1e-9), 50, 110
        )
        strokes.append(Stroke(time, piece, int(velocity)))
    on_beat = sum(1 for slot, _, _ in slots if slot % 2 == 0)
    return HatPart(strokes, on_beat, len(slots) - on_beat, np.array(decays))


def _slots_with_onset(
    spectrogram: Spectrogram,
    grid: BeatGrid,
    duration: float,
    flux: np.ndarray,
    threshold: np.float64,
    drum_strokes: Sequence[Stroke],
) -> list[tuple[int, float, float]]:
    """(slot index, onset time, onset strength) for each eighth-note slot with a cymbal onset."""
    fps = spectrogram.frames_per_second
    reach = spectrogram.frames(0.035)
    first_slot = -int(grid.anchor / grid.eighth)
    last_slot = int((duration - grid.anchor) / grid.eighth)
    slots = []
    for slot in range(first_slot, last_slot):
        centre = int((grid.anchor + slot * grid.eighth) * fps)
        start = max(0, centre - reach)
        window = flux[start : centre + reach + 1]
        if len(window) == 0 or window.max() <= threshold:
            continue
        time = (start + int(np.argmax(window))) / fps
        is_off_beat = slot % 2 == 1
        if is_off_beat and _pitched_drum_at(time, drum_strokes):
            continue
        slots.append((slot, time, float(window.max())))
    return slots


def _pitched_drum_at(time: float, drum_strokes: Sequence[Stroke]) -> bool:
    return any(
        abs(stroke.time - time) < SAME_HIT_SECONDS and stroke.piece in PITCHED_DRUMS
        for stroke in drum_strokes
    )


def closed_passages(hat_strokes: Sequence[Stroke]) -> list[ClosedPassage]:
    """Stretches where the hat is played closed for several strokes in a row."""
    passages: list[ClosedPassage] = []
    run: list[float] = []
    for stroke in hat_strokes:
        if stroke.piece == DrumPiece.CLOSED_HAT:
            run.append(stroke.time)
            continue
        _close_run(run, passages)
        run = []
    _close_run(run, passages)
    return passages


def _close_run(run: list[float], passages: list[ClosedPassage]) -> None:
    if len(run) >= CLOSED_PASSAGE_MIN_STROKES:
        passages.append(ClosedPassage(run[0], run[-1], len(run)))
