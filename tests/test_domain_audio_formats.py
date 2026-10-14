"""Tests for domain audio format constants."""

from infamous_audio.domain.audio_formats import (
    INPUT_SUFFIXES,
    WRITABLE_SUFFIXES,
    is_accepted_suffix,
)


def test_accepted_suffixes_covers_current_and_new_formats() -> None:
    for suffix in (
        ".wav",
        ".mp3",
        ".flac",
        ".aiff",
        ".aif",
        ".ogg",
        ".m4a",
        ".mpeg",
        ".mpg",
        ".mpga",
        ".mp2",
        ".wave",
        ".aifc",
        ".mp4",
        ".aac",
        ".wma",
        ".ra",
        ".opus",
        ".webm",
        ".amr",
    ):
        assert suffix in INPUT_SUFFIXES


def test_accepted_suffixes_excludes_unknown() -> None:
    assert ".txt" not in INPUT_SUFFIXES
    assert ".exe" not in INPUT_SUFFIXES


def test_writable_suffixes_excludes_undecodable_but_decodable_by_soundfile() -> None:
    assert ".caf" not in WRITABLE_SUFFIXES
    assert ".aifc" not in WRITABLE_SUFFIXES


def test_is_accepted_suffix_is_case_insensitive() -> None:
    assert is_accepted_suffix(".MPEG")
    assert not is_accepted_suffix(".txt")
