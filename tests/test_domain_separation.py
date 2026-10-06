"""Tests for stem separation domain types."""

from __future__ import annotations

from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import (
    SEPARATION_PROTOCOL,
    HelperVersion,
    ModelRef,
    RemoveKind,
    SeparateAll,
    StemKind,
    output_name,
)


def test_output_name_for_stem() -> None:
    """Test output name for separation (not removal)."""
    result = output_name("mix", ModelRef("htdemucs", "1"), StemKind.BASS, False)
    assert result == "mix__htdemucs__bass"


def test_output_name_for_removal() -> None:
    """Test output name for removal."""
    result = output_name("mix", ModelRef("htdemucs", "1"), StemKind.BASS, True)
    assert result == "mix__htdemucs__no_bass"


def test_helper_compatible_only_on_equal_protocol() -> None:
    """Test that HelperVersion.is_compatible only returns True for matching protocol."""
    compatible = HelperVersion("1.0", SEPARATION_PROTOCOL)
    incompatible = HelperVersion("1.0", SEPARATION_PROTOCOL + 1)
    assert compatible.is_compatible is True
    assert incompatible.is_compatible is False


def test_cancel_token_starts_clear_and_latches() -> None:
    """Test that CancelToken starts not cancelled and can be cancelled."""
    token = CancelToken()
    assert token.cancelled is False
    token.cancel()
    assert token.cancelled is True


def test_stem_kind_values() -> None:
    """Test that StemKind has the expected string values."""
    assert StemKind.DRUMS.value == "drums"
    assert StemKind.BASS.value == "bass"
    assert StemKind.VOCALS.value == "vocals"
    assert StemKind.OTHER.value == "other"


def test_separate_all_hash_and_equality() -> None:
    """Test that SeparateAll instances are equal and hashable."""
    a = SeparateAll()
    b = SeparateAll()
    assert a == b
    assert hash(a) == hash(b)
    assert {a, b} == {a}


def test_remove_kind_hash_and_equality() -> None:
    """Test that RemoveKind instances with same kind are equal and hashable."""
    a = RemoveKind(StemKind.BASS)
    b = RemoveKind(StemKind.BASS)
    assert a == b
    assert hash(a) == hash(b)
    assert {a, b} == {a}


def test_cancel_token_can_be_cancelled_multiple_times() -> None:
    """Test that CancelToken can be cancelled multiple times idempotently."""
    token = CancelToken()
    token.cancel()
    assert token.cancelled is True
    token.cancel()
    assert token.cancelled is True
