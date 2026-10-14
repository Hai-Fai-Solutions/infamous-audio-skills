"""Accepted and writable audio file suffixes.

Pure domain constants — no I/O, no imports beyond the standard library.
"""

from __future__ import annotations

# All suffixes the product accepts as input (lowercase, including the dot).
INPUT_SUFFIXES: frozenset[str] = frozenset(
    {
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
    }
)

# Suffixes libsndfile (soundfile) can *encode* (a subset of INPUT_SUFFIXES).
# Excludes formats that are read-only in libsndfile: .caf, .aifc.
WRITABLE_SUFFIXES: frozenset[str] = frozenset(
    {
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
        ".mp4",
        ".aac",
        ".wma",
        ".ra",
        ".opus",
        ".webm",
        ".amr",
    }
)


def is_accepted_suffix(suffix: str) -> bool:
    """Check whether *suffix* (case-insensitive) is in the accepted set."""
    return suffix.lower() in INPUT_SUFFIXES
