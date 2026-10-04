"""Reading and writing audio files with soundfile (and librosa for decoding and resampling)."""

from __future__ import annotations

from pathlib import Path

import soundfile as sf

from infamous_audio.domain.signal import AudioClip, AudioInfo, MonoSignal
from infamous_audio.infrastructure.librosa_analysis import load_mono


class SoundfileAudioFiles:
    def info(self, path: Path) -> AudioInfo:
        info = sf.info(str(path))
        return AudioInfo(info.samplerate, info.frames, info.subtype)

    def read_mono(self, path: Path, sample_rate: int | None = None) -> MonoSignal:
        return load_mono(path, sample_rate)

    def read_clip(self, path: Path) -> AudioClip:
        samples, sample_rate = sf.read(str(path), always_2d=True)
        return AudioClip(samples, sample_rate, sf.info(str(path)).subtype)

    def write_clip(self, path: Path, clip: AudioClip) -> None:
        sf.write(str(path), clip.samples, clip.sample_rate, subtype=clip.encoding)
