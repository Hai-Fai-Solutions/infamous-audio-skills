"""The onion's one rule: dependencies point inwards."""

import ast
from pathlib import Path

import pytest

PACKAGE = Path(__file__).parent.parent / "src" / "infamous_audio"
IO_LIBRARIES = {"librosa", "soundfile", "typer", "subprocess", "tempfile", "json"}
FORBIDDEN = {
    "domain": {"infamous_audio.application", "infamous_audio.adapters", "infamous_audio.cli"}
    | IO_LIBRARIES,
    "application": {"infamous_audio.adapters", "infamous_audio.cli"} | IO_LIBRARIES,
    "adapters": {"infamous_audio.cli", "typer"},
}


def imported_modules(path: Path) -> set[str]:
    modules = set()
    for node in ast.walk(ast.parse(path.read_text())):
        if isinstance(node, ast.Import):
            modules |= {alias.name for alias in node.names}
        elif isinstance(node, ast.ImportFrom) and node.module:
            modules.add(node.module)
    return modules


@pytest.mark.parametrize("layer", FORBIDDEN)
def test_layer_only_depends_inwards(layer):
    violations = [
        f"{path.relative_to(PACKAGE)} imports {module}"
        for path in (PACKAGE / layer).rglob("*.py")
        for module in imported_modules(path)
        for banned in FORBIDDEN[layer]
        if module == banned or module.startswith(banned + ".")
    ]
    assert not violations, "\n".join(violations)


def test_local_path_never_imports_cloud_adapters():
    banned = "infamous_audio.adapters.cloud"
    violations = [
        f"{path.relative_to(PACKAGE)} imports {module}"
        for layer in ("ui", "cli")
        for path in (PACKAGE / layer).rglob("*.py")
        for module in imported_modules(path)
        if module == banned or module.startswith(banned + ".")
    ]
    assert not violations, "\n".join(violations)
