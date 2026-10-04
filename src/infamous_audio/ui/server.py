"""Launcher for the web UI: starts uvicorn and opens the default browser."""

from __future__ import annotations

import argparse
import ipaddress
import os
import socket
import threading
import time
import webbrowser

import uvicorn

_APP = "infamous_audio.ui.app:app"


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


def serve(
    host: str = "127.0.0.1", port: int = 8000, *, reload: bool = False, open_browser: bool = True
) -> None:
    extra = _extra_host(host)
    if extra:
        os.environ[ALLOWED_HOSTS_ENV] = extra
    # Started here, in the parent process, so --reload restarts never reopen the browser.
    if open_browser:
        open_browser_when_ready(host, port)
    if reload:
        uvicorn.run(_APP, host=host, port=port, reload=True)
        return
    # Passing the app object (not an import string) keeps this working in frozen binaries.
    from infamous_audio.ui.app import app

    if extra:
        app.state.allowed_hosts.add(extra)
    uvicorn.run(app, host=host, port=port)


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(prog="infamous-audio-ui", description="Run the web UI.")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8000)
    parser.add_argument("--reload", action="store_true", help="restart on code changes")
    parser.add_argument("--no-browser", action="store_true", help="do not open a browser")
    args = parser.parse_args(argv)
    serve(args.host, args.port, reload=args.reload, open_browser=not args.no_browser)
