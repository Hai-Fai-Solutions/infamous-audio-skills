"""Tests for application-wide settings and the Settings page."""

from __future__ import annotations

import json
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

import pytest
from fastapi.testclient import TestClient

from helpers import UiEnv, local_store
from infamous_audio.domain.projects import LOCAL_USER
from infamous_audio.ui import app as ui_module
from infamous_audio.ui.folder_picker import PickerUnavailable
from infamous_audio.ui.settings import (
    DEFAULT_PROJECTS_ROOT,
    AppSettings,
    LocalUserSettings,
    SettingsStore,
    UserSettings,
    validate_export_roots,
    validate_normalize_target,
    validate_peak_ceiling,
    validate_playback_quality,
    validate_projects_root,
)
from infamous_audio.ui.shortcuts import ShortcutBinding


def test_load_defaults_when_missing(tmp_path: Path) -> None:
    assert SettingsStore(tmp_path / "s.json").load() == AppSettings()
    assert AppSettings().projects_root == DEFAULT_PROJECTS_ROOT


def test_save_and_load_roundtrip(tmp_path: Path) -> None:
    store = SettingsStore(tmp_path / "cfg" / "s.json")
    store.save(AppSettings(projects_root=tmp_path / "mine"))
    assert store.load().projects_root == tmp_path / "mine"


@pytest.mark.parametrize("content", ["not json", "[]", '{"projects_root": 5}', "{}"])
def test_load_falls_back_on_corrupt_file(tmp_path: Path, content: str) -> None:
    path = tmp_path / "s.json"
    path.write_text(content)
    assert SettingsStore(path).load() == AppSettings()


def test_load_rejects_relative_path(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": "relative/dir"}))
    assert SettingsStore(path).load() == AppSettings()


def test_validate_creates_folder(tmp_path: Path) -> None:
    target = tmp_path / "a" / "b"
    assert validate_projects_root(f"  {target}  ") == target
    assert target.is_dir()


@pytest.mark.parametrize("text", ["", "   ", "relative/path"])
def test_validate_rejects_bad_input(text: str) -> None:
    with pytest.raises(ValueError):
        validate_projects_root(text)


def test_validate_rejects_file(tmp_path: Path) -> None:
    f = tmp_path / "file"
    f.write_text("x")
    with pytest.raises(ValueError, match="not a folder"):
        validate_projects_root(str(f))


@pytest.fixture()
def client(ui_env: UiEnv) -> TestClient:
    return TestClient(ui_env.app, raise_server_exceptions=False)


def _saved(ui_env: UiEnv) -> AppSettings:
    return SettingsStore(ui_env.settings_path).load()


def test_settings_page_shows_current_folder(client: TestClient, ui_env: UiEnv) -> None:
    resp = client.get("/settings")
    assert resp.status_code == 200
    assert str(ui_env.projects_root) in resp.text


def test_save_settings_switches_store_and_persists(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    new_root = tmp_path / "elsewhere"
    resp = client.post("/settings", data={"projects_root": str(new_root)})
    assert resp.status_code == 200
    assert "alert-success" in resp.text
    assert ui_env.container.local_storage.root == new_root
    assert _saved(ui_env).projects_root == new_root
    client.post("/projects/new", data={"name": "fresh"})
    assert (new_root / "fresh").is_dir()


def test_save_settings_rejects_relative_path(client: TestClient, ui_env: UiEnv) -> None:
    resp = client.post("/settings", data={"projects_root": "nope"})
    assert "alert-error" in resp.text
    assert ui_env.container.local_storage.root == ui_env.projects_root


def test_pick_folder_fills_field(client: TestClient, tmp_path: Path) -> None:
    chosen = tmp_path / "picked"
    with patch.object(ui_module, "pick_folder", return_value=chosen) as picker:
        resp = client.post("/settings/pick-folder", data={"projects_root": str(tmp_path)})
    assert resp.status_code == 200
    assert f'value="{chosen}"' in resp.text
    picker.assert_called_once_with(tmp_path)


def test_pick_folder_cancel_keeps_typed_value(client: TestClient, tmp_path: Path) -> None:
    with patch.object(ui_module, "pick_folder", return_value=None):
        resp = client.post("/settings/pick-folder", data={"projects_root": str(tmp_path)})
    assert f'value="{tmp_path}"' in resp.text
    assert "pick-error" not in resp.text


def test_pick_folder_unavailable_shows_message(client: TestClient, tmp_path: Path) -> None:
    with patch.object(ui_module, "pick_folder", side_effect=PickerUnavailable("no tool.")):
        resp = client.post("/settings/pick-folder", data={"projects_root": str(tmp_path)})
    assert resp.status_code == 200
    assert 'id="pick-error"' in resp.text
    assert "Type the path instead" in resp.text


def test_validate_playback_quality_preview() -> None:
    assert validate_playback_quality("preview") == "preview"


def test_validate_playback_quality_full() -> None:
    assert validate_playback_quality("full") == "full"


def test_validate_playback_quality_invalid() -> None:
    with pytest.raises(ValueError):
        validate_playback_quality("ultra")


def test_playback_quality_roundtrip(tmp_path: Path) -> None:
    store = SettingsStore(tmp_path / "cfg" / "s.json")
    store.save(AppSettings(projects_root=tmp_path / "mine", playback_quality="full"))
    loaded = store.load()
    assert loaded.playback_quality == "full"


def test_playback_quality_backward_compatibility_missing(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path)}))
    loaded = SettingsStore(path).load()
    assert loaded.playback_quality == "preview"


