import numpy as np
import pytest

from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.signal import (
    AudioClip,
    AudioInfo,
    MonoSignal,
    average_signals,
    sum_signals,
    to_db,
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
