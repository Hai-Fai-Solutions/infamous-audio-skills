"""Path-traversal and open-redirect hardening for the web UI."""

from __future__ import annotations

import os
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from unittest.mock import patch

import pytest
from fastapi import FastAPI, Request
from fastapi.testclient import TestClient

from helpers import local_store
from infamous_audio.ui import app as ui_app
from infamous_audio.ui.app import create_app
from infamous_audio.ui.config import ServerConfig
from infamous_audio.ui.container import local_container
from infamous_audio.ui.export_roots import allowed_export_roots, windows_drive_roots
from infamous_audio.ui.folder_picker import PickerUnavailable
from infamous_audio.ui.projects import (
    _safe_child,
    is_valid_project_name,
)
from infamous_audio.ui.settings import AppSettings, SettingsStore, UserSettings
from infamous_audio.ui.shortcuts import ShortcutBinding

BAD_NAMES = [
    "..",
    ".",
    "%2e%2e",
    "a%2fb",
    "..%5c",
    "%5c..",
    "a%00b",
    "%20lead",
    "trail%20",
    ".hidden",
    "dot.",
    "x" * 101,
]


@pytest.fixture
def env(tmp_path: Path) -> Iterator[tuple[TestClient, Path]]:
    base = tmp_path / "base"
    root = base / "projects"
    sibling = root / "good"
    sibling.mkdir(parents=True)
    (sibling / "keep.txt").write_text("x")
    (base / "sentinel.txt").write_text("secret")
    (tmp_path / "outer.txt").write_text("outer")
    config = ServerConfig(data_dir=base, allowed_hosts=frozenset({"testserver"}))
    app = create_app(local_container(config))
    yield TestClient(app, follow_redirects=False), base


def _intact(base: Path) -> None:
    assert (base / "sentinel.txt").read_text() == "secret"
    assert (base.parent / "outer.txt").read_text() == "outer"
    assert (base / "projects" / "good" / "keep.txt").read_text() == "x"


class TestValidator:
    @pytest.mark.parametrize(
        "name", ["my-session", "a_b", "with space", "A1", "x" * 100, "a b-c_d"]
    )
    def test_valid(self, name: str) -> None:
        assert is_valid_project_name(name)

    @pytest.mark.parametrize(
        "name",
        ["", ".", "..", "a/b", "a\\b", "a\x00b", " a", "a ", ".a", "a.", "x" * 101, "é", "a\nb"],
    )
    def test_invalid(self, name: str) -> None:
        assert not is_valid_project_name(name)


class TestHelpers:
    def test_project_dir_inside_root(self, tmp_path: Path) -> None:
        assert local_store(tmp_path).create("abc").path == tmp_path / "abc"

    @pytest.mark.parametrize(
        ("name", "reaches"),
        [
            ("..", ""),
            (".", "root"),
            ("", "root"),
            ("../x", "x"),
            ("a/b", "root/a/b"),
            ("a\x00", None),
        ],
    )
    def test_project_dir_rejects(self, tmp_path: Path, name: str, reaches: str | None) -> None:
        root = tmp_path / "root"
        root.mkdir()
        # Create the directory the name would reach if validation were bypassed, so a
        # None result proves rejection rather than absence.
        if reaches is not None:
            (tmp_path / reaches).mkdir(parents=True, exist_ok=True)
        assert local_store(root).get(name) is None

    def test_safe_child(self, tmp_path: Path) -> None:
        assert _safe_child(tmp_path, "a.wav") == tmp_path / "a.wav"

    @pytest.mark.parametrize(
        "name", ["", ".", "..", "../a", "a/b", "a\\b", "a\x00", "/etc/passwd", "..\\a"]
    )
    def test_safe_child_rejects(self, tmp_path: Path, name: str) -> None:
        assert _safe_child(tmp_path, name) is None


