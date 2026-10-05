"""Serves the built MkDocs site (docs/) from the web UI at /manual."""

from __future__ import annotations

from pathlib import Path

from fastapi import FastAPI
from fastapi.responses import HTMLResponse
from fastapi.staticfiles import StaticFiles

MANUAL_DIR = Path(__file__).parent / "manual"
MANUAL_PATH = "/manual"

_MISSING = (
    "<!doctype html><title>Manual not built</title>"
    "<h1>Manual not built</h1>"
    "<p>This install does not include the documentation site. "
    "Build it with <code>mise run docs-build</code> and restart the UI.</p>"
    '<p><a href="/">Back to projects</a></p>'
)


def mount_manual(app: FastAPI, directory: Path = MANUAL_DIR) -> None:
    """Mount the built docs at /manual, or a short explanation when they were not built."""
    if (directory / "index.html").is_file():
        app.mount(MANUAL_PATH, StaticFiles(directory=directory, html=True), name="manual")
        return

    @app.get(MANUAL_PATH, response_class=HTMLResponse, include_in_schema=False)
    @app.get(MANUAL_PATH + "/{rest:path}", response_class=HTMLResponse, include_in_schema=False)
    def manual_missing(rest: str = "") -> HTMLResponse:
        return HTMLResponse(_MISSING, status_code=404)
