from __future__ import annotations

import hashlib
import json
import os
import sys
import threading
from collections.abc import Iterator
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from infamous_audio.adapters.separation.installer import (
    InstallError,
    LocalSeparationInstaller,
    OfflineRefused,
)
from infamous_audio.adapters.separation.layout import (
    helper_executable_name,
    helper_path,
    resolve_active_helper,
)
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import HelperVersion
from infamous_audio.domain.separation_manifest import (
    HelperBuild,
    ModelEntry,
    ModelFile,
    current_platform,
)


@dataclass
class _Route:
    path: str
    body: bytes


@dataclass
class _Seen:
    path: str
    range: str | None


@dataclass
class _Site:
    routes: list[_Route] = field(default_factory=list)
    seen: list[_Seen] = field(default_factory=list)
    cut_first_response_at: int | None = None
    cut_done: bool = False
    base: str = ""

    def add(self, path: str, body: bytes) -> str:
        self.routes = [r for r in self.routes if r.path != path]
        self.routes.append(_Route(path, body))
        return self.base + path


def _handler(site: _Site) -> type[BaseHTTPRequestHandler]:
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: object) -> None:
            pass

        def do_GET(self) -> None:
            header = self.headers.get("Range")
            site.seen.append(_Seen(self.path, header))
            route = next((r for r in site.routes if r.path == self.path), None)
            if route is None:
                self.send_error(404)
                return
            body = route.body
            start = 0
            if header is not None:
                start = int(header.removeprefix("bytes=").rstrip("-"))
                self.send_response(206)
                self.send_header("Content-Range", f"bytes {start}-{len(body) - 1}/{len(body)}")
            else:
                self.send_response(200)
            part = body[start:]
            self.send_header("Content-Length", str(len(part)))
            self.end_headers()
            cut = site.cut_first_response_at
            if cut is not None and not site.cut_done:
                site.cut_done = True
                self.wfile.write(part[:cut])
                self.wfile.flush()
                self.close_connection = True
                return
            self.wfile.write(part)

    return Handler


@pytest.fixture()
def site() -> Iterator[_Site]:
    state = _Site()
    server = ThreadingHTTPServer(("127.0.0.1", 0), _handler(state))
    state.base = f"http://127.0.0.1:{server.server_address[1]}"
    thread = threading.Thread(
        target=server.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True
    )
    thread.start()
    yield state
    server.shutdown()
    server.server_close()
    thread.join()


HELPER_BODY = b"#!/bin/sh\necho helper\n" + b"x" * 300_000


def _sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _build(site: _Site, version: str = "1.0.0", body: bytes = HELPER_BODY) -> HelperBuild:
    url = site.add(f"/helper-{version}", body)
    return HelperBuild(version, 1, current_platform(), url, _sha(body), len(body))


MODEL_A = b"weights-a" * 1000
MODEL_B = b'{"config": true}'


def _entry(site: _Site, revision: str = "r1") -> ModelEntry:
    return ModelEntry(
        id="htdemucs",
        revision=revision,
        files=(
            ModelFile("a.th", site.add(f"/{revision}/a.th", MODEL_A), _sha(MODEL_A), len(MODEL_A)),
            ModelFile("b.json", site.add(f"/{revision}/b.json", MODEL_B), _sha(MODEL_B), 16),
        ),
        license="MIT",
        note="default",
    )


@dataclass
class _Env:
    installer: LocalSeparationInstaller
    sep: Path
    models: Path
    offline: list[bool]
    probed: list[Path]


def _probe_factory(protocol: int, probed: list[Path]):  # type: ignore[no-untyped-def]
    def probe(path: Path) -> HelperVersion:
        probed.append(path)
        assert path.is_file()
        assert sys.platform == "win32" or os.access(path, os.X_OK)
        return HelperVersion("1.0.0", protocol)

    return probe


