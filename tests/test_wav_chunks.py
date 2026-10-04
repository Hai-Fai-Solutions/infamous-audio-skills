import shutil
import struct
import subprocess
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path

import numpy as np
import pytest
import soundfile as sf

from infamous_audio.adapters.audio.wav_chunks import RiffWavMetadataWriter
from infamous_audio.application.ports import WavMetadata
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.markers import Marker

SR = 22050
MARKERS = (
    Marker(0, "start 2.1", "start"),
    Marker(11025, "2.2", "beat"),
    Marker(44100, "Bar 3", "bar"),
    Marker(52000, "end 3.2", "end"),
)


def _meta(**overrides: object) -> WavMetadata:
    base = WavMetadata(
        title="intro",
        description="intro | drums | warped-120bpm | bars 2.1-3.1",
        created=datetime(2026, 3, 4, 5, 6, 7, tzinfo=UTC),
        time_reference_samples=(5 << 32) + 12345,
        markers=MARKERS,
        loop=True,
        tempo_bpm=120.0,
        beats=8,
    )
    fields = {**base.__dict__, **overrides}
    return WavMetadata(**fields)  # type: ignore[arg-type]


@dataclass(frozen=True)
class Chunk:
    chunk_id: bytes
    payload: bytes


def parse_riff(data: bytes) -> list[Chunk]:
    assert data[:4] == b"RIFF" and data[8:12] == b"WAVE"
    assert struct.unpack("<I", data[4:8])[0] == len(data) - 8
    assert len(data) % 2 == 0
    chunks: list[Chunk] = []
    pos = 12
    while pos < len(data):
        cid, size = struct.unpack("<4sI", data[pos : pos + 8])
        chunks.append(Chunk(cid, data[pos + 8 : pos + 8 + size]))
        pos += 8 + size + (size & 1)
    assert pos == len(data)
    return chunks


def ids(chunks: list[Chunk]) -> list[bytes]:
    return [c.chunk_id for c in chunks]


def by_id(chunks: list[Chunk], cid: bytes) -> Chunk:
    return next(c for c in chunks if c.chunk_id == cid)


def sub_chunks(payload: bytes) -> list[Chunk]:
    out: list[Chunk] = []
    pos = 4
    while pos < len(payload):
        cid, size = struct.unpack("<4sI", payload[pos : pos + 8])
        out.append(Chunk(cid, payload[pos + 8 : pos + 8 + size]))
        pos += 8 + size + (size & 1)
    return out


def list_of(chunks: list[Chunk], form: bytes) -> Chunk:
    return next(c for c in chunks if c.chunk_id == b"LIST" and c.payload[:4] == form)


def make_wav(
    path: Path, subtype: str = "PCM_16", channels: int = 1, frames: int = 60000
) -> np.ndarray:
    rng = np.random.default_rng(1)
    samples: np.ndarray = (rng.random((frames, channels)) - 0.5) * 0.5
    sf.write(str(path), samples, SR, subtype=subtype)
    return np.asarray(sf.read(str(path), always_2d=True)[0])


@pytest.mark.parametrize(("subtype", "channels"), [("PCM_16", 1), ("PCM_24", 1), ("FLOAT", 2)])
def test_embed_keeps_audio_and_writes_all_chunks(
    tmp_path: Path, subtype: str, channels: int
) -> None:
    path = tmp_path / "r.wav"
    before = make_wav(path, subtype, channels)
    original = parse_riff(path.read_bytes())

    RiffWavMetadataWriter().embed(path, _meta())

    info = sf.info(str(path))
    assert (info.frames, info.samplerate, info.channels) == (60000, SR, channels)
    after = np.asarray(sf.read(str(path), always_2d=True)[0])
    assert np.array_equal(before, after)

    chunks = parse_riff(path.read_bytes())
    for old in original:
        if old.chunk_id in (b"fmt ", b"data"):
            assert by_id(chunks, old.chunk_id) == old
    names = ids(chunks)
    tail = [b"bext", b"LIST", b"cue ", b"LIST", b"smpl", b"acid"]
    assert names[names.index(b"data") + 1 :][-6:] == tail

    bext = by_id(chunks, b"bext").payload
    assert len(bext) == 602
    assert bext[:256].rstrip(b"\0").decode() == "intro | drums | warped-120bpm | bars 2.1-3.1"
    assert bext[256:288].rstrip(b"\0") == b"infamous-audio"
    assert bext[288:320] == bytes(32)
    assert bext[320:330] == b"2026-03-04"
    assert bext[330:338] == b"05:06:07"
    low, high, version = struct.unpack("<IIH", bext[338:348])
    assert (low, high, version) == (12345, 5, 1)
    assert bext[348:] == bytes(64 + 190)

    infos = {
        c.chunk_id: c.payload.rstrip(b"\0").decode()
        for c in sub_chunks(list_of(chunks, b"INFO").payload)
    }
    assert infos == {
        b"INAM": "intro",
        b"ICMT": "intro | drums | warped-120bpm | bars 2.1-3.1",
        b"ISFT": "infamous-audio",
        b"ICRD": "2026-03-04",
    }

    cue = by_id(chunks, b"cue ").payload
    assert struct.unpack("<I", cue[:4])[0] == len(MARKERS)
    for i, marker in enumerate(MARKERS):
        rec = struct.unpack("<II4sIII", cue[4 + 24 * i : 28 + 24 * i])
        assert rec == (i + 1, i, b"data", 0, 0, marker.offset)
    labels = [
        (struct.unpack("<I", c.payload[:4])[0], c.payload[4:].rstrip(b"\0").decode())
        for c in sub_chunks(list_of(chunks, b"adtl").payload)
        if c.chunk_id == b"labl"
    ]
    assert labels == [(i + 1, m.label) for i, m in enumerate(MARKERS)]

    smpl = by_id(chunks, b"smpl").payload
    assert len(smpl) == 60
    head = struct.unpack("<9I", smpl[:36])
    assert head == (0, 0, round(1e9 / SR), 60, 0, 0, 0, 1, 0)
    assert struct.unpack("<6I", smpl[36:]) == (0, 0, 0, 59999, 0, 0)

    acid = by_id(chunks, b"acid").payload
    flags, root, _, _, beats, den, num, tempo = struct.unpack("<IHHfIHHf", acid)
    assert (flags, root, beats, den, num, tempo) == (0x10, 60, 8, 4, 4, 120.0)


