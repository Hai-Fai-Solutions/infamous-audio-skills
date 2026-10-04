"""Path-traversal and open-redirect hardening for the web UI."""

from __future__ import annotations

from collections.abc import Iterator
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from infamous_audio.ui import app as ui_app
from infamous_audio.ui.projects import (
    ProjectStore,
    _project_dir,
    _safe_child,
    is_valid_project_name,
)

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
def env(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[tuple[TestClient, Path]]:
    base = tmp_path / "base"
    root = base / "projects"
    sibling = root / "good"
    sibling.mkdir(parents=True)
    (sibling / "keep.txt").write_text("x")
    (base / "sentinel.txt").write_text("secret")
    (tmp_path / "outer.txt").write_text("outer")
    monkeypatch.setattr(ui_app, "_store", ProjectStore(root=root))
    yield TestClient(ui_app.app, follow_redirects=False), base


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
        assert _project_dir(tmp_path, "abc") == tmp_path / "abc"

    @pytest.mark.parametrize("name", ["..", ".", "../x", "a/b", "", "a\x00"])
    def test_project_dir_rejects(self, tmp_path: Path, name: str) -> None:
        assert _project_dir(tmp_path, name) is None

    def test_safe_child(self, tmp_path: Path) -> None:
        assert _safe_child(tmp_path, "a.wav") == tmp_path / "a.wav"

    @pytest.mark.parametrize(
        "name", ["", ".", "..", "../a", "a/b", "a\\b", "a\x00", "/etc/passwd", "..\\a"]
    )
    def test_safe_child_rejects(self, tmp_path: Path, name: str) -> None:
        assert _safe_child(tmp_path, name) is None


class TestStore:
    def test_create_rejects(self, tmp_path: Path) -> None:
        store = ProjectStore(root=tmp_path / "r")
        for name in ("..", "a/b", ""):
            with pytest.raises(ValueError):
                store.create(name)

    def test_get_and_delete_noop(self, tmp_path: Path) -> None:
        root = tmp_path / "r"
        root.mkdir()
        store = ProjectStore(root=root)
        assert store.get("..") is None
        store.delete("..")
        assert root.exists() and tmp_path.exists()

    def test_list_all_skips_invalid(self, tmp_path: Path) -> None:
        (tmp_path / "ok").mkdir()
        (tmp_path / ".hidden").mkdir()
        assert [p.name for p in ProjectStore(root=tmp_path).list_all()] == ["ok"]

    def test_delete_valid(self, tmp_path: Path) -> None:
        store = ProjectStore(root=tmp_path)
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
        assert [p.name for p in ui_app._store.list_all()] == ["good"]

    def test_create_valid_names(self, env: tuple[TestClient, Path]) -> None:
        client, _ = env
        for name in ("my session", "a-b_c", "x" * 100):
            resp = client.post("/projects/new", data={"name": name})
            assert resp.status_code == 303
            assert resp.headers["location"].startswith("/projects/")
            assert client.get(resp.headers["location"]).status_code == 200

    def test_upload_sanitises_filename(self, env: tuple[TestClient, Path]) -> None:
        client, base = env
        client.post(
            "/projects/good/upload",
            files=[
                ("files", ("../../evil.wav", b"1")),
                ("files", ("..\\..\\evil2.wav", b"1")),
                ("files", ("..", b"1")),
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

    def test_project_path_quotes(self) -> None:
        assert ui_app._project_path("a b", "/files") == "/projects/a%20b/files"
