"""Tests for domain.regions: region spans, warped beat timelines, drift detection."""

from __future__ import annotations

import numpy as np
import pytest

from infamous_audio.domain.regions import (
    BEATS_PER_BAR,
    bar_beat_label,
    beat_position_seconds,
    beat_span_seconds,
    beats_fingerprint,
    format_timecode,
    seconds_to_beat_position,
    seconds_to_sample,
    suspect_intervals,
    timecode_token,
    warped_beat_times,
)


class TestBeatsPerBar:
    """BEATS_PER_BAR constant."""

    def test_beats_per_bar_is_four(self) -> None:
        """BEATS_PER_BAR == 4."""
        assert BEATS_PER_BAR == 4


class TestWarpedBeatTimes:
    """warped_beat_times: uniform spacing 60/bpm starting at smooth[0]."""

    def test_returns_array_same_length_as_input(self) -> None:
        """Output length == input length."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        warped = warped_beat_times(beat_times, 120.0)
        assert len(warped) == len(beat_times)

    def test_uniform_spacing_of_60_over_bpm(self) -> None:
        """Spacing between consecutive warped beats is exactly 60/bpm."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        bpm = 120.0
        warped = warped_beat_times(beat_times, bpm)

        diffs = np.diff(warped)
        expected_period = 60.0 / bpm
        np.testing.assert_array_almost_equal(diffs, expected_period)

    def test_starts_at_smooth_zero(self) -> None:
        """First warped beat time equals smooth_beats[0]."""
        beat_times = np.array([0.5, 1.5, 2.5, 3.5], dtype=np.float64)
        bpm = 100.0
        warped = warped_beat_times(beat_times, bpm)

        from infamous_audio.domain.beats import smooth_beats

        smooth = smooth_beats(beat_times)
        assert warped[0] == pytest.approx(smooth[0])

    def test_different_bpms_produce_different_spacing(self) -> None:
        """Different BPMs produce different inter-beat intervals."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        warped_120 = warped_beat_times(beat_times, 120.0)
        warped_60 = warped_beat_times(beat_times, 60.0)

        diff_120 = warped_120[1] - warped_120[0]
        diff_60 = warped_60[1] - warped_60[0]

        assert diff_120 < diff_60


class TestBeatSpanSeconds:
    """beat_span_seconds: valid spans, boundary checks."""

    def test_valid_span(self) -> None:
        """Valid span returns (beat_times[start], beat_times[end])."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0, 4.0], dtype=np.float64)
        start_sec, end_sec = beat_span_seconds(beat_times, 1, 3)
        assert start_sec == pytest.approx(1.0)
        assert end_sec == pytest.approx(3.0)

    def test_adjacent_beats(self) -> None:
        """Span from beat i to beat i+1."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        start_sec, end_sec = beat_span_seconds(beat_times, 0, 1)
        assert start_sec == pytest.approx(0.0)
        assert end_sec == pytest.approx(1.0)

    def test_full_span(self) -> None:
        """Span from first to last beat."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        start_sec, end_sec = beat_span_seconds(beat_times, 0, 3)
        assert start_sec == pytest.approx(0.0)
        assert end_sec == pytest.approx(3.0)

    def test_error_start_beat_negative(self) -> None:
        """ValueError when start_beat < 0."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, -1, 1)

    def test_error_start_beat_equals_end_beat(self) -> None:
        """ValueError when start_beat >= end_beat."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, 1, 1)

    def test_error_start_beat_greater_than_end_beat(self) -> None:
        """ValueError when start_beat > end_beat."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, 2, 1)

    def test_error_end_beat_out_of_range(self) -> None:
        """ValueError when end_beat >= len(beat_times)."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, 0, 3)

    def test_error_empty_beat_times(self) -> None:
        """ValueError on empty beat_times."""
        beat_times = np.array([], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, 0, 1)

    def test_error_single_beat(self) -> None:
        """ValueError when only one beat available."""
        beat_times = np.array([0.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, 0, 1)


class TestSuspectIntervals:
    """suspect_intervals: detection of tempo deviations."""

    def test_empty_beat_times(self) -> None:
        """Empty beat_times returns []."""
        beat_times = np.array([], dtype=np.float64)
        result = suspect_intervals(beat_times)
        assert result == []

    def test_single_beat(self) -> None:
        """Single beat returns []."""
        beat_times = np.array([0.0], dtype=np.float64)
        result = suspect_intervals(beat_times)
        assert result == []

    def test_two_beats_no_suspects(self) -> None:
        """Exactly 2 beats may have deviations."""
        beat_times = np.array([0.0, 1.0], dtype=np.float64)
        result = suspect_intervals(beat_times)
        assert isinstance(result, list)

    def test_uniform_tempo_no_suspects(self) -> None:
        """Uniform beat spacing returns no suspects."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0, 4.0], dtype=np.float64)
        result = suspect_intervals(beat_times, tolerance=0.15)
        assert result == []

    def test_detects_large_interval_deviation(self) -> None:
        """Large deviation detected: interval >> median."""
        beat_times = np.array([0.0, 1.0, 2.0, 4.0, 5.0], dtype=np.float64)
        result = suspect_intervals(beat_times, tolerance=0.15)
        assert (2, 3) in result

    def test_detects_small_interval_deviation(self) -> None:
        """Small deviation detected: interval << median."""
        beat_times = np.array([0.0, 1.0, 1.5, 2.5, 3.5], dtype=np.float64)
        result = suspect_intervals(beat_times, tolerance=0.15)
        assert (1, 2) in result

    def test_returns_beat_index_pairs(self) -> None:
        """Return value is list of (i, i+1) pairs."""
        beat_times = np.array([0.0, 1.0, 2.0, 4.0, 5.0, 6.0], dtype=np.float64)
        result = suspect_intervals(beat_times, tolerance=0.15)
        for pair in result:
            assert isinstance(pair, tuple)
            assert len(pair) == 2
            assert pair[1] == pair[0] + 1

    def test_tolerance_parameter(self) -> None:
        """tolerance controls detection sensitivity."""
        beat_times = np.array([0.0, 1.0, 2.0, 2.5, 3.5], dtype=np.float64)
        strict = suspect_intervals(beat_times, tolerance=0.05)
        lenient = suspect_intervals(beat_times, tolerance=0.5)
        assert len(strict) >= len(lenient)

    def test_multiple_suspects(self) -> None:
        """Multiple deviations detected correctly."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.5, 4.5, 5.0, 6.0], dtype=np.float64)
        result = suspect_intervals(beat_times, tolerance=0.15)
        assert len(result) >= 1

    def test_returns_plain_python_ints(self) -> None:
        """Indices are plain Python ints, not numpy types."""
        beat_times = np.array([0.0, 1.0, 2.0, 4.0, 5.0], dtype=np.float64)
        result = suspect_intervals(beat_times, tolerance=0.15)
        for i, j in result:
            assert isinstance(i, int)
            assert isinstance(j, int)


class TestBeatPositionSeconds:
    """beat_position_seconds: linear interpolation of fractional beat positions."""

    def test_integer_position_returns_beat_time(self) -> None:
        """Fractional position at an integer beats returns exact beat time."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        assert beat_position_seconds(beat_times, 0.0) == pytest.approx(0.0)
        assert beat_position_seconds(beat_times, 1.0) == pytest.approx(1.0)
        assert beat_position_seconds(beat_times, 3.0) == pytest.approx(3.0)

    def test_midbeat_position_interpolates(self) -> None:
        """Fractional position between beats interpolates linearly."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        assert beat_position_seconds(beat_times, 0.5) == pytest.approx(0.5)
        assert beat_position_seconds(beat_times, 1.5) == pytest.approx(1.5)
        assert beat_position_seconds(beat_times, 2.25) == pytest.approx(2.25)

    def test_uneven_beat_times_interpolates(self) -> None:
        """Interpolation works with non-uniform beat spacing."""
        beat_times = np.array([0.0, 1.0, 3.0, 6.0], dtype=np.float64)
        assert beat_position_seconds(beat_times, 0.5) == pytest.approx(0.5)
        assert beat_position_seconds(beat_times, 1.5) == pytest.approx(2.0)
        assert beat_position_seconds(beat_times, 2.5) == pytest.approx(4.5)

    def test_error_position_negative(self) -> None:
        """ValueError when position < 0."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_position_seconds(beat_times, -0.5)

    def test_error_position_too_large(self) -> None:
        """ValueError when position > len-1."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_position_seconds(beat_times, 3.0)

    def test_error_fewer_than_two_beats(self) -> None:
        """ValueError when fewer than 2 beats."""
        beat_times = np.array([0.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_position_seconds(beat_times, 0.0)

    def test_returns_plain_float(self) -> None:
        """Return value is plain Python float."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        result = beat_position_seconds(beat_times, 0.5)
        assert isinstance(result, float)
        assert not isinstance(result, np.ndarray)


class TestSecondsToBeatPosition:
    """seconds_to_beat_position: inverse of beat_position_seconds."""

    def test_beat_time_returns_integer_position(self) -> None:
        """Seconds at a beat time returns the beat index."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        assert seconds_to_beat_position(beat_times, 0.0) == pytest.approx(0.0)
        assert seconds_to_beat_position(beat_times, 1.0) == pytest.approx(1.0)
        assert seconds_to_beat_position(beat_times, 3.0) == pytest.approx(3.0)

    def test_midbeat_time_returns_fractional_position(self) -> None:
        """Seconds between beats returns fractional position."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        assert seconds_to_beat_position(beat_times, 0.5) == pytest.approx(0.5)
        assert seconds_to_beat_position(beat_times, 1.5) == pytest.approx(1.5)
        assert seconds_to_beat_position(beat_times, 2.25) == pytest.approx(2.25)

    def test_uneven_beat_times_converts_correctly(self) -> None:
        """Conversion works with non-uniform beat spacing."""
        beat_times = np.array([0.0, 1.0, 3.0, 6.0], dtype=np.float64)
        assert seconds_to_beat_position(beat_times, 0.5) == pytest.approx(0.5)
        assert seconds_to_beat_position(beat_times, 2.0) == pytest.approx(1.5)
        assert seconds_to_beat_position(beat_times, 4.5) == pytest.approx(2.5)

    def test_before_first_beat_clamped_to_zero(self) -> None:
        """Seconds before first beat clamped to 0."""
        beat_times = np.array([1.0, 2.0, 3.0], dtype=np.float64)
        assert seconds_to_beat_position(beat_times, 0.0) == pytest.approx(0.0)
        assert seconds_to_beat_position(beat_times, -1.0) == pytest.approx(0.0)

    def test_after_last_beat_clamped_to_max(self) -> None:
        """Seconds after last beat clamped to len-1."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        assert seconds_to_beat_position(beat_times, 2.0) == pytest.approx(2.0)
        assert seconds_to_beat_position(beat_times, 5.0) == pytest.approx(2.0)

    def test_error_fewer_than_two_beats(self) -> None:
        """ValueError when fewer than 2 beats."""
        beat_times = np.array([0.0], dtype=np.float64)
        with pytest.raises(ValueError):
            seconds_to_beat_position(beat_times, 0.0)

    def test_round_trip_conversion(self) -> None:
        """Converting position -> seconds -> position returns the original."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0, 5.0], dtype=np.float64)
        for pos in [0.0, 0.5, 1.0, 1.75, 2.5, 3.0, 4.0]:
            seconds = beat_position_seconds(beat_times, pos)
            result = seconds_to_beat_position(beat_times, seconds)
            assert result == pytest.approx(pos)

    def test_returns_plain_float(self) -> None:
        """Return value is plain Python float."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        result = seconds_to_beat_position(beat_times, 0.5)
        assert isinstance(result, float)
        assert not isinstance(result, np.ndarray)


class TestBeatSpanSecondsWithFloats:
    """beat_span_seconds with fractional beat positions."""

    def test_integer_positions_work_as_before(self) -> None:
        """Existing integer-based tests still pass."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0, 4.0], dtype=np.float64)
        start_sec, end_sec = beat_span_seconds(beat_times, 1.0, 3.0)
        assert start_sec == pytest.approx(1.0)
        assert end_sec == pytest.approx(3.0)

    def test_fractional_positions(self) -> None:
        """Fractional positions interpolate correctly."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0, 4.0], dtype=np.float64)
        start_sec, end_sec = beat_span_seconds(beat_times, 0.5, 2.5)
        assert start_sec == pytest.approx(0.5)
        assert end_sec == pytest.approx(2.5)

    def test_uneven_spacing_with_floats(self) -> None:
        """Fractional spans with non-uniform beat times."""
        beat_times = np.array([0.0, 1.0, 3.0, 6.0], dtype=np.float64)
        start_sec, end_sec = beat_span_seconds(beat_times, 0.5, 2.5)
        assert start_sec == pytest.approx(0.5)
        assert end_sec == pytest.approx(4.5)

    def test_error_start_negative(self) -> None:
        """ValueError when start_beat < 0."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, -0.1, 1.0)

    def test_error_start_equals_end(self) -> None:
        """ValueError when start_beat >= end_beat."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, 1.0, 1.0)

    def test_error_end_too_large(self) -> None:
        """ValueError when end_beat >= len(beat_times)."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        with pytest.raises(ValueError):
            beat_span_seconds(beat_times, 0.0, 3.0)

    def test_returns_plain_floats(self) -> None:
        """Return values are plain Python floats."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        start_sec, end_sec = beat_span_seconds(beat_times, 0.0, 1.0)
        assert isinstance(start_sec, float)
        assert isinstance(end_sec, float)


class TestBeatsFingerprint:
    """beats_fingerprint: stable hash of beat times."""

    def test_same_beats_same_fingerprint(self) -> None:
        """Same beat times produce the same fingerprint."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        fp1 = beats_fingerprint(beat_times)
        fp2 = beats_fingerprint(beat_times)
        assert fp1 == fp2

    def test_fingerprint_includes_count(self) -> None:
        """Different beat counts produce different fingerprints."""
        beats_4 = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        beats_3 = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        assert beats_fingerprint(beats_4) != beats_fingerprint(beats_3)

    def test_1ms_change_changes_fingerprint(self) -> None:
        """1 ms change in beat times changes the fingerprint."""
        beats_1 = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        beats_2 = np.array([0.0, 1.001, 2.0, 3.0], dtype=np.float64)
        assert beats_fingerprint(beats_1) != beats_fingerprint(beats_2)

    def test_sub_millisecond_change_same_fingerprint(self) -> None:
        """Sub-1ms change in beat times produces same fingerprint."""
        beats_1 = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        beats_2 = np.array([0.0, 1.0005, 2.0, 3.0], dtype=np.float64)
        assert beats_fingerprint(beats_1) == beats_fingerprint(beats_2)

    def test_fingerprint_is_16_chars(self) -> None:
        """Fingerprint is exactly 16 hex characters."""
        beat_times = np.array([0.0, 1.0, 2.0, 3.0], dtype=np.float64)
        fp = beats_fingerprint(beat_times)
        assert len(fp) == 16
        assert all(c in "0123456789abcdef" for c in fp)

    def test_returns_string(self) -> None:
        """Return value is a plain string."""
        beat_times = np.array([0.0, 1.0, 2.0], dtype=np.float64)
        result = beats_fingerprint(beat_times)
        assert isinstance(result, str)


class TestSecondsToSample:
    """seconds_to_sample: convert seconds to sample index."""

    def test_zero_seconds_is_zero_sample(self) -> None:
        """0 seconds -> 0 samples."""
        assert seconds_to_sample(0.0, 44100) == 0

    def test_positive_seconds(self) -> None:
        """Positive seconds convert correctly."""
        assert seconds_to_sample(1.0, 44100) == 44100
        assert seconds_to_sample(0.5, 44100) == 22050
        assert seconds_to_sample(2.0, 48000) == 96000

    def test_rounding(self) -> None:
        """Results are rounded correctly."""
        assert seconds_to_sample(1.001, 44100) == 44144
        assert seconds_to_sample(0.5, 44100) == 22050

    def test_negative_clamped_to_zero(self) -> None:
        """Negative seconds clamp to 0 samples."""
        assert seconds_to_sample(-1.0, 44100) == 0
        assert seconds_to_sample(-0.5, 44100) == 0

    def test_returns_plain_int(self) -> None:
        """Return value is plain Python int."""
        result = seconds_to_sample(1.0, 44100)
        assert isinstance(result, int)
        assert not isinstance(result, np.integer)


class TestFormatTimecode:
    """format_timecode: format seconds as H:MM:SS.mmm."""

    def test_zero_seconds(self) -> None:
        """0 seconds -> "0:00:00.000"."""
        assert format_timecode(0.0) == "0:00:00.000"

    def test_seconds_only(self) -> None:
        """Seconds without minutes or hours."""
        assert format_timecode(3.25) == "0:00:03.250"
        assert format_timecode(59.999) == "0:00:59.999"

    def test_milliseconds_round_up_carry(self) -> None:
        """Rounding to 1000 ms carries into the seconds instead of printing 4 digits."""
        assert format_timecode(2.9996) == "0:00:03.000"
        assert format_timecode(59.9996) == "0:01:00.000"
        assert format_timecode(3599.9999) == "1:00:00.000"

    def test_minutes_and_seconds(self) -> None:
        """Seconds with minutes."""
        assert format_timecode(62.5) == "0:01:02.500"
        assert format_timecode(125.0) == "0:02:05.000"

    def test_hours_minutes_seconds(self) -> None:
        """Full timecode with hours."""
        assert format_timecode(3725.5) == "1:02:05.500"
        assert format_timecode(7325.0) == "2:02:05.000"

    def test_milliseconds_precision(self) -> None:
        """Milliseconds are formatted with 3 digits."""
        assert format_timecode(0.5) == "0:00:00.500"
        assert format_timecode(1.001) == "0:00:01.001"
        assert format_timecode(1.1) == "0:00:01.100"

    def test_rounding_of_milliseconds(self) -> None:
        """Milliseconds are rounded correctly."""
        assert format_timecode(0.0015) == "0:00:00.002"
        assert format_timecode(0.0004) == "0:00:00.000"

    def test_negative_clamped_to_zero(self) -> None:
        """Negative seconds clamp to 0:00:00.000."""
        assert format_timecode(-1.0) == "0:00:00.000"
        assert format_timecode(-0.5) == "0:00:00.000"

    def test_returns_string(self) -> None:
        """Return value is a plain string."""
        result = format_timecode(3.25)
        assert isinstance(result, str)


class TestTimecodeToken:
    """timecode_token: filename-safe timecode <h>h<mm>m<ss>s<mmm>."""

    def test_zero_seconds(self) -> None:
        """0 seconds -> "0h00m00s000"."""
        assert timecode_token(0.0) == "0h00m00s000"

    def test_seconds_only(self) -> None:
        """Seconds without minutes or hours."""
        assert timecode_token(2.0) == "0h00m02s000"
        assert timecode_token(3.25) == "0h00m03s250"
        assert timecode_token(59.999) == "0h00m59s999"

    def test_milliseconds_round_up_carry(self) -> None:
        """Rounding to 1000 ms carries into the seconds."""
        assert timecode_token(2.9996) == "0h00m03s000"
        assert timecode_token(59.9996) == "0h01m00s000"
        assert timecode_token(3599.9999) == "1h00m00s000"

    def test_minutes_and_seconds(self) -> None:
        """Seconds with minutes."""
        assert timecode_token(62.5) == "0h01m02s500"
        assert timecode_token(125.0) == "0h02m05s000"

    def test_hours_minutes_seconds(self) -> None:
        """Full timecode with hours."""
        assert timecode_token(3725.5) == "1h02m05s500"
        assert timecode_token(7325.0) == "2h02m05s000"

    def test_milliseconds_precision(self) -> None:
        """Milliseconds are formatted with 3 digits."""
        assert timecode_token(0.5) == "0h00m00s500"
        assert timecode_token(1.001) == "0h00m01s001"
        assert timecode_token(1.1) == "0h00m01s100"

    def test_rounding_of_milliseconds(self) -> None:
        """Milliseconds are rounded correctly."""
        assert timecode_token(0.0015) == "0h00m00s002"
        assert timecode_token(0.0004) == "0h00m00s000"

    def test_negative_clamped_to_zero(self) -> None:
        """Negative seconds clamp to 0h00m00s000."""
        assert timecode_token(-1.0) == "0h00m00s000"
        assert timecode_token(-0.5) == "0h00m00s000"

    def test_returns_string(self) -> None:
        """Return value is a plain string."""
        result = timecode_token(3.25)
        assert isinstance(result, str)

    def test_no_dots_or_colons_filename_safe(self) -> None:
        """Format is filename-safe: no dots, colons, or special chars."""
        assert "." not in timecode_token(3.25)
        assert ":" not in timecode_token(3.25)
        for seconds in [0.0, 1.5, 62.5, 3725.5]:
            token = timecode_token(seconds)
            assert all(c.isalnum() or c in "hms" for c in token)


class TestBarBeatLabel:
    """bar_beat_label: format position as bar.beat with optional fraction."""

    def test_position_zero(self) -> None:
        """Position 0.0 -> "1.1"."""
        assert bar_beat_label(0.0) == "1.1"

    def test_position_at_beat(self) -> None:
        """Integer beat positions."""
        assert bar_beat_label(1.0) == "1.2"
        assert bar_beat_label(2.0) == "1.3"
        assert bar_beat_label(3.0) == "1.4"
        assert bar_beat_label(4.0) == "2.1"

    def test_position_at_bar(self) -> None:
        """Position at bar boundary."""
        assert bar_beat_label(4.0) == "2.1"
        assert bar_beat_label(8.0) == "3.1"

    def test_fractional_position_with_fraction(self) -> None:
        """Fractional positions show fraction."""
        assert bar_beat_label(0.5) == "1.1+0.50"
        assert bar_beat_label(4.25) == "2.1+0.25"
        assert bar_beat_label(6.5) == "2.3+0.50"

    def test_very_small_fraction_not_shown(self) -> None:
        """Fractions < 0.005 are not shown."""
        assert bar_beat_label(0.001) == "1.1"
        assert bar_beat_label(1.004) == "1.2"

    def test_fraction_threshold_at_0_005(self) -> None:
        """Fraction exactly 0.005 is shown."""
        assert bar_beat_label(0.005) == "1.1+0.01"

    def test_rounding_near_integer(self) -> None:
        """Positions within 1e-9 of an integer are rounded."""
        pos = 1.0 + 1e-10
        assert bar_beat_label(pos) == "1.2"

    def test_custom_beats_per_bar(self) -> None:
        """Custom beats_per_bar parameter."""
        assert bar_beat_label(0.0, beats_per_bar=3) == "1.1"
        assert bar_beat_label(3.0, beats_per_bar=3) == "2.1"
        assert bar_beat_label(1.5, beats_per_bar=3) == "1.2+0.50"

    def test_returns_string(self) -> None:
        """Return value is a plain string."""
        result = bar_beat_label(1.5)
        assert isinstance(result, str)