def test_idempotent(tmp_path: Path) -> None:
    path = tmp_path / "r.wav"
    make_wav(path)
    writer = RiffWavMetadataWriter()
    writer.embed(path, _meta())
    first = path.read_bytes()
    writer.embed(path, _meta())
    assert path.read_bytes() == first
    assert list(tmp_path.iterdir()) == [path]


def test_optional_chunks_omitted(tmp_path: Path) -> None:
    path = tmp_path / "r.wav"
    make_wav(path)
    RiffWavMetadataWriter().embed(path, _meta(loop=False, tempo_bpm=None))
    names = ids(parse_riff(path.read_bytes()))
    assert b"smpl" not in names and b"acid" not in names
    assert b"bext" in names


def test_default_beats_computed(tmp_path: Path) -> None:
    path = tmp_path / "r.wav"
    make_wav(path, frames=SR * 4)
    RiffWavMetadataWriter().embed(path, _meta(beats=None, markers=()))
    chunks = parse_riff(path.read_bytes())
    assert struct.unpack("<IHHfIHHf", by_id(chunks, b"acid").payload)[4] == 8
    assert b"cue " not in ids(chunks)


def test_odd_length_strings_stay_padded(tmp_path: Path) -> None:
    path = tmp_path / "r.wav"
    make_wav(path)
    meta = _meta(
        title="abc",
        description="abcd",
        markers=(Marker(0, "x", "start"), Marker(5, "abcdé✓", "end")),
    )
    RiffWavMetadataWriter().embed(path, meta)
    chunks = parse_riff(path.read_bytes())
    infos = sub_chunks(list_of(chunks, b"INFO").payload)
    assert infos[0].payload == b"abc\0"
    adtl = sub_chunks(list_of(chunks, b"adtl").payload)
    assert adtl[1].payload[4:] == b"abcd\xe9?\0"


def test_preserves_foreign_chunks_and_replaces_old_ones(tmp_path: Path) -> None:
    path = tmp_path / "r.wav"
    make_wav(path)
    raw = path.read_bytes()
    extra = b"junk" + struct.pack("<I", 3) + b"abc\0"
    old_list = b"LIST" + struct.pack("<I", 4) + b"INFO"
    patched = raw + extra + old_list + b"bext" + struct.pack("<I", 2) + b"zz"
    patched = patched[:4] + struct.pack("<I", len(patched) - 8) + patched[8:]
    path.write_bytes(patched)
    RiffWavMetadataWriter().embed(path, _meta())
    chunks = parse_riff(path.read_bytes())
    assert by_id(chunks, b"junk").payload == b"abc"
    assert ids(chunks).count(b"bext") == 1
    assert sum(c.chunk_id == b"LIST" and c.payload[:4] == b"INFO" for c in chunks) == 1


def test_non_wav_rejected_and_untouched(tmp_path: Path) -> None:
    path = tmp_path / "bad.wav"
    path.write_bytes(b"not a wave file at all")
    with pytest.raises(AudioWorkflowError):
        RiffWavMetadataWriter().embed(path, _meta())
    assert path.read_bytes() == b"not a wave file at all"
    assert list(tmp_path.iterdir()) == [path]


def test_truncated_wav_rejected(tmp_path: Path) -> None:
    path = tmp_path / "r.wav"
    make_wav(path)
    path.write_bytes(path.read_bytes()[:500])
    before = path.read_bytes()
    with pytest.raises(AudioWorkflowError):
        RiffWavMetadataWriter().embed(path, _meta())
    assert path.read_bytes() == before


@pytest.mark.skipif(
    shutil.which("afinfo") is None and shutil.which("ffprobe") is None,
    reason="afinfo/ffprobe not installed",
)
def test_external_tool_accepts_file(tmp_path: Path) -> None:
    path = tmp_path / "r.wav"
    make_wav(path)
    RiffWavMetadataWriter().embed(path, _meta())
    tool = ["afinfo"] if shutil.which("afinfo") else ["ffprobe", "-v", "error"]
    result = subprocess.run([*tool, str(path)], capture_output=True, check=False)
    assert result.returncode == 0
