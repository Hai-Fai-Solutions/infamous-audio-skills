"""Standard MIDI File (format 1) writer for the songs the domain describes."""

from __future__ import annotations

import struct
from pathlib import Path

from infamous_audio.domain.midi import Song, Track

END_OF_TRACK = b"\x00\xff\x2f\x00"
FOUR_FOUR = b"\xff\x58\x04\x04\x02\x18\x08"
_BEFORE_NOTE_ON, _NOTE_ON = 0, 1  # at one tick, note-offs and setup go before new notes


def variable_length(value: int) -> bytes:
    """MIDI's variable-length quantity: seven bits per byte, high bit set on all but the last."""
    groups = [value & 0x7F]
    value >>= 7
    while value:
        groups.append((value & 0x7F) | 0x80)
        value >>= 7
    return bytes(reversed(groups))


def _track_name(name: str) -> bytes:
    encoded = name.encode()
    return b"\xff\x03" + variable_length(len(encoded)) + encoded


def _chunk(events: list[tuple[int, int, bytes]]) -> bytes:
    data, previous = b"", 0
    for tick, _, message in sorted(events, key=lambda event: (event[0], event[1])):
        data += variable_length(tick - previous) + message
        previous = tick
    data += END_OF_TRACK
    return b"MTrk" + struct.pack(">I", len(data)) + data


def _tempo_chunk(song: Song) -> bytes:
    events = [
        (0, _BEFORE_NOTE_ON, _track_name(song.tempo_track_name)),
        (0, _BEFORE_NOTE_ON, FOUR_FOUR),
    ]
    for change in song.tempo_changes:
        tempo = b"\xff\x51\x03" + struct.pack(">I", change.microseconds_per_quarter)[1:]
        events.append((change.tick, _BEFORE_NOTE_ON, tempo))
    return _chunk(events)


def _note_chunk(track: Track) -> bytes:
    events = [(0, _BEFORE_NOTE_ON, _track_name(track.name))]
    if track.program is not None:
        events.append((0, _BEFORE_NOTE_ON, bytes([0xC0 | track.channel, track.program])))
    for note in track.notes:
        events.append(
            (note.start_tick, _NOTE_ON, bytes([0x90 | track.channel, note.pitch, note.velocity]))
        )
        events.append(
            (note.end_tick, _BEFORE_NOTE_ON, bytes([0x80 | track.channel, note.pitch, 0]))
        )
    return _chunk(events)


def encode(song: Song) -> bytes:
    header = b"MThd" + struct.pack(">IHHH", 6, 1, 1 + len(song.tracks), song.pulses_per_quarter)
    return header + _tempo_chunk(song) + b"".join(_note_chunk(track) for track in song.tracks)


class StandardMidiFiles:
    def write(self, song: Song, path: Path) -> None:
        path.write_bytes(encode(song))
