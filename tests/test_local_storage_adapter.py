"""Behaviour specific to the local filesystem adapter."""

from pathlib import Path

import pytest

from infamous_audio.adapters.storage.local import LocalProjectStorage
from infamous_audio.domain.projects import LOCAL_ORG, ProjectId, ProjectRef


@pytest.fixture
def root(tmp_path: Path) -> Path:
    return tmp_path / "projects"


@pytest.fixture
def storage(root: Path) -> LocalProjectStorage:
    return LocalProjectStorage(root)


def test_list_ignores_files_and_invalid_names(storage: LocalProjectStorage, root: Path) -> None:
    storage.create_project(LOCAL_ORG, "real")
    (root / "stray.txt").write_text("x")
    (root / ".hidden").mkdir()
    (root / "bad.name").mkdir()
    assert [p.name for p in storage.list_projects(LOCAL_ORG)] == ["real"]


def test_delete_refuses_symlink(storage: LocalProjectStorage, root: Path, tmp_path: Path) -> None:
    storage.create_project(LOCAL_ORG, "real")
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "keep.txt").write_text("keep")
    (root / "link").symlink_to(outside, target_is_directory=True)
    storage.delete_project(ProjectRef(LOCAL_ORG, ProjectId("link")))
    assert outside.is_dir()
    assert (outside / "keep.txt").read_text() == "keep"
