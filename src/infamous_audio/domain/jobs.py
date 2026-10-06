"""Job management domain types."""

from __future__ import annotations

import threading
from dataclasses import dataclass
from typing import Literal

JobState = Literal["running", "done", "failed", "cancelled"]


class CancelToken:
    """Token for signaling job cancellation."""

    def __init__(self) -> None:
        """Initialize a new cancel token in the non-cancelled state."""
        self._event = threading.Event()

    def cancel(self) -> None:
        """Signal cancellation."""
        self._event.set()

    @property
    def cancelled(self) -> bool:
        """Check if cancellation has been signaled."""
        return self._event.is_set()


@dataclass(frozen=True)
class JobStatus:
    """Status of a long-running job."""

    id: str
    state: JobState
    progress: float  # Fraction from 0.0 to 1.0 indicating job completion
    message: str
