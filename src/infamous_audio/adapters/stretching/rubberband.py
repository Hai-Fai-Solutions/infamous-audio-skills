"""Time stretching with the Rubber Band command line tool (R3 engine)."""

from __future__ import annotations

import shutil
import subprocess
import tempfile
from pathlib import Path

import soundfile as sf

from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.pitch import Pitch
from infamous_audio.domain.signal import AudioClip
from infamous_audio.domain.time_map import TimeMap

EXECUTABLE = "rubberband-r3"
INSTALL_HINT = "install it with 'brew install rubberband' or 'apt install rubberband-cli'"


class RubberbandStretcher:
    def stretch(
        self,
        clip: AudioClip,
        time_map: TimeMap,
        linked_stereo: bool,
        pitch: Pitch = Pitch.NONE,
    ) -> AudioClip:
        executable = shutil.which(EXECUTABLE)
        if executable is None:
            raise AudioWorkflowError(f"{EXECUTABLE} not found; {INSTALL_HINT}")
        with tempfile.TemporaryDirectory() as workspace:
            source, target, anchors = (
                Path(workspace) / name for name in ("in.wav", "out.wav", "map.txt")
            )
            sf.write(str(source), clip.samples, clip.sample_rate, subtype=clip.encoding)
            anchors.write_text("".join(f"{src} {dst}\n" for src, dst in time_map.anchors))
            command = [
                executable,
                "-q",
                "--timemap",
                str(anchors),
                "-D",
                f"{time_map.target_duration:.6f}",
            ]
            if not pitch.is_zero:
                # --pitch is silently ignored next to --timemap; a constant pitch map is not.
                pitch_map = Path(workspace) / "pitch.txt"
                pitch_map.write_text(f"0 {pitch.total_semitones:g}\n")
                command += ["--pitchmap", str(pitch_map)]
            if linked_stereo:
                command.append("--centre-focus")
            self._run(command + [str(source), str(target)])
            samples, sample_rate = sf.read(str(target), always_2d=True)
        return AudioClip(samples, sample_rate, clip.encoding)

    @staticmethod
    def _run(command: list[str]) -> None:
        try:
            subprocess.run(command, check=True, capture_output=True, text=True)
        except subprocess.CalledProcessError as error:
            raise AudioWorkflowError(f"rubberband failed: {error.stderr.strip()}") from error
