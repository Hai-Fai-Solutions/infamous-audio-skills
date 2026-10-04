"""InstallSkills use case."""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path

from infamous_audio.application.ports import SkillInstaller, SkillSource


@dataclass(frozen=True)
class InstallResult:
    harness: str
    paths: list[Path] = field(default_factory=list)


class InstallSkills:
    def execute(
        self, source: SkillSource, installer: SkillInstaller, base_dir: Path
    ) -> InstallResult:
        paths = [installer.install(skill, base_dir) for skill in source.skills()]
        return InstallResult(harness=installer.harness, paths=paths)
