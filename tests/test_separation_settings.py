"""Stem separation settings: storage, environment overrides, page and path relocation."""

from __future__ import annotations

import json
import os
import sys
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

import pytest
from fastapi.testclient import TestClient

from helpers import install_fake_helper
from infamous_audio.ui.app import create_app
from infamous_audio.ui.config import (
    ServerConfig,
    effective_separation,
    effective_separation_paths,
)
from infamous_audio.ui.container import local_container
from infamous_audio.ui.settings import (
    DEFAULT_MANIFEST_URL,
    AppSettings,
    LocalUserSettings,
    SeparationSettings,
    SettingsStore,
    UserSettings,
    validate_device,
    validate_export_roots,
    validate_install_dir,
    validate_manifest_url,
    validate_model_id,
    validate_projects_root,
)

_FORM = {
    "auto_check": "1",
    "manifest_url": "https://example.org/m.json",
    "install_dir": "",
    "default_model": "htdemucs",
    "device": "cpu",
}


def _client(tmp_path: Path, **config: object) -> tuple[TestClient, Path]:
    cfg = ServerConfig(data_dir=tmp_path / "data", allowed_hosts=frozenset({"testserver"}))
    cfg = replace(cfg, **config)  # type: ignore[arg-type]
    return TestClient(create_app(local_container(cfg))), cfg.settings_path


def test_defaults_round_trip_through_settings_store(tmp_path: Path) -> None:
    store = SettingsStore(tmp_path / "s.json")
    default = SeparationSettings()
    assert default.manifest_url == DEFAULT_MANIFEST_URL
    store.save(store.load())
    assert store.load().separation == default
    custom = SeparationSettings(
        auto_check=True,
        manifest_url="http://localhost:8000/m.json",
        install_dir=tmp_path / "sep",
        default_model="other",
        device="mps",
        offline=True,
    )
    store.save(replace(store.load(), separation=custom))
    assert store.load().separation == custom
    users = LocalUserSettings(store)
    loaded = users.load("u")  # type: ignore[arg-type]
    assert loaded.separation == custom
    users.save("u", replace(UserSettings(), separation=default))  # type: ignore[arg-type]
    assert store.load().separation == default


