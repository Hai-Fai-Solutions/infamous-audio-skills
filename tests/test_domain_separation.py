"""Tests for stem separation domain types."""

from __future__ import annotations

from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import (
    HelperVersion,
    ModelRef,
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
    v1 = HelperVersion("1.0", 1)
    assert v1.is_compatible(1) is True
    assert v1.is_compatible(2) is False


def test_cancel_token_starts_clear_and_latches() -> None:
    """Test that CancelToken starts not cancelled and can be cancelled."""
    token = CancelToken()
    assert token.cancelled is False
    token.cancel()
    assert token.cancelled is True
