"""Embeds BWF, INFO, cue/adtl, smpl and acid chunks into a WAV file with plain struct code."""

from __future__ import annotations

import os
import shutil
import struct
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import BinaryIO

from infamous_audio.application.ports import WavMetadata
from infamous_audio.domain.errors import AudioWorkflowError

_MAX_SIZE = 0xFFFFFFFF
_COPY_BLOCK = 1 << 20
_DROPPED_IDS = {b"bext", b"cue ", b"smpl", b"acid"}
_DROPPED_LIST_FORMS = {b"INFO", b"adtl"}


@dataclass(frozen=True)
class _Chunk:
    chunk_id: bytes
    data_start: int
    size: int
    dropped: bool = False

    @property
    def span_end(self) -> int:
        return self.data_start + self.size + (self.size & 1)


@dataclass(frozen=True)
class _Layout:
    chunks: list[_Chunk]
    sample_rate: int
    block_align: int


def _text(value: str) -> bytes:
    return value.encode("latin-1", errors="replace")


def _fixed(value: str, length: int) -> bytes:
    return _text(value)[:length].ljust(length, b"\0")


def _chunk(chunk_id: bytes, payload: bytes) -> bytes:
    pad = b"\0" if len(payload) & 1 else b""
    return chunk_id + struct.pack("<I", len(payload)) + payload + pad


def _cstring_chunk(chunk_id: bytes, prefix: bytes, value: str) -> bytes:
    return _chunk(chunk_id, prefix + _text(value) + b"\0")


def _parse(handle: BinaryIO, total: int) -> _Layout:
    head = handle.read(12)
    if len(head) < 12 or head[:4] != b"RIFF" or head[8:12] != b"WAVE":
        raise AudioWorkflowError("Not a RIFF/WAVE file")
    riff_end = min(total, struct.unpack("<I", head[4:8])[0] + 8)
    chunks: list[_Chunk] = []
    fmt: tuple[int, int] | None = None
    pos = 12
    while pos + 8 <= riff_end:
        handle.seek(pos)
        chunk_id, size = struct.unpack("<4sI", handle.read(8))
        chunk = _Chunk(chunk_id, pos + 8, size)
        if chunk.data_start + size > total:
            raise AudioWorkflowError("WAV file has a truncated chunk")
        if chunk_id == b"fmt ":
            if size < 16:
                raise AudioWorkflowError("WAV fmt chunk is too short")
            raw = handle.read(16)
            _, _, rate, _, align, _ = struct.unpack("<HHIIHH", raw)
            fmt = (rate, align)
        dropped = chunk_id in _DROPPED_IDS
        if chunk_id == b"LIST" and size >= 4:
            dropped = handle.read(4) in _DROPPED_LIST_FORMS
        chunks.append(_Chunk(chunk_id, chunk.data_start, size, dropped))
        pos = chunk.span_end
    if fmt is None or not any(c.chunk_id == b"data" for c in chunks):
        raise AudioWorkflowError("WAV file lacks fmt or data chunk")
    return _Layout(chunks, fmt[0], max(fmt[1], 1))


def _bext(meta: WavMetadata) -> bytes:
    ref = meta.time_reference_samples
    payload = (
        _fixed(meta.description, 256)
        + _fixed(meta.originator, 32)
        + _fixed("", 32)
        + _fixed(meta.created.strftime("%Y-%m-%d"), 10)
        + _fixed(meta.created.strftime("%H:%M:%S"), 8)
        + struct.pack("<IIH", ref & 0xFFFFFFFF, (ref >> 32) & 0xFFFFFFFF, 1)
        + bytes(64)
        + bytes(190)
    )
    return _chunk(b"bext", payload)


def _info(meta: WavMetadata) -> bytes:
    items = [
        (b"INAM", meta.title),
        (b"ICMT", meta.description),
        (b"ISFT", meta.software),
        (b"ICRD", meta.created.strftime("%Y-%m-%d")),
    ]
    body = b"INFO" + b"".join(_cstring_chunk(cid, b"", value) for cid, value in items)
    return _chunk(b"LIST", body)


def _cue_and_adtl(meta: WavMetadata) -> bytes:
    if not meta.markers:
        return b""
    points = b"".join(
        struct.pack("<II4sIII", i, i - 1, b"data", 0, 0, marker.offset)
        for i, marker in enumerate(meta.markers, start=1)
    )
    cue = _chunk(b"cue ", struct.pack("<I", len(meta.markers)) + points)
    labels = b"".join(
        _cstring_chunk(b"labl", struct.pack("<I", i), marker.label)
        for i, marker in enumerate(meta.markers, start=1)
    )
    return cue + _chunk(b"LIST", b"adtl" + labels)


def _smpl(sample_rate: int, frames: int) -> bytes:
    header = struct.pack("<IIIIIIIII", 0, 0, round(1e9 / sample_rate), 60, 0, 0, 0, 1, 0)
    loop = struct.pack("<IIIIII", 0, 0, 0, max(frames - 1, 0), 0, 0)
    return _chunk(b"smpl", header + loop)


def _acid(meta: WavMetadata, tempo: float, sample_rate: int, frames: int) -> bytes:
    beats = meta.beats if meta.beats is not None else round(frames / sample_rate * tempo / 60.0)
    # ACIDized layout: flags 0x10, root 60, 0x8000, float 0, beats, meter 4/4, float32 tempo.
    payload = struct.pack("<IHHfIHHf", 0x10, 60, 0x8000, 0.0, beats, 4, 4, tempo)
    return _chunk(b"acid", payload)


def _copy(src: BinaryIO, dst: BinaryIO, start: int, length: int) -> None:
    src.seek(start)
    remaining = length
    while remaining > 0:
        block = src.read(min(_COPY_BLOCK, remaining))
        if not block:
            raise AudioWorkflowError("WAV file ended unexpectedly")
        dst.write(block)
        remaining -= len(block)


class RiffWavMetadataWriter:
    def embed(self, path: Path, metadata: WavMetadata) -> None:
        total = path.stat().st_size
        if total > _MAX_SIZE:
            raise AudioWorkflowError("WAV file is larger than 4 GiB")
        fd, tmp_name = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.", suffix=".tmp")
        tmp = Path(tmp_name)
        try:
            with os.fdopen(fd, "wb") as dst, path.open("rb") as src:
                self._write(src, dst, total, metadata)
            shutil.copymode(path, tmp)
            os.replace(tmp, path)
        except BaseException:
            tmp.unlink(missing_ok=True)
            raise

    def _write(self, src: BinaryIO, dst: BinaryIO, total: int, meta: WavMetadata) -> None:
        layout = _parse(src, total)
        data_size = next(c.size for c in layout.chunks if c.chunk_id == b"data")
        frames = data_size // layout.block_align
        dst.write(b"RIFF\0\0\0\0WAVE")
        for chunk in layout.chunks:
            if chunk.dropped:
                continue
            _copy(src, dst, chunk.data_start - 8, 8 + chunk.size)
            if chunk.size & 1:
                dst.write(b"\0")
        extra = [_bext(meta), _info(meta), _cue_and_adtl(meta)]
        if meta.loop:
            extra.append(_smpl(layout.sample_rate, frames))
        if meta.tempo_bpm is not None:
            extra.append(_acid(meta, meta.tempo_bpm, layout.sample_rate, frames))
        for block in extra:
            dst.write(block)
        size = dst.tell()
        if size > _MAX_SIZE:
            raise AudioWorkflowError("WAV file would exceed 4 GiB")
        dst.seek(4)
        dst.write(struct.pack("<I", size - 8))