def test_playback_quality_backward_compatibility_invalid(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path), "playback_quality": "unknown"}))
    loaded = SettingsStore(path).load()
    assert loaded.playback_quality == "preview"


def test_save_settings_route_saves_playback_quality(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    resp = client.post(
        "/settings",
        data={"projects_root": str(tmp_path / "proj"), "playback_quality": "full"},
    )
    assert resp.status_code == 200
    assert "alert-success" in resp.text
    assert _saved(ui_env).playback_quality == "full"


def test_save_settings_route_keeps_current_quality_when_empty(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    new_root = tmp_path / "first"
    client.post(
        "/settings",
        data={"projects_root": str(new_root), "playback_quality": "full"},
    )
    second_root = tmp_path / "second"
    resp = client.post(
        "/settings",
        data={"projects_root": str(second_root), "playback_quality": ""},
    )
    assert resp.status_code == 200
    assert "alert-success" in resp.text
    assert _saved(ui_env).playback_quality == "full"


def test_save_settings_route_rejects_invalid_quality(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    original_root = tmp_path / "original"
    client.post(
        "/settings",
        data={"projects_root": str(original_root), "playback_quality": "full"},
    )
    resp = client.post(
        "/settings",
        data={"projects_root": str(original_root), "playback_quality": "bad"},
    )
    assert "alert-error" in resp.text
    assert _saved(ui_env).projects_root == original_root
    assert _saved(ui_env).playback_quality == "full"


# ---------------------------------------------------------------------------
# Mono pan compensation
# ---------------------------------------------------------------------------


def test_mono_pan_compensation_defaults_on() -> None:
    assert AppSettings().mono_pan_compensation is True


def test_mono_pan_compensation_missing_key_loads_on(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path)}))
    assert SettingsStore(path).load().mono_pan_compensation is True


def test_mono_pan_compensation_non_bool_falls_back_on(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path), "mono_pan_compensation": "yes"}))
    assert SettingsStore(path).load().mono_pan_compensation is True


def test_mono_pan_compensation_round_trip(tmp_path: Path) -> None:
    store = SettingsStore(tmp_path / "cfg" / "s.json")
    store.save(AppSettings(projects_root=tmp_path / "mine", mono_pan_compensation=False))
    assert store.load().mono_pan_compensation is False


def test_settings_page_has_mono_pan_compensation_checkbox(
    client: TestClient, ui_env: UiEnv
) -> None:
    SettingsStore(ui_env.settings_path).save(
        AppSettings(projects_root=ui_env.projects_root, mono_pan_compensation=True)
    )
    html = client.get("/settings").text
    assert 'name="mono_pan_compensation"' in html
    assert (
        '<input type="checkbox" name="mono_pan_compensation" value="1" '
        'class="checkbox checkbox-sm" checked' in html
    )


