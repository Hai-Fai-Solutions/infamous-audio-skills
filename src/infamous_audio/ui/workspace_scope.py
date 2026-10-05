"""Request-scoped workspaces, committed only after a successful response."""

from __future__ import annotations

import logging
import threading
from contextlib import AbstractContextManager, ExitStack
from contextvars import ContextVar

from starlette.responses import PlainTextResponse
from starlette.types import ASGIApp, Message, Receive, Scope, Send

from infamous_audio.application.ports import Workspace

logger = logging.getLogger(__name__)

_COMMIT_FAILED_BODY = "Saving changes failed."


class WorkspaceScope:
    """Holds every workspace entered during one request."""

    def __init__(self) -> None:
        self._stack = ExitStack()
        self._workspaces: list[Workspace] = []
        self._lock = threading.Lock()  # sync routes run in worker threads

    def enter(self, cm: AbstractContextManager[Workspace]) -> Workspace:
        with self._lock:
            workspace = self._stack.enter_context(cm)
            self._workspaces.append(workspace)
            return workspace

    def commit_all(self) -> None:
        with self._lock:
            workspaces = list(self._workspaces)
        for workspace in workspaces:
            workspace.commit()

    def close(self) -> None:
        with self._lock:
            self._workspaces.clear()
            self._stack.close()


current_scope: ContextVar[WorkspaceScope | None] = ContextVar("current_scope", default=None)


class WorkspaceScopeMiddleware:
    """Opens a WorkspaceScope per HTTP request and commits it before any success response starts."""

    def __init__(self, app: ASGIApp) -> None:
        self._app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] != "http":
            await self._app(scope, receive, send)
            return
        workspace_scope = WorkspaceScope()
        token = current_scope.set(workspace_scope)
        commit_failed = False

        async def guarded_send(message: Message) -> None:
            nonlocal commit_failed
            if commit_failed:
                return
            if message["type"] == "http.response.start" and message["status"] < 400:
                try:
                    workspace_scope.commit_all()
                except Exception:
                    logger.exception("workspace commit failed")
                    commit_failed = True
                    await PlainTextResponse(_COMMIT_FAILED_BODY, status_code=500)(
                        scope, receive, send
                    )
                    return
            await send(message)

        try:
            await self._app(scope, receive, guarded_send)
        finally:
            current_scope.reset(token)
            workspace_scope.close()
