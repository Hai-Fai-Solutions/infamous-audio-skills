"""Consent, install flow, update banner and version management (Task 10)."""

from __future__ import annotations

import json
import re
import socket
import sys
import threading
import time
from collections.abc import Callable
from dataclasses import dataclass, field, replace
from pathlib import Path

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from fastapi.testclient import TestClient
from httpx2 import Response

from infamous_audio.adapters.separation.installer import LocalSeparationInstaller
from infamous_audio.adapters.separation.layout import (
    ACTIVE_FILE,
    helper_path,
    installed_model_ids,
)
from infamous_audio.application.ports import SeparationInstaller
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.projects import LOCAL_USER
from infamous_audio.domain.separation import HelperVersion
from infamous_audio.domain.separation_manifest import (
    HelperBuild,
    ModelEntry,
    current_platform,
)
from infamous_audio.ui.app import create_app
from infamous_audio.ui.config import SeparationPaths, ServerConfig, effective_separation
from infamous_audio.ui.container import UiContainer, local_container, separation_paths
from infamous_audio.ui.projects import ProjectStore
from infamous_audio.ui.separation_consent import ConsentRegistry, UpdateCache
from test_separation_installer import _sha, _Site, site  # noqa: F401  (site is a fixture)

pytestmark = pytest.mark.skipif(
    sys.platform == "win32", reason="the fake helper is a shebang script (macOS/Linux only)"
)

SLOT = "separation-consent-slot"
TOKEN = re.compile(r'name="token" value="([^"]+)"')
JOB = re.compile(r"/separation/install/([0-9a-f]{32})")
LICENSE = "unspecified (code: MIT)"
MODEL_A = b"weights-a" * 500
MODEL_B = b'{"config": true}'
FAKE = Path(__file__).with_name("fake_helper.py").read_text()


def _helper_body(version: str) -> bytes:
    return f"#!{sys.executable}\n{FAKE}\n# version {version}\n".encode()


def _probe(path: Path) -> HelperVersion:
    last = path.read_text().rstrip().splitlines()[-1]
    return HelperVersion(last.removeprefix("# version "), 1)


class _Gated(LocalSeparationInstaller):
    """A real installer whose helper download waits for a gate (or a cancel)."""

    gate: threading.Event
    entered: threading.Event
    model_gate: threading.Event
    model_entered: threading.Event
    after_helper: list[Callable[[CancelToken], None]]

    def install_helper(
        self, build: HelperBuild, on_progress: Callable[[float], None], cancel: CancelToken
    ) -> None:
        self.entered.set()
        while not self.gate.is_set() and not cancel.cancelled:
            time.sleep(0.01)
        super().install_helper(build, on_progress, cancel)
        for hook in self.after_helper:
            hook(cancel)

    def install_model(
        self, entry: ModelEntry, on_progress: Callable[[float], None], cancel: CancelToken
    ) -> None:
        self.model_entered.set()
        while not self.model_gate.is_set() and not cancel.cancelled:
            time.sleep(0.01)
        super().install_model(entry, on_progress, cancel)


