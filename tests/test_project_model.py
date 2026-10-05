from __future__ import annotations

import json
import os
from pathlib import Path

import pytest

from helpers import local_store
from infamous_audio.ui.projects import Project


def _project(tmp_path: Path) -> Project:
    return local_store(tmp_path).create("demo")


def _touch(path: Path, mtime: float | None = None) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"x")
    if mtime is not None:
        os.utime(path, (mtime, mtime))
    return path


def _beats(p: Project, mtime: float | None = None, bpm: float = 120.0) -> None:
    p.beats_path.write_text(json.dumps({"median_bpm": bpm, "beats": [0.25, 0.75]}))
    if mtime is not None:
        os.utime(p.beats_path, (mtime, mtime))


def _stem(p: Project, name: str = "kick.wav") -> None:
    _touch(p.stems_dir / name)


def _states(p: Project) -> list[str]:
    return [s.state for s in p.steps()]


def test_artifacts_empty(tmp_path: Path) -> None:
    assert _project(tmp_path).artifacts() == []


def test_artifacts_groups_and_ordering(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _touch(p.warped_dir / "b.wav")
    _touch(p.warped_dir / "a.wav")
    _touch(p.midi_dir / "drums_gm.mid")
    _touch(p.midi_dir / "bass.mid")
    _touch(p.midi_dir / "other.mid")
    assert [a.name for a in p.artifacts("tempo")] == ["a.wav", "b.wav"]
    assert [a.name for a in p.artifacts("drums")] == ["drums_gm.mid"]
    assert [a.name for a in p.artifacts("bass")] == ["bass.mid"]
    assert [(a.group, a.name) for a in p.artifacts()] == [
        ("tempo", "a.wav"),
        ("tempo", "b.wav"),
        ("drums", "drums_gm.mid"),
        ("bass", "bass.mid"),
    ]


def test_kit_labels(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _touch(p.midi_dir / "drums_bfd3.mid")
    _touch(p.midi_dir / "drums.mid")
    _touch(p.midi_dir / "bass.mid")
    _touch(p.warped_dir / "a.wav")
    labels = {a.name: a.label for a in p.artifacts()}
    assert labels["drums_bfd3.mid"] == "bfd3"
    assert labels["drums.mid"] == ""
    assert labels["bass.mid"] == ""
    assert labels["a.wav"] == ""


def test_artifact_urls(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _touch(p.warped_dir / "a.wav")
    _touch(p.midi_dir / "drums_gm.mid")
    _touch(p.midi_dir / "bass.mid")
    urls = {a.name: a.url for a in p.artifacts()}
    assert urls["a.wav"] == "/projects/demo/warped/a.wav"
    assert urls["drums_gm.mid"] == "/projects/demo/midi/drums_gm.mid"
    assert urls["bass.mid"] == "/projects/demo/midi/bass.mid"


def test_staleness(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _touch(p.warped_dir / "old.wav", 1000)
    _touch(p.warped_dir / "same.wav", 2000)
    _touch(p.warped_dir / "new.wav", 3000)
    assert not any(a.stale for a in p.artifacts())
    _beats(p, 2000)
    stale = {a.name: a.stale for a in p.artifacts()}
    assert stale == {"new.wav": False, "old.wav": True, "same.wav": False}


def test_fresh_project_steps(tmp_path: Path) -> None:
    p = _project(tmp_path)
    steps = p.steps()
    assert [s.id for s in steps] == ["files", "analyze", "stretch", "drums", "bass"]
    assert [s.label for s in steps] == [
        "Files",
        "Tempo Analyze",
        "Tempo Stretch",
        "Drums → MIDI",
        "Bass → MIDI",
    ]
    assert [s.page for s in steps] == ["files", "tempo", "tempo", "drums", "bass"]
    assert [s.url for s in steps] == [
        "/projects/demo/files",
        "/projects/demo/tempo",
        "/projects/demo/tempo",
        "/projects/demo/transcribe/drums",
        "/projects/demo/transcribe/bass",
    ]
    assert _states(p) == ["ready", "locked", "locked", "locked", "locked"]
    assert all(s.summary == "" for s in steps)
    nxt = p.next_step()
    assert nxt is not None and nxt.id == "files"


def test_stems_uploaded(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _stem(p)
    assert _states(p) == ["done", "ready", "locked", "locked", "locked"]
    assert p.steps()[0].summary == "1 stem uploaded"
    _stem(p, "snare.wav")
    assert p.steps()[0].summary == "2 stems uploaded"
    nxt = p.next_step()
    assert nxt is not None and nxt.id == "analyze"


def test_analyzed(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _stem(p)
    _beats(p)
    steps = p.steps()
    assert [s.state for s in steps] == ["done", "done", "ready", "ready", "ready"]
    assert steps[1].summary == "120.00 BPM, first beat 0.250s"
    nxt = p.next_step()
    assert nxt is not None and nxt.id == "stretch"


def test_analyze_without_stems_is_done(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _beats(p)
    assert p.steps()[1].state == "done"


def test_stretch_done_and_summary(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _stem(p)
    _beats(p, 1000)
    _touch(p.warped_dir / "a.wav", 2000)
    step = p.steps()[2]
    assert step.state == "done"
    assert step.summary == "1 warped stem"
    _touch(p.warped_dir / "b.wav", 2000)
    assert p.steps()[2].summary == "2 warped stems"


def test_drums_summaries(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _beats(p, 1000)
    _touch(p.midi_dir / "drums_gm.mid", 2000)
    step = p.steps()[3]
    assert step.state == "done"
    assert step.summary == "1 kit: gm"
    _touch(p.midi_dir / "drums_bfd3.mid", 2000)
    assert p.steps()[3].summary == "2 kits: bfd3, gm"
    _touch(p.midi_dir / "drums.mid", 2000)
    assert p.steps()[3].summary == "3 kits: drums.mid, bfd3, gm"


def test_bass_summary(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _beats(p, 1000)
    _touch(p.midi_dir / "bass.mid", 2000)
    step = p.steps()[4]
    assert step.state == "done"
    assert step.summary == "bass.mid"


def test_stale_state_and_next_step(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _stem(p)
    _touch(p.warped_dir / "a.wav", 1000)
    _touch(p.midi_dir / "drums_gm.mid", 1000)
    _touch(p.midi_dir / "bass.mid", 3000)
    _beats(p, 2000)
    assert _states(p) == ["done", "done", "stale", "stale", "done"]
    nxt = p.next_step()
    assert nxt is not None and nxt.id == "stretch"
    # drums stays stale even though it has artifacts
    assert p.steps()[3].summary == "1 kit: gm"


def test_next_step_none_when_all_done(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _stem(p)
    _beats(p, 1000)
    _touch(p.warped_dir / "a.wav", 2000)
    _touch(p.midi_dir / "drums_gm.mid", 2000)
    _touch(p.midi_dir / "bass.mid", 2000)
    assert _states(p) == ["done"] * 5
    assert p.next_step() is None


@pytest.mark.parametrize(
    ("page", "suffix"),
    [
        ("overview", ""),
        ("files", "/files"),
        ("tempo", "/tempo"),
        ("drums", "/transcribe/drums"),
        ("bass", "/transcribe/bass"),
        ("outputs", "/outputs"),
    ],
)
def test_page_url(tmp_path: Path, page: str, suffix: str) -> None:
    assert _project(tmp_path).page_url(page) == f"/projects/demo{suffix}"


def test_page_url_unknown(tmp_path: Path) -> None:
    with pytest.raises(ValueError):
        _project(tmp_path).page_url("nope")


def test_warped_tree_and_artifact_labels_unchanged(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _touch(p.warped_dir / "a_120bpm.wav")
    _touch(p.regions_dir / "intro__drums__original.wav")
    assert [g.label for g in p.warped_tree()] == ["120 BPM"]
    assert [a.label for a in p.artifacts("regions")] == ["intro"]
    assert [r.region for r in p.region_tree()] == ["intro"]
