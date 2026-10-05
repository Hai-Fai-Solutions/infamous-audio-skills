"""Projects as plain folders on the local filesystem."""

from __future__ import annotations

import shutil
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

from infamous_audio.adapters.storage.safe_paths import direct_child
from infamous_audio.application.ports import Workspace
from infamous_audio.domain.errors import InvalidProjectName, ProjectNotFound, UnknownOrg
from infamous_audio.domain.projects import (
    LOCAL_ORG,
    OrgId,
    ProjectId,
    ProjectInfo,
    ProjectRef,
    is_valid_project_name,
)


@dataclass(frozen=True)
class _LocalWorkspace:
    path: Path

    def commit(self) -> None:
        """Work happens in place, so there is nothing to persist."""


class LocalProjectStorage:
    def __init__(self, root: Path) -> None:
        self._root = root

    @property
    def root(self) -> Path:
        return self._root

    @root.setter
    def root(self, value: Path) -> None:
        self._root = value

    def _info(self, name: str) -> ProjectInfo:
        return ProjectInfo(ref=ProjectRef(LOCAL_ORG, ProjectId(name)), name=name)

    def _dir(self, name: str) -> Path | None:
        if not is_valid_project_name(name):
            return None
        return direct_child(self._root, name)

    def list_projects(self, org: OrgId) -> list[ProjectInfo]:
        if org != LOCAL_ORG or not self._root.exists():
            return []
        return sorted(
            (
                self._info(d.name)
                for d in self._root.iterdir()
                if d.is_dir() and is_valid_project_name(d.name)
            ),
            key=lambda p: p.name,
        )

    def get_project(self, ref: ProjectRef) -> ProjectInfo | None:
        if ref.org_id != LOCAL_ORG:
            return None
        path = self._dir(ref.project_id)
        if path is None or not path.is_dir():
            return None
        return self._info(ref.project_id)

    def create_project(self, org: OrgId, name: str) -> ProjectInfo:
        if org != LOCAL_ORG:
            raise UnknownOrg(org)
        path = self._dir(name)
        if path is None:
            raise InvalidProjectName(f"Invalid project name: {name!r}")
        path.mkdir(parents=True, exist_ok=True)
        return self._info(name)

    def delete_project(self, ref: ProjectRef) -> None:
        if ref.org_id != LOCAL_ORG:
            return
        path = self._dir(ref.project_id)
        if path is not None and path.is_dir() and not path.is_symlink():
            shutil.rmtree(path)

    @contextmanager
    def open_workspace(self, ref: ProjectRef) -> Iterator[Workspace]:
        if ref.org_id != LOCAL_ORG:
            raise UnknownOrg(ref.org_id)
        path = self._dir(ref.project_id)
        if path is None or not path.is_dir():
            raise ProjectNotFound(ref.project_id)
        yield _LocalWorkspace(path)