def _make(tmp_path: Path, protocol: int = 1, public_key: bytes = b"") -> _Env:
    offline = [False]
    probed: list[Path] = []
    sep, models = tmp_path / "separation", tmp_path / "models"
    installer = LocalSeparationInstaller(
        sep,
        models,
        public_key,
        lambda: offline[0],
        version_probe=_probe_factory(protocol, probed),
    )
    return _Env(installer, sep, models, offline, probed)


@pytest.fixture()
def env(tmp_path: Path) -> _Env:
    return _make(tmp_path)


def _install(env: _Env, build: HelperBuild) -> None:
    env.installer.install_helper(build, lambda _: None, CancelToken())


def _tree(root: Path) -> list[str]:
    return sorted(str(p.relative_to(root)) for p in root.rglob("*")) if root.exists() else []


def test_install_downloads_verifies_and_moves_into_place(env: _Env, site: _Site) -> None:
    build = _build(site)
    progress: list[float] = []
    env.installer.install_helper(build, progress.append, CancelToken())
    target = helper_path(env.sep, "1.0.0")
    assert target.read_bytes() == HELPER_BODY
    assert progress and progress[-1] == 1.0 and progress == sorted(progress)
    assert all(0.0 <= p <= 1.0 for p in progress)
    [installed] = env.installer.installed()
    assert (installed.version, installed.protocol, installed.path) == ("1.0.0", 1, target)
    assert not installed.active
    assert not [p for p in env.sep.rglob("*") if p.suffix == ".part"]

    entry = _entry(site)
    env.installer.install_model(entry, lambda _: None, CancelToken())
    folder = env.models / "htdemucs" / "r1"
    assert (folder / "a.th").read_bytes() == MODEL_A
    assert (folder / "b.json").read_bytes() == MODEL_B
    [model] = env.installer.installed_models()
    assert model == entry or (model.id, model.revision, model.files) == (
        entry.id,
        entry.revision,
        entry.files,
    )
    assert (model.license, model.note) == ("MIT", "default")


def test_checksum_mismatch_leaves_nothing_behind_and_keeps_active(env: _Env, site: _Site) -> None:
    good = _build(site)
    _install(env, good)
    env.installer.activate("1.0.0")
    before = _tree(env.sep)

    tampered = HelperBuild("2.0.0", 1, current_platform(), good.url, "0" * 64, good.size)
    with pytest.raises(InstallError, match="checksum"):
        _install(env, tampered)
    assert _tree(env.sep) == before
    active = env.installer.active()
    assert active is not None and active.version == "1.0.0"

    wrong_size = HelperBuild("2.0.0", 1, current_platform(), good.url, good.sha256, good.size + 1)
    with pytest.raises(InstallError):
        _install(env, wrong_size)
    assert _tree(env.sep) == before

    entry = _entry(site)
    bad_file = ModelFile("b.json", entry.files[1].url, "0" * 64, 16)
    bad = ModelEntry("htdemucs", "r1", (entry.files[0], bad_file), "MIT", "n")
    with pytest.raises(InstallError, match="checksum"):
        env.installer.install_model(bad, lambda _: None, CancelToken())
    assert _tree(env.models) == []
    assert env.installer.installed_models() == ()


def test_interrupted_download_resumes_with_range_request(env: _Env, site: _Site) -> None:
    build = _build(site)
    site.cut_first_response_at = 100_000
    with pytest.raises(InstallError):
        _install(env, build)
    assert env.installer.installed() == ()
    assert [s.range for s in site.seen] == [None]

    _install(env, build)
    assert site.seen[-1].range == "bytes=100000-"
    assert helper_path(env.sep, "1.0.0").read_bytes() == HELPER_BODY