def test_save_settings_route_toggles_mono_pan_compensation(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    root = str(tmp_path / "proj")
    resp = client.post("/settings", data={"projects_root": root, "mono_pan_compensation": "1"})
    assert resp.status_code == 200
    assert "alert-success" in resp.text
    assert _saved(ui_env).mono_pan_compensation is True
    client.post("/settings", data={"projects_root": root})
    assert _saved(ui_env).mono_pan_compensation is False


def test_local_user_settings_forwards_mono_pan_compensation(tmp_path: Path) -> None:
    repo = LocalUserSettings(SettingsStore(tmp_path / "s.json"))
    settings = UserSettings(mono_pan_compensation=False)
    repo.save(LOCAL_USER, settings)
    assert repo.load(LOCAL_USER) == settings
    assert repo.load(LOCAL_USER).mono_pan_compensation is False


# ---------------------------------------------------------------------------
# Shortcuts
# ---------------------------------------------------------------------------


def test_shortcuts_roundtrip_including_unbound(tmp_path: Path) -> None:
    store = SettingsStore(tmp_path / "s.json")
    overrides = (ShortcutBinding("metronome", "K"), ShortcutBinding("zoom_in", ""))
    store.save(AppSettings(projects_root=tmp_path, shortcuts=overrides))
    assert store.load().shortcuts == overrides
    doc = json.loads((tmp_path / "s.json").read_text())
    assert doc["shortcuts"] == [
        {"action": "metronome", "key": "K"},
        {"action": "zoom_in", "key": ""},
    ]


def test_shortcuts_backward_compatible_and_lenient(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path)}))
    assert SettingsStore(path).load().shortcuts == ()
    path.write_text(
        json.dumps(
            {
                "projects_root": str(tmp_path),
                "shortcuts": [
                    {"action": "metronome", "key": "k"},
                    {"action": "nope", "key": "X"},
                    {"action": "follow", "key": "Tab"},
                    {"action": "zoom_out"},
                    "junk",
                ],
            }
        )
    )
    assert SettingsStore(path).load().shortcuts == (ShortcutBinding("metronome", "K"),)
    path.write_text(json.dumps({"projects_root": str(tmp_path), "shortcuts": "bad"}))
    assert SettingsStore(path).load().shortcuts == ()


def test_shortcuts_page_and_tabs(client: TestClient) -> None:
    resp = client.get("/settings/shortcuts")
    assert resp.status_code == 200
    assert 'id="shortcuts-form"' in resp.text
    assert 'data-action="play_pause"' in resp.text
    assert 'id="settings-tab-shortcuts"' in resp.text
    assert "tab-active" in resp.text
    general = client.get("/settings").text
    assert 'id="settings-tab-general"' in general
    assert 'id="settings-storage"' in general


def test_shortcuts_json_defaults_and_no_store(client: TestClient) -> None:
    resp = client.get("/settings/shortcuts.json")
    assert resp.status_code == 200
    assert resp.headers["cache-control"] == "no-store"
    rows = resp.json()
    assert rows[0] == {
        "action": "play_pause",
        "key": "Space",
        "label": "Play from locator / stop",
        "group": "Transport",
    }
    assert len(rows) == 9


def _post_shortcuts(client: TestClient, pairs: list[tuple[str, str]], **extra: str) -> object:
    data = {"action": [a for a, _ in pairs], "key": [k for _, k in pairs], **extra}
    return client.post("/settings/shortcuts", data=data)


def test_save_shortcuts_stores_only_overrides(client: TestClient, ui_env: UiEnv) -> None:
    from infamous_audio.ui.shortcuts import ACTIONS

    pairs = [(a.id, a.default) for a in ACTIONS]
    pairs = [(a, "shift+k" if a == "metronome" else "" if a == "zoom_in" else k) for a, k in pairs]
    resp = _post_shortcuts(client, pairs)
    assert "alert-success" in resp.text and "Shortcuts saved." in resp.text  # type: ignore[attr-defined]
    stored = SettingsStore(ui_env.settings_path).load().shortcuts
    assert stored == (ShortcutBinding("metronome", "Shift+K"), ShortcutBinding("zoom_in", ""))
    keys = {r["action"]: r["key"] for r in client.get("/settings/shortcuts.json").json()}
    assert keys["metronome"] == "Shift+K" and keys["zoom_in"] == ""


