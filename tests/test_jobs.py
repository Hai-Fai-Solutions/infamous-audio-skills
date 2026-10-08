"""Tests for the background job runner."""

from __future__ import annotations

import threading
from collections.abc import Callable

import pytest

from infamous_audio.application.jobs import JobAlreadyRunning, JobRunner
from infamous_audio.domain.errors import JobCancelled
from infamous_audio.domain.jobs import CancelToken, JobStatus

TIMEOUT = 5.0


def _wait_done(runner: JobRunner, job_id: str) -> JobStatus:
    done = runner.wait(job_id, TIMEOUT)
    assert done
    status = runner.status(job_id)
    assert status is not None
    return status


def test_job_reports_progress_then_done_with_message() -> None:
    runner = JobRunner()
    reported = threading.Event()
    release = threading.Event()

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        progress(0.5)
        reported.set()
        assert release.wait(TIMEOUT)
        return "all done"

    job_id = runner.start("a", work)
    assert reported.wait(TIMEOUT)
    mid = runner.status(job_id)
    assert mid is not None
    assert mid.state == "running"
    assert mid.progress == 0.5
    release.set()
    final = _wait_done(runner, job_id)
    assert final.state == "done"
    assert final.progress == 1.0
    assert final.message == "all done"


def test_exception_becomes_failed_with_message() -> None:
    runner = JobRunner()

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        raise RuntimeError("boom")

    final = _wait_done(runner, runner.start("a", work))
    assert final.state == "failed"
    assert "boom" in final.message


def test_cancel_reports_cancelling_until_thread_exits_then_cancelled() -> None:
    runner = JobRunner()
    started = threading.Event()
    cancel_called = threading.Event()
    release = threading.Event()
    seen: list[bool] = []

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        started.set()
        assert cancel_called.wait(TIMEOUT)
        seen.append(token.cancelled)
        assert release.wait(TIMEOUT)
        raise JobCancelled("Cancelled. Nothing changed.")

    job_id = runner.start("a", work)
    assert started.wait(TIMEOUT)
    runner.cancel(job_id)
    cancel_called.set()
    mid = runner.status(job_id)
    assert mid is not None
    assert mid.state == "running"
    assert mid.message == "Cancelling\u2026"
    assert runner.active_for("a") == job_id
    with pytest.raises(JobAlreadyRunning):
        runner.start("a", work)
    release.set()
    final = _wait_done(runner, job_id)
    assert seen == [True]
    assert final.state == "cancelled"
    assert final.message == "Cancelled. Nothing changed."
    assert runner.active_for("a") is None


def test_cancel_arriving_after_work_returned_normally_is_done() -> None:
    runner = JobRunner()
    started = threading.Event()
    cancel_called = threading.Event()

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        started.set()
        assert cancel_called.wait(TIMEOUT)
        assert token.cancelled
        return "finished anyway"

    job_id = runner.start("a", work)
    assert started.wait(TIMEOUT)
    runner.cancel(job_id)
    cancel_called.set()
    final = _wait_done(runner, job_id)
    assert final.state == "done"
    assert final.message == "finished anyway"


def test_other_error_after_cancel_is_failed_not_cancelled() -> None:
    runner = JobRunner()

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        token.cancel()
        raise RuntimeError("disk full")

    final = _wait_done(runner, runner.start("a", work))
    assert final.state == "failed"
    assert "disk full" in final.message


def test_base_exception_does_not_leave_key_busy() -> None:
    runner = JobRunner()

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        raise SystemExit(3)

    job_id = runner.start("a", work)
    final = _wait_done(runner, job_id)
    assert final.state == "failed"
    assert runner.active_for("a") is None
    runner.start("a", lambda p, t: "ok")


def test_thread_start_failure_frees_key(monkeypatch: pytest.MonkeyPatch) -> None:
    runner = JobRunner()

    def boom(self: threading.Thread) -> None:
        raise RuntimeError("can't start new thread")

    monkeypatch.setattr(threading.Thread, "start", boom)
    with pytest.raises(RuntimeError):
        runner.start("a", lambda p, t: "ok")
    assert runner.active_for("a") is None
    monkeypatch.undo()
    _wait_done(runner, runner.start("a", lambda p, t: "ok"))


