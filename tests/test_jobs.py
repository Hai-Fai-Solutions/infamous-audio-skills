"""Tests for the background job runner."""

from __future__ import annotations

import threading
from collections.abc import Callable

import pytest

from infamous_audio.application.jobs import JobAlreadyRunning, JobRunner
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


def test_cancel_sets_token_and_state_cancelled() -> None:
    runner = JobRunner()
    started = threading.Event()
    seen: list[bool] = []

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        started.set()
        assert token._event.wait(TIMEOUT)
        seen.append(token.cancelled)
        return "stopped"

    job_id = runner.start("a", work)
    assert started.wait(TIMEOUT)
    runner.cancel(job_id)
    final = _wait_done(runner, job_id)
    assert seen == [True]
    assert final.state == "cancelled"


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


def test_retention_keeps_only_last_50_finished_jobs() -> None:
    runner = JobRunner()

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        return "ok"

    ids = []
    for i in range(55):
        job_id = runner.start(f"k{i}", work)
        _wait_done(runner, job_id)
        ids.append(job_id)
    runner.start("last", work)
    assert runner.status(ids[0]) is None
    assert runner.status(ids[-1]) is not None


def test_retention_drops_finished_jobs_after_one_hour() -> None:
    now = [0.0]
    runner = JobRunner(clock=lambda: now[0])

    def work(progress: Callable[[float], None], token: CancelToken) -> str:
        return "ok"

    job_id = runner.start("a", work)
    _wait_done(runner, job_id)
    now[0] = 3601.0
    assert runner.status(job_id) is None