@dataclass
class Env:
    client: TestClient
    container: UiContainer
    site: _Site
    config: ServerConfig
    signer: Ed25519PrivateKey
    gate: threading.Event
    entered: threading.Event
    now: list[float]
    model_gate: threading.Event
    model_entered: threading.Event
    after_helper: list[Callable[[CancelToken], None]]
    helpers: list[HelperBuild] = field(default_factory=list)

    @property
    def manifest_url(self) -> str:
        return self.site.base + "/manifest.json"

    def installer(self) -> SeparationInstaller:
        return self.container.installer_factory(None)

    def publish(self, *versions: str, protocol: int = 1) -> None:
        self.helpers = []
        for version in versions:
            body = _helper_body(version)
            url = self.site.add(f"/helper-{version}", body)
            self.helpers.append(
                HelperBuild(version, protocol, current_platform(), url, _sha(body), len(body))
            )
        files = [
            {
                "name": "a.th",
                "url": self.site.add("/m/a.th", MODEL_A),
                "sha256": _sha(MODEL_A),
                "size": len(MODEL_A),
            },
            {
                "name": "b.json",
                "url": self.site.add("/m/b.json", MODEL_B),
                "sha256": _sha(MODEL_B),
                "size": len(MODEL_B),
            },
        ]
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
                for h in self.helpers
            ],
            "models": [
                {
                    "id": "htdemucs",
                    "revision": "r1",
                    "files": files,
                    "license": LICENSE,
                    "note": "default model",
                }
            ],
        }
        raw = json.dumps(document).encode()
        self.site.add("/manifest.json", raw)
        self.site.add("/manifest.json.sig", self.signer.sign(raw))

    def count(self, prefix: str) -> int:
        return sum(1 for seen in self.site.seen if seen.path.startswith(prefix))

    def install_now(self, *versions: str, activate: str | None = None) -> None:
        """Install helpers straight through the installer (not the UI)."""
        installer = self.installer()
        for version in versions:
            build = next(h for h in self.helpers if h.version == version)
            installer.install_helper(build, lambda _: None, CancelToken())
        if activate:
            installer.activate(activate)

    def settings(self, **form: str) -> None:
        response = self.client.post("/settings/separation", data=form)
        assert response.status_code == 200 and "alert-success" in response.text, response.text

    def consent(self) -> Response:
        return self.client.post("/separation/consent")

    def token(self) -> str:
        match = TOKEN.search(self.consent().text)
        assert match
        return match.group(1)

    def install(self, token: str) -> Response:
        return self.client.post("/separation/install", data={"token": token})

    def wait_install(self, response: Response) -> None:
        match = JOB.search(response.text)
        assert match, response.text
        assert self.container.jobs.wait(match.group(1), 20)


@pytest.fixture
def env(tmp_path: Path, site: _Site) -> Env:  # noqa: F811
    key = Ed25519PrivateKey.generate()
    public = key.public_key().public_bytes(
        serialization.Encoding.Raw, serialization.PublicFormat.Raw
    )
    config = ServerConfig(
        data_dir=tmp_path / "data",
        allowed_hosts=frozenset({"testserver"}),
        separation_manifest_url=site.base + "/manifest.json",
    )
    base = local_container(config)
    gate, entered = threading.Event(), threading.Event()
    gate.set()
    model_gate, model_entered = threading.Event(), threading.Event()
    model_gate.set()
    after_helper: list[Callable[[CancelToken], None]] = []
    now = [1000.0]

    def make(paths: SeparationPaths | None = None) -> SeparationInstaller:
        paths = paths or separation_paths(config, base.user_settings)

        def offline() -> bool:
            stored = base.user_settings.load(LOCAL_USER).separation
            return effective_separation(config, stored).offline

        installer = _Gated(
            paths.separation_dir, paths.models_dir, public, offline, version_probe=_probe
        )
        installer.gate, installer.entered = gate, entered
        installer.model_gate, installer.model_entered = model_gate, model_entered
        installer.after_helper = after_helper
        return installer

    container = replace(
        base,
        installer_factory=make,
        update_cache=UpdateCache(clock=lambda: now[0]),
        consents=ConsentRegistry(clock=lambda: now[0]),
    )
    client = TestClient(create_app(container))
    result = Env(
        client,
        container,
        site,
        config,
        key,
        gate,
        entered,
        now,
        model_gate,
        model_entered,
        after_helper,
    )
    result.publish("1.0.0")
    return result


def _project(env: Env) -> None:
    project = ProjectStore(env.container.storage).create("band")
    project.stems_dir.mkdir(parents=True, exist_ok=True)
    (project.stems_dir / "mix.wav").write_bytes(b"RIFF")


# ---- consent -------------------------------------------------------------


def test_consent_lists_size_source_license_and_location(env: Env) -> None:
    response = env.consent()
    assert response.status_code == 200
    html = response.text
    helper = env.helpers[0]
    assert "1.0.0" in html and f"{helper.size:,} bytes" in html
    assert helper.url in html and env.manifest_url in html
    assert "htdemucs" in html and "r1" in html
    assert "a.th" in html and "b.json" in html
    assert f"{len(MODEL_A):,} bytes" in html
    assert "http://127.0.0.1" in html and "/m/a.th" in html
    assert LICENSE in html
    paths = separation_paths(env.config, env.container.user_settings)
    assert str(paths.separation_dir) in html and str(paths.models_dir) in html
    assert "Download" in html and "Cancel" in html
    assert response.headers["HX-Retarget"] == f"#{SLOT}"
    assert response.headers["HX-Reswap"] == "innerHTML show:top"
    assert TOKEN.search(html)
    assert env.count("/helper") == 0  # listing is not a download


