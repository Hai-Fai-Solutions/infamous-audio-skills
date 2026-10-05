"""Request-scoped workspaces commit only after a successful response and always close."""

from __future__ import annotations

import asyncio
import threading
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field
from pathlib import Path

import httpx2
import pytest
from fastapi import FastAPI, HTTPException
from fastapi.responses import PlainTextResponse
from fastapi.testclient import TestClient

from infamous_audio.application.ports import Workspace
from infamous_audio.domain.projects import OrgId, ProjectId, ProjectInfo, ProjectRef
from infamous_audio.ui.projects import ProjectStore
from infamous_audio.ui.workspace_scope import (
    WorkspaceScope,
    WorkspaceScopeMiddleware,
    current_scope,
)


@dataclass
class RecordingWorkspace:
    ref: ProjectRef
    path: Path
    events: list[str]
    fail_commit: bool = False

    def commit(self) -> None:
        self.events.append(f"commit:{self.ref.project_id}")
        if self.fail_commit:
            raise RuntimeError("upload failed")


@dataclass
class RecordingStorage:
    root: Path
    fail_commit: bool = False
    events: list[str] = field(default_factory=list)

    @contextmanager
    def open_workspace(self, ref: ProjectRef) -> Iterator[Workspace]:
        self.events.append(f"open:{ref.project_id}")
        try:
            yield RecordingWorkspace(ref, self.root, self.events, self.fail_commit)
        finally:
            self.events.append(f"close:{ref.project_id}")


def build_app(storage: RecordingStorage, barrier: threading.Barrier | None = None) -> FastAPI:
    app = FastAPI()
    app.add_middleware(WorkspaceScopeMiddleware)
    store = ProjectStore(storage)  # type: ignore[arg-type]

    @app.get("/ok/{name}")
    def ok(name: str) -> PlainTextResponse:
        store.get(name)
        if barrier is not None:
            barrier.wait(timeout=5)
        return PlainTextResponse(name)

    @app.get("/missing/{name}")
    def missing(name: str) -> None:
        store.get(name)
        raise HTTPException(status_code=404)

    @app.get("/boom/{name}")
    def boom(name: str) -> None:
        store.get(name)
        raise RuntimeError("boom")

    return app


def test_commit_called_after_2xx(tmp_path: Path) -> None:
    storage = RecordingStorage(tmp_path)
    response = TestClient(build_app(storage)).get("/ok/a")
    assert response.status_code == 200
    assert storage.events == ["open:a", "commit:a", "close:a"]


def test_no_commit_after_404(tmp_path: Path) -> None:
    storage = RecordingStorage(tmp_path)
    response = TestClient(build_app(storage)).get("/missing/a")
    assert response.status_code == 404
    assert storage.events == ["open:a", "close:a"]


def test_no_commit_after_unhandled_exception(tmp_path: Path) -> None:
    storage = RecordingStorage(tmp_path)
    with pytest.raises(RuntimeError, match="boom"):
        TestClient(build_app(storage)).get("/boom/a")
    assert storage.events == ["open:a", "close:a"]


def test_commit_failure_returns_500(tmp_path: Path, caplog: pytest.LogCaptureFixture) -> None:
    storage = RecordingStorage(tmp_path, fail_commit=True)
    response = TestClient(build_app(storage)).get("/ok/a")
    assert response.status_code == 500
    assert any(r.getMessage() == "workspace commit failed" and r.exc_info for r in caplog.records)
    assert storage.events == ["open:a", "commit:a", "close:a"]


def test_workspace_closed_in_all_cases(tmp_path: Path) -> None:
    for path, fail_commit in (("/ok/a", False), ("/ok/a", True), ("/missing/a", False)):
        storage = RecordingStorage(tmp_path, fail_commit=fail_commit)
        TestClient(build_app(storage)).get(path)
        assert storage.events[-1] == "close:a"
    storage = RecordingStorage(tmp_path)
    with pytest.raises(RuntimeError):
        TestClient(build_app(storage)).get("/boom/a")
    assert storage.events[-1] == "close:a"
    assert current_scope.get() is None


def test_store_without_scope_uses_transient_workspace(tmp_path: Path) -> None:
    storage = RecordingStorage(tmp_path)
    assert ProjectStore(storage).get("a") is not None  # type: ignore[arg-type]
    assert storage.events == ["open:a", "close:a"]


def test_overlapping_requests_commit_only_their_own_workspaces(tmp_path: Path) -> None:
    storage = RecordingStorage(tmp_path)
    app = build_app(storage, barrier=threading.Barrier(2))

    async def run() -> list[httpx2.Response]:
        transport = httpx2.ASGITransport(app=app)
        async with httpx2.AsyncClient(transport=transport, base_url="http://localhost") as client:
            return list(await asyncio.gather(client.get("/ok/a"), client.get("/ok/b")))

    responses = asyncio.run(run())

    assert [r.status_code for r in responses] == [200, 200]
    assert sorted(storage.events) == sorted(
        ["open:a", "open:b", "commit:a", "commit:b", "close:a", "close:b"]
    )
    # Each request closed after its own commit, never committing the other's workspace.
    for name in ("a", "b"):
        assert storage.events.index(f"commit:{name}") < storage.events.index(f"close:{name}")
        assert storage.events.index(f"open:{name}") < storage.events.index(f"commit:{name}")
    # Both were open at the same time: both opens precede both closes.
    assert max(storage.events.index("open:a"), storage.events.index("open:b")) < min(
        storage.events.index("close:a"), storage.events.index("close:b")
    )


def test_list_all_stays_out_of_the_request_scope_while_get_enters_it(tmp_path: Path) -> None:
    @dataclass
    class ListingStorage(RecordingStorage):
        def list_projects(self, org: OrgId) -> list[ProjectInfo]:
            return [ProjectInfo(ref=ProjectRef(org, ProjectId("a")), name="a")]

    storage = ListingStorage(tmp_path)
    store = ProjectStore(storage)  # type: ignore[arg-type]
    scope = WorkspaceScope()
    token = current_scope.set(scope)
    try:
        assert len(store.list_all()) == 1
        assert storage.events == ["open:a", "close:a"]
        assert store.get("a") is not None
        assert storage.events == ["open:a", "close:a", "open:a"]
    finally:
        current_scope.reset(token)
        scope.close()
    assert storage.events[-1] == "close:a"
