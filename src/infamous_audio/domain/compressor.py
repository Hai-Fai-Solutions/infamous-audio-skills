"""Python wrapper around the audiofx PyO3 extension."""

from __future__ import annotations

from typing import cast

import numpy as np

try:
    from audiofx import analyze_and_suggest as _analyze_and_suggest
    from audiofx import compress as _compress
except ImportError:
    _compress = None
    _analyze_and_suggest = None


def apply_compressor(
    samples: np.ndarray,
    sample_rate: int,
    threshold_db: float,
    ratio: float,
    attack_ms: float = 10.0,
    release_ms: float = 100.0,
    makeup_db: float = 0.0,
    wet_pct: float = 0.0,
) -> np.ndarray:
    """Apply VCA compression to audio samples via the Rust bridge."""
    if _compress is None:
        raise RuntimeError("audiofx extension not available")
    result = _compress(
        samples.astype(np.float32).ravel().tolist(),
        sample_rate,
        "vca",
        threshold_db,
        ratio,
        attack_ms,
        release_ms,
        makeup_db,
        wet_pct,
    )
    return np.array(result, dtype=np.float32).reshape(samples.shape)


def analyze_and_suggest_raw(samples: np.ndarray, sample_rate: int) -> str:
    """Analyze audio and return the suggested preset as JSON text.

    The bridge hands back a serialized string; parsing it is a boundary concern and
    lives in `infamous_audio.ui.compressor` (the domain layer may not import json).
    """
    if _analyze_and_suggest is None:
        raise RuntimeError("audiofx extension not available")

    return cast(
        str,
        _analyze_and_suggest(
            samples.astype(np.float32).ravel().tolist(),
            sample_rate,
        ),
    )
