"""Skill domain entity."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Skill:
    name: str
    description: str
    content: str  # raw SKILL.md text including frontmatter — written verbatim by installers


def load_skill(path: Path) -> Skill:
    """Parse name and description from YAML frontmatter; store full content."""
    content = path.read_text()
    name = ""
    description = ""
    lines = content.splitlines()
    if lines and lines[0].strip() == "---":
        for line in lines[1:]:
            if line.strip() == "---":
                break
            if line.startswith("name:"):
                name = line[len("name:") :].strip()
            elif line.startswith("description:"):
                description = line[len("description:") :].strip()
    return Skill(name=name, description=description, content=content)
