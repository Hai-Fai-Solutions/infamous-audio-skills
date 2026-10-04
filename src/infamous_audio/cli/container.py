"""Composition root: the one place that knows which adapters serve which use case.

Adapters are imported inside the factory functions, so `--help` does not pay for loading librosa.
"""

from __future__ import annotations

from infamous_audio.application.tempo import (
    AnalyzeTake,
    CompareSpeed,
    ExportTempoMap,
    VerifyGrid,
    WarpTake,
)
from infamous_audio.application.transcription import TranscribeBass, TranscribeDrums


def analyze_take() -> AnalyzeTake:
    from infamous_audio.infrastructure.audio_files import SoundfileAudioFiles
    from infamous_audio.infrastructure.beats_json import JsonBeatsRepository
    from infamous_audio.infrastructure.librosa_analysis import (
        LibrosaBeatTracker,
        LibrosaSignalAnalyzer,
    )

    return AnalyzeTake(
        SoundfileAudioFiles(), LibrosaSignalAnalyzer(), LibrosaBeatTracker(), JsonBeatsRepository()
    )


def compare_speed() -> CompareSpeed:
    from infamous_audio.infrastructure.audio_files import SoundfileAudioFiles
    from infamous_audio.infrastructure.librosa_analysis import LibrosaSignalAnalyzer

    return CompareSpeed(SoundfileAudioFiles(), LibrosaSignalAnalyzer())


def verify_grid() -> VerifyGrid:
    from infamous_audio.infrastructure.audio_files import SoundfileAudioFiles
    from infamous_audio.infrastructure.librosa_analysis import LibrosaBeatTracker

    return VerifyGrid(SoundfileAudioFiles(), LibrosaBeatTracker())


def warp_take() -> WarpTake:
    from infamous_audio.infrastructure.audio_files import SoundfileAudioFiles
    from infamous_audio.infrastructure.beats_json import JsonBeatsRepository
    from infamous_audio.infrastructure.rubberband_stretcher import RubberbandStretcher

    return WarpTake(
        SoundfileAudioFiles(), RubberbandStretcher(), JsonBeatsRepository(), verify_grid()
    )


def export_tempo_map() -> ExportTempoMap:
    from infamous_audio.infrastructure.beats_json import JsonBeatsRepository
    from infamous_audio.infrastructure.midi_files import StandardMidiFiles

    return ExportTempoMap(JsonBeatsRepository(), StandardMidiFiles())


def transcribe_drums() -> TranscribeDrums:
    from infamous_audio.infrastructure.audio_files import SoundfileAudioFiles
    from infamous_audio.infrastructure.librosa_analysis import LibrosaSignalAnalyzer
    from infamous_audio.infrastructure.midi_files import StandardMidiFiles

    return TranscribeDrums(SoundfileAudioFiles(), LibrosaSignalAnalyzer(), StandardMidiFiles())


def transcribe_bass() -> TranscribeBass:
    from infamous_audio.infrastructure.audio_files import SoundfileAudioFiles
    from infamous_audio.infrastructure.librosa_analysis import (
        LibrosaAttackDetector,
        LibrosaPitchTracker,
        LibrosaSignalAnalyzer,
    )
    from infamous_audio.infrastructure.midi_files import StandardMidiFiles

    return TranscribeBass(
        SoundfileAudioFiles(),
        LibrosaSignalAnalyzer(),
        LibrosaPitchTracker(),
        LibrosaAttackDetector(),
        StandardMidiFiles(),
    )
