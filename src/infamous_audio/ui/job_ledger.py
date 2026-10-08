"""Remembers which project and source each background job belongs to."""

from __future__ import annotations

import threading
from dataclasses import dataclass

LEDGER_LIMIT = 200


@dataclass(frozen=True)
class JobOrigin:
    job_id: str
    project: str
    source: str
    label: str


class JobLedger:
    """Thread-safe, bounded record of job origins (oldest dropped first)."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._origins: list[JobOrigin] = []

    def add(self, origin: JobOrigin) -> None:
        with self._lock:
            self._origins.append(origin)
            del self._origins[:-LEDGER_LIMIT]

    def find(self, project: str, job_id: str) -> JobOrigin | None:
        """The origin of `job_id`, only if it belongs to `project`."""
        with self._lock:
            for origin in self._origins:
                if origin.job_id == job_id and origin.project == project:
                    return origin
        return None
