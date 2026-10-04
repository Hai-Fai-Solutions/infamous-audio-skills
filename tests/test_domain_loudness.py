from __future__ import annotations

import numpy as np
import pytest

from infamous_audio.domain.loudness import (
    LoudnessStats,
    measure_loudness,
    normalization_gain,
)


def _sine(freq: float, seconds: float, rate: int, amplitude: float = 1.0) -> np.ndarray:
    t = np.arange(round(seconds * rate)) / rate
    wave: np.ndarray = amplitude * np.sin(2 * np.pi * freq * t)
    return wave


def test_full_scale_997hz_sine_reads_minus_3_01_lufs() -> None:
    stats = measure_loudness(_sine(997, 5, 48000), 48000)
    assert stats.peak_db == pytest.approx(0.0, abs=0.01)
    assert stats.rms_db == pytest.approx(-3.01, abs=0.01)
    assert stats.lufs == pytest.approx(-3.01, abs=0.05)


def test_quieter_sine_reads_lower_by_same_amount() -> None:
    loud = measure_loudness(_sine(997, 5, 48000), 48000)
    quiet = measure_loudness(_sine(997, 5, 48000, 10 ** (-20 / 20)), 48000)
    assert loud.lufs is not None and quiet.lufs is not None
    assert loud.lufs - quiet.lufs == pytest.approx(20.0, abs=0.02)
    assert quiet.peak_db == pytest.approx(-20.0, abs=0.01)


def test_silence() -> None:
    stats = measure_loudness(np.zeros(48000 * 2), 48000)
    assert (stats.peak_db, stats.rms_db, stats.lufs) == (-120.0, -120.0, None)
    assert normalization_gain(stats).method == "none"


def test_empty_signal() -> None:
    assert measure_loudness(np.zeros(0), 48000) == LoudnessStats(-120.0, -120.0, None)


def test_short_signal_has_no_lufs_and_falls_back_to_peak() -> None:
    stats = measure_loudness(_sine(997, 0.2, 48000, 0.5), 48000)
    assert stats.lufs is None
    result = normalization_gain(stats, peak_ceiling_db=-1.0)
    assert result.method == "peak"
    assert result.gain_db == pytest.approx(-1.0 - stats.peak_db)


def test_stereo_power_sums_channels() -> None:
    mono = _sine(997, 3, 48000, 0.5)
    stereo = np.stack([mono, mono], axis=1)
    one, two = measure_loudness(mono, 48000), measure_loudness(stereo, 48000)
    assert one.lufs is not None and two.lufs is not None
    assert two.lufs - one.lufs == pytest.approx(3.01, abs=0.01)
    assert two.peak_db == pytest.approx(one.peak_db)
    left_only = np.stack([mono, np.zeros_like(mono)], axis=1)
    assert measure_loudness(left_only, 48000).lufs == pytest.approx(one.lufs, abs=0.01)


def test_sample_rate_independent() -> None:
    a = measure_loudness(_sine(997, 5, 44100, 0.3), 44100)
    b = measure_loudness(_sine(997, 5, 48000, 0.3), 48000)
    assert a.lufs is not None and b.lufs is not None
    assert abs(a.lufs - b.lufs) < 0.1


def test_k_weighting_attenuates_low_frequencies() -> None:
    low = measure_loudness(_sine(30, 5, 48000), 48000)
    mid = measure_loudness(_sine(997, 5, 48000), 48000)
    assert low.lufs is not None and mid.lufs is not None
    assert low.lufs < mid.lufs - 3.0


def test_relative_gate_ignores_long_quiet_tail() -> None:
    rate = 48000
    loud = _sine(997, 4, rate, 0.5)
    tail = _sine(997, 20, rate, 0.5 * 10 ** (-30 / 20))  # 30 dB below, above absolute gate
    gated = measure_loudness(np.concatenate([loud, tail]), rate)
    reference = measure_loudness(loud, rate)
    assert gated.lufs is not None and reference.lufs is not None
    assert gated.lufs == pytest.approx(reference.lufs, abs=0.2)


def test_absolute_gate_drops_near_silence() -> None:
    stats = measure_loudness(_sine(997, 3, 48000, 10 ** (-90 / 20)), 48000)
    assert stats.lufs is None
    assert stats.peak_db > -100


def test_gain_loudness_unlimited() -> None:
    stats = LoudnessStats(peak_db=-20.0, rms_db=-30.0, lufs=-33.0)
    result = normalization_gain(stats, target_lufs=-23.0, peak_ceiling_db=-1.0)
    assert (result.method, result.limited_by_peak) == ("loudness", False)
    assert result.gain_db == pytest.approx(10.0)


def test_gain_loudness_limited_by_peak() -> None:
    stats = LoudnessStats(peak_db=-6.0, rms_db=-30.0, lufs=-33.0)
    result = normalization_gain(stats, target_lufs=-23.0, peak_ceiling_db=-1.0)
    assert result.limited_by_peak is True
    assert result.gain_db == pytest.approx(5.0)


def test_gain_cuts_loud_stems_without_limit() -> None:
    stats = LoudnessStats(peak_db=0.0, rms_db=-10.0, lufs=-12.0)
    result = normalization_gain(stats, target_lufs=-23.0, peak_ceiling_db=-1.0)
    assert result.gain_db == pytest.approx(-11.0)
    assert result.limited_by_peak is False


def test_gain_clamps() -> None:
    quiet = LoudnessStats(peak_db=-90.0, rms_db=-99.0, lufs=-95.0)
    assert normalization_gain(quiet, max_gain_db=24.0).gain_db == 24.0
    assert normalization_gain(quiet, max_gain_db=12.0).gain_db == 12.0
    loud = LoudnessStats(peak_db=0.0, rms_db=0.0, lufs=60.0)
    assert normalization_gain(loud).gain_db == -60.0


def test_gain_peak_fallback_and_silence() -> None:
    stats = LoudnessStats(peak_db=-12.0, rms_db=-20.0, lufs=None)
    result = normalization_gain(stats, peak_ceiling_db=-3.0)
    assert (result.method, result.gain_db) == ("peak", 9.0)
    silent = LoudnessStats(peak_db=-120.0, rms_db=-120.0, lufs=-30.0)
    assert normalization_gain(silent) == normalization_gain(LoudnessStats(-100.0, -120.0, None))
    assert normalization_gain(silent).gain_db == 0.0
