from __future__ import annotations

import hashlib
import http.client
import io
import json
import os
import shutil
import socket
import sys
import threading
import urllib.request
from collections.abc import Callable, Iterator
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
    _StrictRedirects,
    probe_helper_version,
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
    ignore_range: bool = False
    redirects: list[_Route] = field(default_factory=list)
    unavailable: list[str] = field(default_factory=list)  # paths that answer 503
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
            if self.path in site.unavailable:
                self.send_error(503)
                return
            jump = next((r for r in site.redirects if r.path == self.path), None)
            if jump is not None:
                self.send_response(302)
                self.send_header("Location", jump.body.decode())
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            route = next((r for r in site.routes if r.path == self.path), None)
            if route is None:
                self.send_error(404)
                return
            body = route.body
            start = 0
            if header is not None and not site.ignore_range:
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


def _body(version: str = "1.0.0") -> bytes:
    return b"#!/bin/sh\necho " + version.encode() + b"\n" + b"x" * 300_000


HELPER_BODY = _body()


def _sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _build(site: _Site, version: str = "1.0.0", body: bytes | None = None) -> HelperBuild:
    body = _body(version) if body is None else body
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
    entered: threading.Event
    release: threading.Event


def _probe_factory(
    protocol: int, probed: list[Path], entered: threading.Event, release: threading.Event
) -> Callable[[Path], HelperVersion]:
    def probe(path: Path) -> HelperVersion:
        probed.append(path)
        entered.set()
        assert release.wait(10)
        assert path.is_file()
        assert sys.platform == "win32" or os.access(path, os.X_OK)
        first = path.read_bytes().split(b"\n")[1]
        return HelperVersion(first.removeprefix(b"echo ").decode(), protocol)

    return probe


def _make(tmp_path: Path, protocol: int = 1, public_key: bytes = b"") -> _Env:
    offline = [False]
    probed: list[Path] = []
    entered, release = threading.Event(), threading.Event()
    release.set()
    sep, models = tmp_path / "separation", tmp_path / "models"
    installer = LocalSeparationInstaller(
        sep,
        models,
        public_key,
        lambda: offline[0],
        version_probe=_probe_factory(protocol, probed, entered, release),
    )
    return _Env(installer, sep, models, offline, probed, entered, release)


@pytest.fixture()
def env(tmp_path: Path) -> _Env:
    return _make(tmp_path)


def _install(env: _Env, build: HelperBuild) -> None:
    env.installer.install_helper(build, lambda _: None, CancelToken())


def _tree(root: Path) -> list[str]:
    if not root.exists():
        return []
    # Empty bookkeeping directories under "partial downloads" are harmless and ignored.
    return sorted(
        str(p.relative_to(root))
        for p in root.rglob("*")
        if not p.name.startswith("install lock")
        and not (p.is_dir() and p.relative_to(root).parts[0] == "partial downloads")
    )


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
    assert model == entry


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
    assert len(env.probed) == 1  # only the good install was ever probed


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


def test_remove_old_keeps_active_newer_and_the_rollback_target(env: _Env, site: _Site) -> None:
    for version in ("1.0.0", "1.1.0", "1.2.0", "1.10.0"):
        _install(env, _build(site, version))
    assert env.installer.prune_candidates() == ()
    env.installer.activate("1.2.0")
    candidates = env.installer.prune_candidates()
    assert [c.version for c in candidates] == ["1.0.0"]
    assert len(env.installer.installed()) == 4
    freed = env.installer.remove_old()
    assert freed >= len(HELPER_BODY)
    assert {h.version for h in env.installer.installed()} == {"1.1.0", "1.2.0", "1.10.0"}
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
    env: _Env, site: _Site, monkeypatch: pytest.MonkeyPatch
) -> None:
    build = _build(site)
    entry = _entry(site)
    env.offline[0] = True

    def boom(*args: object, **kwargs: object) -> None:
        raise AssertionError("network touched")

    monkeypatch.setattr(urllib.request, "urlopen", boom)
    monkeypatch.setattr(socket, "getaddrinfo", boom)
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


def _hold_first_install(
    env: _Env, start: Callable[[], None]
) -> tuple[threading.Thread, list[BaseException]]:
    errors: list[BaseException] = []

    def run() -> None:
        try:
            start()
        except BaseException as exc:  # noqa: BLE001
            errors.append(exc)

    env.release.clear()
    env.entered.clear()
    thread = threading.Thread(target=run)
    thread.start()
    assert env.entered.wait(10)
    return thread, errors


