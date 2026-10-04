"""Tests for drum hit detection and cymbal detection using synthetic spectrograms."""

import numpy as np
import pytest

from infamous_audio.domain.drums.cymbals import (
    _pitched_drum_at,
    find_crashes,
    find_hat_strokes,
)
from infamous_audio.domain.drums.hits import detect_hits, measure_hits
from infamous_audio.domain.drums.kit import DrumPiece, Stroke
from infamous_audio.domain.grid import BeatGrid
from infamous_audio.domain.signal import MonoSignal
from infamous_audio.domain.spectrum import Spectrogram

SAMPLE_RATE = 22050
HOP = 512


def make_spectrogram(n_frames: int = 300, hit_frames: list[int] | None = None) -> Spectrogram:
    """Quiet background with large spikes across all bands at hit_frames."""
    rng = np.random.default_rng(42)
    n_bins = 512
    mag = rng.random((n_bins, n_frames)) * 0.005
    frequencies = np.linspace(0, SAMPLE_RATE / 2, n_bins)
    for f in hit_frames or []:
        mag[:, f] = 10.0
    return Spectrogram(mag, frequencies, SAMPLE_RATE, HOP)


def make_signal(n_frames: int = 300) -> MonoSignal:
    return MonoSignal(np.zeros(n_frames * HOP), SAMPLE_RATE)


# --- detect_hits ---


def test_detect_hits_finds_transients_at_known_frames():
    spec = make_spectrogram(hit_frames=[60, 150, 240])
    frames = detect_hits(spec)
    assert len(frames) == 3
    for expected in [60, 150, 240]:
        assert any(abs(f - expected) <= 2 for f in frames)


def test_detect_hits_returns_empty_on_quiet_background():
    spec = make_spectrogram()
    assert len(detect_hits(spec)) == 0


# --- measure_hits ---


def test_measure_hits_shape_matches_hit_count():
    spec = make_spectrogram(hit_frames=[60, 150])
    frames = np.array([60, 150])
    result = measure_hits(spec, make_signal(), frames)
    assert len(result) == 2
    assert result.rise.shape == (2, 4)
    assert result.level.shape == (2, 4)


def test_measure_hits_times_correspond_to_frames():
    spec = make_spectrogram(hit_frames=[80])
    frames = np.array([80])
    result = measure_hits(spec, make_signal(), frames)
    expected_time = 80 * HOP / SAMPLE_RATE
    assert result.times[0] == pytest.approx(expected_time)


# --- find_crashes ---


def test_find_crashes_empty_on_quiet_spectrogram():
    spec = make_spectrogram()
    assert find_crashes(spec, np.array([])) == []


def test_find_crashes_snaps_to_nearby_hit_time():
    """If crashes are found, each one snaps to the nearest provided hit time."""
    rng = np.random.default_rng(1)
    n_frames = 500
    n_bins = 512
    fps = SAMPLE_RATE / HOP
    frequencies = np.linspace(0, SAMPLE_RATE / 2, n_bins)
    cymbal_bins = (frequencies >= 4000) & (frequencies < 14000)
    mag = rng.random((n_bins, n_frames)) * 0.005
    mag[cymbal_bins, 80:160] = 5.0
    mag[cymbal_bins, :80] = 0.1
    spec = Spectrogram(mag, frequencies, SAMPLE_RATE, HOP)
    hit_times = np.arange(0, n_frames / fps, 0.1)
    crashes = find_crashes(spec, hit_times)
    # If any crashes are detected they must be snapped to one of the hit times
    for crash in crashes:
        assert any(abs(crash.time - t) < 0.01 for t in hit_times)


# --- find_hat_strokes ---


def test_find_hat_strokes_returns_hat_part_on_quiet_spectrogram():
    spec = make_spectrogram(n_frames=400)
    grid = BeatGrid(120.0, 0.0)
    duration = 400 * HOP / SAMPLE_RATE
    result = find_hat_strokes(spec, grid, duration, [], [])
    assert isinstance(result.strokes, list)
    assert isinstance(result.on_beat_slots, int)
    assert isinstance(result.off_beat_slots, int)


# --- _pitched_drum_at ---


def test_pitched_drum_at_detects_nearby_snare():
    strokes = [Stroke(1.0, DrumPiece.SNARE, 80)]
    assert _pitched_drum_at(1.02, strokes)


def test_pitched_drum_at_misses_distant_snare():
    strokes = [Stroke(1.0, DrumPiece.SNARE, 80)]
    assert not _pitched_drum_at(1.5, strokes)


def test_pitched_drum_at_ignores_kick():
    # KICK is not in PITCHED_DRUMS — only snare and toms are
    strokes = [Stroke(1.0, DrumPiece.KICK, 80)]
    assert not _pitched_drum_at(1.02, strokes)


def test_pitched_drum_at_ignores_hat_strokes():
    strokes = [Stroke(1.0, DrumPiece.CLOSED_HAT, 80)]
    assert not _pitched_drum_at(1.02, strokes)
