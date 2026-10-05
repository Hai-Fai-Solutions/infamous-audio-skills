"""Behaviour every ProjectStorage implementation must share."""

from collections.abc import Callable
from pathlib import Path

import pytest

from infamous_audio.adapters.storage.local import LocalProjectStorage
from infamous_audio.application.ports import ProjectStorage
from infamous_audio.domain.errors import InvalidProjectName, ProjectNotFound, UnknownOrg
from infamous_audio.domain.projects import LOCAL_ORG, OrgId, ProjectId, ProjectRef

OTHER_ORG = OrgId("someone-else")

FACTORIES: list[Callable[[Path], ProjectStorage]] = [
    lambda tmp_path: LocalProjectStorage(tmp_path / "projects"),
]


@pytest.fixture(params=FACTORIES, ids=["local"])
def storage(request: pytest.FixtureRequest, tmp_path: Path) -> ProjectStorage:
    factory: Callable[[Path], ProjectStorage] = request.param
    return factory(tmp_path)


def ref(name: str, org: OrgId = LOCAL_ORG) -> ProjectRef:
    return ProjectRef(org, ProjectId(name))


def test_create_then_get_and_list(storage: ProjectStorage) -> None:
    storage.create_project(LOCAL_ORG, "zeta")
    created = storage.create_project(LOCAL_ORG, "alpha")
    assert created.name == "alpha"
    assert created.ref == ref("alpha")
    assert storage.get_project(ref("alpha")) == created
    assert [p.name for p in storage.list_projects(LOCAL_ORG)] == ["alpha", "zeta"]


def test_create_is_idempotent(storage: ProjectStorage) -> None:
    first = storage.create_project(LOCAL_ORG, "song")
    second = storage.create_project(LOCAL_ORG, "song")
    assert first == second
    assert len(storage.list_projects(LOCAL_ORG)) == 1


@pytest.mark.parametrize("name", ["", "..", "a/b", "a\x00b", " lead", "x" * 101])
def test_invalid_names_raise_invalid_project_name(storage: ProjectStorage, name: str) -> None:
    with pytest.raises(InvalidProjectName):
        storage.create_project(LOCAL_ORG, name)


@pytest.mark.parametrize(
    ("name", "reaches"),
    [
        ("../x", "x"),
        ("a/../b", "projects/b"),
        ("a/b", "projects/a/b"),
        ("", "projects"),
        ("a\x00", None),
    ],
)
def test_get_rejects_traversal_returns_none(
    storage: ProjectStorage, tmp_path: Path, name: str, reaches: str | None
) -> None:
    # Create what the name would reach if validation were bypassed, so None means
    # "rejected", not "absent". Factories root their store at tmp_path / "projects".
    # "a" must exist so that "a/../b" is walkable by a naive lookup.
    (tmp_path / "projects" / "a").mkdir(parents=True, exist_ok=True)
    if reaches is not None:
        (tmp_path / reaches).mkdir(parents=True, exist_ok=True)
    assert storage.get_project(ref(name)) is None


def test_get_missing_returns_none(storage: ProjectStorage) -> None:
    assert storage.get_project(ref("nope")) is None


def test_delete_removes_project(storage: ProjectStorage) -> None:
    storage.create_project(LOCAL_ORG, "gone")
    storage.delete_project(ref("gone"))
    assert storage.get_project(ref("gone")) is None
    assert storage.list_projects(LOCAL_ORG) == []


def test_delete_of_unresolvable_name_is_a_noop_and_keeps_other_projects(
    storage: ProjectStorage,
) -> None:
    keep = storage.create_project(LOCAL_ORG, "keep")
    storage.delete_project(ref("never-created"))
    storage.delete_project(ref("../x"))
    assert storage.get_project(ref("keep")) == keep
    assert storage.list_projects(LOCAL_ORG) == [keep]


def test_workspace_is_project_folder_and_commit_is_noop(storage: ProjectStorage) -> None:
    storage.create_project(LOCAL_ORG, "song")
    with storage.open_workspace(ref("song")) as ws:
        assert ws.path.is_dir()
        assert ws.path.name == "song"
        (ws.path / "beats.json").write_text("{}")
        ws.commit()
    with storage.open_workspace(ref("song")) as ws:
        assert (ws.path / "beats.json").read_text() == "{}"


def test_workspace_of_missing_project_raises_project_not_found(storage: ProjectStorage) -> None:
    with pytest.raises(ProjectNotFound), storage.open_workspace(ref("nope")):
        pass


def test_other_org_is_empty(storage: ProjectStorage) -> None:
    storage.create_project(LOCAL_ORG, "mine")
    assert storage.list_projects(OTHER_ORG) == []
    assert storage.get_project(ref("mine", OTHER_ORG)) is None
    with pytest.raises(UnknownOrg):
        storage.create_project(OTHER_ORG, "mine")
    with pytest.raises(UnknownOrg), storage.open_workspace(ref("mine", OTHER_ORG)):
        pass