def test_activate_switches_only_after_install_and_keeps_previous(env: _Env, site: _Site) -> None:
    with pytest.raises(InstallError):
        env.installer.activate("1.0.0")
    assert env.installer.active() is None and resolve_active_helper(env.sep) is None

    _install(env, _build(site, "1.0.0"))
    env.installer.activate("1.0.0")
    _install(env, _build(site, "1.1.0"))
    active = env.installer.active()
    assert active is not None and active.version == "1.0.0" and active.active
    env.installer.activate("1.1.0")
    active = env.installer.active()
    assert active is not None and active.version == "1.1.0"
    assert {h.version for h in env.installer.installed()} == {"1.0.0", "1.1.0"}
    assert resolve_active_helper(env.sep) == helper_path(env.sep, "1.1.0")
    assert (env.sep / "active").read_text().strip() == "1.1.0"
    assert not [p for p in env.sep.iterdir() if p.name.startswith("active.")]


def test_incompatible_helper_is_not_left_installed(tmp_path: Path, site: _Site) -> None:
    bad = _make(tmp_path, protocol=99)
    with pytest.raises(InstallError, match="protocol"):
        _install(bad, _build(site))
    assert bad.installer.installed() == ()
    assert _tree(bad.sep) == []
    assert len(bad.probed) == 1


def test_remove_refuses_the_active_version(env: _Env, site: _Site) -> None:
    _install(env, _build(site, "1.0.0"))
    _install(env, _build(site, "1.1.0"))
    env.installer.activate("1.1.0")
    with pytest.raises(InstallError, match="active"):
        env.installer.remove("1.1.0")
    env.installer.remove("1.0.0")
    assert [h.version for h in env.installer.installed()] == ["1.1.0"]
    with pytest.raises(InstallError):
        env.installer.remove("../escape")


def test_remove_old_reports_freed_bytes(env: _Env, site: _Site) -> None:
    for version in ("1.0.0", "1.1.0", "1.2.0", "1.10.0"):
        _install(env, _build(site, version))
    env.installer.activate("1.2.0")
    candidates = env.installer.prune_candidates()
    assert [c.version for c in candidates] == ["1.1.0", "1.0.0"]
    assert len(env.installer.installed()) == 4
    freed = env.installer.remove_old()
    assert freed >= 2 * len(HELPER_BODY)
    assert {h.version for h in env.installer.installed()} == {"1.2.0", "1.10.0"}
    assert env.installer.remove_old() == 0


def test_cancel_stops_download_and_cleans_temp(env: _Env, site: _Site) -> None:
    token = CancelToken()

    def progress(fraction: float) -> None:
        token.cancel()

    with pytest.raises(InstallError, match="cancel"):
        env.installer.install_helper(_build(site), progress, token)
    assert env.installer.installed() == ()
    assert _tree(env.sep) == []
    with pytest.raises(InstallError):
        env.installer.install_model(_entry(site), progress, token)
    assert _tree(env.models) == []


def test_offline_switch_makes_check_and_install_refuse_without_network_calls(
    env: _Env, site: _Site
) -> None:
    build = _build(site)
    entry = _entry(site)
    env.offline[0] = True
    status = env.installer.check(site.base + "/manifest.json")
    assert not status.reachable and "offline" in status.message.lower()
    with pytest.raises(OfflineRefused):
        _install(env, build)
    with pytest.raises(OfflineRefused):
        env.installer.install_model(entry, lambda _: None, CancelToken())
    assert site.seen == []


def test_unreachable_manifest_returns_status_not_exception(env: _Env, site: _Site) -> None:
    status = env.installer.check("http://127.0.0.1:9/manifest.json")
    assert not status.reachable and status.helper is None and status.message
    missing = env.installer.check(site.base + "/nope.json")
    assert not missing.reachable and "404" in missing.message


