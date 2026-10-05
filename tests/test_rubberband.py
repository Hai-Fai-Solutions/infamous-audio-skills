from pathlib import Path

import numpy as np
import pytest
import soundfile as sf

from infamous_audio.adapters.stretching import rubberband
from infamous_audio.adapters.stretching.rubberband import RubberbandStretcher
from infamous_audio.domain.pitch import Pitch
from infamous_audio.domain.signal import AudioClip
from infamous_audio.domain.time_map import TimeMap

RATE = 8000


@pytest.fixture
def commands(monkeypatch: pytest.MonkeyPatch) -> list[list[str]]:
    seen: list[list[str]] = []

    def fake_run(command: list[str]) -> None:
        seen.append(command)
        if "--pitchmap" in command:
            seen.append(["pitchmap", Path(command[command.index("--pitchmap") + 1]).read_text()])
        sf.write(command[-1], np.zeros((RATE, 1)), RATE)

    monkeypatch.setattr(rubberband.shutil, "which", lambda name: "/bin/rubberband-r3")
    monkeypatch.setattr(RubberbandStretcher, "_run", staticmethod(fake_run))
    return seen


def _stretch(pitch: Pitch | None) -> None:
    clip = AudioClip(np.zeros((RATE, 1)), RATE, "PCM_16")
    time_map = TimeMap(((0, 0), (RATE, RATE)), 1.0, 1.0, 1.0, 0.0)
    if pitch is None:
        RubberbandStretcher().stretch(clip, time_map, linked_stereo=False)
    else:
        RubberbandStretcher().stretch(clip, time_map, linked_stereo=False, pitch=pitch)


def test_no_pitch_has_no_pitch_argument(commands: list[list[str]]) -> None:
    _stretch(None)
    assert "--pitchmap" not in commands[0]


def test_pitch_passes_total_semitones_as_pitch_map(commands: list[list[str]]) -> None:
    _stretch(Pitch(2, 15))
    assert "--pitch" not in commands[0]  # rubberband drops --pitch when a time map is given
    assert commands[1] == ["pitchmap", "0 2.15\n"]


def test_zero_pitch_equals_no_pitch(commands: list[list[str]]) -> None:
    _stretch(Pitch(0, 0))
    assert "--pitchmap" not in commands[0]


def test_real_rubberband_shifts_pitch_and_keeps_length(tmp_path: Path) -> None:
    if rubberband.shutil.which(rubberband.EXECUTABLE) is None:
        pytest.skip("rubberband-r3 not installed")
    from infamous_audio.domain.time_map import identity_time_map

    rate = 22050
    t = np.arange(rate * 2) / rate
    clip = AudioClip(np.sin(2 * np.pi * 440 * t)[:, None], rate, "PCM_16")
    out = RubberbandStretcher().stretch(
        clip, identity_time_map(rate, rate * 2), linked_stereo=False, pitch=Pitch(12, 0)
    )
    assert abs(len(out.samples) - len(clip.samples)) < rate * 0.05
    spectrum = np.abs(np.fft.rfft(out.samples[:, 0]))
    peak_hz = np.argmax(spectrum) * rate / len(out.samples)
    assert peak_hz == pytest.approx(880, rel=0.03)


def test_real_rubberband_pitch_with_tempo_change(tmp_path: Path) -> None:
    if rubberband.shutil.which(rubberband.EXECUTABLE) is None:
        pytest.skip("rubberband-r3 not installed")
    rate = 22050
    t = np.arange(rate * 2) / rate
    clip = AudioClip(np.sin(2 * np.pi * 440 * t)[:, None], rate, "PCM_16")
    time_map = TimeMap(((0, 0), (rate * 2, rate * 2 + rate // 5)), 2.2, 1.1, 1.1, 0.0)
    out = RubberbandStretcher().stretch(clip, time_map, linked_stereo=False, pitch=Pitch(12, 0))
    assert abs(len(out.samples) - round(2.2 * rate)) < rate * 0.05
    spectrum = np.abs(np.fft.rfft(out.samples[:, 0]))
    assert np.argmax(spectrum) * rate / len(out.samples) == pytest.approx(880, rel=0.03)
