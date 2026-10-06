"""Fixtures for the stem-separation e2e tests (POSIX only: the helper is a shebang script).

A second app + uvicorn server runs on its own port, so the existing e2e suite is untouched.
The installer trusts a throw-away Ed25519 test key (never the real public key), the manifest
URL points at a local http.server, and the helper is ``tests/fake_helper.py``.
"""

from __future__ import annotations

import hashlib
import json
import shutil
import socket
import sys
import threading
import time
from collections.abc import Iterator
from dataclasses import dataclass, field, replace
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import numpy as np
import pytest
import soundfile as sf
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from fastapi import FastAPI

from infamous_audio.adapters.separation.installer import LocalSeparationInstaller
from infamous_audio.application.ports import SeparationInstaller
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.projects import LOCAL_USER
from infamous_audio.domain.separation import HelperVersion
from infamous_audio.domain.separation_manifest import (
    HelperBuild,
    ModelEntry,
    ModelFile,
    current_platform,
)
from infamous_audio.ui.config import SeparationPaths, ServerConfig, effective_separation
from infamous_audio.ui.container import UiContainer, separation_paths

SEPARATION_PORT = 18_766
STEM_NAME = "mix.wav"
PROJECT = "sepdemo"
LICENSE = "unspecified (code: MIT)"
_FAKE_HELPER = Path(__file__).parents[1].joinpath("fake_helper.py")
_YAML = b"models: [htdemucs]\n"
_WEIGHTS = b"safetensors-weights" * 400


def _sha(body: bytes) -> str:
    return hashlib.sha256(body).hexdigest()


def helper_body(version: str) -> bytes:
    """The fake helper as an executable shebang script; the last line carries its version."""
    return f"#!{sys.executable}\n{_FAKE_HELPER.read_text()}\n# version {version}\n".encode()


def _probe(path: Path) -> HelperVersion:
    last = path.read_text().rstrip().splitlines()[-1]
    return HelperVersion(last.removeprefix("# version "), 1)


@dataclass
class _Route:
    path: str
    body: bytes


@dataclass
class LocalSite:
    """A loopback http server; ``requests`` records every path it was asked for."""

    base: str = ""
    routes: list[_Route] = field(default_factory=list)
    requests: list[str] = field(default_factory=list)
    lock: threading.Lock = field(default_factory=threading.Lock)

    def add(self, path: str, body: bytes) -> str:
        with self.lock:
            self.routes = [r for r in self.routes if r.path != path]
            self.routes.append(_Route(path, body))
        return self.base + path

    def find(self, path: str) -> bytes | None:
        with self.lock:
            return next((r.body for r in self.routes if r.path == path), None)

    def reset(self) -> None:
        with self.lock:
            self.routes = []
            self.requests = []

    def count(self) -> int:
        with self.lock:
            return len(self.requests)


def _handler(site: LocalSite) -> type[BaseHTTPRequestHandler]:
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: object) -> None:
            pass

        def do_GET(self) -> None:
            with site.lock:
                site.requests.append(self.path)
            body = site.find(self.path)
            if body is None:
                self.send_response(404)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    return Handler


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port: int = probe.getsockname()[1]
        return port