def test_concurrent_helper_installs_of_one_version_are_serialised(env: _Env, site: _Site) -> None:
    build = _build(site)
    thread, errors = _hold_first_install(env, lambda: _install(env, build))
    with pytest.raises(InstallError, match="already installing 1.0.0"):
        _install(env, build)
    env.release.set()
    thread.join(10)
    assert errors == []
    assert helper_path(env.sep, "1.0.0").read_bytes() == HELPER_BODY
    assert len(env.probed) == 1
    assert [h.version for h in env.installer.installed()] == ["1.0.0"]


def test_concurrent_model_installs_of_one_revision_are_serialised(env: _Env, site: _Site) -> None:
    entry = _entry(site)
    gate, go = threading.Event(), threading.Event()

    def slow(fraction: float) -> None:
        gate.set()
        assert go.wait(10)

    errors: list[BaseException] = []

    def run() -> None:
        try:
            env.installer.install_model(entry, slow, CancelToken())
        except BaseException as exc:  # noqa: BLE001
            errors.append(exc)

    thread = threading.Thread(target=run)
    thread.start()
    assert gate.wait(10)
    with pytest.raises(InstallError, match="already installing"):
        env.installer.install_model(entry, lambda _: None, CancelToken())
    go.set()
    thread.join(10)
    assert errors == []
    assert (env.models / "htdemucs" / "r1" / "a.th").read_bytes() == MODEL_A
    assert env.installer.installed_models() == (entry,)


def test_server_ignoring_range_restarts_cleanly(env: _Env, site: _Site) -> None:
    build = _build(site)
    site.cut_first_response_at = 100_000
    with pytest.raises(InstallError):
        _install(env, build)
    site.ignore_range = True
    _install(env, build)
    assert site.seen[-1].range == "bytes=100000-"
    assert helper_path(env.sep, "1.0.0").read_bytes() == HELPER_BODY


def test_stale_partial_of_a_different_build_is_not_reused(env: _Env, site: _Site) -> None:
    old = _build(site, "1.0.0", _body("1.0.0"))
    site.cut_first_response_at = 100_000
    with pytest.raises(InstallError):
        _install(env, old)
    other = b"#!/bin/sh\necho 1.0.0\n" + b"y" * 300_000
    _install(env, _build(site, "1.0.0", other))
    assert site.seen[-1].range is None
    assert helper_path(env.sep, "1.0.0").read_bytes() == other


def test_redirect_to_an_insecure_host_is_refused(env: _Env, site: _Site) -> None:
    build = _build(site)
    site.redirects.append(_Route("/jump", b"http://example.invalid/helper"))
    jumped = HelperBuild(
        "1.0.0", 1, current_platform(), site.base + "/jump", build.sha256, build.size
    )
    with pytest.raises(InstallError, match="redirect"):
        _install(env, jumped)
    assert env.installer.installed() == ()
    site.redirects.append(_Route("/manifest.json", b"http://example.invalid/m"))
    status = env.installer.check(site.base + "/manifest.json")
    assert not status.reachable and "redirect" in status.message


def test_redirect_to_loopback_is_followed(env: _Env, site: _Site) -> None:
    build = _build(site)
    site.redirects.append(_Route("/jump", build.url.encode()))
    jumped = HelperBuild(
        "1.0.0", 1, current_platform(), site.base + "/jump", build.sha256, build.size
    )
    _install(env, jumped)
    assert helper_path(env.sep, "1.0.0").read_bytes() == HELPER_BODY


def test_helper_reporting_a_different_version_is_not_installed(env: _Env, site: _Site) -> None:
    build = _build(site, "1.0.0")
    wrong = HelperBuild("1.0.1", 1, build.platform, build.url, build.sha256, build.size)
    with pytest.raises(InstallError, match="version"):
        _install(env, wrong)
    assert env.installer.installed() == ()
    assert _tree(env.sep) == []


def test_probe_failures_surface_as_install_errors(tmp_path: Path, site: _Site) -> None:
    def broken(path: Path) -> HelperVersion:
        raise UnicodeDecodeError("utf-8", b"\xff", 0, 1, "bad")

    installer = LocalSeparationInstaller(
        tmp_path / "s", tmp_path / "m", b"", lambda: False, version_probe=broken
    )
    with pytest.raises(InstallError):
        installer.install_helper(_build(site), lambda _: None, CancelToken())
    assert _tree(tmp_path / "s") == []


@pytest.mark.skipif(sys.platform == "win32", reason="uses a shell script")
@pytest.mark.parametrize(
    "script",
    [
        "#!/bin/sh\nprintf '\\377\\376 not json'\n",
        "#!/bin/sh\necho '[1]'\n",
        "#!/bin/sh\n",
        '#!/bin/sh\necho \'{"version": "1", "protocol": true}\'\n',
        "not executable format",
    ],
)
def test_default_probe_wraps_bad_output(tmp_path: Path, script: str) -> None:
    path = tmp_path / "h"
    path.write_text(script)
    path.chmod(0o755)
    with pytest.raises(InstallError):
        probe_helper_version(path)