def test_save_shortcuts_conflict_names_both_actions(client: TestClient, ui_env: UiEnv) -> None:
    resp = _post_shortcuts(client, [("metronome", "R")])
    text = resp.text  # type: ignore[attr-defined]
    assert "alert-error" in text
    assert "Toggle metronome" in text and "Toggle region tool" in text
    assert not ui_env.settings_path.exists()


@pytest.mark.parametrize(("action", "key"), [("metronome", "Tab"), ("metronome", "AB"), ("x", "K")])
def test_save_shortcuts_invalid(client: TestClient, action: str, key: str) -> None:
    resp = _post_shortcuts(client, [(action, key)])
    assert "alert-error" in resp.text  # type: ignore[attr-defined]


def test_reset_all_clears_overrides_and_keeps_other_settings(
    client: TestClient, ui_env: UiEnv
) -> None:
    store = SettingsStore(ui_env.settings_path)
    store.save(
        AppSettings(
            projects_root=ui_env.projects_root,
            playback_quality="full",
            shortcuts=(ShortcutBinding("metronome", "K"),),
        )
    )
    resp = client.post("/settings/shortcuts", data={"reset": "all"})
    assert "alert-success" in resp.text
    loaded = store.load()
    assert loaded.shortcuts == ()
    assert loaded.playback_quality == "full"
    assert loaded.projects_root == ui_env.projects_root


def test_general_save_preserves_shortcuts(client: TestClient, ui_env: UiEnv) -> None:
    store = SettingsStore(ui_env.settings_path)
    store.save(
        AppSettings(projects_root=ui_env.projects_root, shortcuts=(ShortcutBinding("follow", "G"),))
    )
    client.post("/settings", data={"projects_root": str(ui_env.projects_root)})
    assert store.load().shortcuts == (ShortcutBinding("follow", "G"),)


def test_normalize_defaults() -> None:
    assert AppSettings().normalize_target_lufs == -23.0
    assert AppSettings().normalize_peak_ceiling_db == -1.0


def test_normalize_roundtrip_and_backward_compat(tmp_path: Path) -> None:
    store = SettingsStore(tmp_path / "s.json")
    store.save(
        AppSettings(
            projects_root=tmp_path, normalize_target_lufs=-18.5, normalize_peak_ceiling_db=-2.0
        )
    )
    loaded = store.load()
    assert (loaded.normalize_target_lufs, loaded.normalize_peak_ceiling_db) == (-18.5, -2.0)
    (tmp_path / "old.json").write_text(json.dumps({"projects_root": str(tmp_path)}))
    old = SettingsStore(tmp_path / "old.json").load()
    assert (old.normalize_target_lufs, old.normalize_peak_ceiling_db) == (-23.0, -1.0)


@pytest.mark.parametrize("bad", ["x", None, True, 5.0, -90, "nan"])
def test_normalize_invalid_stored_values_fall_back(tmp_path: Path, bad: object) -> None:
    path = tmp_path / "s.json"
    path.write_text(
        json.dumps(
            {
                "projects_root": str(tmp_path),
                "normalize_target_lufs": bad,
                "normalize_peak_ceiling_db": bad,
            }
        )
    )
    loaded = SettingsStore(path).load()
    assert (loaded.normalize_target_lufs, loaded.normalize_peak_ceiling_db) == (-23.0, -1.0)


def test_validate_normalize_target() -> None:
    assert validate_normalize_target(" -18 ") == -18.0
    assert validate_normalize_target("-40") == -40.0
    assert validate_normalize_target("-6") == -6.0
    for bad in ("-41", "-5.9", "loud", "nan", ""):
        with pytest.raises(ValueError, match="Normalize target"):
            validate_normalize_target(bad)


