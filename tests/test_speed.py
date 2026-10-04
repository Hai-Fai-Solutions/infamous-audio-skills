import numpy as np

from infamous_audio.domain.speed import (
    SAME_TAKE_CORRELATION,
    SpeedMatch,
    match_onset_profiles,
    speed_candidates,
)


def test_speed_candidates_first_entry_is_true_speed():
    candidates = speed_candidates(44100)
    assert candidates[0].label == "true speed"
    assert candidates[0].assumed_sample_rate == 44100


def test_speed_candidates_excludes_own_rate_from_alternatives():
    for rate in (44100, 48000, 96000):
        candidates = speed_candidates(rate)
        assert all(c.assumed_sample_rate != rate for c in candidates[1:])


def test_speed_candidates_for_48k_includes_44k_and_96k():
    candidates = speed_candidates(48000)
    rates = [c.assumed_sample_rate for c in candidates]
    assert 44100 in rates
    assert 96000 in rates


def test_match_onset_profiles_identical_signals_correlate_near_one():
    rng = np.random.default_rng(0)
    profile = rng.random(200) + 0.1
    corr, offset = match_onset_profiles(profile, profile)
    assert corr > 0.99
    assert abs(offset) < 0.02


def test_match_onset_profiles_unrelated_signals_have_low_correlation():
    rng = np.random.default_rng(0)
    a = rng.random(300)
    b = rng.random(300)
    corr, _ = match_onset_profiles(a, b)
    assert corr < SAME_TAKE_CORRELATION


def test_match_onset_profiles_shifted_copy_finds_the_offset():
    profile = np.zeros(200)
    profile[50::20] = 1.0  # beats every 20 frames
    shifted = np.zeros(200)
    shifted[55::20] = 1.0  # same pattern, 5 frames late
    corr, offset = match_onset_profiles(profile, shifted)
    assert corr > SAME_TAKE_CORRELATION


def test_speed_match_is_same_take_above_threshold():
    assert SpeedMatch("a", 1.0, SAME_TAKE_CORRELATION + 0.01, 0.0).is_same_take


def test_speed_match_is_not_same_take_below_threshold():
    assert not SpeedMatch("b", 1.0, SAME_TAKE_CORRELATION - 0.01, 0.0).is_same_take