@pytest.mark.skipif(sys.platform == "win32", reason="uses a shell script")
def test_default_probe_reads_version_json(tmp_path: Path) -> None:
    path = tmp_path / "h"
    path.write_text('#!/bin/sh\necho \'{"version": "1.2.3", "protocol": 1}\'\n')
    path.chmod(0o755)
    assert probe_helper_version(path) == HelperVersion("1.2.3", 1)


def test_check_does_not_offer_an_installed_but_inactive_build(tmp_path: Path, site: _Site) -> None:
    build = _build(site, "1.0.0")
    env = _signed_site(tmp_path, site, [build])
    _install(env, build)
    status = env.installer.check(site.base + "/manifest.json")
    assert status.reachable and status.helper is None
    assert "not active" in status.message


def test_activate_refuses_a_helper_with_the_wrong_recorded_protocol(env: _Env, site: _Site) -> None:
    _install(env, _build(site))
    meta = env.sep / "1.0.0" / "helper.json"
    meta.write_text(json.dumps({"version": "1.0.0", "protocol": 99}))
    with pytest.raises(InstallError, match="protocol"):
        env.installer.activate("1.0.0")
    assert not (env.sep / "active").exists()


def test_active_file_leaves_no_temp_and_orphaned_swap_is_recovered(env: _Env, site: _Site) -> None:
    _install(env, _build(site, "1.0.0"))
    env.installer.activate("1.0.0")
    assert [p.name for p in env.sep.iterdir() if p.name.endswith(".tmp")] == []
    # Simulate a crash between the two replaces of a swap: the old install sits aside.
    partial = env.sep / "partial downloads"
    partial.mkdir(exist_ok=True)
    (env.sep / "1.0.0").rename(partial / "old-abc123")
    again = LocalSeparationInstaller(env.sep, env.models, b"", lambda: False)
    assert [h.version for h in again.installed()] == ["1.0.0"]
    assert not (partial / "old-abc123").exists()
    # An orphan whose target exists again is just removed.
    shutil.copytree(env.sep / "1.0.0", partial / "old-def456")
    LocalSeparationInstaller(env.sep, env.models, b"", lambda: False)
    assert not (partial / "old-def456").exists()
    assert [h.version for h in again.installed()] == ["1.0.0"]


def _run_threads(jobs: list[Callable[[], None]]) -> list[BaseException]:
    errors: list[BaseException] = []

    def wrap(job: Callable[[], None]) -> Callable[[], None]:
        def run() -> None:
            try:
                job()
            except BaseException as exc:  # noqa: BLE001
                errors.append(exc)

        return run

    threads = [threading.Thread(target=wrap(job)) for job in jobs]
    for t in threads:
        t.start()
    for t in threads:
        t.join(60)
    return errors


def test_many_concurrent_installs_of_different_models_do_not_disturb_each_other(
    env: _Env, site: _Site
) -> None:
    entries = [
        ModelEntry(
            f"m{n}",
            "r1",
            (
                ModelFile(
                    "a.th",
                    site.add(f"/m{n}/a.th", MODEL_A + bytes([n])),
                    _sha(MODEL_A + bytes([n])),
                    len(MODEL_A) + 1,
                ),
            ),
            "MIT",
            "n",
        )
        for n in range(24)
    ]

    def job(e: ModelEntry) -> Callable[[], None]:
        return lambda: env.installer.install_model(e, lambda _: None, CancelToken())

    jobs = [job(e) for e in entries]
    assert _run_threads(jobs) == []
    assert {m.id for m in env.installer.installed_models()} == {e.id for e in entries}
    for n in range(24):
        assert (env.models / f"m{n}" / "r1" / "a.th").read_bytes() == MODEL_A + bytes([n])
    assert not list(env.models.rglob("*.part"))


def test_many_concurrent_installs_of_different_helper_versions(env: _Env, site: _Site) -> None:
    builds = [_build(site, f"1.{n}.0") for n in range(16)]

    def job(b: HelperBuild) -> Callable[[], None]:
        return lambda: _install(env, b)

    jobs = [job(b) for b in builds]
    assert _run_threads(jobs) == []
    assert {h.version for h in env.installer.installed()} == {b.version for b in builds}
    for b in builds:
        assert helper_path(env.sep, b.version).read_bytes() == _body(b.version)