class TestStore:
    def test_create_rejects(self, tmp_path: Path) -> None:
        store = local_store(tmp_path / "r")
        for name in ("..", "a/b", ""):
            with pytest.raises(ValueError):
                store.create(name)

    def test_get_and_delete_noop(self, tmp_path: Path) -> None:
        root = tmp_path / "r"
        root.mkdir()
        store = local_store(root)
        assert store.get("..") is None
        store.delete("..")
        assert root.exists() and tmp_path.exists()

    def test_list_all_skips_invalid(self, tmp_path: Path) -> None:
        (tmp_path / "ok").mkdir()
        (tmp_path / ".hidden").mkdir()
        assert [p.name for p in local_store(tmp_path).list_all()] == ["ok"]

    def test_delete_valid(self, tmp_path: Path) -> None:
        store = local_store(tmp_path)
        store.create("my proj")
        store.delete("my proj")
        assert store.get("my proj") is None


class TestRoutes:
    @pytest.mark.parametrize("bad", BAD_NAMES)
    def test_every_route_safe(self, env: tuple[TestClient, Path], bad: str) -> None:
        client, base = env
        p = f"/projects/{bad}"
        calls = [
            ("get", p),
            ("get", f"{p}/files"),
            ("get", f"{p}/tempo"),
            ("get", f"{p}/outputs"),
            ("get", f"{p}/export"),
            ("get", f"{p}/waveforms"),
            ("get", f"{p}/waveforms/data"),
            ("get", f"{p}/waveforms/onsets?stem=a"),
            ("get", f"{p}/waveforms/audio?stem=a"),
            ("get", f"{p}/regions"),
            ("get", f"{p}/locator"),
            ("get", f"{p}/outputs/zip"),
            ("get", f"{p}/midi/a.mid"),
            ("get", f"{p}/warped/a.wav"),
            ("get", f"{p}/regions-files/a.wav"),
            ("delete", f"{p}/regions/abc"),
            ("post", f"{p}/stems/a.wav/delete"),
            ("post", f"{p}/artifacts/regions/a.wav/delete"),
            ("post", f"{p}/open-folder"),
            ("post", f"{p}/delete"),
        ]
        for method, url in calls:
            resp = client.request(method, url)
            assert resp.status_code in (200, 303, 404, 405, 422), (url, resp.status_code)
            if resp.status_code == 303:
                assert resp.headers["location"] in ("/", "/?error=invalid-name") or (
                    resp.headers["location"].startswith("/projects/")
                )
        resp = client.post(f"{p}/upload", files={"files": ("a.wav", b"data")})
        assert resp.status_code in (303, 404, 405)
        resp = client.put(f"{p}/locator", json={"beat": 1.0})
        assert resp.status_code in (404, 405)
        _intact(base)
        assert not (base / "a.wav").exists() and not (base / "projects" / "a.wav").exists()
        assert not list((base / "projects").glob("stems"))

    def test_delete_dotdot_keeps_root(self, env: tuple[TestClient, Path]) -> None:
        client, base = env
        for bad in ("%2e%2e", "..", "%2e", "..%2f..", "%2e%2e%2f"):
            client.post(f"/projects/{bad}/delete")
        _intact(base)
        assert (base / "projects").is_dir()

    def test_create_rejects_bad_names(self, env: tuple[TestClient, Path]) -> None:
        client, base = env
        for bad in ("..", ".", "a/b", "a\\b", "x" * 101, "a.", ".a"):
            resp = client.post("/projects/new", data={"name": bad})
            assert resp.headers["location"] == "/?error=invalid-name"
        _intact(base)
        assert [p.name for p in local_store(base / "projects").list_all()] == ["good"]

    def test_create_valid_names(self, env: tuple[TestClient, Path]) -> None:
        client, _ = env
        for name in ("my session", "a-b_c", "x" * 100):
            resp = client.post("/projects/new", data={"name": name})
            assert resp.status_code == 303
            assert resp.headers["location"].startswith("/projects/")
            assert client.get(resp.headers["location"]).status_code == 200

    def test_upload_sanitises_filename(self, env: tuple[TestClient, Path]) -> None:
        import io

        import numpy as np
        import soundfile as sf

        client, base = env
        buf = io.BytesIO()
        sf.write(buf, np.zeros((441, 1), dtype="float32"), 44100, format="WAV")
        wav_bytes = buf.getvalue()
        client.post(
            "/projects/good/upload",
            files=[
                ("files", ("../../evil.wav", wav_bytes)),
                ("files", ("..\\..\\evil2.wav", wav_bytes)),
                ("files", ("..", wav_bytes)),
            ],
        )
        assert not (base / "evil.wav").exists()
        assert not (base / "projects" / "evil.wav").exists()
        assert (base / "projects" / "good" / "stems" / "evil.wav").exists()
        _intact(base)

    @pytest.mark.parametrize("fname", ["..%2f..%2fsentinel.txt", "%2e%2e", "..%5csentinel.txt"])
    def test_download_traversal(self, env: tuple[TestClient, Path], fname: str) -> None:
        client, base = env
        (base / "projects" / "good" / "midi").mkdir()
        for route in ("midi", "warped", "regions-files"):
            resp = client.get(f"/projects/good/{route}/{fname}")
            assert resp.status_code == 404
        resp = client.get("/projects/good/midi/..%2f..%2fsentinel.txt.mid")
        assert resp.status_code == 404

    def test_download_valid_midi(self, env: tuple[TestClient, Path]) -> None:
        client, base = env
        midi = base / "projects" / "good" / "midi"
        midi.mkdir()
        (midi / "bass.mid").write_bytes(b"MThd")
        assert client.get("/projects/good/midi/bass.mid").status_code == 200

    def test_delete_artifact_traversal(self, env: tuple[TestClient, Path]) -> None:
        client, base = env
        client.post("/projects/good/artifacts/regions/..%2f..%2fsentinel.txt/delete")
        client.post("/projects/good/stems/..%2f..%2f..%2fsentinel.txt/delete")
        _intact(base)

    def test_return_to_allow_list(self, env: tuple[TestClient, Path]) -> None:
        client, _ = env
        resp = client.post(
            "/projects/good/artifacts/tempo/x.wav/delete", data={"return_to": "//evil.example"}
        )
        assert resp.headers["location"] == "/projects/good/outputs"

    def test_export_relative_destination_rejected(self, env: tuple[TestClient, Path]) -> None:
        client, _ = env
        resp = client.post("/projects/good/outputs/export", data={"destination": "rel/dir"})
        assert "absolute" in resp.text


