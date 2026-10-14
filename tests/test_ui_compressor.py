"""Tests for the ui-layer compressor glue (parses the bridge's JSON)."""

from __future__ import annotations

import numpy as np
import pytest

from infamous_audio.ui import compressor as ui_compressor


def test_analyze_and_suggest_parses_bridge_json(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(
        ui_compressor,
        "analyze_and_suggest_raw",
        lambda samples, sample_rate: '{"preset": "vca", "threshold_db": -18.0}',
    )
    result = ui_compressor.analyze_and_suggest(np.zeros(8, dtype=np.float32), 44100)
    assert result == {"preset": "vca", "threshold_db": -18.0}


def test_analyze_and_suggest_returns_dict(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(ui_compressor, "analyze_and_suggest_raw", lambda samples, sample_rate: "{}")
    result = ui_compressor.analyze_and_suggest(np.zeros(8, dtype=np.float32), 44100)
    assert isinstance(result, dict)