def test_cancel_and_transport_errors_survive_cleanup_hitting_missing_paths(
    env: _Env, site: _Site, monkeypatch: pytest.MonkeyPatch
) -> None:
    def vanished(self: Path, *args: object, **kwargs: object) -> object:
        raise FileNotFoundError(str(self))

    token = CancelToken()

    def cancel_and_break(fraction: float) -> None:
        token.cancel()
        monkeypatch.setattr(Path, "rmdir", vanished)
        monkeypatch.setattr(Path, "rglob", vanished)

    with pytest.raises(InstallError, match="cancel"):
        env.installer.install_helper(_build(site), cancel_and_break, token)
    monkeypatch.undo()
    site.cut_first_response_at = 100_000
    monkeypatch.setattr(Path, "rmdir", vanished)
    monkeypatch.setattr(Path, "rglob", vanished)
    with pytest.raises(InstallError, match="interrupted"):
        _install(env, _build(site, "1.1.0"))
    monkeypatch.undo()
    assert env.installer.installed() == ()


def test_cleanup_after_a_successful_swap_cannot_fail_the_install(
    env: _Env, site: _Site, monkeypatch: pytest.MonkeyPatch
) -> None:
    def vanished(self: Path, *args: object, **kwargs: object) -> object:
        raise FileNotFoundError(str(self))

    build = _build(site)
    monkeypatch.setattr(Path, "rmdir", vanished)
    monkeypatch.setattr(Path, "rglob", vanished)
    _install(env, build)
    monkeypatch.undo()
    assert helper_path(env.sep, "1.0.0").read_bytes() == HELPER_BODY


@pytest.mark.skipif(sys.platform == "win32" or os.geteuid() == 0, reason="needs POSIX permissions")
def test_unwritable_install_root_is_an_install_error(tmp_path: Path, site: _Site) -> None:
    locked = tmp_path / "locked"
    locked.mkdir()
    locked.chmod(0o500)
    try:
        installer = LocalSeparationInstaller(
            locked / "sep", locked / "models", b"", lambda: False, version_probe=_never_probe
        )
        with pytest.raises(InstallError):
            installer.install_helper(_build(site), lambda _: None, CancelToken())
        with pytest.raises(InstallError):
            installer.install_model(_entry(site), lambda _: None, CancelToken())
    finally:
        locked.chmod(0o700)


def _never_probe(path: Path) -> HelperVersion:
    raise AssertionError("not reached")


def test_other_builds_stale_parts_are_removed(env: _Env, site: _Site) -> None:
    site.cut_first_response_at = 100_000
    with pytest.raises(InstallError):
        _install(env, _build(site, "1.0.0"))
    assert len(list(env.sep.rglob("*.part"))) == 1
    other = b"#!/bin/sh\necho 1.0.0\n" + b"y" * 300_000
    _install(env, _build(site, "1.0.0", other))
    assert list(env.sep.rglob("*.part")) == []


def test_recovery_removes_orphan_stages_and_active_temps_only_when_idle(
    env: _Env, site: _Site
) -> None:
    _install(env, _build(site, "1.0.0"))
    partial = env.sep / "partial downloads"
    partial.mkdir(exist_ok=True)
    (partial / "new-deadbeef").mkdir()
    (partial / "new-deadbeef" / "x").write_bytes(b"x")
    (env.sep / "active.cafe.tmp").write_text("1.0.0")

    thread, errors = _hold_first_install(env, lambda: _install(env, _build(site, "1.1.0")))
    LocalSeparationInstaller(env.sep, env.models, b"", lambda: False)
    assert (partial / "new-deadbeef").exists()  # an install is running: touch nothing
    env.release.set()
    thread.join(10)
    assert errors == []

    LocalSeparationInstaller(env.sep, env.models, b"", lambda: False)
    assert not (partial / "new-deadbeef").exists()
    assert not (env.sep / "active.cafe.tmp").exists()
    assert {h.version for h in env.installer.installed()} == {"1.0.0", "1.1.0"}


def test_contained_rejects_the_root_itself(tmp_path: Path) -> None:
    with pytest.raises(InstallError):
        LocalSeparationInstaller._contained(tmp_path, tmp_path)
    assert LocalSeparationInstaller._contained(tmp_path, tmp_path / "a") == tmp_path / "a"


def test_redirect_from_a_remote_host_to_loopback_http_is_refused() -> None:
    handler = _StrictRedirects()
    headers = http.client.HTTPMessage()

    def follow(origin: str, target: str) -> object:
        request = urllib.request.Request(origin)
        return handler.redirect_request(request, io.BytesIO(), 302, "Found", headers, target)

    with pytest.raises(InstallError, match="redirect"):
        follow("https://example.org/a", "http://127.0.0.1/x")
    assert follow("https://example.org/a", "https://example.net/x") is not None
    assert follow("http://127.0.0.1:9/a", "http://localhost:9/x") is not None
