"""Use cases that turn a recorded instrument into a MIDI file."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

from infamous_audio.application.ports import (
    AttackDetector,
    AudioFiles,
    DrumMapper,
    MidiFiles,
    PitchTracker,
    SignalAnalyzer,
)
from infamous_audio.domain.bass import BassTranscription, render_bass_song, transcribe_bass
from infamous_audio.domain.drums.kit import DrumPiece
from infamous_audio.domain.drums.transcription import (
    DrumTranscription,
    render_drum_song,
    transcribe_drums,
)
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.grid import BeatGrid, QuantizeReport
from infamous_audio.domain.signal import average_signals

DRUM_FFT_SIZE = 2048
DRUM_HOP = 128
BASS_SAMPLE_RATE = 11025  # plenty for a bass, and keeps pitch tracking fast
BASS_HOP = 128
BASS_LOUDNESS_FRAME = 1024
MIN_SECONDS_BETWEEN_ATTACKS = 0.07


@dataclass(frozen=True)
class DrumMidiResult:
    transcription: DrumTranscription
    quantize: QuantizeReport | None
    mapper: DrumMapper


class TranscribeDrums:
    def __init__(self, audio: AudioFiles, analyzer: SignalAnalyzer, midi: MidiFiles):
        self._audio, self._analyzer, self._midi = audio, analyzer, midi

    def execute(
        self,
        files: Sequence[Path],
        bpm: float,
        first_beat: float,
        output: Path,
        quantize: bool,
        mapper: DrumMapper,
    ) -> DrumMidiResult:
        kit = average_signals([self._audio.read_mono(path) for path in files])
        spectrogram = self._analyzer.spectrogram(kit, DRUM_FFT_SIZE, DRUM_HOP)
        transcription = transcribe_drums(spectrogram, kit, bpm, first_beat)
        note_map = {int(piece): mapper.note(piece) for piece in DrumPiece}
        song, report = render_drum_song(transcription, note_map, quantize)
        self._midi.write(song, output)
        return DrumMidiResult(transcription, report, mapper)


@dataclass(frozen=True)
class BassMidiResult:
    transcription: BassTranscription
    quantize: QuantizeReport | None


class TranscribeBass:
    def __init__(
        self,
        audio: AudioFiles,
        analyzer: SignalAnalyzer,
        pitch: PitchTracker,
        attacks: AttackDetector,
        midi: MidiFiles,
    ):
        self._audio, self._analyzer, self._pitch, self._attacks, self._midi = (
            audio,
            analyzer,
            pitch,
            attacks,
            midi,
        )

    def execute(
        self,
        file: Path,
        bpm: float,
        output: Path,
        first_beat: float | None,
        quantize: bool,
        lowest_hz: float,
        highest_hz: float,
        attack_sensitivity: float,
    ) -> BassMidiResult:
        if quantize and first_beat is None:
            raise AudioWorkflowError("quantizing needs the time of a beat (--first-beat)")
        bass = self._audio.read_mono(file, sample_rate=BASS_SAMPLE_RATE)
        pitch_track = self._pitch.track(bass, lowest_hz, highest_hz, BASS_HOP)
        attacks = self._attacks.attacks(
            bass, BASS_HOP, attack_sensitivity, MIN_SECONDS_BETWEEN_ATTACKS
        )
        loudness = self._analyzer.loudness(bass, BASS_LOUDNESS_FRAME, BASS_HOP)
        transcription = transcribe_bass(pitch_track, attacks, loudness)
        grid = BeatGrid(bpm, first_beat) if (quantize and first_beat is not None) else None
        song, report = render_bass_song(transcription, bpm, grid)
        self._midi.write(song, output)
        return BassMidiResult(transcription, report)
