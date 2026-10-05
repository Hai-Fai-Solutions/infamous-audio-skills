"""Tests for domain project types and identifiers."""

import pytest

from infamous_audio.domain.errors import InvalidProjectName
from infamous_audio.domain.projects import (
    LOCAL_ORG,
    LOCAL_USER,
    MAX_NAME_LENGTH,
    VALID_NAME_CHARS,
    OrgId,
    ProjectId,
    ProjectInfo,
    ProjectRef,
    is_valid_project_name,
)


class TestValidNames:
    """Test valid project names."""

    @pytest.mark.parametrize(
        "name",
        [
            "my-session",
            "A b_1",
        ],
    )
    def test_valid_names(self, name: str) -> None:
        """Valid names should pass validation."""
        assert is_valid_project_name(name)


class TestInvalidNames:
    """Test invalid project names."""

    @pytest.mark.parametrize(
        "name",
        [
            "",  # empty
            ".",  # dot
            "..",  # double dot
            " x",  # leading space
            "x ",  # trailing space
            "a/b",  # slash
            "a\x00b",  # null byte
            "x" * 101,  # too long
        ],
    )
    def test_invalid_names(self, name: str) -> None:
        """Invalid names should fail validation."""
        assert not is_valid_project_name(name)


class TestProjectRefIsHashableAndEqual:
    """Test that ProjectRef is hashable and supports equality."""

    def test_project_ref_is_hashable(self) -> None:
        """ProjectRef should be hashable."""
        ref = ProjectRef(org_id=OrgId("org1"), project_id=ProjectId("proj1"))
        # Should not raise
        hash(ref)
        # Should work in a set
        ref_set = {ref}
        assert ref in ref_set

    def test_project_ref_equality(self) -> None:
        """Two ProjectRef instances with the same values should be equal."""
        ref1 = ProjectRef(org_id=OrgId("org1"), project_id=ProjectId("proj1"))
        ref2 = ProjectRef(org_id=OrgId("org1"), project_id=ProjectId("proj1"))
        assert ref1 == ref2

    def test_project_ref_inequality(self) -> None:
        """ProjectRef instances with different values should not be equal."""
        ref1 = ProjectRef(org_id=OrgId("org1"), project_id=ProjectId("proj1"))
        ref2 = ProjectRef(org_id=OrgId("org2"), project_id=ProjectId("proj1"))
        assert ref1 != ref2


class TestLocalIds:
    """Test LOCAL_ORG and LOCAL_USER constants."""

    def test_local_org_value(self) -> None:
        """LOCAL_ORG should equal 'local'."""
        assert LOCAL_ORG == "local"

    def test_local_user_value(self) -> None:
        """LOCAL_USER should equal 'local'."""
        assert LOCAL_USER == "local"


class TestInvalidProjectNameIsValueError:
    """Test that InvalidProjectName is a ValueError."""

    def test_invalid_project_name_is_value_error(self) -> None:
        """InvalidProjectName should inherit from ValueError."""
        assert issubclass(InvalidProjectName, ValueError)


class TestProjectInfo:
    """Test ProjectInfo frozen dataclass."""

    def test_project_info_creation(self) -> None:
        """ProjectInfo should be creatable with ref and name."""
        ref = ProjectRef(org_id=OrgId("org1"), project_id=ProjectId("proj1"))
        info = ProjectInfo(ref=ref, name="My Project")
        assert info.ref == ref
        assert info.name == "My Project"

    def test_project_info_is_frozen(self) -> None:
        """ProjectInfo should be frozen (immutable)."""
        ref = ProjectRef(org_id=OrgId("org1"), project_id=ProjectId("proj1"))
        info = ProjectInfo(ref=ref, name="My Project")
        with pytest.raises(AttributeError):
            info.name = "Other"  # type: ignore


class TestValidNameChars:
    """Test VALID_NAME_CHARS constant."""

    def test_valid_name_chars_includes_expected_chars(self) -> None:
        """VALID_NAME_CHARS should include letters, digits, hyphen, underscore, and space."""
        assert "a" in VALID_NAME_CHARS
        assert "Z" in VALID_NAME_CHARS
        assert "0" in VALID_NAME_CHARS
        assert "-" in VALID_NAME_CHARS
        assert "_" in VALID_NAME_CHARS
        assert " " in VALID_NAME_CHARS

    def test_valid_name_chars_is_frozenset(self) -> None:
        """VALID_NAME_CHARS should be a frozenset."""
        assert isinstance(VALID_NAME_CHARS, frozenset)


class TestMaxNameLength:
    """Test MAX_NAME_LENGTH constant."""

    def test_max_name_length_is_100(self) -> None:
        """MAX_NAME_LENGTH should be 100."""
        assert MAX_NAME_LENGTH == 100

    def test_name_at_max_length_is_valid(self) -> None:
        """A name at max length with valid chars should be valid."""
        name = "a" * 100
        assert is_valid_project_name(name)

    def test_name_exceeding_max_length_is_invalid(self) -> None:
        """A name exceeding max length should be invalid."""
        name = "a" * 101
        assert not is_valid_project_name(name)
