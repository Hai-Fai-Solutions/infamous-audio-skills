"""Domain types for projects, organizations, and users."""

from __future__ import annotations

from dataclasses import dataclass
from typing import NewType

OrgId = NewType("OrgId", str)
ProjectId = NewType("ProjectId", str)
UserId = NewType("UserId", str)

LOCAL_ORG = OrgId("local")
LOCAL_USER = UserId("local")

VALID_NAME_CHARS = frozenset("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_ ")
MAX_NAME_LENGTH = 100


def is_valid_project_name(name: str) -> bool:
    """Strict whitelist: safe characters only, no leading/trailing space or dot, 1-100 chars."""
    return (
        0 < len(name) <= MAX_NAME_LENGTH
        and all(c in VALID_NAME_CHARS for c in name)
        and name == name.strip(" ")
        and name not in (".", "..")
    )


@dataclass(frozen=True)
class ProjectRef:
    """Reference to a project by organization and project ID."""

    org_id: OrgId
    project_id: ProjectId


@dataclass(frozen=True)
class ProjectInfo:
    """Metadata about a project."""

    ref: ProjectRef
    name: str