def test_validate_peak_ceiling() -> None:
    assert validate_peak_ceiling("-12") == -12.0
    assert validate_peak_ceiling("0") == 0.0
    for bad in ("-13", "0.5", "inf", "x"):
        with pytest.raises(ValueError, match="Peak ceiling"):
            validate_peak_ceiling(bad)


def test_settings_page_has_normalize_inputs(client: TestClient) -> None:
    html = client.get("/settings").text
    assert 'name="normalize_target_lufs"' in html
    assert 'name="normalize_peak_ceiling_db"' in html
    assert "Normalize target (LUFS)" in html
    assert "Peak ceiling (dBFS)" in html


def test_save_settings_route_saves_normalize(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    resp = client.post(
        "/settings",
        data={
            "projects_root": str(tmp_path / "proj"),
            "normalize_target_lufs": "-18",
            "normalize_peak_ceiling_db": "-2.5",
        },
    )
    assert "alert-success" in resp.text
    assert "-18.0 LUFS" in resp.text
    saved = _saved(ui_env)
    assert (saved.normalize_target_lufs, saved.normalize_peak_ceiling_db) == (-18.0, -2.5)
    client.post("/settings", data={"projects_root": str(tmp_path / "proj")})
    kept = _saved(ui_env)
    assert (kept.normalize_target_lufs, kept.normalize_peak_ceiling_db) == (-18.0, -2.5)


def test_save_settings_route_rejects_bad_normalize(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    root = str(tmp_path / "proj")
    client.post("/settings", data={"projects_root": root, "normalize_target_lufs": "-20"})
    resp = client.post(
        "/settings",
        data={"projects_root": str(tmp_path / "other"), "normalize_target_lufs": "5"},
    )
    assert "alert-error" in resp.text
    resp = client.post("/settings", data={"projects_root": root, "normalize_peak_ceiling_db": "3"})
    assert "alert-error" in resp.text
    assert _saved(ui_env).normalize_target_lufs == -20.0
    assert _saved(ui_env).projects_root == Path(root)


def test_shortcut_save_keeps_normalize_settings(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    client.post(
        "/settings",
        data={"projects_root": str(tmp_path / "proj"), "normalize_target_lufs": "-16"},
    )
    client.post("/settings/shortcuts", data={"reset": "all"})
    assert _saved(ui_env).normalize_target_lufs == -16.0


def test_export_roots_roundtrip(tmp_path: Path) -> None:
    store = SettingsStore(tmp_path / "s.json")
    roots = (tmp_path / "a", tmp_path / "b")
    store.save(AppSettings(projects_root=tmp_path / "p", export_roots=roots))
    assert store.load().export_roots == roots


def test_export_roots_missing_key_is_empty(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path / "p")}))
    assert SettingsStore(path).load().export_roots == ()


def test_export_roots_invalid_entries_dropped(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    doc = {
        "projects_root": str(tmp_path / "p"),
        "export_roots": ["rel/dir", 5, "/ok/one", "/bad\u0000nul", "/ok/one"],
    }
    path.write_text(json.dumps(doc))
    assert SettingsStore(path).load().export_roots == (Path("/ok/one"),)


def test_validate_export_roots() -> None:
    assert validate_export_roots("") == ()
    assert validate_export_roots(" /a/b \n\n/a/b\n/c ") == (Path("/a/b"), Path("/c"))
    for bad in ("relative", "/a\x00b", "\n".join(f"/d{i}" for i in range(51))):
        with pytest.raises(ValueError):
            validate_export_roots(bad)


# ---------------------------------------------------------------------------
# Per-user settings port
# ---------------------------------------------------------------------------


def test_local_user_settings_round_trip(tmp_path: Path) -> None:
    repo = LocalUserSettings(SettingsStore(tmp_path / "s.json"))
    settings = UserSettings(
        playback_quality="full",
        shortcuts=(ShortcutBinding("metronome", "K"),),
        normalize_target_lufs=-18.0,
        normalize_peak_ceiling_db=-2.0,
        export_roots=(tmp_path / "out",),
    )
    repo.save(LOCAL_USER, settings)
    assert repo.load(LOCAL_USER) == settings


def test_save_preserves_projects_root(tmp_path: Path) -> None:
    store = SettingsStore(tmp_path / "s.json")
    store.save(AppSettings(projects_root=tmp_path / "mine"))
    LocalUserSettings(store).save(LOCAL_USER, UserSettings(playback_quality="full"))
    loaded = store.load()
    assert loaded.projects_root == tmp_path / "mine"
    assert loaded.playback_quality == "full"


def test_written_file_keeps_format(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    LocalUserSettings(SettingsStore(path)).save(LOCAL_USER, UserSettings())
    assert set(json.loads(path.read_text())) == {
        "projects_root",
        "playback_quality",
        "mono_pan_compensation",
        "shortcuts",
        "normalize_target_lufs",
        "normalize_peak_ceiling_db",
        "mix_render_mode",
        "export_roots",
        "separation",
    }


def test_legacy_file_with_only_projects_root_loads_defaults(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path)}))
    assert LocalUserSettings(SettingsStore(path)).load(LOCAL_USER) == UserSettings()


