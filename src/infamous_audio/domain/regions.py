"""Regions: spans between beat positions, warped beat timelines."""

from __future__ import annotations

import hashlib
import math

import numpy as np

from infamous_audio.domain.beats import smooth_beats

BEATS_PER_BAR = 4


def warped_beat_times(beat_times: np.ndarray, bpm: float) -> np.ndarray:
    """Warped beat timeline: smooth curve at constant BPM after anchor.

    warped_beat_times(beats, bpm)[i] = smooth_beats(beats)[0] + i * 60.0 / bpm
    """
    smooth = smooth_beats(beat_times)
    n_beats = len(smooth)
    period = 60.0 / bpm
    result: np.ndarray = smooth[0] + np.arange(n_beats) * period
    return result


def beat_position_seconds(beat_times: np.ndarray, position: float) -> float:
    """Linear interpolation of the time of a fractional beat position.

    ValueError if position < 0 or > len(beat_times) - 1 or fewer than 2 beats.
    """
    if len(beat_times) < 2:
        raise ValueError("beat_position_seconds requires at least 2 beats")
    max_pos = float(len(beat_times) - 1)
    if position < 0 or position > max_pos:
        raise ValueError(f"position {position} out of range [0, {max_pos}]")

    beat_index = int(np.floor(position))
    frac = position - beat_index

    if beat_index >= len(beat_times) - 1:
        result: float = float(beat_times[-1])
    elif frac == 0:
        result = float(beat_times[beat_index])
    else:
        t0 = beat_times[beat_index]
        t1 = beat_times[beat_index + 1]
        result = float(t0 + frac * (t1 - t0))
    return result


def seconds_to_beat_position(beat_times: np.ndarray, seconds: float) -> float:
    """Inverse of beat_position_seconds; clamped to [0, len-1].

    ValueError for fewer than 2 beats.
    """
    if len(beat_times) < 2:
        raise ValueError("seconds_to_beat_position requires at least 2 beats")

    first_beat_sec = float(beat_times[0])
    last_beat_sec = float(beat_times[-1])

    if seconds <= first_beat_sec:
        return 0.0
    if seconds >= last_beat_sec:
        return float(len(beat_times) - 1)

    idx = int(np.searchsorted(beat_times, seconds, side="right")) - 1
    idx = max(0, min(idx, len(beat_times) - 2))

    t0 = float(beat_times[idx])
    t1 = float(beat_times[idx + 1])

    frac = 0.0 if t1 == t0 else (seconds - t0) / (t1 - t0)
    position = idx + frac
    return float(position)


def beat_span_seconds(
    beat_times: np.ndarray, start_beat: float, end_beat: float
) -> tuple[float, float]:
    """Seconds of beat start_beat and beat end_beat (fractional positions).

    ValueError if start_beat < 0, start_beat >= end_beat or end_beat >=
    len(beat_times).
    """
    n_beats = len(beat_times)
    if start_beat < 0 or start_beat >= end_beat or end_beat >= n_beats:
        raise ValueError(
            f"Invalid beat range: start_beat={start_beat}, end_beat={end_beat}, n_beats={n_beats}"
        )
    start_sec = beat_position_seconds(beat_times, start_beat)
    end_sec = beat_position_seconds(beat_times, end_beat)
    return (start_sec, end_sec)


def beats_fingerprint(beat_times: np.ndarray) -> str:
    """Stable short hex digest (sha1, first 16 chars) of beat times in ms + count."""
    rounded_ms: np.ndarray = np.round(beat_times * 1000).astype(np.int64)
    count = len(beat_times)
    data_str = ",".join(str(int(ms)) for ms in rounded_ms) + f":{count}"
    hash_obj = hashlib.sha1(data_str.encode("utf-8"))
    return hash_obj.hexdigest()[:16]


def seconds_to_sample(seconds: float, sample_rate: int) -> int:
    """Convert seconds to sample index: round(seconds * sample_rate)."""
    if seconds < 0:
        return 0
    return int(round(seconds * sample_rate))


def format_timecode(seconds: float) -> str:
    """Format seconds as "H:MM:SS.mmm" e.g. 3725.5 -> "1:02:05.500".

    Negatives clamp to 0.
    """
    if seconds < 0:
        seconds = 0.0

    total_ms = int(round(seconds * 1000))
    hours, rest = divmod(total_ms, 3_600_000)
    minutes, rest = divmod(rest, 60_000)
    secs, millis = divmod(rest, 1000)

    return f"{hours}:{minutes:02d}:{secs:02d}.{millis:03d}"


def timecode_token(seconds: float) -> str:
    """Filename-safe timecode "<h>h<mm>m<ss>s<mmm>" e.g. 2.0 -> "0h00m02s000".

    Examples: 3725.5 -> "1h02m05s500", 59.9996 -> "0h01m00s000".
    Negatives clamp to 0.
    """
    if seconds < 0:
        seconds = 0.0

    total_ms = int(round(seconds * 1000))
    hours, rest = divmod(total_ms, 3_600_000)
    minutes, rest = divmod(rest, 60_000)
    secs, millis = divmod(rest, 1000)

    return f"{hours}h{minutes:02d}m{secs:02d}s{millis:03d}"


def bar_beat_label(position: float, beats_per_bar: int = BEATS_PER_BAR) -> str:
    """Format position as "bar.beat" or "bar.beat+frac".

    0.0 -> "1.1", 4.0 -> "2.1", 6.5 -> "2.3+0.50".
    Round positions within 1e-9 of an integer to that integer first.
    """
    if abs(position - round(position)) < 1e-9:
        position = float(round(position))

    bar = int(np.floor(position / beats_per_bar)) + 1
    beat_pos = position % beats_per_bar
    beat = int(np.floor(beat_pos)) + 1
    frac = position - math.floor(position)

    label = f"{bar}.{beat}"
    if frac >= 0.005:
        label += f"+{frac:.2f}"

    return label


def suspect_intervals(beat_times: np.ndarray, tolerance: float = 0.15) -> list[tuple[int, int]]:
    """(i, i+1) beat index pairs with interval > tolerance * median.

    Fewer than 2 beats -> [].
    """
    if len(beat_times) < 2:
        return []

    intervals: np.ndarray = np.diff(beat_times)
    median_interval = float(np.median(intervals))

    if median_interval == 0:
        return []

    relative_deviations: np.ndarray = np.abs(intervals - median_interval) / median_interval
    suspect_indices: np.ndarray = np.where(relative_deviations > tolerance)[0]

    return [(int(i), int(i + 1)) for i in suspect_indices]
