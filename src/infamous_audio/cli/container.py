"""Composition root: the one place that knows which adapters serve which use case.

Adapters are imported inside the factory functions, so `--help` does not pay for loading librosa.
"""

from __future__ import annotations

from infamous_audio.application.ports import (
    DrumMapper,
    SkillInstaller,
    SkillSource,
    WavMetadataWriter,
)
from infamous_audio.application.tempo import (
    AnalyzeTake,
    CompareSpeed,
    ExportTempoMap,
    VerifyGrid,
    WarpTake,
)
from infamous_audio.application.transcription import TranscribeBass, TranscribeDrums
from infamous_audio.application.waveform import (
    ComputeWaveform,
    DetectOnsets,
    ExtractRegion,
    RenderPreview,
)


def analyze_take() -> AnalyzeTake:
    from infamous_audio.adapters.analysis.librosa_analysis import (
        LibrosaBeatTracker,
        LibrosaSignalAnalyzer,
    )
    from infamous_audio.adapters.audio.beats_json import JsonBeatsRepository
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles

    return AnalyzeTake(
        SoundfileAudioFiles(), LibrosaSignalAnalyzer(), LibrosaBeatTracker(), JsonBeatsRepository()
    )


def compare_speed() -> CompareSpeed:
    from infamous_audio.adapters.analysis.librosa_analysis import LibrosaSignalAnalyzer
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles

    return CompareSpeed(SoundfileAudioFiles(), LibrosaSignalAnalyzer())


def verify_grid() -> VerifyGrid:
    from infamous_audio.adapters.analysis.librosa_analysis import LibrosaBeatTracker
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles

    return VerifyGrid(SoundfileAudioFiles(), LibrosaBeatTracker())


def warp_take() -> WarpTake:
    from infamous_audio.adapters.audio.beats_json import JsonBeatsRepository
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles
    from infamous_audio.adapters.audio.warp_records_json import JsonWarpRecordStore
    from infamous_audio.adapters.stretching.rubberband import RubberbandStretcher

    return WarpTake(
        SoundfileAudioFiles(),
        RubberbandStretcher(),
        JsonBeatsRepository(),
        verify_grid(),
        JsonWarpRecordStore(),
    )


def export_tempo_map() -> ExportTempoMap:
    from infamous_audio.adapters.audio.beats_json import JsonBeatsRepository
    from infamous_audio.adapters.midi.standard_midi import StandardMidiFiles

    return ExportTempoMap(JsonBeatsRepository(), StandardMidiFiles())


def drum_mapper(kit: str) -> DrumMapper:
    if kit == "bfd3":
        from infamous_audio.adapters.midi.drum_maps.bfd3 import Bfd3DrumMapper

        return Bfd3DrumMapper()
    if kit == "sd3":
        from infamous_audio.adapters.midi.drum_maps.sd3 import Sd3DrumMapper

        return Sd3DrumMapper()
    if kit == "ez":
        from infamous_audio.adapters.midi.drum_maps.ez import EzDrummerMapper

        return EzDrummerMapper()
    from infamous_audio.adapters.midi.drum_maps.gm import GmDrumMapper

    return GmDrumMapper()


def transcribe_drums() -> TranscribeDrums:
    from infamous_audio.adapters.analysis.librosa_analysis import LibrosaSignalAnalyzer
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles
    from infamous_audio.adapters.midi.standard_midi import StandardMidiFiles

    return TranscribeDrums(SoundfileAudioFiles(), LibrosaSignalAnalyzer(), StandardMidiFiles())


def skill_source() -> SkillSource:
    from infamous_audio.adapters.skills.package_source import PackageSkillSource

    return PackageSkillSource()


def skill_installer(harness: str) -> SkillInstaller:
    if harness == "claude":
        from infamous_audio.adapters.skills.claude_code import ClaudeCodeInstaller

        return ClaudeCodeInstaller()
    from infamous_audio.domain.errors import AudioWorkflowError

    raise AudioWorkflowError(f"unknown harness '{harness}'; supported: claude")


def transcribe_bass() -> TranscribeBass:
    from infamous_audio.adapters.analysis.librosa_analysis import (
        LibrosaAttackDetector,
        LibrosaPitchTracker,
        LibrosaSignalAnalyzer,
    )
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles
    from infamous_audio.adapters.midi.standard_midi import StandardMidiFiles

    return TranscribeBass(
        SoundfileAudioFiles(),
        LibrosaSignalAnalyzer(),
        LibrosaPitchTracker(),
        LibrosaAttackDetector(),
        StandardMidiFiles(),
    )


def compute_waveform() -> ComputeWaveform:
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles

    return ComputeWaveform(SoundfileAudioFiles())


def detect_onsets() -> DetectOnsets:
    from infamous_audio.adapters.analysis.librosa_analysis import LibrosaOnsetDetector
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles

    return DetectOnsets(SoundfileAudioFiles(), LibrosaOnsetDetector())


def extract_region() -> ExtractRegion:
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles

    return ExtractRegion(SoundfileAudioFiles())


def render_preview() -> RenderPreview:
    from infamous_audio.adapters.audio.soundfile_files import SoundfileAudioFiles

    return RenderPreview(SoundfileAudioFiles())


def wav_metadata_writer() -> WavMetadataWriter:
    from infamous_audio.adapters.audio.wav_chunks import RiffWavMetadataWriter

    return RiffWavMetadataWriter()
