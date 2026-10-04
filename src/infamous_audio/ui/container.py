"""Wiring for the web UI entry point — re-uses CLI adapter factories (no new adapters needed).

Mirrors cli/container.py: UI routes import from here, not directly from cli/container.
"""

from __future__ import annotations

from infamous_audio.cli.container import (
    analyze_take,
    compute_waveform,
    detect_onsets,
    drum_mapper,
    extract_region,
    render_preview,
    transcribe_bass,
    transcribe_drums,
    warp_take,
    wav_metadata_writer,
)

__all__ = [
    "analyze_take",
    "compute_waveform",
    "detect_onsets",
    "drum_mapper",
    "extract_region",
    "render_preview",
    "transcribe_bass",
    "transcribe_drums",
    "warp_take",
    "wav_metadata_writer",
]