def test_invalid_stored_values_fall_back_to_defaults(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(
        json.dumps(
            {
                "projects_root": str(tmp_path / "p"),
                "separation": {
                    "auto_check": True,
                    "device": "tpu",
                    "manifest_url": "ftp://x/y",
                    "install_dir": "relative/dir",
                    "default_model": "../evil",
                    "offline": "yes",
                },
            }
        )
    )
    loaded = SettingsStore(path).load().separation
    assert loaded == SeparationSettings(auto_check=True)


def test_legacy_settings_file_without_separation_key_still_loads(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(json.dumps({"projects_root": str(tmp_path / "p"), "playback_quality": "full"}))
    loaded = SettingsStore(path).load()
    assert loaded.playback_quality == "full"
    assert loaded.separation == SeparationSettings()


def test_env_overrides_stored_settings(tmp_path: Path) -> None:
    env = {
        "INFAMOUS_AUDIO_SEPARATION_OFFLINE": "Yes",
        "INFAMOUS_AUDIO_SEPARATION_MANIFEST_URL": "https://env.test/m.json",
        "INFAMOUS_AUDIO_SEPARATION_DIR": str(tmp_path / "envdir"),
    }
    with patch.dict(os.environ, env):
        config = ServerConfig.from_env()
    stored = SeparationSettings(offline=False, install_dir=tmp_path / "stored")
    effective = effective_separation(config, stored)
    assert effective.offline is True
    assert effective.manifest_url == "https://env.test/m.json"
    assert effective.install_dir == tmp_path / "envdir"
    paths = effective_separation_paths(config, stored)
    assert paths.separation_dir == tmp_path / "envdir" / "separation"
    assert paths.models_dir == tmp_path / "envdir" / "models"


def test_env_falsy_and_invalid_values(tmp_path: Path) -> None:
    with patch.dict(os.environ, {"INFAMOUS_AUDIO_SEPARATION_OFFLINE": "off"}):
        assert ServerConfig.from_env().separation_offline is False
    bad = {
        "INFAMOUS_AUDIO_SEPARATION_OFFLINE": "maybe",
        "INFAMOUS_AUDIO_SEPARATION_MANIFEST_URL": "file:///etc/passwd",
        "INFAMOUS_AUDIO_SEPARATION_DIR": "relative",
    }
    with patch.dict(os.environ, bad):
        config = ServerConfig.from_env()
    assert config.separation_offline is None
    assert config.separation_manifest_url is None
    assert config.separation_dir_override is None
    stored = SeparationSettings(offline=True)
    assert effective_separation(config, stored) == stored


def test_settings_page_shows_disclosure_text_and_saves_changes(tmp_path: Path) -> None:
    client, settings_path = _client(tmp_path)
    page = client.get("/settings/separation")
    assert page.status_code == 200
    assert "no audio or project data is ever sent" in page.text.lower()
    assert "ask it to check for updates" in page.text
    assert ".sig" in page.text
    assert DEFAULT_MANIFEST_URL in page.text
    assert 'id="settings-tab-separation"' in page.text

    resp = client.post("/settings/separation", data=_FORM)
    assert resp.status_code == 200
    assert "Settings saved" in resp.text
    saved = SettingsStore(settings_path).load().separation
    assert saved == SeparationSettings(
        auto_check=True, manifest_url="https://example.org/m.json", device="cpu"
    )
    # Unchecked boxes are simply absent from the form.
    resp = client.post(
        "/settings/separation", data={k: v for k, v in _FORM.items() if k != "auto_check"}
    )
    assert SettingsStore(settings_path).load().separation.auto_check is False


def test_manifest_url_must_be_http_or_https(tmp_path: Path) -> None:
    client, settings_path = _client(tmp_path)
    resp = client.post("/settings/separation", data={**_FORM, "manifest_url": "ftp://x/m.json"})
    assert "http" in resp.text
    assert "Settings saved" not in resp.text
    assert not settings_path.exists()
    for bad in (
        "",
        "file:///x",
        "javascript:alert(1)",
        "http://",
        "not a url",
        "http://example.org/m.json",
        "http://:80/m",
        "https://u:p@example.org/m.json",
    ):
        with pytest.raises(ValueError):
            validate_manifest_url(bad)
    assert validate_manifest_url(" https://a.test/m.json ") == "https://a.test/m.json"
    assert validate_manifest_url("http://127.0.0.1:8000/m.json") == "http://127.0.0.1:8000/m.json"


def test_install_dir_model_and_device_validation(tmp_path: Path) -> None:
    assert validate_install_dir("") is None
    assert validate_install_dir(str(tmp_path)) == tmp_path
    with pytest.raises(ValueError, match="absolute"):
        validate_install_dir("rel/dir")
    with pytest.raises(ValueError):
        validate_model_id("../x")
    assert validate_model_id("htdemucs_ft") == "htdemucs_ft"
    with pytest.raises(ValueError):
        validate_device("tpu")
    assert validate_device("mps") == "mps"
    with pytest.raises(ValueError):
        validate_device("cuda")  # not offered: the helper ships CPU-only torch
    client, settings_path = _client(tmp_path)
    for field, value in (("install_dir", "rel"), ("default_model", "a/b"), ("device", "tpu")):
        resp = client.post("/settings/separation", data={**_FORM, field: value})
        assert "Settings saved" not in resp.text
    assert not settings_path.exists()


def test_env_overridden_fields_render_disabled_and_keep_stored_value(tmp_path: Path) -> None:
    client, settings_path = _client(
        tmp_path,
        separation_offline=True,
        separation_manifest_url="https://env.test/m.json",
        separation_dir_override=tmp_path / "envdir",
    )
    text = client.get("/settings/separation").text
    for name in ("OFFLINE", "MANIFEST_URL", "DIR"):
        assert f"INFAMOUS_AUDIO_SEPARATION_{name}" in text
    for input_id in ("sep-offline", "sep-manifest-url", "sep-install-dir"):
        tag = text[text.index(f'id="{input_id}"') :].split(">", 1)[0]
        assert "disabled" in tag, input_id
    for input_id in ("sep-auto-check", "sep-default-model", "sep-device"):
        tag = text[text.index(f'id="{input_id}"') :].split(">", 1)[0]
        assert "disabled" not in tag, input_id
    client.post("/settings/separation", data=_FORM)
    saved = SettingsStore(settings_path).load().separation
    assert saved.manifest_url == DEFAULT_MANIFEST_URL
    assert saved.install_dir is None
    assert saved.offline is False


@pytest.mark.skipif(sys.platform == "win32", reason="fake helper is POSIX only")
def test_install_dir_change_relocates_separator_factory_without_restart(tmp_path: Path) -> None:
    container = local_container(
        ServerConfig(data_dir=tmp_path / "data", allowed_hosts=frozenset({"testserver"}))
    )
    client = TestClient(create_app(container))
    new_base = tmp_path / "elsewhere"
    assert container.separator_factory() is None
    install_fake_helper(
        local_container(ServerConfig(data_dir=new_base, allowed_hosts=frozenset({"testserver"})))
    )
    # helper lives under <new_base>/separation, invisible until the setting changes
    assert container.separator_factory() is None
    resp = client.post("/settings/separation", data={**_FORM, "install_dir": str(new_base)})
    assert "Settings saved" in resp.text
    assert container.separator_factory() is not None


def test_unknown_home_directory_is_never_fatal(tmp_path: Path) -> None:
    bad = "~nosuchuserzz/x"
    with pytest.raises(ValueError, match="home"):
        validate_install_dir(bad)
    with pytest.raises(ValueError, match="home"):
        validate_projects_root(bad)
    with pytest.raises(ValueError, match="home"):
        validate_export_roots(bad)
    path = tmp_path / "s.json"
    path.write_text(
        json.dumps({"projects_root": str(tmp_path / "p"), "separation": {"install_dir": bad}})
    )
    assert SettingsStore(path).load().separation.install_dir is None
    path.write_text(json.dumps({"projects_root": bad}))
    assert SettingsStore(path).load() == AppSettings()
    with patch.dict(os.environ, {"INFAMOUS_AUDIO_SEPARATION_DIR": bad}):
        assert ServerConfig.from_env().separation_dir_override is None
    client, settings_path = _client(tmp_path)
    resp = client.post("/settings/separation", data={**_FORM, "install_dir": bad})
    assert resp.status_code == 200
    assert "home" in resp.text
    assert not settings_path.exists()


def test_env_manifest_url_uses_the_installer_rule() -> None:
    with patch.dict(os.environ, {"INFAMOUS_AUDIO_SEPARATION_MANIFEST_URL": "http://example.org/m"}):
        assert ServerConfig.from_env().separation_manifest_url is None


def test_stored_manifest_url_uses_the_installer_rule(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(
        json.dumps(
            {
                "projects_root": str(tmp_path / "p"),
                "separation": {"manifest_url": "http://example.org/m.json"},
            }
        )
    )
    assert SettingsStore(path).load().separation.manifest_url == DEFAULT_MANIFEST_URL


def test_save_is_atomic_and_leaves_no_temp_files(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    store = SettingsStore(path)
    store.save(AppSettings(projects_root=tmp_path / "a"))
    before = path.read_text()
    with (
        patch("infamous_audio.ui.settings.os.replace", side_effect=OSError("boom")),
        pytest.raises(OSError),
    ):
        store.save(AppSettings(projects_root=tmp_path / "b"))
    assert path.read_text() == before
    assert [p.name for p in tmp_path.iterdir()] == ["s.json"]
    store.save(AppSettings(projects_root=tmp_path / "b"))
    assert store.load().projects_root == tmp_path / "b"


def test_one_request_resolves_paths_once(tmp_path: Path) -> None:
    config = ServerConfig(data_dir=tmp_path / "d")
    assert config.default_separation_dir == tmp_path / "d" / "separation"
    assert config.default_models_dir == tmp_path / "d" / "models"


def test_stored_cuda_device_falls_back_to_default(tmp_path: Path) -> None:
    path = tmp_path / "s.json"
    path.write_text(
        json.dumps({"projects_root": str(tmp_path / "p"), "separation": {"device": "cuda"}})
    )
    assert SettingsStore(path).load().separation.device == "auto"
