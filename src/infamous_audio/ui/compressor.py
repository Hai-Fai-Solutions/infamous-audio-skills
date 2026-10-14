"""UI glue for the audiofx compressor: parse the bridge's suggestion JSON."""

from __future__ import annotations

import json
from typing import Any, cast

import numpy as np

from infamous_audio.domain.compressor import analyze_and_suggest_raw


def analyze_and_suggest(samples: np.ndarray, sample_rate: int) -> dict[str, Any]:
    """Analyze audio and return the suggested preset as a dict."""
    return cast("dict[str, Any]", json.loads(analyze_and_suggest_raw(samples, sample_rate)))
