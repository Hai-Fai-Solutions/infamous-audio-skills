"""PackageSkillSource: reads skills bundled with the installed package."""

from __future__ import annotations

from pathlib import Path

from infamous_audio.domain.skill import Skill, load_skill

_SKILLS_DIR = Path(__file__).parent.parent.parent / "skills"  # → src/infamous_audio/skills/


class PackageSkillSource:
    def skills(self) -> list[Skill]:
        return [load_skill(p / "SKILL.md") for p in sorted(_SKILLS_DIR.iterdir()) if p.is_dir()]