def test_install_without_consent_token_is_rejected(env: Env) -> None:
    for form in ({}, {"token": ""}, {"token": "made-up"}):
        response = env.client.post("/separation/install", data=form)
        assert response.status_code == 400, form
    assert env.count("/helper") == 0 and env.count("/m/") == 0
    assert env.installer().installed() == ()
    assert env.installer().installed_models() == ()
    assert not env.container.jobs.active_for("install")


def test_token_is_single_use(env: Env) -> None:
    token = env.token()
    first = env.install(token)
    assert first.status_code == 200
    env.wait_install(first)
    assert env.count("/helper") == 1
    replay = env.install(token)
    assert replay.status_code == 400
    assert env.count("/helper") == 1 and not env.container.jobs.active_for("install")


def test_token_is_bound_to_the_install_folder(env: Env, tmp_path: Path) -> None:
    token = env.token()
    env.settings(install_dir=str(tmp_path / "elsewhere"), manifest_url=env.manifest_url)
    # The manifest URL field is env-locked in this fixture, so only the folder changes.
    assert env.install(token).status_code == 400
    assert env.count("/helper") == 0


def test_first_use_flow_installs_helper_and_model_then_separation_works(env: Env) -> None:
    _project(env)
    started = env.client.post(
        "/projects/band/separate", data={"stem": "mix.wav", "mode": "all", "model": "htdemucs"}
    )
    assert started.status_code == 200
    assert "not installed" in started.text and "Download" in started.text
    assert started.headers["HX-Retarget"] == f"#{SLOT}"
    assert env.installer().installed() == ()  # nothing without a click

    token = TOKEN.search(started.text)
    assert token
    response = env.install(token.group(1))
    assert response.status_code == 200
    env.wait_install(response)
    done = env.client.get(JOB.search(response.text).group(0))  # type: ignore[union-attr]
    assert "separation-install-card" in done.text and "hx-trigger" not in done.text
    active = env.installer().active()
    assert active is not None and active.version == "1.0.0"
    assert [(m.id, m.revision) for m in env.installer().installed_models()] == [("htdemucs", "r1")]

    again = env.client.post(
        "/projects/band/separate", data={"stem": "mix.wav", "mode": "all", "model": "htdemucs"}
    )
    match = re.search(r"/jobs/([0-9a-f]{32})", again.text)
    assert match, again.text
    assert env.container.jobs.wait(match.group(1), 20)
    page = env.client.get("/projects/band/files").text
    assert "mix__htdemucs__drums.wav" in page


def test_start_separation_says_which_of_the_three_applies(env: Env) -> None:
    _project(env)
    form = {"stem": "mix.wav", "mode": "all", "model": "htdemucs"}
    assert "not installed" in env.client.post("/projects/band/separate", data=form).text
    env.publish("1.0.0")
    env.install_now("1.0.0", activate="1.0.0")
    missing = env.client.post("/projects/band/separate", data=form).text
    assert "model" in missing.lower() and "htdemucs" in missing and "Download" in missing


# ---- install job ---------------------------------------------------------


def test_second_install_request_returns_running_card_without_duplicate_id(env: Env) -> None:
    env.gate.clear()
    first_token, second_token = env.token(), env.token()
    first = env.install(first_token)
    assert first.status_code == 200
    assert first.text.count('id="separation-install-card"') == 1
    assert first.headers["HX-Retarget"] == f"#{SLOT}"
    second = env.install(second_token)
    assert second.status_code == 200
    assert second.text.count('id="separation-install-card"') == 1
    assert second.headers["HX-Retarget"] == f"#{SLOT}"
    assert second.headers["HX-Reswap"] == "innerHTML show:top"
    assert "already running" in second.text
    assert JOB.search(first.text).group(1) == JOB.search(second.text).group(1)  # type: ignore[union-attr]
    env.gate.set()
    env.wait_install(first)
    assert env.count("/helper") == 1