def test_progress_after_finish_is_ignored() -> None:
    runner = JobRunner()
    saved: list[Callable[[float], None]] = []

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        saved.append(progress)
        return "ok"

    job_id = runner.start("a", work)
    _wait_done(runner, job_id)
    saved[0](0.2)
    status = runner.status(job_id)
    assert status is not None
    assert status.progress == 1.0


def test_same_key_refused_while_running() -> None:
    runner = JobRunner()
    started = threading.Event()
    release = threading.Event()

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        started.set()
        assert release.wait(TIMEOUT)
        return "ok"

    job_id = runner.start("k", work)
    assert started.wait(TIMEOUT)
    assert runner.active_for("k") == job_id
    with pytest.raises(JobAlreadyRunning):
        runner.start("k", work)
    release.set()
    _wait_done(runner, job_id)


def test_key_free_again_after_finish() -> None:
    runner = JobRunner()

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        return "ok"

    first = runner.start("k", work)
    _wait_done(runner, first)
    assert runner.active_for("k") is None
    second = runner.start("k", work)
    assert second != first
    _wait_done(runner, second)


def test_different_keys_run_concurrently() -> None:
    runner = JobRunner()
    both_started = threading.Barrier(2, timeout=TIMEOUT)

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        both_started.wait()
        return "ok"

    a = runner.start("a", work)
    b = runner.start("b", work)
    assert _wait_done(runner, a).state == "done"
    assert _wait_done(runner, b).state == "done"


def test_unknown_job_id_returns_none() -> None:
    runner = JobRunner()
    assert runner.status("nope") is None
    assert runner.active_for("nope") is None
    runner.cancel("nope")


def _ok(progress: Callable[[float], None], token: CancelToken) -> str:
    return "ok"


def test_retention_keeps_exactly_50_and_evicts_oldest_finished() -> None:
    now = [0.0]

    def clock() -> float:
        now[0] += 0.001
        return now[0]

    runner = JobRunner(clock=clock)
    ids = []
    for i in range(50):
        job_id = runner.start(f"k{i}", _ok)
        _wait_done(runner, job_id)
        ids.append(job_id)
    assert all(runner.status(i) is not None for i in ids)
    extra = runner.start("extra", _ok)
    _wait_done(runner, extra)
    assert runner.status(ids[0]) is None
    assert all(runner.status(i) is not None for i in ids[1:])
    assert runner.status(extra) is not None


def test_retention_orders_by_finish_time_not_start_time() -> None:
    now = [0.0]

    def clock() -> float:
        now[0] += 0.001
        return now[0]

    runner = JobRunner(clock=clock)
    release = threading.Event()

    def slow(progress: Callable[[float], None], token: CancelToken) -> str:
        assert release.wait(TIMEOUT)
        return "ok"

    first = runner.start("slow", slow)
    others = []
    for i in range(50):
        job_id = runner.start(f"k{i}", _ok)
        _wait_done(runner, job_id)
        others.append(job_id)
    release.set()
    _wait_done(runner, first)
    assert runner.status(first) is not None
    assert runner.status(others[0]) is None
    assert runner.status(others[1]) is not None


def test_running_job_survives_pruning() -> None:
    now = [0.0]
    runner = JobRunner(clock=lambda: now[0])
    release = threading.Event()

    def slow(progress: Callable[[float], None], token: CancelToken) -> str:
        assert release.wait(TIMEOUT)
        return "ok"

    running = runner.start("slow", slow)
    now[0] = 10_000.0
    runner.start("other", _ok)
    status = runner.status(running)
    assert status is not None
    assert status.state == "running"
    release.set()
    _wait_done(runner, running)


def test_retention_age_boundary() -> None:
    now = [0.0]
    runner = JobRunner(clock=lambda: now[0])
    job_id = runner.start("a", _ok)
    _wait_done(runner, job_id)
    now[0] = 3599.0
    assert runner.status(job_id) is not None
    now[0] = 3601.0
    assert runner.status(job_id) is None


def test_any_active_matches_running_keys_by_prefix() -> None:
    runner = JobRunner()
    release = threading.Event()
    assert not runner.any_active("sep:")
    job_id = runner.start("sep:band", lambda _p, _c: release.wait(TIMEOUT) and "x" or "x")
    runner.start("install", lambda _p, _c: release.wait(TIMEOUT) and "x" or "x")
    assert runner.any_active("sep:") and runner.any_active("install")
    assert not runner.any_active("other")
    release.set()
    assert runner.wait(job_id, TIMEOUT)
    assert not runner.any_active("sep:")