class TestRedirectHelper:
    @pytest.mark.parametrize(
        "target",
        ["//evil.example", "\\evil", "http://x", "/a\r\nSet-Cookie: x=1", "evil", "/\\evil", ""],
    )
    def test_rejects(self, target: str) -> None:
        assert ui_app._redirect(target).headers["location"] == "/"

    def test_allows_local(self) -> None:
        assert ui_app._redirect("/projects/a/files").headers["location"] == "/projects/a/files"
        assert (
            ui_app._redirect("/?error=invalid-name").headers["location"] == "/?error=invalid-name"
        )

    def test_route_path_quotes_and_resolves(self) -> None:
        request = Request({"type": "http", "app": ui_app.app, "headers": []})
        assert ui_app._route_path(request, "project_files", name="a b") == "/projects/a%20b/files"
        assert ui_app._route_path(request, "home") == "/"

    def test_route_path_cannot_escape(self) -> None:
        request = Request({"type": "http", "app": ui_app.app, "headers": []})
        path = ui_app._route_path(request, "project_overview", name="//evil.example/..")
        assert path.startswith("/projects/%2F%2Fevil")

    def test_redirect_routes_use_named_paths(self, env: tuple[TestClient, Path]) -> None:
        client, _ = env
        assert client.get("/projects/a%20b/export").headers["location"] == "/projects/a%20b/outputs"
        resp = client.post("/projects/new", data={"name": "///evil.example"})
        assert resp.headers["location"] == "/?error=invalid-name"
        resp = client.post("/projects/new", data={"name": "fresh one"})
        assert resp.headers["location"] == "/projects/fresh%20one"


