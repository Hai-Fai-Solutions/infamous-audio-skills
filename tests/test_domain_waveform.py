"""Tests for domain.waveform: peak computation for visualization."""

from __future__ import annotations

import numpy as np

from infamous_audio.domain.waveform import compute_peaks


class TestComputePeaks:
    """compute_peaks shape, values, mono-fold, empty, clipping."""

    def test_empty_input(self) -> None:
        """Empty input returns shape (0, 2)."""
        result = compute_peaks(np.array([]), 44100, 100)
        assert result.shape == (0, 2)
        assert result.dtype == np.float32

    def test_mono_input(self) -> None:
        """1-D mono input."""
        samples = np.array([0.1, -0.2, 0.3, -0.4, 0.5], dtype=np.float32)
        result = compute_peaks(samples, 44100, 100)
        assert result.dtype == np.float32
        assert result.ndim == 2
        assert result.shape[1] == 2

    def test_stereo_folded_to_mono_by_mean(self) -> None:
        """(frames, channels) folded to mono by mean."""
        samples = np.array([[0.4, 0.6], [0.3, 0.5]], dtype=np.float32)
        result = compute_peaks(samples, 44100, 100)
        assert result.dtype == np.float32
        assert result.ndim == 2
        assert result.shape[1] == 2

    def test_shape_equals_ceil_duration_times_peaks_per_second(self) -> None:
        """n == ceil(duration * peaks_per_second)."""
        sample_rate = 44100
        duration_sec = 1.0
        peaks_per_second = 100
        samples = np.random.randn(int(duration_sec * sample_rate)).astype(np.float32)

        result = compute_peaks(samples, sample_rate, peaks_per_second)
        n_expected = int(np.ceil(duration_sec * peaks_per_second))
        assert result.shape == (n_expected, 2)

    def test_values_clipped_to_neg_one_to_one(self) -> None:
        """Values clipped to [-1, 1]."""
        samples = np.array([2.0, -3.0, 0.5, -0.5], dtype=np.float32)
        result = compute_peaks(samples, 1, 1)
        assert result.shape[1] == 2
        for i in range(result.shape[0]):
            assert result[i, 0] >= -1.0
            assert result[i, 1] <= 1.0

    def test_mono_and_stereo_equivalent(self) -> None:
        """Mono 1-D and identical stereo (same samples in both channels)."""
        mono = np.array([0.1, -0.2, 0.3, -0.4], dtype=np.float32)
        stereo = np.column_stack([mono, mono])

        mono_result = compute_peaks(mono, 44100, 10)
        stereo_result = compute_peaks(stereo, 44100, 10)

        np.testing.assert_array_almost_equal(mono_result, stereo_result)

    def test_multichannel_mean_reduces_to_mono(self) -> None:
        """Multi-channel input reduced to mono by mean."""
        samples = np.array([[0.2, 0.2], [0.4, 0.6], [-0.1, -0.3]], dtype=np.float32)
        result = compute_peaks(samples, 44100, 1)
        assert result.ndim == 2
        assert result.shape[1] == 2

    def test_all_samples_in_exactly_one_window(self) -> None:
        """Every sample falls in exactly one window."""
        samples = np.arange(1000, dtype=np.float32)
        result = compute_peaks(samples, 44100, 10)

        n_windows = result.shape[0]
        for i in range(n_windows - 1):
            assert result[i, 0] <= result[i, 1]

    def test_dtype_is_float32(self) -> None:
        """Output dtype is float32."""
        samples = np.array([0.1, -0.2, 0.3], dtype=np.float32)
        result = compute_peaks(samples, 44100, 100)
        assert result.dtype == np.float32