@dataclass
class SeparationEnv:
    """Everything a separation e2e test needs, reset before each test."""

    base_url: str
    container: UiContainer
    data_dir: Path
    site: LocalSite
    signer: Ed25519PrivateKey
    gate: Path
    patcher: pytest.MonkeyPatch
    helpers: list[HelperBuild] = field(default_factory=list)

    @property
    def projects_root(self) -> Path:
        return self.data_dir / "projects"

    @property
    def project(self) -> Path:
        return self.projects_root / PROJECT

    @property
    def separation_dir(self) -> Path:
        return self.data_dir / "separation"

    @property
    def models_dir(self) -> Path:
        return self.data_dir / "models"

    def installer(self) -> SeparationInstaller:
        return self.container.installer_factory(None)

    def make_project(self) -> Path:
        """A project holding one tiny real WAV stem."""
        stems = self.project / "stems"
        stems.mkdir(parents=True, exist_ok=True)
        samples = (0.1 * np.sin(2 * np.pi * 220 * np.arange(4410) / 22_050)).astype(np.float32)
        sf.write(stems / STEM_NAME, samples, 22_050)
        return self.project

    def files_under(self, root: Path) -> list[str]:
        if not root.exists():
            return []
        return sorted(str(p.relative_to(root)) for p in root.rglob("*") if p.is_file())

    def publish(self, *versions: str) -> list[HelperBuild]:
        """Serve these helper builds and a signed manifest listing exactly them."""
        builds: list[HelperBuild] = []
        for version in versions:
            body = helper_body(version)
            url = self.site.add(f"/helper-{version}", body)
            builds.append(HelperBuild(version, 1, current_platform(), url, _sha(body), len(body)))
        yaml_url = self.site.add("/m/htdemucs.yaml", _YAML)
        weights_url = self.site.add("/m/htdemucs.safetensors", _WEIGHTS)
        document = {
            "helpers": [
                {
                    "version": b.version,
                    "protocol": b.protocol,
                    "platform": b.platform,
                    "url": b.url,
                    "sha256": b.sha256,
                    "size": b.size,
                }
                for b in builds
            ],
            "models": [
                {
                    "id": "htdemucs",
                    "revision": "r1",
                    "files": [
                        {
                            "name": "htdemucs.yaml",
                            "url": yaml_url,
                            "sha256": _sha(_YAML),
                            "size": len(_YAML),
                        },
                        {
                            "name": "htdemucs.safetensors",
                            "url": weights_url,
                            "sha256": _sha(_WEIGHTS),
                            "size": len(_WEIGHTS),
                        },
                    ],
                    "license": LICENSE,
                    "note": "default model",
                }
            ],
        }
        raw = json.dumps(document).encode()
        self.site.add("/separation-manifest.json", raw)
        self.site.add("/separation-manifest.json.sig", self.signer.sign(raw))
        self.helpers = builds
        return builds

    def install_now(self, *versions: str, activate: str | None = None, model: bool = False) -> None:
        """Install already-published helpers (and the model) through the real installer."""
        installer = self.installer()
        for version in versions:
            build = next(h for h in self.helpers if h.version == version)
            installer.install_helper(build, lambda _: None, CancelToken())
        if activate:
            installer.activate(activate)
        if model:
            entry = ModelEntry(
                "htdemucs",
                "r1",
                (
                    ModelFile(
                        "htdemucs.yaml",
                        self.site.base + "/m/htdemucs.yaml",
                        _sha(_YAML),
                        len(_YAML),
                    ),
                    ModelFile(
                        "htdemucs.safetensors",
                        self.site.base + "/m/htdemucs.safetensors",
                        _sha(_WEIGHTS),
                        len(_WEIGHTS),
                    ),
                ),
                LICENSE,
                "default model",
            )
            installer.install_model(entry, lambda _: None, CancelToken())

    def hold_helper(self) -> None:
        """Make the next fake-helper run wait (after 50% progress) until release_gate()."""
        self.gate.unlink(missing_ok=True)
        self.patcher.setenv("FAKE_HELPER_GATE", str(self.gate))

    def release_gate(self) -> None:
        """Let a held fake-helper run finish."""
        self.gate.write_text("go")

    def wait_idle(self, timeout: float = 20.0) -> None:
        deadline = time.monotonic() + timeout
        while self.container.jobs.any_active("sep:") or self.container.jobs.any_active("install"):
            if time.monotonic() > deadline:
                raise RuntimeError("a separation or install job is still running")
            time.sleep(0.05)


@dataclass
class _Server:
    app: FastAPI
    container: UiContainer
    site: LocalSite
    signer: Ed25519PrivateKey
    data_dir: Path


@pytest.fixture(scope="session")
def separation_server(tmp_path_factory: pytest.TempPathFactory) -> Iterator[_Server]:
    """App + uvicorn on SEPARATION_PORT, trusting a test key and a local manifest server."""
    import uvicorn

    from infamous_audio.ui.app import create_app
    from infamous_audio.ui.container import local_container

    data_dir = tmp_path_factory.mktemp("e2e_separation_data")
    site = LocalSite()
    httpd = ThreadingHTTPServer(("127.0.0.1", _free_port()), _handler(site))
    site.base = f"http://127.0.0.1:{httpd.server_address[1]}"
    threading.Thread(target=httpd.serve_forever, daemon=True).start()

    signer = Ed25519PrivateKey.generate()
    public = signer.public_key().public_bytes(
        serialization.Encoding.Raw, serialization.PublicFormat.Raw
    )
    config = ServerConfig(
        data_dir=data_dir, separation_manifest_url=site.base + "/separation-manifest.json"
    )
    base = local_container(config)

    def make(paths: SeparationPaths | None = None) -> SeparationInstaller:
        paths = paths or separation_paths(config, base.user_settings)

        def offline() -> bool:
            stored = base.user_settings.load(LOCAL_USER).separation
            return effective_separation(config, stored).offline

        return LocalSeparationInstaller(
            paths.separation_dir, paths.models_dir, public, offline, version_probe=_probe
        )

    container = replace(base, installer_factory=make)
    app = create_app(container)
    server = uvicorn.Server(
        uvicorn.Config(app, host="127.0.0.1", port=SEPARATION_PORT, log_level="error")
    )
    thread = threading.Thread(target=server.run, daemon=True)
    thread.start()
    for _ in range(100):
        if server.started:
            break
        time.sleep(0.05)
    else:
        raise RuntimeError("separation e2e server did not start in time")
    try:
        yield _Server(app, container, site, signer, data_dir)
    finally:
        server.should_exit = True
        thread.join(timeout=5)
        httpd.shutdown()


@pytest.fixture()
def sep(
    separation_server: _Server, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> Iterator[SeparationEnv]:
    """A clean separation environment with a project, v1.0.0 published, and a held-open gate."""
    server = separation_server
    env = SeparationEnv(
        f"http://127.0.0.1:{SEPARATION_PORT}",
        server.container,
        server.data_dir,
        server.site,
        server.signer,
        tmp_path / "helper.gate",
        monkeypatch,
    )

    def wipe() -> None:
        env.wait_idle()
        for folder in (env.projects_root, env.separation_dir, env.models_dir):
            shutil.rmtree(folder, ignore_errors=True)
        env.data_dir.joinpath("settings.json").unlink(missing_ok=True)
        server.container.update_cache.clear()
        server.site.reset()

    wipe()
    env.make_project()
    env.publish("1.0.0")
    server.site.requests.clear()
    try:
        yield env
    finally:
        env.release_gate()  # never leave a helper holding the gate
        wipe()
