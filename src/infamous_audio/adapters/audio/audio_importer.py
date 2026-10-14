"""AudioFileImporter: copy decodable files, transcode undecodable ones."""

from __future__ import annotations

import shutil
from pathlib import Path

import soundfile as sf

from infamous_audio.adapters.audio.transcode import (
    transcode_available,
    transcode_to_wav,
)
from infamous_audio.application.ports import AudioImporter
from infamous_audio.domain.errors import AudioWorkflowError


class AudioFileImporter(AudioImporter):
    """Copy a file as-is if soundfile can read it; transcode to WAV otherwise."""

    def import_file(self, source: Path, dest_dir: Path) -> Path:
        dest_dir.mkdir(parents=True, exist_ok=True)
        try:
            # Probe with soundfile — if it works, copy the file verbatim.
            sf.info(str(source))
            dest = dest_dir / source.name
            shutil.copy2(source, dest)
            return dest
        except Exception:
            pass

        # soundfile couldn't decode it — try ffmpeg.
        if not transcode_available():
            raise AudioWorkflowError(
                f"Cannot decode {source.name}. "
                "Install ffmpeg to support this format: "
                "brew install ffmpeg (macOS) or apt install ffmpeg (Debian/Ubuntu)."
            )

        dest = dest_dir / f"{source.stem}.wav"
        return transcode_to_wav(source, dest)
