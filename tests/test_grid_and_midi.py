import numpy as np
import pytest

from infamous_audio.adapters.midi.standard_midi import encode, variable_length
from infamous_audio.domain.grid import BeatGrid, refine_anchor
from infamous_audio.domain.midi import Note, Song, TempoChange, Track, constant_tempo


def test_refine_anchor_snaps_a_rough_beat_onto_the_pulse_of_the_hits():
    eighth = 60.0 / 120 / 2
    hits = 0.31 + np.arange(40) * eighth
    assert refine_anchor(hits, 120, rough_beat=0.36) == pytest.approx(0.31)
    assert refine_anchor(hits, 120, rough_beat=0.80) == pytest.approx(0.31 + 2 * eighth)


def test_grid_places_its_anchor_on_bar_one_beat_two():
    grid = BeatGrid(bpm=120, anchor=0.3)
    assert grid.sixteenth_tick(grid.nearest_sixteenth(0.3)) == 480
    assert grid.sixteenth_tick(grid.nearest_sixteenth(0.3 + grid.beat)) == 960
    assert grid.audio_shift_ms == pytest.approx(200)


def test_distance_to_sixteenth_is_signed():
    grid = BeatGrid(bpm=120, anchor=0.0)
    assert grid.distance_to_sixteenth_ms(0.135) == pytest.approx(10)
    assert grid.distance_to_sixteenth_ms(0.115) == pytest.approx(-10)


@pytest.mark.parametrize(
    ("value", "encoded"),
    [(0, b"\x00"), (127, b"\x7f"), (128, b"\x81\x00"), (480, b"\x83\x60"), (0x3FFF, b"\xff\x7f")],
)
def test_variable_length_quantity(value, encoded):
    assert variable_length(value) == encoded


def test_encoded_song_has_a_tempo_track_and_one_track_per_instrument():
    notes = (Note(0, 60, 36, 100), Note(480, 540, 38, 90))
    song = Song("Tempo", (constant_tempo(120),), (Track("Drums", 9, notes),))
    data = encode(song)
    assert data[:4] == b"MThd"
    assert data[8:14] == b"\x00\x01\x00\x02\x01\xe0"  # format 1, two tracks, 480 ppq
    assert data.count(b"MTrk") == 2
    assert b"\xff\x51\x03\x07\xa1\x20" in data  # 500000 microseconds per quarter = 120 BPM
    assert b"\x99\x24\x64" in data and b"\x89\x24\x00" in data


def test_note_off_is_written_before_a_note_on_at_the_same_tick():
    notes = (Note(0, 480, 40, 100), Note(480, 960, 40, 100))
    data = encode(Song("Tempo", (TempoChange(0, 500000),), (Track("Bass", 0, notes, program=34),)))
    assert data.index(b"\x80\x28\x00") < data.rindex(b"\x90\x28\x64")
    assert b"\xc0\x22" in data