@pytest.fixture
def export_env(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[ExportEnv]:
    home = tmp_path / "home"
    projects = tmp_path / "projects"
    outside = tmp_path / "outside"
    for folder in (home, projects / "good" / "midi", outside):
        folder.mkdir(parents=True)
    (projects / "good" / "midi" / "d.mid").write_bytes(b"MThd")
    monkeypatch.setenv("HOME", str(home))
    monkeypatch.setenv("USERPROFILE", str(home))
    config = ServerConfig(data_dir=tmp_path, allowed_hosts=frozenset({"testserver"}))
    container = local_container(config)
    app = create_app(container)
    settings = SettingsStore(container.config.settings_path)
    yield ExportEnv(TestClient(app), app, home, projects, outside, settings)


@dataclass
class ExportEnv:
    client: TestClient
    app: FastAPI
    home: Path
    projects: Path
    outside: Path
    settings: SettingsStore

    def export(self, destination: str) -> str:
        resp = self.client.post(
            "/projects/good/outputs/export",
            data={"destination": destination, "include_midi": "on"},
        )
        assert resp.status_code == 200
        return resp.text


class TestExportAllowList:
    def test_inside_home(self, export_env: ExportEnv) -> None:
        export_env.export(str(export_env.home / "daw"))
        assert (export_env.home / "daw" / "d.mid").exists()

    def test_tilde_expands_to_home(self, export_env: ExportEnv) -> None:
        export_env.export("~/tilde-session")
        assert (export_env.home / "tilde-session" / "d.mid").exists()

    def test_inside_projects_root(self, export_env: ExportEnv) -> None:
        export_env.export(str(export_env.projects / "out"))
        assert (export_env.projects / "out" / "d.mid").exists()

    def test_outside_rejected_and_nothing_written(self, export_env: ExportEnv) -> None:
        target = export_env.outside / "new"
        text = export_env.export(str(target))
        assert "outside the allowed export folders" in text
        assert not target.exists()

    @pytest.mark.parametrize("dest", ["/etc", "/", "/etc/cron.d", "/usr/local/bin"])
    def test_system_locations_rejected(self, export_env: ExportEnv, dest: str) -> None:
        assert "outside the allowed export folders" in export_env.export(dest)

    def test_traversal_resolving_outside_rejected(self, export_env: ExportEnv) -> None:
        text = export_env.export(f"{export_env.home}/../outside/escaped")
        assert "outside the allowed export folders" in text
        assert not (export_env.outside / "escaped").exists()

    def test_traversal_staying_inside_allowed(self, export_env: ExportEnv) -> None:
        export_env.export(f"{export_env.home}/a/../b")
        assert (export_env.home / "b" / "d.mid").exists()

    def test_symlink_escaping_allowed_root_rejected(self, export_env: ExportEnv) -> None:
        link = export_env.home / "link"
        link.symlink_to(export_env.outside, target_is_directory=True)
        text = export_env.export(str(link / "sub"))
        assert "outside the allowed export folders" in text
        assert list(export_env.outside.iterdir()) == []

    def test_sibling_with_shared_prefix_rejected(self, export_env: ExportEnv) -> None:
        sibling = Path(str(export_env.home) + "-evil")
        text = export_env.export(str(sibling))
        assert "outside the allowed export folders" in text
        assert not sibling.exists()

    def test_nul_rejected(self, export_env: ExportEnv) -> None:
        text = export_env.export(f"{export_env.home}/a\x00b")
        assert "absolute" in text
        assert not (export_env.home / "a").exists()

    def test_relative_rejected(self, export_env: ExportEnv) -> None:
        assert "absolute" in export_env.export("rel/dir")

    def test_picked_root_registration(self, export_env: ExportEnv) -> None:
        picked = export_env.outside / "picked"
        picked.mkdir()
        with patch.object(ui_app, "pick_folder", return_value=picked):
            resp = export_env.client.post(
                "/projects/good/outputs/pick-destination", data={"destination": ""}
            )
        assert str(picked) in resp.text
        export_env.export(str(picked / "inner"))
        assert (picked / "inner" / "d.mid").exists()

    def test_picker_cancel_registers_nothing(self, export_env: ExportEnv) -> None:
        with patch.object(ui_app, "pick_folder", return_value=None):
            export_env.client.post(
                "/projects/good/outputs/pick-destination", data={"destination": ""}
            )
        assert export_env.app.state.picked_export_roots == set()

    def test_picker_unavailable_message(self, export_env: ExportEnv) -> None:
        with patch.object(ui_app, "pick_folder", side_effect=PickerUnavailable("no dialog.")):
            resp = export_env.client.post(
                "/projects/good/outputs/pick-destination", data={"destination": "/x"}
            )
        assert "Folder picker unavailable" in resp.text
        assert 'value="/x"' in resp.text

    def test_settings_extra_root_allows_export(self, export_env: ExportEnv) -> None:
        resp = export_env.client.post(
            "/settings",
            data={
                "projects_root": str(export_env.projects),
                "export_roots": str(export_env.outside),
            },
        )
        assert "Settings saved" in resp.text
        export_env.export(str(export_env.outside / "ok"))
        assert (export_env.outside / "ok" / "d.mid").exists()

    def test_settings_save_keeps_other_settings(self, export_env: ExportEnv) -> None:
        export_env.settings.save(
            AppSettings(
                projects_root=export_env.projects,
                shortcuts=(ShortcutBinding("play_pause", "K"),),
                normalize_target_lufs=-20.0,
                export_roots=(export_env.outside,),
            )
        )
        export_env.client.post("/settings", data={"projects_root": str(export_env.projects)})
        loaded = export_env.settings.load()
        assert loaded.shortcuts == (ShortcutBinding("play_pause", "K"),)
        assert loaded.normalize_target_lufs == -20.0
        assert loaded.export_roots == (export_env.outside,)

    def test_settings_rejects_relative_root(self, export_env: ExportEnv) -> None:
        resp = export_env.client.post(
            "/settings", data={"projects_root": str(export_env.projects), "export_roots": "rel"}
        )
        assert "absolute" in resp.text
        assert export_env.settings.load().export_roots == ()


class TestAllowedExportRoots:
    def test_default_roots(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setenv("HOME", str(tmp_path / "h"))
        (tmp_path / "h").mkdir()
        roots = allowed_export_roots(UserSettings(), tmp_path / "p", [])
        assert os.path.realpath(tmp_path / "h") in roots
        assert os.path.realpath(tmp_path / "p") in roots
        assert "" not in roots
        assert os.sep not in roots
        assert not any(r in ("/tmp", "/private", "/var", "/etc", "/usr") for r in roots)

    def test_extra_and_picked_are_realpathed_and_deduplicated(self, tmp_path: Path) -> None:
        real = tmp_path / "real"
        real.mkdir()
        link = tmp_path / "link"
        link.symlink_to(real, target_is_directory=True)
        settings = UserSettings(export_roots=(link,))
        roots = allowed_export_roots(settings, tmp_path / "p", [str(real), str(link)])
        assert roots.count(os.path.realpath(real)) == 1
        assert str(link) not in roots or os.path.realpath(link) == str(link)

    def test_existing_mount_parents_included(self, tmp_path: Path) -> None:
        roots = allowed_export_roots(UserSettings(), tmp_path, [])
        for mount in ("/Volumes", "/media", "/mnt", "/run/media"):
            assert (os.path.realpath(mount) in roots) == os.path.isdir(mount)

    def test_windows_system_drive_excluded(self, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setenv("SYSTEMDRIVE", "C:")
        monkeypatch.setattr(os.path, "exists", lambda p: p in ("C:/", "D:/", "E:/"))
        monkeypatch.setattr(os, "sep", "/")
        assert windows_drive_roots() == ["D:", "E:"]
