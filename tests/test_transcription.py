import numpy as np
import pytest

from infamous_audio.domain.bass import (
    BassNote,
    BassTranscription,
    PitchTrack,
    pitch_name,
    render_bass_song,
    transcribe_bass,
)
from infamous_audio.domain.drums.classify import classify_hits
from infamous_audio.domain.drums.cymbals import closed_passages
from infamous_audio.domain.drums.hits import HitMeasurements
from infamous_audio.domain.drums.kit import DrumPiece, Stroke
from infamous_audio.domain.drums.transcription import DrumTranscription, render_drum_song
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.grid import BeatGrid

HOP, RATE = 128, 11025


def pitch_track(segments):
    """segments: (frames, hz or None)"""
    frequency = np.concatenate([np.full(n, hz if hz else np.nan) for n, hz in segments])
    return PitchTrack(frequency, ~np.isnan(frequency), RATE, HOP)


def hz(midi, cents=0.0):
    return 440.0 * 2 ** ((midi - 69 + cents / 100) / 12)


def test_pitch_names_use_c4_for_middle_c():
    assert [pitch_name(n) for n in (28, 33, 60)] == ["E1", "A1", "C4"]


def test_held_pitches_become_notes_and_silence_is_skipped():
    track = pitch_track([(40, hz(28)), (20, None), (40, hz(33))])
    result = transcribe_bass(track, attack_frames=np.array([]), loudness=np.ones(100))
    assert [note.pitch for note in result.notes] == [28, 33]
    assert result.notes_from_reattacks == 0


def test_an_attack_inside_a_held_pitch_splits_it_into_repeated_notes():
    track = pitch_track([(80, hz(33))])
    result = transcribe_bass(track, attack_frames=np.array([40]), loudness=np.ones(80))
    assert [note.pitch for note in result.notes] == [33, 33]
    assert result.notes[0].end == pytest.approx(result.notes[1].start)
    assert result.notes_from_reattacks == 1


def test_a_band_tuned_sharp_still_gets_the_right_notes():
    track = pitch_track([(40, hz(28, 30)), (40, hz(33, 30))])
    result = transcribe_bass(track, np.array([]), np.ones(80))
    assert result.tuning_cents == pytest.approx(30, abs=1)
    assert [note.pitch for note in result.notes] == [28, 33]


def test_a_track_without_pitch_is_an_error():
    with pytest.raises(AudioWorkflowError):
        transcribe_bass(pitch_track([(50, None)]), np.array([]), np.ones(50))


def test_quantized_bass_stays_monophonic():
    notes = [BassNote(0.00, 0.60, 28, 80), BassNote(0.26, 0.50, 33, 90)]
    song, report = render_bass_song(BassTranscription(notes, 0, 0, 1, 0), 120, BeatGrid(120, 0.0))
    first, second = song.tracks[0].notes
    assert first.end_tick <= second.start_tick
    assert report.notes == 2


def measurements(rows):
    """rows: (sub rise, body rise, sub level, body level, body hz, body db)"""
    data = np.array(rows, float)
    rise = np.zeros((len(rows), 4))
    level = np.zeros((len(rows), 4))
    rise[:, 0], rise[:, 1], level[:, 0], level[:, 1] = (
        data[:, 0],
        data[:, 1],
        data[:, 2],
        data[:, 3],
    )
    return HitMeasurements(np.arange(len(rows)) * 0.5, rise, level, data[:, 4], data[:, 5])


KICK = (30, 20, 45, 30, 70, 10)
SNARE = (0, 27, 25, 35, 190, 30)
FLOOR_TOM = (28, 24, 40, 38, 100, 30)
RACK_TOM = (1, 12, 25, 30, 146, 30)
FAINT = (0, 1, 20, 10, 300, 5)


def test_kick_snare_toms_and_unknown_hits_are_told_apart():
    pieces, snare_hz = classify_hits(measurements([KICK, SNARE] * 5 + [FLOOR_TOM, RACK_TOM, FAINT]))
    assert list(pieces[:2]) == [DrumPiece.KICK, DrumPiece.SNARE]
    assert list(pieces[-3:]) == [DrumPiece.FLOOR_TOM, DrumPiece.MID_TOM, DrumPiece.UNCERTAIN]
    assert snare_hz == pytest.approx(190)


def test_closed_passages_need_three_closed_strokes_in_a_row():
    pattern = (
        [DrumPiece.OPEN_HAT]
        + [DrumPiece.CLOSED_HAT] * 3
        + [DrumPiece.OPEN_HAT]
        + [DrumPiece.CLOSED_HAT] * 2
    )
    strokes = [Stroke(i * 0.25, piece, 80) for i, piece in enumerate(pattern)]
    passages = closed_passages(strokes)
    assert [(p.start, p.end, p.strokes) for p in passages] == [(0.25, 0.75, 3)]


def drum_transcription(strokes, grid):
    return DrumTranscription(strokes, grid, 190.0, [], 0, 0, np.array([]), [])


def test_note_map_moves_pieces_to_the_notes_a_sampler_expects():
    grid = BeatGrid(120, 0.0)
    strokes = [Stroke(0.0, DrumPiece.MID_TOM, 90), Stroke(0.5, DrumPiece.OPEN_HAT, 70)]
    song, report = render_drum_song(
        drum_transcription(strokes, grid), {47: 48, 46: 51}, quantize=False
    )
    assert [note.pitch for note in song.tracks[0].notes] == [48, 51]
    assert report is None


def test_quantizing_drums_keeps_the_louder_of_two_hits_on_one_sixteenth():
    grid = BeatGrid(120, 0.0)
    strokes = [
        Stroke(0.49, DrumPiece.SNARE, 60),
        Stroke(0.51, DrumPiece.SNARE, 110),
        Stroke(0.5, DrumPiece.KICK, 90),
    ]
    song, report = render_drum_song(drum_transcription(strokes, grid), {}, quantize=True)
    notes = song.tracks[0].notes
    assert sorted((note.pitch, note.velocity, note.start_tick) for note in notes) == [
        (36, 90, 960),
        (38, 110, 960),
    ]
    assert report.audio_shift_ms == pytest.approx(500)
