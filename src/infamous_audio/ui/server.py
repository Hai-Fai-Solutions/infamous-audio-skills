"""Launcher for the web UI: starts uvicorn and opens the default browser."""

from __future__ import annotations

import argparse
import contextlib
import ipaddress
import os
import socket
import threading
import time
import webbrowser
from collections.abc import Iterator
from dataclasses import replace

import uvicorn

from infamous_audio.ui.app import create_app
from infamous_audio.ui.config import ServerConfig
from infamous_audio.ui.container import local_container

_APP = "infamous_audio.ui.app:create_default_app"


def _wait_until_listening(host: str, port: int, timeout: float = 15.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with socket.create_connection((host, port), timeout=0.25):
                return True
        except OSError:
            time.sleep(0.1)
    return False


def open_browser_when_ready(host: str, port: int, timeout: float = 15.0) -> threading.Thread:
    def _open() -> None:
        if _wait_until_listening(host, port, timeout):
            webbrowser.open(f"http://{host}:{port}")

    thread = threading.Thread(target=_open, daemon=True)
    thread.start()
    return thread


ALLOWED_HOSTS_ENV = "INFAMOUS_AUDIO_ALLOWED_HOSTS"


def _extra_host(host: str) -> str | None:
    """The --host value when it is a hostname the Host guard must accept (not an IP literal)."""
    name = host.strip().strip("[]").lower()
    try:
        ipaddress.ip_address(name)
    except ValueError:
        return name or None
    return None


@contextlib.contextmanager
def _child_environment(name: str, value: str) -> Iterator[None]:
    """Expose ``name`` to child processes spawned inside the block, then restore the parent."""
    previous = os.environ.get(name)
    os.environ[name] = value
    try:
        yield
    finally:
        if previous is None:
            os.environ.pop(name, None)
        else:
            os.environ[name] = previous


def serve(
    host: str = "127.0.0.1", port: int = 8000, *, reload: bool = False, open_browser: bool = True
) -> None:
    extra = _extra_host(host)
    env_config = ServerConfig.from_env()
    allowed = env_config.allowed_hosts | ({extra} if extra else frozenset())
    # Started here, in the parent process, so --reload restarts never reopen the browser.
    if open_browser:
        open_browser_when_ready(host, port)
    if reload:
        # The reload child rebuilds the app from its own environment via the factory.
        with _child_environment(ALLOWED_HOSTS_ENV, ",".join(sorted(allowed))):
            uvicorn.run(_APP, factory=True, host=host, port=port, reload=True)
        return
    # Passing the app object (not an import string) keeps this working in frozen binaries.
    config = replace(env_config, allowed_hosts=frozenset(allowed))
    uvicorn.run(create_app(local_container(config)), host=host, port=port)


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="infamous-audio-ui", description="Run the web UI.")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8000)
    parser.add_argument("--reload", action="store_true", help="restart on code changes")
    parser.add_argument("--no-browser", action="store_true", help="do not open a browser")
    args = parser.parse_args(argv)
    serve(args.host, args.port, reload=args.reload, open_browser=not args.no_browser)
