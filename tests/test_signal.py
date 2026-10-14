import numpy as np
import pytest

from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.signal import (
    AudioClip,
    AudioInfo,
    MonoSignal,
    apply_pan,
    average_signals,
    sum_signals,
    to_db,
    true_peak,
)


def mono(samples, rate=44100):
    return MonoSignal(np.asarray(samples, float), rate)


def test_audio_info_duration():
    assert AudioInfo(44100, 44100, "PCM_16").duration == pytest.approx(1.0)
    assert AudioInfo(48000, 24000, "PCM_24").duration == pytest.approx(0.5)


def test_audio_clip_stores_samples_and_rate():
    samples = np.zeros((100, 2))
    clip = AudioClip(samples, 44100, "PCM_16")
    assert clip.sample_rate == 44100
    assert clip.samples.shape == (100, 2)


def test_sum_signals_adds_samples():
    result = sum_signals([mono([1.0, 2.0, 3.0]), mono([0.5, 0.5, 0.5])])
    assert result.samples == pytest.approx([1.5, 2.5, 3.5])
    assert result.sample_rate == 44100


def test_sum_signals_trims_to_shortest():
    result = sum_signals([mono([1.0, 2.0, 3.0, 4.0]), mono([0.5, 0.5])])
    assert len(result.samples) == 2


def test_sum_signals_raises_on_mismatched_sample_rates():
    with pytest.raises(AudioWorkflowError, match="sample rates differ"):
        sum_signals([mono([1.0], rate=44100), mono([1.0], rate=48000)])


def test_average_signals_folds_to_mean():
    result = average_signals([mono([0.0, 2.0]), mono([2.0, 0.0])])
    assert result.samples == pytest.approx([1.0, 1.0])


def test_average_signals_trims_to_shortest():
    result = average_signals([mono([1.0, 2.0, 3.0]), mono([1.0])])
    assert len(result.samples) == 1


def test_to_db_converts_amplitude():
    assert to_db(1.0) == pytest.approx(0.0, abs=0.1)
    assert to_db(0.5) == pytest.approx(-6.0, abs=0.2)


def test_pan_zero_leaves_stereo_unchanged():
    right = np.linspace(-1.0, 1.0, 8, dtype=np.float32)
    stereo = np.column_stack([np.zeros(8, dtype=np.float32), right])
    result = apply_pan(stereo, 0.0)
    assert np.array_equal(result, stereo)
    assert result.shape == (8, 2)
    assert result.dtype == np.float32
    quad = np.column_stack([np.zeros(8, dtype=np.float32), right, right, right])
    result_quad = apply_pan(quad, 0.0)
    assert np.array_equal(result_quad, quad)
    assert result_quad.shape == (8, 4)
    assert result_quad.dtype == np.float32


def test_pan_zero_leaves_compensated_mono_mono():
    data = np.full((8, 1), 0.5, dtype=np.float32)
    result = apply_pan(data, 0.0, compensate_mono=True)
    assert np.array_equal(result, data)
    assert result.shape == (8, 1)


def test_pan_zero_uncompensated_mono_scales_by_equal_power():
    data = np.ones((8, 1), dtype=np.float32)
    result = apply_pan(data, 0.0, compensate_mono=False)
    assert result.shape == (8, 1)
    assert result == pytest.approx(np.sqrt(0.5))


def test_mono_expands_to_stereo_at_nonzero_pan():
    data = np.ones((8, 1), dtype=np.float32)
    compensated = apply_pan(data, -0.5, compensate_mono=True)
    assert compensated.shape == (8, 2)
    assert compensated[:, 0] == pytest.approx(np.sqrt(2) * np.cos(np.pi / 8))
    assert compensated[:, 1] == pytest.approx(np.sqrt(2) * np.sin(np.pi / 8))
    plain = apply_pan(data, -0.5, compensate_mono=False)
    assert plain.shape == (8, 2)
    assert plain[:, 0] == pytest.approx(np.cos(np.pi / 8))
    assert plain[:, 1] == pytest.approx(np.sin(np.pi / 8))


def test_hard_left_mono_compensated_puts_signal_left():
    data = np.full((8, 1), 0.25, dtype=np.float32)
    result = apply_pan(data, -1.0, compensate_mono=True)
    assert result.shape == (8, 2)
    assert result[:, 0] == pytest.approx(np.sqrt(2) * 0.25)
    assert (result[:, 1] == 0).all()


def test_hard_left_stereo_balance():
    left = np.linspace(-1.0, 1.0, 8, dtype=np.float32)
    right = np.linspace(1.0, -1.0, 8, dtype=np.float32)
    data = np.column_stack([left, right])
    result = apply_pan(data, -1.0)
    assert result[:, 0] == pytest.approx(left + right)
    assert (result[:, 1] == 0).all()


def test_hard_right_stereo_balance():
    left = np.linspace(-1.0, 1.0, 8, dtype=np.float32)
    right = np.linspace(1.0, -1.0, 8, dtype=np.float32)
    data = np.column_stack([left, right])
    result = apply_pan(data, 1.0)
    assert result[:, 1] == pytest.approx(right + left)
    assert np.abs(result[:, 0]).max() < 1e-6


def test_pan_is_clamped():
    data = np.column_stack(
        [np.linspace(-1.0, 1.0, 8, dtype=np.float32), np.linspace(1.0, -1.0, 8, dtype=np.float32)]
    )
    assert np.array_equal(apply_pan(data, 2.0), apply_pan(data, 1.0))
    assert np.array_equal(apply_pan(data, -3.0), apply_pan(data, -1.0))


def test_extra_channels_pass_through():
    base = np.linspace(-1.0, 1.0, 8, dtype=np.float32)
    extra = np.linspace(0.25, -0.25, 8, dtype=np.float32)
    data = np.column_stack([base, extra, base, extra])
    result = apply_pan(data, -1.0)
    assert result[:, 0] == pytest.approx(data[:, 0] + data[:, 1])
    assert (result[:, 1] == 0).all()
    assert np.array_equal(result[:, 2:], data[:, 2:])


def test_output_is_float32():
    stereo64 = np.ones((8, 2), dtype=np.float64)
    assert apply_pan(stereo64, 0.25).dtype == np.float32
    assert apply_pan(stereo64, 0.0).dtype == np.float32
    mono64 = np.ones((8, 1), dtype=np.float64)
    assert apply_pan(mono64, 0.0).dtype == np.float32
    assert apply_pan(mono64, 0.0, compensate_mono=True).dtype == np.float32


def test_true_peak_dc_matches_sample_peak() -> None:
    # abs=1e-3: edge-padded resample_poly leaves ~0.0005 of passband ripple on DC
    assert true_peak(np.full((441, 1), 0.5, dtype=np.float32)) == pytest.approx(0.5, abs=1e-3)


def test_true_peak_catches_inter_sample_peaks() -> None:
    # 0.3 cycles/sample: samples top out at sin(108°)=0.951 of the crest
    t = np.arange(4800) / 48000.0
    sine = (0.9 * np.sin(2 * np.pi * 0.3 * 48000 * t)).astype(np.float32).reshape(-1, 1)
    assert true_peak(sine) > float(np.abs(sine).max()) + 1e-3


def test_true_peak_maxes_channels() -> None:
    loud = np.full((64, 1), 0.7, dtype=np.float32)
    stereo = np.column_stack([loud, np.full((64, 1), 0.2, dtype=np.float32)])
    assert true_peak(stereo) == pytest.approx(0.7, abs=1e-3)


def test_true_peak_empty_returns_zero() -> None:
    assert true_peak(np.zeros((0, 2), dtype=np.float32)) == 0.0