def test_unknown_keys_are_ignored(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path), "future": 1}))
    assert LocalUserSettings(SettingsStore(path)).load(LOCAL_USER) == UserSettings()


def test_wrong_types_fall_back_to_defaults(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(
        json.dumps(
            {
                "projects_root": str(tmp_path),
                "playback_quality": 5,
                "shortcuts": "bad",
                "normalize_target_lufs": "loud",
                "normalize_peak_ceiling_db": None,
                "export_roots": 3,
            }
        )
    )
    assert LocalUserSettings(SettingsStore(path)).load(LOCAL_USER) == UserSettings()


def test_corrupt_json_loads_defaults(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text("not json")
    assert LocalUserSettings(SettingsStore(path)).load(LOCAL_USER) == UserSettings()


def test_changing_projects_folder_applies_to_next_request(ui_env: UiEnv, tmp_path: Path) -> None:
    new_root = tmp_path / "elsewhere"
    local_store(new_root).create("in-new-folder")
    local_store(ui_env.projects_root).create("in-old-folder")
    ui_env.app.state.picked_export_roots = set()
    client = ui_env.client

    resp = client.post("/settings", data={"projects_root": str(new_root)})
    assert "alert-success" in resp.text

    home = client.get("/").text
    assert "in-new-folder" in home
    assert "in-old-folder" not in home
    assert _saved(ui_env).projects_root == new_root

    (new_root / "in-new-folder" / "midi").mkdir()
    (new_root / "in-new-folder" / "midi" / "d.mid").write_bytes(b"MThd")
    target = new_root / "exports"
    export = client.post(
        "/projects/in-new-folder/outputs/export",
        data={"destination": str(target), "include_midi": "on"},
    )
    assert "outside the allowed export folders" not in export.text
    assert (target / "d.mid").exists()


def test_mix_render_mode_defaults_to_loudness(tmp_path: Path) -> None:
    SettingsStore(tmp_path / "settings.json").save(AppSettings(projects_root=tmp_path))
    assert SettingsStore(tmp_path / "settings.json").load().mix_render_mode == "loudness"


def test_mix_render_mode_roundtrips_peak(tmp_path: Path) -> None:
    path = tmp_path / "settings.json"
    store = SettingsStore(path)
    store.save(replace(AppSettings(projects_root=tmp_path), mix_render_mode="peak"))
    assert store.load().mix_render_mode == "peak"


def test_mix_render_mode_invalid_falls_back(tmp_path: Path) -> None:
    path = tmp_path / "settings.json"
    SettingsStore(path).save(AppSettings(projects_root=tmp_path))
    doc = json.loads(path.read_text())
    doc["mix_render_mode"] = "banana"
    path.write_text(json.dumps(doc))
    assert SettingsStore(path).load().mix_render_mode == "loudness"


def test_save_settings_form_persists_mix_render_mode(
    client: TestClient, tmp_path: Path, ui_env: UiEnv
) -> None:
    root = str(tmp_path / "proj")
    resp = client.post("/settings", data={"projects_root": root, "mix_render_mode": "peak"})
    assert resp.status_code == 200
    assert "alert-success" in resp.text
    doc = json.loads(ui_env.settings_path.read_text())
    assert doc["mix_render_mode"] == "peak"
