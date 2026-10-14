"""Python wrapper around the audiofx PyO3 extension."""

from __future__ import annotations

import json
from typing import Any, cast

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


def analyze_and_suggest(samples: np.ndarray, sample_rate: int) -> dict[str, Any]:
    """Analyze audio and return suggested preset as dict."""
    if _analyze_and_suggest is None:
        raise RuntimeError("audiofx extension not available")

    result = json.loads(
        _analyze_and_suggest(
            samples.astype(np.float32).ravel().tolist(),
            sample_rate,
        )
    )
    return cast("dict[str, Any]", result)
