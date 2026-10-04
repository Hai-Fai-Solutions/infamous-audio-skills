import numpy as np
import pytest

from infamous_audio.domain import beats
from infamous_audio.domain.tempo_map import build_tempo_map
from infamous_audio.domain.time_map import build_time_map


def steady_beats(bpm=120.0, count=64, first=0.5):
    return first + np.arange(count) * 60.0 / bpm


def drifting_beats(start_bpm=110.0, end_bpm=130.0, count=128, first=0.5):
    periods = 60.0 / np.linspace(start_bpm, end_bpm, count - 1)
    return first + np.concatenate([[0], np.cumsum(periods)])


def test_median_bpm_of_a_steady_take():
    assert beats.median_bpm(steady_beats(120)) == pytest.approx(120)


def test_steady_take_has_no_drift_and_no_suspects():
    times = steady_beats()
    assert beats.max_drift_ms(times) == pytest.approx(0, abs=1e-6)
    assert beats.suspect_intervals(times) == []


def test_a_slipped_beat_is_reported_as_suspect():
    times = steady_beats()
    times[20:] += 0.2
    suspects = beats.suspect_intervals(times)
    assert [s.beat_index for s in suspects] == [19]


def test_smoothing_keeps_drift_but_removes_jitter():
    clean = drifting_beats()
    jitter = np.random.default_rng(1).normal(0, 0.01, len(clean))
    smoothed = beats.smooth_beats(clean + jitter)
    assert np.abs(smoothed - clean).max() < np.abs(jitter).max()
    assert beats.max_drift_ms(smoothed) > 500


def test_time_map_of_a_steady_take_at_its_own_tempo_changes_nothing():
    time_map = build_time_map(steady_beats(120), 120, sample_rate=48000, frames=48000 * 40)
    assert time_map.slowest_ratio == pytest.approx(1)
    assert time_map.fastest_ratio == pytest.approx(1)
    assert all(source == target for source, target in time_map.anchors)
    assert time_map.target_duration == pytest.approx(40)


def test_time_map_puts_anchors_on_a_rigid_grid():
    time_map = build_time_map(drifting_beats(), 120, sample_rate=1000, frames=70000)
    targets = np.array([target for _, target in time_map.anchors]) / 1000
    assert np.diff(targets)[:-1] == pytest.approx(4 * 0.5, abs=2e-3)
    assert time_map.slowest_ratio < 1 < time_map.fastest_ratio


def test_tempo_map_makes_the_grid_land_on_the_beats():
    times = drifting_beats()
    tempo_map = build_tempo_map(times, pickup_quarters=1, beats_per_change=4)
    changes = tempo_map.song.tempo_changes
    elapsed, grid_times = 0.0, []
    for change, following in zip(changes, list(changes[1:]) + [None], strict=True):
        last_quarter = (following.tick if following else changes[-1].tick + 4 * 480) // 480
        for _ in range(change.tick // 480, last_quarter):
            elapsed += change.microseconds_per_quarter / 1e6
            grid_times.append(elapsed)
    anchors = beats.smooth_beats(times)[::4]
    assert np.array(grid_times)[::4][: len(anchors)] == pytest.approx(anchors, abs=1e-4)
    assert len(tempo_map.song.tracks[0].notes) == len(times)
