"""ClaudeCodeInstaller: installs skills into a Claude Code project."""

from __future__ import annotations

from pathlib import Path

from infamous_audio.domain.skill import Skill


class ClaudeCodeInstaller:
    @property
    def harness(self) -> str:
        return "claude"

    def install(self, skill: Skill, base_dir: Path) -> Path:
        target = base_dir / ".claude" / "skills" / skill.name / "SKILL.md"
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(skill.content)
        return target
