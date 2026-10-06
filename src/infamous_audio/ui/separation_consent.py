"""In-memory state behind the consent, install and update-banner routes."""

from __future__ import annotations

import secrets
import threading
import time
from collections.abc import Callable
from dataclasses import dataclass

from infamous_audio.application.ports import UpdateStatus
from infamous_audio.domain.separation_manifest import HelperBuild, ModelEntry
from infamous_audio.ui.config import SeparationPaths

CONSENT_LIMIT = 32
CONSENT_TTL_SECONDS = 900.0
INSTALL_JOB_LIMIT = 20
CHECK_TTL_SECONDS = 3600.0
FAILED_CHECK_TTL_SECONDS = 300.0


@dataclass(frozen=True)
class InstallPlan:
    """What one consent click installs. Built server-side from the signed manifest only."""

    helper: HelperBuild | None
    activate: str | None
    model: ModelEntry | None

    @property
    def download_bytes(self) -> int:
        helper = self.helper.size if self.helper else 0
        model = sum(f.size for f in self.model.files) if self.model else 0
        return helper + model

    @property
    def is_empty(self) -> bool:
        return self.helper is None and self.activate is None and self.model is None


@dataclass(frozen=True)
class ConsentGrant:
    token: str
    plan: InstallPlan
    paths: SeparationPaths
    issued_at: float = 0.0


class ConsentRegistry:
    """Single-use consent tokens that expire and are bounded (oldest dropped first)."""

    def __init__(
        self,
        limit: int = CONSENT_LIMIT,
        clock: Callable[[], float] = time.monotonic,
        ttl: float = CONSENT_TTL_SECONDS,
    ) -> None:
        self._limit = limit
        self._clock = clock
        self._ttl = ttl
        self._lock = threading.Lock()
        self._grants: list[ConsentGrant] = []

    def issue(self, plan: InstallPlan, paths: SeparationPaths) -> str:
        grant = ConsentGrant(secrets.token_urlsafe(32), plan, paths, self._clock())
        with self._lock:
            self._grants.append(grant)
            del self._grants[: -self._limit]
        return grant.token

    def consume(self, token: str) -> ConsentGrant | None:
        """The grant for `token`, removed so it cannot be used again; None if unknown or used."""
        with self._lock:
            for grant in self._grants:
                if secrets.compare_digest(grant.token.encode(), token.encode()):
                    self._grants.remove(grant)
                    return grant if self._clock() - grant.issued_at <= self._ttl else None
        return None


class InstallJobIds:
    """Which job ids are install jobs, so the install card never shows other jobs."""

    def __init__(self, limit: int = INSTALL_JOB_LIMIT) -> None:
        self._limit = limit
        self._lock = threading.Lock()
        self._ids: list[str] = []

    def add(self, job_id: str) -> None:
        with self._lock:
            self._ids.append(job_id)
            del self._ids[: -self._limit]

    def __contains__(self, job_id: object) -> bool:
        with self._lock:
            return job_id in self._ids


@dataclass(frozen=True)
class _Cached:
    manifest_url: str
    install_root: str
    status: UpdateStatus
    stored_at: float


class UpdateCache:
    """The last manifest check, kept for an hour so page loads do not hit the network."""

    def __init__(self, clock: Callable[[], float] = time.monotonic) -> None:
        self._clock = clock
        self._lock = threading.Lock()
        self._entry: _Cached | None = None

    def get(self, manifest_url: str, paths: SeparationPaths) -> UpdateStatus | None:
        with self._lock:
            entry = self._entry
            if entry is None:
                return None
            ttl = CHECK_TTL_SECONDS if entry.status.reachable else FAILED_CHECK_TTL_SECONDS
            fresh = self._clock() - entry.stored_at < ttl
            same = entry.manifest_url == manifest_url and entry.install_root == str(
                paths.separation_dir
            )
            return entry.status if fresh and same else None

    def put(self, manifest_url: str, paths: SeparationPaths, status: UpdateStatus) -> None:
        with self._lock:
            self._entry = _Cached(manifest_url, str(paths.separation_dir), status, self._clock())

    def clear(self) -> None:
        with self._lock:
            self._entry = None
