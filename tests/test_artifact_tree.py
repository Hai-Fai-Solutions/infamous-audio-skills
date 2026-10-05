from __future__ import annotations

import json
import re
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import MagicMock, patch

import pytest
from fastapi.testclient import TestClient

from helpers import UiEnv, local_store
from infamous_audio.domain.pitch import Pitch
from infamous_audio.ui import container as ui_container
from infamous_audio.ui.projects import Project


def _touch(path: Path) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"x")
    return path


def _project(tmp_path: Path) -> Project:
    return local_store(tmp_path).create("demo")


def _warped(p: Project, *names: str) -> None:
    for n in names:
        _touch(p.warped_dir / n)


def _regions(p: Project, *names: str) -> None:
    for n in names:
        _touch(p.regions_dir / n)


def test_warped_tree_empty(tmp_path: Path) -> None:
    assert _project(tmp_path).warped_tree() == []
    assert _project(tmp_path).region_tree() == []


def test_warped_tree_groups_and_orders_by_bpm(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _warped(
        p,
        "drums_120bpm.wav",
        "bass_120bpm.wav",
        "drums_97.5bpm.wav",
        "drums_100bpm.wav",
        "notes.txt",
        "weird.wav",
    )
    tree = p.warped_tree()
    assert [(g.bpm, g.label) for g in tree] == [
        (97.5, "97.5 BPM"),
        (100.0, "100 BPM"),
        (120.0, "120 BPM"),
        (None, "Other"),
    ]
    assert [a.name for a in tree[2].files] == ["bass_120bpm.wav", "drums_120bpm.wav"]
    assert [a.name for a in tree[3].files] == ["notes.txt", "weird.wav"]


def test_region_tree_new_and_legacy_names(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _regions(
        p,
        "verse__drums__warped-120bpm__b4.000-8.000__0h00m02s000-0h00m04s000__44100hz.wav",
        "verse__bass__warped-120bpm__b4.000-8.000__0h00m02s000-0h00m04s000__44100hz.wav",
        "verse__drums__original__b4.000-8.000__0h00m02s100-0h00m04s100__44100hz.wav",
        "verse__drums__warped-97.5bpm__b4.000-8.000__0h00m02s000-0h00m04s000__44100hz.wav",
        "verse__drums__warped-120bpm__b4.000-8.000__0h00m02s000-0h00m04s000__44100hz.json",
        "intro__drums__original.wav",
        "garbage.wav",
        "a__b__c.wav",
    )
    tree = p.region_tree()
    assert [r.region for r in tree] == ["intro", "verse", "other"]
    assert tree[0].file_count == 1
    verse = tree[1]
    assert [(s.source_token, s.label) for s in verse.sources] == [
        ("original", "Original"),
        ("warped-97.5bpm", "Warped · 97.5 BPM"),
        ("warped-120bpm", "Warped · 120 BPM"),
    ]
    assert [a.name.split("__")[1] for a in verse.sources[2].files] == ["bass", "drums"]
    assert verse.file_count == 4
    assert [(s.source_token, s.label) for s in tree[2].sources] == [("other", "Other")]
    assert tree[2].file_count == 2
    assert verse.sources[0].files[0].label == "verse"


def test_region_tree_groups_current_previous_and_legacy_names(tmp_path: Path) -> None:
    p = _project(tmp_path)
    tail = "b4.000-8.000__0h00m02s000-0h00m04s000"
    _regions(
        p,
        f"verse__drums__original__120.00bpm__bars2.1-3.1__{tail}__s88200-176400__2.000s__44100hz.wav",
        f"verse__bass__warped-100bpm__100.00bpm__bars2.1-3.1__{tail}__s1-2__2.000s__44100hz.wav",
        f"verse__bass__original__{tail}__44100hz.wav",
        "verse__lead__original.wav",
        f"verse__drums__original__120.00bpm__bars2.1-3.1__{tail}__s88200-176400__2.000s__44100hz.json",
    )
    (verse,) = p.region_tree()
    assert verse.region == "verse"
    assert [(s.source_token, len(s.files)) for s in verse.sources] == [
        ("original", 3),
        ("warped-100bpm", 1),
    ]


@pytest.fixture()
def store_root(ui_env: UiEnv) -> Path:
    return ui_env.projects_root


@pytest.fixture()
def client(ui_env: UiEnv) -> TestClient:
    return TestClient(ui_env.app, raise_server_exceptions=False)


def _seed(store_root: Path) -> Project:
    p = local_store(store_root).create("p")
    _warped(p, "drums_120bpm.wav", "bass_120bpm.wav", "drums_100bpm.wav")
    _regions(
        p,
        "intro__drums__original__b0.000-4.000__0h00m00s000-0h00m02s000__44100hz.wav",
        "intro__drums__warped-120bpm__b0.000-4.000__0h00m00s000-0h00m02s000__44100hz.wav",
    )
    return p


def _row_count(html: str, name: str) -> int:
    return len(re.findall(rf'data-artifact="{re.escape(name)}"', html))


def test_tempo_page_renders_tree(client: TestClient, store_root: Path) -> None:
    _seed(store_root)
    html = client.get("/projects/p/tempo").text
    assert 'id="artifacts-tempo"' in html
    assert html.count('class="artifact-group artifact-tempo') == 2
    assert 'data-tempo="120 BPM"' in html
    assert 'data-tempo="100 BPM"' in html
    assert "2 files" in html and "1 file<" in html
    assert html.index("100 BPM") < html.index("120 BPM")
    for name in ("drums_120bpm.wav", "bass_120bpm.wav", "drums_100bpm.wav"):
        assert _row_count(html, name) == 1
        assert f"/projects/p/artifacts/tempo/{name}/delete" in html
    assert 'name="return_to" value="tempo"' in html


def test_outputs_page_renders_both_trees(client: TestClient, store_root: Path) -> None:
    _seed(store_root)
    html = client.get("/projects/p/outputs").text
    assert 'id="artifacts-tempo"' in html and 'id="artifacts-regions"' in html
    assert 'id="download-zip"' in html
    assert 'data-region="intro"' in html
    assert 'data-source="original"' in html and 'data-source="warped-120bpm"' in html
    assert "Warped · 120 BPM" in html
    assert "Warped stems (3 file(s))" in html
    assert "Region exports (2 file(s))" in html
    for a in _seed(store_root).artifacts():
        assert _row_count(html, a.name) == 1
    assert "/projects/p/artifacts/regions/intro__drums__original__" in html


def test_empty_state_kept(client: TestClient, store_root: Path) -> None:
    local_store(store_root).create("p")
    html = client.get("/projects/p/tempo").text
    assert "No outputs yet." in html
    assert "artifact-group" not in html


def test_stretch_oob_renders_tree(client: TestClient, store_root: Path) -> None:
    p = _seed(store_root)
    p.beats_path.write_text(json.dumps({"median_bpm": 120.0, "beats": [0.5, 1.0]}))
    result = SimpleNamespace(
        outputs=[p.warped_dir / "drums_120bpm.wav"],
        target_bpm=120.0,
        time_map=SimpleNamespace(slowest_ratio=0.9, fastest_ratio=1.1),
    )
    use_case = MagicMock()
    use_case.execute.return_value = result
    with patch.object(ui_container, "warp_take", return_value=use_case):
        resp = client.post("/projects/p/tempo/stretch", data={"files": "/x/drums.wav"})
    assert resp.status_code == 200
    html = resp.text
    assert 'id="artifacts-tempo" hx-swap-oob="true"' in html
    assert 'data-tempo="100 BPM"' in html and 'data-tempo="120 BPM"' in html
    assert _row_count(html, "drums_120bpm.wav") == 1


# ---------------------------------------------------------------------------
# pitch-aware warped outputs
# ---------------------------------------------------------------------------


def test_warped_stems_ignore_sidecars(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _warped(p, "kick_120bpm.wav", "kick_120bpm.wav.json")
    assert [s.name for s in p.warped_stems()] == ["kick_120bpm.wav"]


def test_warped_tree_separates_pitch(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _warped(
        p,
        "kick_120bpm.wav",
        "kick_120bpm_+2st+15c.wav",
        "kick_-1st+0c.wav",
        "kick_100bpm.wav",
        "weird.wav",
        "kick_120bpm.wav.json",
    )
    assert [(g.bpm, g.label) for g in p.warped_tree()] == [
        (None, "Original tempo · -1st+0c"),
        (100.0, "100 BPM"),
        (120.0, "120 BPM"),
        (120.0, "120 BPM · +2st+15c"),
        (None, "Other"),
    ]


def test_download_warped_rejects_sidecar(client: TestClient, store_root: Path) -> None:
    p = local_store(store_root).create("p")
    _warped(p, "kick_120bpm.wav", "kick_120bpm.wav.json")
    assert client.get("/projects/p/warped/kick_120bpm.wav").status_code == 200
    assert client.get("/projects/p/warped/kick_120bpm.wav.json").status_code == 404


def test_delete_removes_sidecar(client: TestClient, store_root: Path) -> None:
    p = local_store(store_root).create("p")
    _warped(p, "kick_120bpm.wav", "kick_120bpm.wav.json")
    client.post("/projects/p/artifacts/tempo/kick_120bpm.wav/delete")
    assert not (p.warped_dir / "kick_120bpm.wav").exists()
    assert not (p.warped_dir / "kick_120bpm.wav.json").exists()


def _stretch(client: TestClient, store_root: Path, data: dict[str, str]) -> tuple[MagicMock, str]:
    p = _seed(store_root)
    p.beats_path.write_text(json.dumps({"median_bpm": 120.0, "beats": [0.5, 1.0]}))
    result = SimpleNamespace(
        outputs=[p.warped_dir / "drums_120bpm.wav"],
        target_bpm=data.get("expect_bpm_badge") and 120.0,
        pitch=Pitch(int(data["semitones"]), 0)
        if data.get("semitones", "").lstrip("-").isdigit() and abs(int(data["semitones"])) <= 12
        else Pitch.NONE,
        time_map=SimpleNamespace(slowest_ratio=0.9, fastest_ratio=1.1),
    )
    use_case = MagicMock()
    use_case.execute.return_value = result
    form = {k: v for k, v in data.items() if k != "expect_bpm_badge"}
    with patch.object(ui_container, "warp_take", return_value=use_case):
        resp = client.post("/projects/p/tempo/stretch", data={"files": "/x/drums.wav", **form})
    return use_case, resp.text


def test_stretch_route_passes_pitch(client: TestClient, store_root: Path) -> None:
    use_case, _ = _stretch(
        client, store_root, {"bpm": "120", "semitones": "2", "cents": "15", "expect_bpm_badge": "y"}
    )
    kwargs = use_case.execute.call_args.kwargs
    assert kwargs["pitch"] == Pitch(2, 15)
    assert kwargs["target_bpm"] == 120.0
    assert kwargs["keep_tempo"] is False


def test_stretch_route_keep_tempo(client: TestClient, store_root: Path) -> None:
    use_case, html = _stretch(client, store_root, {"keep_tempo": "on", "semitones": "-1"})
    kwargs = use_case.execute.call_args.kwargs
    assert kwargs["keep_tempo"] is True
    assert kwargs["target_bpm"] is None
    assert kwargs["pitch"] == Pitch(-1, 0)
    assert "-1st+0c" in html
    assert "BPM</span>" not in html.split("Stretch complete")[1].split("</ul>")[0]


def test_stretch_route_rejects_non_numeric_pitch(client: TestClient, store_root: Path) -> None:
    use_case, html = _stretch(client, store_root, {"semitones": "abc"})
    use_case.execute.assert_not_called()
    assert "semitones" in html


def test_stretch_route_rejects_out_of_range_pitch(client: TestClient, store_root: Path) -> None:
    use_case, html = _stretch(client, store_root, {"semitones": "13"})
    use_case.execute.assert_not_called()
    assert "semitones must be within" in html


def test_warped_tree_prefers_sidecar_over_ambiguous_name(tmp_path: Path) -> None:
    from datetime import datetime

    from infamous_audio.adapters.audio.warp_records_json import JsonWarpRecordStore
    from infamous_audio.application.ports import WarpRecord

    p = _project(tmp_path)
    _warped(p, "take_120bpm_+1st+0c.wav", "take_120bpm.wav")
    JsonWarpRecordStore().save(
        WarpRecord("take_120bpm", None, Pitch(1, 0), datetime(2026, 10, 5)),
        p.warped_dir / "take_120bpm_+1st+0c.wav",
    )
    assert [g.label for g in p.warped_tree()] == ["Original tempo · +1st+0c", "120 BPM"]


def test_stretch_done_ignores_orphan_sidecars(tmp_path: Path) -> None:
    p = _project(tmp_path)
    _warped(p, "kick_120bpm.wav.json")
    assert not p.stretch_done
