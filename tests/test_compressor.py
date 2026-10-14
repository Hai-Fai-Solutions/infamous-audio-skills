"""Tests for the compressor domain layer."""

from __future__ import annotations

import numpy as np

from infamous_audio.domain.compressor import apply_compressor


def test_apply_compressor_wet_zero_returns_input() -> None:
    samples = np.array([0.5, -0.3, 0.8, 0.1], dtype=np.float32)
    result = apply_compressor(samples, 44100, -20.0, 4.0, wet_pct=0.0)
    np.testing.assert_array_equal(result, samples)


def test_apply_compressor_output_same_shape() -> None:
    samples = np.random.randn(1000, 2).astype(np.float32)
    result = apply_compressor(samples, 44100, -20.0, 4.0, wet_pct=100.0)
    assert result.shape == samples.shape
    assert result.dtype == np.float32


def test_apply_compressor_mono_stays_mono() -> None:
    samples = np.random.randn(1000, 1).astype(np.float32)
    result = apply_compressor(samples, 44100, -20.0, 4.0, wet_pct=100.0)
    assert result.shape == (1000, 1)


def test_apply_compressor_sample_rate_propagated() -> None:
    """Same signal at different sample rates should produce different results."""
    samples = np.random.randn(441, 1).astype(np.float32)
    result_44k = apply_compressor(samples, 44100, -20.0, 4.0, wet_pct=100.0)
    result_48k = apply_compressor(samples, 48000, -20.0, 4.0, wet_pct=100.0)
    # Different sample rates => different attack/release coefficients => different output
    assert not np.allclose(result_44k, result_48k)
