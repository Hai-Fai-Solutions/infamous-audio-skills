"""Tests for the web UI launcher."""

from __future__ import annotations

import os
import socket
from unittest.mock import patch

import pytest
from fastapi import FastAPI

from infamous_audio.ui import server
from infamous_audio.ui.container import UiContainer


def test_opens_browser_once_port_is_listening() -> None:
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        port = listener.getsockname()[1]
        with patch.object(server.webbrowser, "open") as opened:
            server.open_browser_when_ready("127.0.0.1", port).join(timeout=5)
    opened.assert_called_once_with(f"http://127.0.0.1:{port}")


def test_does_not_open_browser_when_server_never_starts() -> None:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    with patch.object(server.webbrowser, "open") as opened:
        server.open_browser_when_ready("127.0.0.1", port, timeout=0.3).join(timeout=5)
    opened.assert_not_called()


def test_main_starts_server_and_opens_browser() -> None:
    with (
        patch.object(server.uvicorn, "run") as run,
        patch.object(server, "open_browser_when_ready") as opener,
    ):
        server.main(["--port", "9123"])
    opener.assert_called_once_with("127.0.0.1", 9123)
    run.assert_called_once()
    assert run.call_args.kwargs == {"host": "127.0.0.1", "port": 9123}
    app = run.call_args.args[0]
    assert isinstance(app, FastAPI)
    assert isinstance(app.state.container, UiContainer)


def test_main_no_browser_flag_skips_opening() -> None:
    with (
        patch.object(server.uvicorn, "run") as run,
        patch.object(server, "open_browser_when_ready") as opener,
    ):
        server.main(["--no-browser", "--reload"])
    opener.assert_not_called()
    run.assert_called_once_with(
        "infamous_audio.ui.app:create_default_app",
        factory=True,
        host="127.0.0.1",
        port=8000,
        reload=True,
    )


def test_custom_host_is_allowed_without_touching_environ() -> None:
    before = dict(os.environ)
    with (
        patch.object(server.uvicorn, "run") as run,
        patch.object(server, "open_browser_when_ready"),
    ):
        server.main(["--host", "studio.lan"])
    assert dict(os.environ) == before
    assert "studio.lan" in run.call_args.args[0].state.allowed_hosts


_HOSTS_ENV = "INFAMOUS_AUDIO_ALLOWED_HOSTS"


@pytest.mark.parametrize("outer", [None, "already.set"])
def test_reload_hands_allowed_hosts_to_the_child_and_restores_environ(
    monkeypatch: pytest.MonkeyPatch, outer: str | None
) -> None:
    if outer is None:
        monkeypatch.delenv(_HOSTS_ENV, raising=False)
    else:
        monkeypatch.setenv(_HOSTS_ENV, outer)
    seen: list[str] = []

    def fake_run(*args: object, **kwargs: object) -> None:
        seen.append(os.environ[_HOSTS_ENV])

    with patch.object(server.uvicorn, "run", side_effect=fake_run):
        server.main(["--no-browser", "--reload", "--host", "studio.lan"])
    assert len(seen) == 1
    assert "studio.lan" in seen[0].split(",")
    assert os.environ.get(_HOSTS_ENV) == outer


@pytest.mark.parametrize("outer", [None, "already.set"])
def test_reload_restores_environ_when_the_server_raises(
    monkeypatch: pytest.MonkeyPatch, outer: str | None
) -> None:
    if outer is None:
        monkeypatch.delenv(_HOSTS_ENV, raising=False)
    else:
        monkeypatch.setenv(_HOSTS_ENV, outer)

    def boom(*args: object, **kwargs: object) -> None:
        assert _HOSTS_ENV in os.environ
        raise RuntimeError("server died")

    with (
        patch.object(server.uvicorn, "run", side_effect=boom),
        pytest.raises(RuntimeError, match="server died"),
    ):
        server.main(["--no-browser", "--reload", "--host", "studio.lan"])
    assert os.environ.get(_HOSTS_ENV) == outer


def test_cli_ui_command_serves_and_opens_browser() -> None:
    from typer.testing import CliRunner

    from infamous_audio.cli.app import app as cli_app

    with (
        patch.object(server.uvicorn, "run") as run,
        patch.object(server, "open_browser_when_ready") as opener,
    ):
        result = CliRunner().invoke(cli_app, ["ui", "--port", "9124"])
    assert result.exit_code == 0
    opener.assert_called_once_with("127.0.0.1", 9124)
    assert run.call_args.kwargs == {"host": "127.0.0.1", "port": 9124}