def _signed_site(tmp_path: Path, site: _Site, helpers: list[HelperBuild]) -> _Env:
    key = Ed25519PrivateKey.generate()
    public = key.public_key().public_bytes(
        serialization.Encoding.Raw, serialization.PublicFormat.Raw
    )
    entry = _entry(site)
    document = {
        "helpers": [
            {
                "version": h.version,
                "protocol": h.protocol,
                "platform": h.platform,
                "url": h.url,
                "sha256": h.sha256,
                "size": h.size,
            }
            for h in helpers
        ],
        "models": [
            {
                "id": entry.id,
                "revision": entry.revision,
                "files": [
                    {"name": f.name, "url": f.url, "sha256": f.sha256, "size": f.size}
                    for f in entry.files
                ],
                "license": entry.license,
                "note": entry.note,
            }
        ],
    }
    raw = json.dumps(document).encode()
    site.add("/manifest.json", raw)
    site.add("/manifest.json.sig", key.sign(raw))
    return _make(tmp_path, public_key=public)


def test_check_reports_newer_helper_and_missing_models(tmp_path: Path, site: _Site) -> None:
    older, newer = _build(site, "1.0.0"), _build(site, "1.1.0")
    env = _signed_site(tmp_path, site, [older, newer])
    status = env.installer.check(site.base + "/manifest.json")
    assert status.reachable
    assert status.helper == newer
    assert [m.id for m in status.models] == ["htdemucs"]

    _install(env, newer)
    env.installer.activate("1.1.0")
    env.installer.install_model(_entry(site), lambda _: None, CancelToken())
    again = env.installer.check(site.base + "/manifest.json")
    assert again.reachable and again.helper is None and again.models == ()


def test_check_with_bad_signature_is_a_status(tmp_path: Path, site: _Site) -> None:
    env = _signed_site(tmp_path, site, [_build(site)])
    site.add("/manifest.json.sig", b"\x00" * 64)
    status = env.installer.check(site.base + "/manifest.json")
    assert not status.reachable and "signature" in status.message


@pytest.mark.skipif(sys.platform == "win32", reason="no exec bit on Windows")
def test_installed_helper_made_executable_on_unix(env: _Env, site: _Site) -> None:
    _install(env, _build(site))
    assert os.access(helper_path(env.sep, "1.0.0"), os.X_OK)
    assert len(env.probed) == 1


def test_unsafe_manifest_values_never_escape_the_install_dirs(env: _Env, site: _Site) -> None:
    good = _build(site)
    evil = HelperBuild("../../evil", 1, current_platform(), good.url, good.sha256, good.size)
    with pytest.raises(InstallError):
        _install(env, evil)
    entry = _entry(site)
    for model in (
        ModelEntry("../x", "r1", entry.files, "MIT", "n"),
        ModelEntry("htdemucs", "..", entry.files, "MIT", "n"),
        ModelEntry("htdemucs", "r1", (ModelFile("../a", *_rest(entry.files[0])),), "MIT", "n"),
    ):
        with pytest.raises(InstallError):
            env.installer.install_model(model, lambda _: None, CancelToken())
    file_url = HelperBuild("1.0.0", 1, current_platform(), "file:///etc/hosts", "a" * 64, 5)
    with pytest.raises(InstallError):
        _install(env, file_url)
    assert not (env.sep.parent / "evil").exists()
    assert site.seen == []


def _rest(f: ModelFile) -> tuple[str, str, int]:
    return f.url, f.sha256, f.size


def test_layout_helpers(tmp_path: Path) -> None:
    name = helper_executable_name()
    assert name.startswith("infamous-audio-separate")
    assert helper_path(tmp_path, "1.2.3") == tmp_path / "1.2.3" / name
    assert resolve_active_helper(tmp_path) is None
    (tmp_path / "active").write_text("1.2.3\n")
    assert resolve_active_helper(tmp_path) is None
    helper_path(tmp_path, "1.2.3").parent.mkdir()
    helper_path(tmp_path, "1.2.3").write_bytes(b"x")
    assert resolve_active_helper(tmp_path) == helper_path(tmp_path, "1.2.3")
    (tmp_path / "active").write_text("../1.2.3")
    assert resolve_active_helper(tmp_path) is None
