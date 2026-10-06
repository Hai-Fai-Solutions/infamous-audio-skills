import pytest

from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.pitch import Pitch, WarpedName
from infamous_audio.domain.time_map import identity_time_map


def test_total_semitones_mixed_signs() -> None:
    assert Pitch(2, -30).total_semitones == pytest.approx(1.7)


def test_label() -> None:
    assert Pitch(2, 15).label == "+2st+15c"
    assert Pitch(-1, -30).label == "-1st-30c"
    assert Pitch(0, 20).label == "+0st+20c"
    assert Pitch.NONE.label == ""


def test_is_zero() -> None:
    assert Pitch.NONE.is_zero
    assert Pitch(0, 0).is_zero
    assert not Pitch(0, 1).is_zero


@pytest.mark.parametrize("semitones,cents", [(13, 0), (-13, 0), (0, 51), (0, -51)])
def test_out_of_range_rejected(semitones: int, cents: int) -> None:
    with pytest.raises(AudioWorkflowError):
        Pitch(semitones, cents)


@pytest.mark.parametrize(
    "name,text",
    [
        (WarpedName("kick", 120.0, Pitch.NONE), "kick_120bpm"),
        (WarpedName("kick", 97.5, Pitch(2, 15)), "kick_97.5bpm_+2st+15c"),
        (WarpedName("kick", None, Pitch(-1, 0)), "kick_-1st+0c"),
        (WarpedName("kick", 100.0, Pitch(2, -30)), "kick_100bpm_+2st-30c"),
        (WarpedName("take_120bpm_final", 100.0, Pitch.NONE), "take_120bpm_final_100bpm"),
    ],
)
def test_format_parse_round_trip(name: WarpedName, text: str) -> None:
    assert name.format() == text
    assert WarpedName.parse(text) == name


def test_parse_plain_name_is_none() -> None:
    assert WarpedName.parse("drums") is None
    assert WarpedName.parse("take_120bpm_final") is None


def test_parse_out_of_range_pitch_is_none() -> None:
    assert WarpedName.parse("kick_+20st+0c") is None


def test_identity_time_map() -> None:
    time_map = identity_time_map(48000, 96000)
    assert time_map.anchors == ((0, 0), (96000, 96000))
    assert time_map.target_duration == 2.0
    assert time_map.slowest_ratio == 1.0
    assert time_map.fastest_ratio == 1.0
    assert time_map.first_beat == 0.0
