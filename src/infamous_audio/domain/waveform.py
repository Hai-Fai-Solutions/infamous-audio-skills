"""Waveform visualization: computing peaks per time window."""

from __future__ import annotations

import numpy as np


def compute_peaks(samples: np.ndarray, sample_rate: int, peaks_per_second: int) -> np.ndarray:
    """(n, 2) float32 array of [min, max] per window.

    samples may be 1-D mono or (frames, channels); multi-channel folded to mono by
    mean. window = sample_rate / peaks_per_second samples (float step; use linspace
    edges so n == ceil(duration * peaks_per_second)). Every sample falls in exactly
    one window, no window empty (repeat previous edge sample if needed). Empty input
    -> shape (0, 2). Values clipped to [-1, 1].
    """
    if samples.size == 0:
        return np.zeros((0, 2), dtype=np.float32)

    if samples.ndim == 2:
        mono: np.ndarray = np.mean(samples, axis=1)
    else:
        mono = samples

    n_frames = len(mono)
    duration = n_frames / sample_rate

    n_windows = int(np.ceil(duration * peaks_per_second))
    if n_windows == 0:
        return np.zeros((0, 2), dtype=np.float32)

    edges: np.ndarray = np.linspace(0, n_frames, n_windows + 1)
    edges = np.round(edges).astype(np.int64)

    peaks_array: np.ndarray = np.zeros((n_windows, 2), dtype=np.float32)
    for i in range(n_windows):
        start_idx = int(edges[i])
        end_idx = int(edges[i + 1])

        if end_idx > start_idx:
            window_data = mono[start_idx:end_idx]
            peaks_array[i, 0] = float(np.min(window_data))
            peaks_array[i, 1] = float(np.max(window_data))
        else:
            if start_idx > 0:
                peaks_array[i] = peaks_array[i - 1]
            else:
                peaks_array[i] = [0.0, 0.0]

    clipped: np.ndarray = np.clip(peaks_array, -1.0, 1.0)
    return clipped
