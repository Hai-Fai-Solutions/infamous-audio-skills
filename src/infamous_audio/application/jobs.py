"""A small thread-based background job runner."""

from __future__ import annotations

import threading
import time
import uuid
from collections.abc import Callable
from dataclasses import dataclass, field

from infamous_audio.domain.errors import AudioWorkflowError, JobCancelled
from infamous_audio.domain.jobs import CancelToken, JobState, JobStatus

ProgressFn = Callable[[float], None]
JobWork = Callable[[ProgressFn, CancelToken], str]

RETENTION_SECONDS = 3600.0
RETENTION_COUNT = 50


class JobAlreadyRunning(AudioWorkflowError):
    """Raised when a job with the same key is already running."""


@dataclass
class _JobRecord:
    """Mutable internal state of one job; guarded by the runner's lock."""

    id: str
    key: str
    token: CancelToken
    state: JobState = "running"
    progress: float = 0.0
    message: str = ""
    finished_at: float | None = None
    thread_done: threading.Event = field(default_factory=threading.Event)

    def snapshot(self) -> JobStatus:
        return JobStatus(self.id, self.state, self.progress, self.message)


class _JobTable:
    """Typed container for job records, in start order."""

    def __init__(self) -> None:
        self.records: list[_JobRecord] = []

    def find(self, job_id: str) -> _JobRecord | None:
        for record in self.records:
            if record.id == job_id:
                return record
        return None

    def active_for(self, key: str) -> _JobRecord | None:
        for record in self.records:
            if record.key == key and not record.thread_done.is_set():
                return record
        return None


class JobRunner:
    """Runs jobs on daemon threads; one running job per key."""

    def __init__(self, clock: Callable[[], float] = time.monotonic) -> None:
        self._clock = clock
        self._lock = threading.Lock()
        self._table = _JobTable()

    def start(self, key: str, work: JobWork) -> str:
        """Start `work` in the background and return its job id."""
        with self._lock:
            self._prune()
            if self._table.active_for(key) is not None:
                raise JobAlreadyRunning(f"A job for '{key}' is already running")
            record = _JobRecord(id=uuid.uuid4().hex, key=key, token=CancelToken())
            self._table.records.append(record)
        try:
            threading.Thread(target=self._run, args=(record, work), daemon=True).start()
        except BaseException:
            with self._lock:
                self._table.records.remove(record)
            raise
        return record.id

    def status(self, job_id: str) -> JobStatus | None:
        """Return the job's status, or None if unknown or expired."""
        with self._lock:
            self._prune()
            record = self._table.find(job_id)
            return record.snapshot() if record is not None else None

    def cancel(self, job_id: str) -> None:
        """Request cancellation; unknown ids are ignored.

        The job keeps reporting "running" (message "Cancelling…") until its
        thread exits, so status() stays consistent with active_for()/start().
        The job ends as cancelled only if the work raises JobCancelled; a cancel that
        arrives too late to stop it leaves the job done (or failed) as it really ended.
        """
        with self._lock:
            record = self._table.find(job_id)
            if record is None or record.finished_at is not None:
                return
            record.token.cancel()
            record.message = "Cancelling…"

    def active_for(self, key: str) -> str | None:
        """Return the id of the running job for `key`, if any."""
        with self._lock:
            record = self._table.active_for(key)
            return record.id if record is not None else None

    def any_active(self, prefix: str) -> bool:
        """True if any running job's key starts with `prefix`."""
        with self._lock:
            return any(
                r.key.startswith(prefix) and not r.thread_done.is_set() for r in self._table.records
            )

    def wait(self, job_id: str, timeout: float | None = None) -> bool:
        """Block until the job's thread has finished; False on timeout/unknown.

        Primarily for tests; the UI polls status() instead.
        """
        with self._lock:
            record = self._table.find(job_id)
        if record is None:
            return False
        return record.thread_done.wait(timeout)

    def _run(self, record: _JobRecord, work: JobWork) -> None:
        def progress(value: float) -> None:
            with self._lock:
                if record.finished_at is None:
                    record.progress = max(0.0, min(1.0, value))

        message = ""
        error: str | None = "Job did not complete"
        cancelled = False
        try:
            message = work(progress, record.token)
            error = None
        except JobCancelled as exc:
            cancelled = True
            message = str(exc)
        except BaseException as exc:
            error = str(exc) or type(exc).__name__
        finally:
            with self._lock:
                # Only work that stopped because of the cancel is "cancelled"; work that
                # returned (or failed otherwise) reports what really happened.
                if cancelled:
                    record.state = "cancelled"
                    record.message = message or "Cancelled"
                elif error is not None:
                    record.state = "failed"
                    record.message = error
                else:
                    record.state = "done"
                    record.progress = 1.0
                    record.message = message
                record.finished_at = self._clock()
                record.thread_done.set()

    def _prune(self) -> None:
        """Drop finished jobs older than an hour or beyond the last 50. Lock held."""
        now = self._clock()
        kept: list[_JobRecord] = []
        for record in self._table.records:
            finished = record.finished_at
            if finished is not None and now - finished > RETENTION_SECONDS:
                continue
            kept.append(record)
        finished_records = [r for r in kept if r.finished_at is not None]
        finished_records.sort(key=lambda r: r.finished_at or 0.0)
        excess = len(finished_records) - RETENTION_COUNT
        if excess > 0:
            drop = {r.id for r in finished_records[:excess]}
            kept = [r for r in kept if r.id not in drop]
        self._table.records = kept
