"""Loudness measurement (ITU-R BS.1770-4) and normalization gain for a single stem."""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import Literal

import numpy as np
from scipy import signal as sp_signal

from infamous_audio.domain.signal import true_peak

FLOOR_DB = -120.0
SILENCE_PEAK_DB = -100.0
MIN_GAIN_DB = -60.0
_BLOCK_SECONDS = 0.4
_STEP_SECONDS = 0.1
_ABSOLUTE_GATE_LUFS = -70.0
_RELATIVE_GATE_LU = -10.0
_LUFS_OFFSET = -0.691

NormalizeMethod = Literal["loudness", "peak", "none"]


@dataclass(frozen=True)
class LoudnessStats:
    peak_db: float
    rms_db: float
    lufs: float | None


@dataclass(frozen=True)
class NormalizeGain:
    gain_db: float
    method: NormalizeMethod
    limited_by_peak: bool


def _to_db(amplitude: float) -> float:
    if amplitude <= 0.0:
        return FLOOR_DB
    return max(FLOOR_DB, 20.0 * math.log10(amplitude))


def _k_weighting(sample_rate: int) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray]:
    """BS.1770 stage 1 (high shelf) and stage 2 (RLB high-pass) biquads for any sample rate."""
    gain_db, q, f0 = 3.999843853973347, 0.7071752369554196, 1681.974450955533
    k = math.tan(math.pi * f0 / sample_rate)
    vh = 10.0 ** (gain_db / 20.0)
    vb = vh**0.4996667741545416
    a0 = 1.0 + k / q + k * k
    shelf_b: np.ndarray = np.array(
        [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ]
    )
    shelf_a: np.ndarray = np.array([1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0])

    q2, f2 = 0.5003270373238773, 38.13547087602444
    k2 = math.tan(math.pi * f2 / sample_rate)
    d = 1.0 + k2 / q2 + k2 * k2
    hp_b: np.ndarray = np.array([1.0, -2.0, 1.0])
    hp_a: np.ndarray = np.array([1.0, 2.0 * (k2 * k2 - 1.0) / d, (1.0 - k2 / q2 + k2 * k2) / d])
    return shelf_b, shelf_a, hp_b, hp_a


def _integrated_lufs(channels: np.ndarray, sample_rate: int) -> float | None:
    block = round(_BLOCK_SECONDS * sample_rate)
    step = max(1, round(_STEP_SECONDS * sample_rate))
    frames = channels.shape[0]
    if block < 1 or frames < block:
        return None
    shelf_b, shelf_a, hp_b, hp_a = _k_weighting(sample_rate)
    power = np.zeros(frames, dtype=np.float64)
    for index in range(channels.shape[1]):
        weighted: np.ndarray = sp_signal.lfilter(shelf_b, shelf_a, channels[:, index])
        weighted = sp_signal.lfilter(hp_b, hp_a, weighted)
        power += weighted * weighted
    cumulative = np.concatenate(([0.0], np.cumsum(power)))
    starts = np.arange(0, frames - block + 1, step)
    block_power: np.ndarray = (cumulative[starts + block] - cumulative[starts]) / block
    with np.errstate(divide="ignore"):
        block_lufs: np.ndarray = _LUFS_OFFSET + 10.0 * np.log10(block_power)
    kept = block_power[block_lufs > _ABSOLUTE_GATE_LUFS]
    if kept.size == 0:
        return None
    relative = _LUFS_OFFSET + 10.0 * math.log10(float(np.mean(kept))) + _RELATIVE_GATE_LU
    kept = block_power[(block_lufs > _ABSOLUTE_GATE_LUFS) & (block_lufs > relative)]
    if kept.size == 0:
        return None
    return _LUFS_OFFSET + 10.0 * math.log10(float(np.mean(kept)))


def measure_loudness(samples: np.ndarray, sample_rate: int) -> LoudnessStats:
    """Sample peak, whole-signal RMS and BS.1770-4 integrated loudness.

    samples is mono 1-D or (frames, channels); channels are weighted 1.0 and power-summed
    for LUFS. RMS is taken over all samples of all channels.
    """
    data: np.ndarray = np.asarray(samples, dtype=np.float64)
    channels = data.reshape(-1, 1) if data.ndim == 1 else data
    if channels.size == 0:
        return LoudnessStats(FLOOR_DB, FLOOR_DB, None)
    peak = _to_db(float(np.max(np.abs(channels))))
    rms = _to_db(math.sqrt(float(np.mean(channels * channels))))
    return LoudnessStats(peak_db=peak, rms_db=rms, lufs=_integrated_lufs(channels, sample_rate))


def normalization_gain(
    stats: LoudnessStats,
    target_lufs: float = -23.0,
    peak_ceiling_db: float = -1.0,
    max_gain_db: float = 24.0,
) -> NormalizeGain:
    """Gain (dB) bringing a stem to target_lufs without its peak passing peak_ceiling_db.

    Falls back to peak normalization when no loudness is available, and to no change for
    silence.
    """
    if stats.peak_db <= SILENCE_PEAK_DB:
        return NormalizeGain(0.0, "none", False)
    limited = False
    if stats.lufs is None:
        method: NormalizeMethod = "peak"
        gain = peak_ceiling_db - stats.peak_db
    else:
        method = "loudness"
        gain = target_lufs - stats.lufs
        room = peak_ceiling_db - stats.peak_db
        if gain > room:
            gain, limited = room, True
    return NormalizeGain(min(max(gain, MIN_GAIN_DB), max_gain_db), method, limited)


MixRenderMode = Literal["loudness", "peak"]
MIX_RENDER_MODES: tuple[MixRenderMode, ...] = ("loudness", "peak")
DEFAULT_MIX_RENDER_MODE: MixRenderMode = "loudness"


def finalize_mix_bus(
    samples: np.ndarray,
    sample_rate: int,
    *,
    mode: MixRenderMode,
    target_lufs: float,
    ceiling_db: float,
) -> np.ndarray:
    """Bus-finalize a summed mix: optional loudness gain, then down-only true-peak limiting.

    The loudness gain (loudness mode only) may turn the bus up or down; the true-peak
    limiter only ever turns down. Unmeasurable loudness (lufs is None) skips the gain
    step, never the limiter step.
    """
    out = samples.astype(np.float32, copy=False)
    if out.size == 0:
        return out
    stats = measure_loudness(out, sample_rate)
    if mode == "loudness" and stats.lufs is not None:
        out = out * np.float32(10 ** ((target_lufs - stats.lufs) / 20))
    tp = true_peak(out)
    if tp > 0 and 20 * np.log10(tp) > ceiling_db:
        out = out * np.float32(10 ** ((ceiling_db - 20 * np.log10(tp)) / 20))
    return out
