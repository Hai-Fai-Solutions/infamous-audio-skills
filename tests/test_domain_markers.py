import numpy as np
import pytest

from infamous_audio.domain.markers import Marker, region_markers
from infamous_audio.domain.regions import seconds_to_sample

SR = 22050
BEATS = 0.25 + 0.5 * np.arange(40)


def _summary(markers: list[Marker]) -> list[tuple[str, str]]:
    return [(m.kind, m.label) for m in markers]


def test_whole_beat_span() -> None:
    markers = region_markers(BEATS, 4, 8, SR)
    assert _summary(markers) == [
        ("start", "start 2.1"),
        ("beat", "2.2"),
        ("beat", "2.3"),
        ("beat", "2.4"),
        ("end", "end 3.1"),
    ]
    start = seconds_to_sample(BEATS[4], SR)
    assert [m.offset for m in markers] == [
        seconds_to_sample(BEATS[k], SR) - start for k in range(4, 9)
    ]


def test_bar_inside_span() -> None:
    markers = region_markers(BEATS, 2, 7, SR)
    assert ("bar", "Bar 2") in _summary(markers)
    bar = next(m for m in markers if m.kind == "bar")
    assert bar.offset == seconds_to_sample(BEATS[4], SR) - seconds_to_sample(BEATS[2], SR)
    assert [m.label for m in markers if m.kind == "bar"] == ["Bar 2"]


def test_fractional_span() -> None:
    markers = region_markers(BEATS, 4.25, 6.75, SR)
    assert _summary(markers) == [
        ("start", "start 2.1+0.25"),
        ("beat", "2.2"),
        ("beat", "2.3"),
        ("end", "end 2.3+0.75"),
    ]
    start = seconds_to_sample(0.25 + 0.5 * 4.25, SR)
    assert markers[1].offset == seconds_to_sample(BEATS[5], SR) - start
    assert markers[-1].offset == seconds_to_sample(0.25 + 0.5 * 6.75, SR) - start


def test_start_on_bar_not_duplicated() -> None:
    markers = region_markers(BEATS, 8, 9.5, SR)
    assert _summary(markers) == [
        ("start", "start 3.1"),
        ("beat", "3.2"),
        ("end", "end 3.2+0.50"),
    ]


def test_end_on_bar_not_duplicated() -> None:
    markers = region_markers(BEATS, 6, 8, SR)
    assert _summary(markers) == [("start", "start 2.3"), ("beat", "2.4"), ("end", "end 3.1")]


def test_adjacent_beats_have_no_inner_markers() -> None:
    assert _summary(region_markers(BEATS, 3, 4, SR)) == [
        ("start", "start 1.4"),
        ("end", "end 2.1"),
    ]


def test_ordering_uniqueness_and_bounds() -> None:
    markers = region_markers(BEATS, 1.5, 21.5, SR)
    offsets = [m.offset for m in markers]
    assert offsets == sorted(set(offsets))
    assert offsets[0] == 0
    assert offsets[-1] == markers[-1].offset
    assert all(0 <= o <= offsets[-1] for o in offsets)
    assert sum(m.kind == "bar" for m in markers) == 5


def test_colliding_offsets_keep_priority() -> None:
    beats = np.array([0.0, 1e-6, 1.0, 2.0])
    markers = region_markers(beats, 0, 2, 1000)
    assert [m.offset for m in markers] == sorted({m.offset for m in markers})
    assert markers[0].kind == "start"
    assert all(m.label != "1.2" for m in markers)


def test_warped_grid() -> None:
    warped = 1.0 + 0.5 * np.arange(20)
    markers = region_markers(warped, 4, 8, SR)
    assert [m.offset for m in markers] == [0, 11025, 22050, 33075, 44100]


def test_custom_beats_per_bar() -> None:
    markers = region_markers(BEATS, 0, 7, SR, beats_per_bar=3)
    assert [m.label for m in markers if m.kind == "bar"] == ["Bar 2", "Bar 3"]


@pytest.mark.parametrize(("start", "end"), [(4, 4), (8, 4), (-1, 4), (4, 40), (4, 100)])
def test_invalid_positions(start: float, end: float) -> None:
    with pytest.raises(ValueError):
        region_markers(BEATS, start, end, SR)