def test_cancel_install_leaves_nothing_installed(env: Env) -> None:
    env.gate.clear()
    response = env.install(env.token())
    job_id = JOB.search(response.text).group(1)  # type: ignore[union-attr]
    assert env.entered.wait(10)
    cancelled = env.client.post(f"/separation/install/{job_id}/cancel")
    assert cancelled.status_code == 200
    assert env.container.jobs.wait(job_id, 20)
    final = env.client.get(f"/separation/install/{job_id}")
    assert "Cancelled" in final.text and "hx-trigger" not in final.text
    installer = env.installer()
    assert installer.installed() == () and installer.active() is None
    assert installer.installed_models() == ()
    paths = separation_paths(env.config, env.container.user_settings)
    assert not list(paths.models_dir.glob("*/*"))
    assert env.count("/m/") == 0


def test_install_job_ids_are_only_for_install_jobs(env: Env) -> None:
    other = env.container.jobs.start("sep:band", lambda _p, _c: "secret output.wav")
    env.container.jobs.wait(other, 5)
    page = env.client.get(f"/separation/install/{other}")
    assert "secret output" not in page.text and "hx-trigger" not in page.text
    assert env.client.get("/separation/install/not-hex").status_code in (404, 422)


def test_install_refused_while_a_separation_runs(env: Env) -> None:
    release = threading.Event()
    job = env.container.jobs.start("sep:band", lambda _p, _c: release.wait(10) and "x" or "x")
    try:
        token = env.token()
        response = env.install(token)
        assert response.status_code == 200 and "separation is running" in response.text
        assert env.count("/helper") == 0
    finally:
        release.set()
        env.container.jobs.wait(job, 10)
    # The refusal did not burn the token.
    env.wait_install(env.install(token))
    assert env.installer().active() is not None


# ---- banner / check ------------------------------------------------------


def test_check_shows_banner_when_newer_helper_exists_and_not_when_current(env: Env) -> None:
    env.install_now("1.0.0", activate="1.0.0")
    env.publish("1.0.0", "1.1.0")
    banner = env.client.post("/separation/check")
    assert banner.status_code == 200
    assert "1.1.0" in banner.text and "1.0.0" in banner.text
    assert "/separation/consent" in banner.text and "Update" in banner.text
    env.publish("1.0.0")
    current = env.client.post("/separation/check")
    assert "up to date" in current.text and "Update" not in current.text


def test_check_reports_unreachable_update_server(env: Env) -> None:
    env.site.routes = [r for r in env.site.routes if not r.path.startswith("/manifest")]
    response = env.client.post("/separation/check")
    assert response.status_code == 200
    assert "reach the update server" in response.text


def test_banner_never_shown_when_offline_and_no_network_call_made(
    env: Env, monkeypatch: pytest.MonkeyPatch
) -> None:
    env.install_now("1.0.0", activate="1.0.0")
    env.publish("1.0.0", "1.1.0")
    env.settings(offline="1", auto_check="1")
    before = len(env.site.seen)

    def refuse(*args: object, **kwargs: object) -> list[object]:
        raise AssertionError("network used while offline")

    monkeypatch.setattr(socket, "getaddrinfo", refuse)
    check = env.client.post("/separation/check")
    assert "offline" in check.text.lower() and "Update" not in check.text
    banner = env.client.get("/separation/banner")
    assert banner.status_code == 200 and banner.text.strip() == ""
    consent = env.consent()
    assert "offline" in consent.text.lower() and "Download" not in consent.text
    install = env.client.post("/separation/install", data={"token": "x"})
    assert "offline" in install.text.lower() or install.status_code == 400
    page = env.client.get("/settings/separation")
    assert 'hx-get="/separation/banner"' not in page.text
    assert len(env.site.seen) == before


