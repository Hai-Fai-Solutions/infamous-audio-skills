"""Tests for the skills install feature."""

from __future__ import annotations

from pathlib import Path

from infamous_audio.adapters.skills.claude_code import ClaudeCodeInstaller
from infamous_audio.adapters.skills.package_source import PackageSkillSource
from infamous_audio.application.skill_install import InstallSkills
from infamous_audio.domain.skill import Skill, load_skill

_SKILLS_DIR = Path(__file__).parent.parent / "src" / "infamous_audio" / "skills"


def test_load_skill_parses_frontmatter() -> None:
    path = _SKILLS_DIR / "tempo-align" / "SKILL.md"
    skill = load_skill(path)
    assert skill.name == "tempo-align"
    assert "tempo" in skill.description.lower()
    assert "---" in skill.content  # frontmatter preserved


def test_package_source_returns_all_three_skills() -> None:
    source = PackageSkillSource()
    skills = source.skills()
    names = {s.name for s in skills}
    assert names == {"tempo-align", "drums-to-midi", "bass-to-midi"}


def test_claude_code_installer_writes_correct_path(tmp_path: Path) -> None:
    skill = Skill(name="test-skill", description="desc", content="# test\n")
    installer = ClaudeCodeInstaller()
    result = installer.install(skill, tmp_path)
    expected = tmp_path / ".claude" / "skills" / "test-skill" / "SKILL.md"
    assert result == expected
    assert expected.read_text() == "# test\n"


def test_install_skills_installs_all(tmp_path: Path) -> None:
    source = PackageSkillSource()
    installer = ClaudeCodeInstaller()
    result = InstallSkills().execute(source, installer, tmp_path)
    assert result.harness == "claude"
    assert len(result.paths) == 3
    for path in result.paths:
        assert path.exists()
        assert path.name == "SKILL.md"
