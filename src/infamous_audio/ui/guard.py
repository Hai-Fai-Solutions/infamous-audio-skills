"""Host and Origin guard: blocks DNS rebinding and cross-site requests to the local server."""

from __future__ import annotations

import ipaddress
from urllib.parse import urlsplit

from starlette.responses import PlainTextResponse
from starlette.types import ASGIApp, Receive, Scope, Send

_LOOPBACK_NAMES = frozenset({"localhost", "127.0.0.1", "::1"})
_UNSAFE_METHODS = frozenset({"POST", "PUT", "PATCH", "DELETE"})


def host_name(host_header: str) -> str:
    """Hostname part of a Host header value, lowercase, without brackets or port."""
    value = host_header.strip().lower()
    if value.startswith("["):
        return value[1:].split("]", 1)[0]
    if value.count(":") == 1:
        return value.split(":", 1)[0]
    return value


def _is_ip_literal(name: str) -> bool:
    try:
        ipaddress.ip_address(name)
    except ValueError:
        return False
    return True


def is_allowed_host(host_header: str, extra_hosts: frozenset[str]) -> bool:
    name = host_name(host_header)
    return name in _LOOPBACK_NAMES or _is_ip_literal(name) or name in extra_hosts


def is_same_origin(origin: str, host_header: str) -> bool:
    if origin == "null":
        return False
    parts = urlsplit(origin)
    return parts.scheme in ("http", "https") and parts.netloc.lower() == host_header.strip().lower()


class HostOriginGuard:
    def __init__(self, app: ASGIApp) -> None:
        self._app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] != "http":
            await self._app(scope, receive, send)
            return
        headers = {k.decode("latin-1").lower(): v.decode("latin-1") for k, v in scope["headers"]}
        host = headers.get("host", "")
        app = scope.get("app")
        extra = frozenset(getattr(getattr(app, "state", None), "allowed_hosts", ()))
        if not is_allowed_host(host, extra):
            await PlainTextResponse("Invalid host header.", status_code=400)(scope, receive, send)
            return
        if scope["method"] in _UNSAFE_METHODS:
            origin = headers.get("origin")
            cross_site = headers.get("sec-fetch-site", "").lower() == "cross-site"
            if cross_site or (origin is not None and not is_same_origin(origin, host)):
                await PlainTextResponse("Cross-site request blocked.", status_code=403)(
                    scope, receive, send
                )
                return
        await self._app(scope, receive, send)