def test_launch_check_is_cached_for_an_hour_and_off_unless_auto_check(env: Env) -> None:
    env.install_now("1.0.0", activate="1.0.0")
    env.publish("1.0.0", "1.1.0")
    off = env.client.get("/separation/banner")
    assert off.text.strip() == "" and env.count("/manifest.json") == 0
    assert 'hx-get="/separation/banner"' not in env.client.get("/settings/separation").text

    env.settings(auto_check="1")
    page = env.client.get("/settings/separation").text
    assert 'hx-get="/separation/banner"' in page and 'hx-trigger="load"' in page
    first = env.client.get("/separation/banner")
    assert "1.1.0" in first.text and "Update" in first.text
    first_fetches = env.count("/manifest.json")
    assert first_fetches == 2  # manifest + .sig
    env.client.get("/separation/banner")
    env.now[0] += 3599
    env.client.get("/separation/banner")
    assert env.count("/manifest.json") == first_fetches
    env.now[0] += 2
    env.client.get("/separation/banner")
    assert env.count("/manifest.json") == 2 * first_fetches


def test_banner_appears_on_the_files_page_when_auto_check_is_on(env: Env) -> None:
    _project(env)
    env.settings(auto_check="1")
    assert 'hx-get="/separation/banner"' in env.client.get("/projects/band/files").text


# ---- version management --------------------------------------------------


def test_activate_refused_while_job_running(env: Env) -> None:
    env.publish("1.0.0", "1.1.0", "1.2.0")
    env.install_now("1.0.0", "1.1.0", "1.2.0", activate="1.2.0")
    assert [h.version for h in env.installer().prune_candidates()] == ["1.0.0"]
    release = threading.Event()
    job = env.container.jobs.start("sep:band", lambda _p, _c: release.wait(10) and "x" or "x")
    try:
        response = env.client.post("/separation/activate", data={"version": "1.1.0"})
        assert response.status_code == 200 and "running" in response.text
        active = env.installer().active()
        assert active is not None and active.version == "1.2.0"
        pruned = env.client.post("/separation/remove-old")
        assert pruned.status_code == 200 and "running" in pruned.text
        assert len(env.installer().installed()) == 3  # nothing was removed
    finally:
        release.set()
        env.container.jobs.wait(job, 10)
    ok = env.client.post("/separation/activate", data={"version": "1.1.0"})
    assert ok.status_code == 200
    active = env.installer().active()
    assert active is not None and active.version == "1.1.0"


def test_activate_rejects_unsafe_and_unknown_versions(env: Env) -> None:
    env.install_now("1.0.0", activate="1.0.0")
    assert env.client.post("/separation/activate", data={"version": "../x"}).status_code == 422
    unknown = env.client.post("/separation/activate", data={"version": "9.9.9"})
    assert unknown.status_code == 200 and "not installed" in unknown.text


def test_remove_old_keeps_active_and_previous_and_reports_freed_space(env: Env) -> None:
    versions = ("1.0.0", "1.1.0", "1.2.0", "1.3.0")
    env.publish(*versions)
    env.install_now(*versions, activate="1.3.0")
    paths = separation_paths(env.config, env.container.user_settings)
    sizes = {v: helper_path(paths.separation_dir, v).parent.stat() for v in versions}
    assert sizes
    page = env.client.get("/separation/versions").text
    for version in versions:
        assert version in page
    assert "active" in page.lower()
    response = env.client.post("/separation/remove-old")
    assert response.status_code == 200
    assert sorted(h.version for h in env.installer().installed()) == ["1.2.0", "1.3.0"]
    freed = sum(len(_helper_body(v)) for v in ("1.0.0", "1.1.0")) + 2 * len(
        '{"version": "1.0.0", "protocol": 1}'
    )
    match = re.search(r"freed ([\d,]+) bytes", response.text)
    assert match and int(match.group(1).replace(",", "")) >= freed - 10
    assert "1.2.0" in response.text and "1.3.0" in response.text


def test_versions_lists_installed_models(env: Env) -> None:
    env.install_now("1.0.0", activate="1.0.0")
    env.client.post("/separation/check")
    page = env.client.get("/separation/versions").text
    assert "No models installed" in page
    token = env.token()
    env.wait_install(env.install(token))
    assert "htdemucs" in env.client.get("/separation/versions").text


@pytest.mark.parametrize(
    ("protocol", "who"),
    [(99, "app needs updating"), (0, "separator needs updating")],
)
def test_protocol_mismatch_shows_which_side_needs_updating_and_disables_action(
    env: Env, protocol: int, who: str
) -> None:
    paths = separation_paths(env.config, env.container.user_settings)
    folder = paths.separation_dir / "0.5.0"
    folder.mkdir(parents=True)
    helper = helper_path(paths.separation_dir, "0.5.0")
    reply = json.dumps({"version": "0.5.0", "protocol": protocol})
    helper.write_text(f"#!/bin/sh\necho '{reply}'\n")
    helper.chmod(0o755)  # a real, runnable helper that speaks another protocol
    (folder / "helper.json").write_text(json.dumps({"version": "0.5.0", "protocol": protocol}))
    (paths.separation_dir / ACTIVE_FILE).write_text("0.5.0")
    env.publish()  # nothing compatible is published
    html = env.consent().text
    assert who in html.lower()
    assert 'name="token"' not in html and "Download" not in html
    page = env.client.get("/separation/versions").text
    assert "incompatible" in page.lower()
    refused = env.client.post("/separation/activate", data={"version": "0.5.0"})
    assert "protocol" in refused.text
    _project(env)
    again = env.client.post("/projects/band/separate", data={"stem": "mix.wav", "mode": "all"})
    assert who in again.text.lower() and 'name="token"' not in again.text


# ---- carry-over: running separation card is replaced, never duplicated ----


def test_already_running_separation_card_replaces_instead_of_appending(
    env: Env, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    _project(env)
    env.publish("1.0.0")
    env.install_now("1.0.0", activate="1.0.0")
    env.wait_install(env.install(env.token()))  # fetches the model
    gate = tmp_path / "gate"
    monkeypatch.setenv("FAKE_HELPER_GATE", str(gate))
    form = {"stem": "mix.wav", "mode": "all", "model": "htdemucs"}
    first = env.client.post("/projects/band/separate", data=form)
    job_id = re.search(r"/jobs/([0-9a-f]{32})", first.text).group(1)  # type: ignore[union-attr]
    second = env.client.post("/projects/band/separate", data=form)
    assert second.headers["HX-Retarget"] == f"#separation-job-{job_id}"
    assert second.headers["HX-Reswap"] == "outerHTML"
    assert second.text.count(f'id="separation-job-{job_id}"') == 1
    page = env.client.get("/projects/band/files").text
    assert page.count(f'id="separation-job-{job_id}"') == 1  # the retarget exists after a reload
    assert page.index('id="separation-jobs"') < page.index(f'id="separation-job-{job_id}"')
    gate.write_text("go")
    assert env.container.jobs.wait(job_id, 20)


# ---- review fixes ----------------------------------------------------------


def test_cancel_in_model_stage_says_the_helper_was_installed_and_activated(env: Env) -> None:
    env.model_gate.clear()
    response = env.install(env.token())
    job_id = JOB.search(response.text).group(1)  # type: ignore[union-attr]
    assert env.model_entered.wait(10)
    env.client.post(f"/separation/install/{job_id}/cancel")
    assert env.container.jobs.wait(job_id, 20)
    final = env.client.get(f"/separation/install/{job_id}").text
    assert "Nothing was installed" not in final
    assert "1.0.0 was installed and activated" in final and "model was not downloaded" in final
    active = env.installer().active()
    assert active is not None and active.version == "1.0.0"
    assert env.installer().installed_models() == ()


def test_cancel_right_after_the_helper_download_does_not_activate_it(env: Env) -> None:
    env.after_helper.append(lambda cancel: cancel.cancel())
    response = env.install(env.token())
    job_id = JOB.search(response.text).group(1)  # type: ignore[union-attr]
    assert env.container.jobs.wait(job_id, 20)
    final = env.client.get(f"/separation/install/{job_id}").text
    assert "Nothing was installed" not in final
    assert "1.0.0 was installed but not activated" in final
    assert env.installer().active() is None
    assert [h.version for h in env.installer().installed()] == ["1.0.0"]


def test_install_never_activates_while_a_separation_is_running(env: Env) -> None:
    env.gate.clear()
    response = env.install(env.token())
    job_id = JOB.search(response.text).group(1)  # type: ignore[union-attr]
    assert env.entered.wait(10)
    release = threading.Event()
    sep = env.container.jobs.start("sep:band", lambda _p, _c: release.wait(10) and "x" or "x")
    try:
        env.gate.set()
        assert env.container.jobs.wait(job_id, 20)
        final = env.client.get(f"/separation/install/{job_id}").text
        assert "activate it in Settings" in final
        assert env.installer().active() is None
        assert [h.version for h in env.installer().installed()] == ["1.0.0"]
    finally:
        release.set()
        env.container.jobs.wait(sep, 10)


def test_start_separation_is_refused_while_an_install_runs(env: Env) -> None:
    _project(env)
    env.gate.clear()
    job_id = JOB.search(env.install(env.token()).text).group(1)  # type: ignore[union-attr]
    started = env.client.post("/projects/band/separate", data={"stem": "mix.wav", "mode": "all"})
    assert started.status_code == 200
    assert "being installed" in started.text
    assert "/jobs/" not in started.text and 'name="token"' not in started.text
    assert env.container.jobs.active_for("sep:band") is None
    env.gate.set()
    assert env.container.jobs.wait(job_id, 20)


def test_consent_while_an_install_runs_shows_the_install_card(env: Env) -> None:
    env.gate.clear()
    env.install(env.token())
    again = env.consent()
    assert 'id="separation-install-card"' in again.text and 'name="token"' not in again.text
    assert again.headers["HX-Retarget"] == f"#{SLOT}"
    env.gate.set()


def test_consent_token_expires_after_fifteen_minutes(env: Env) -> None:
    token = env.token()
    env.now[0] += 15 * 60 + 1
    assert env.install(token).status_code == 400
    assert env.count("/helper") == 0 and env.installer().installed() == ()
    fresh = env.token()
    env.now[0] += 60
    env.wait_install(env.install(fresh))
    assert env.count("/helper") == 1


def test_model_dropdown_lists_installed_models_and_always_the_default(env: Env) -> None:
    _project(env)
    paths = separation_paths(env.config, env.container.user_settings)
    folder = paths.models_dir / "htdemucs_ft" / "r9"
    folder.mkdir(parents=True)
    (folder / "model.json").write_text("{}")
    page = env.client.get("/projects/band/files").text
    assert 'id="separation-model"' in page and page.count('hx-include="#separation-model"') >= 5
    assert '<option value="htdemucs_ft"' in page
    assert re.search(r'<option value="htdemucs"[^>]*>htdemucs \(not installed', page)


def test_installed_model_ids_agree_with_the_installer(env: Env) -> None:
    env.wait_install(env.install(env.token()))
    paths = separation_paths(env.config, env.container.user_settings)
    expected = tuple(sorted({m.id for m in env.installer().installed_models()}))
    assert installed_model_ids(paths.models_dir) == expected == ("htdemucs",)


# ---- final review fixes ----------------------------------------------------


def test_consent_is_post_only_and_origin_guarded(env: Env) -> None:
    before = len(env.site.seen)
    assert env.client.get("/separation/consent").status_code == 405
    foreign = env.client.post("/separation/consent", headers={"Origin": "http://evil.example"})
    assert foreign.status_code == 403
    cross_site = env.client.post("/separation/consent", headers={"Sec-Fetch-Site": "cross-site"})
    assert cross_site.status_code == 403
    assert len(env.site.seen) == before  # no update check was made on anyone's behalf
    assert env.client.post("/separation/consent").status_code == 200


def test_banner_update_button_posts_to_consent_and_scrolls_the_slot_into_view(env: Env) -> None:
    env.install_now("1.0.0", activate="1.0.0")
    env.publish("1.0.0", "1.1.0")
    banner = env.client.post("/separation/check").text
    assert 'hx-post="/separation/consent"' in banner and "hx-get=" not in banner
    assert 'hx-swap="innerHTML show:top"' in banner


def test_unrunnable_active_helper_is_reported_not_called_installed(env: Env) -> None:
    _project(env)
    env.install_now("1.0.0", activate="1.0.0")
    env.wait_install(env.install(env.token()))  # the model too, so only the helper is wrong
    paths = separation_paths(env.config, env.container.user_settings)
    broken = "#!/bin/sh\necho not-a-version\nexit 7\n"
    helper_path(paths.separation_dir, "1.0.0").write_text(broken)
    response = env.client.post(
        "/projects/band/separate", data={"stem": "mix.wav", "mode": "all", "model": "htdemucs"}
    )
    assert response.status_code == 200
    assert "unreadable version" in response.text
    assert "Reinstall or activate another version in Settings" in response.text
    assert "already installed" not in response.text.lower() and 'name="token"' not in response.text
    assert response.headers["HX-Retarget"] == f"#{SLOT}"
    assert env.container.jobs.active_for("sep:band") is None


def test_missing_active_helper_file_offers_the_install_again(env: Env) -> None:
    _project(env)
    env.install_now("1.0.0", activate="1.0.0")
    paths = separation_paths(env.config, env.container.user_settings)
    helper_path(paths.separation_dir, "1.0.0").unlink()
    response = env.client.post(
        "/projects/band/separate", data={"stem": "mix.wav", "mode": "all", "model": "htdemucs"}
    )
    assert "already installed" not in response.text.lower()
    assert 'name="token"' in response.text


def test_check_says_why_it_is_not_up_to_date(env: Env) -> None:
    env.publish("1.0.0", protocol=2)  # nothing compatible with this app
    none_published = env.client.post("/separation/check").text
    assert "No compatible helper is published" in none_published
    assert "up to date" not in none_published
    env.publish("1.0.0")
    env.install_now("1.0.0")  # installed, never activated
    inactive = env.client.post("/separation/check").text
    assert "1.0.0 is installed but not active" in inactive and "up to date" not in inactive
    env.installer().activate("1.0.0")
    assert "up to date" in env.client.post("/separation/check").text


def test_check_with_an_incompatible_active_helper_does_not_say_up_to_date(env: Env) -> None:
    paths = separation_paths(env.config, env.container.user_settings)
    folder = paths.separation_dir / "0.5.0"
    folder.mkdir(parents=True)
    helper_path(paths.separation_dir, "0.5.0").write_text("#!/bin/sh\n")
    (folder / "helper.json").write_text(json.dumps({"version": "0.5.0", "protocol": 0}))
    (paths.separation_dir / ACTIVE_FILE).write_text("0.5.0")
    env.publish()
    text = env.client.post("/separation/check").text
    assert "separator needs updating" in text and "up to date" not in text


def test_model_failure_after_the_helper_was_installed_says_what_was_installed(env: Env) -> None:
    env.site.unavailable.append("/m/a.th")
    response = env.install(env.token())
    job_id = JOB.search(response.text).group(1)  # type: ignore[union-attr]
    assert env.container.jobs.wait(job_id, 20)
    final = env.client.get(f"/separation/install/{job_id}").text
    assert "Failed:" in final and "503" in final
    assert "Separator 1.0.0 was installed and activated" in final
    assert "the model was not downloaded" in final
    active = env.installer().active()
    assert active is not None and active.version == "1.0.0"
    assert env.installer().installed_models() == ()


def test_cancelled_install_is_a_cancelled_job_with_the_truthful_summary(env: Env) -> None:
    env.model_gate.clear()
    job_id = JOB.search(env.install(env.token()).text).group(1)  # type: ignore[union-attr]
    assert env.model_entered.wait(10)
    env.client.post(f"/separation/install/{job_id}/cancel")
    assert env.container.jobs.wait(job_id, 20)
    status = env.container.jobs.status(job_id)
    assert status is not None and status.state == "cancelled"
    assert status.message == (
        "Cancelled. Separator 1.0.0 was installed and activated; the model was not downloaded."
    )


def test_repeated_refusals_replace_the_notice_instead_of_stacking(env: Env) -> None:
    _project(env)
    env.gate.clear()
    job_id = JOB.search(env.install(env.token()).text).group(1)  # type: ignore[union-attr]
    form = {"stem": "mix.wav", "mode": "all", "model": "htdemucs"}
    for _ in range(3):
        response = env.client.post("/projects/band/separate", data=form)
        assert "being installed" in response.text
        assert response.headers["HX-Retarget"] == f"#{SLOT}"
        assert response.headers["HX-Reswap"] == "innerHTML show:top"
    env.gate.set()
    assert env.container.jobs.wait(job_id, 20)
