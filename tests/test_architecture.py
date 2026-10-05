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


CLOUD_ADAPTERS = "infamous_audio.adapters.cloud"


def qualified_imports(source: str, package: str) -> set[str]:
    """Every fully-qualified name a module imports; `package` resolves relative imports."""
    names: set[str] = set()
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, ast.Import):
            names |= {alias.name for alias in node.names}
        elif isinstance(node, ast.ImportFrom):
            if node.level:
                parts = package.split(".")
                base = parts[: len(parts) - (node.level - 1)]
                module = ".".join([*base, *([node.module] if node.module else [])])
            else:
                module = node.module or ""
            names.add(module)
            names |= {f"{module}.{alias.name}" for alias in node.names}
    return names


def imports_cloud_adapters(source: str, package: str) -> bool:
    return any(
        name == CLOUD_ADAPTERS or name.startswith(CLOUD_ADAPTERS + ".")
        for name in qualified_imports(source, package)
    )


def test_local_path_never_imports_cloud_adapters():
    violations = []
    for layer in ("ui", "cli"):
        for path in (PACKAGE / layer).rglob("*.py"):
            relative = path.relative_to(PACKAGE.parent).with_suffix("")
            package = ".".join(relative.parts[:-1])
            if imports_cloud_adapters(path.read_text(), package):
                violations.append(str(path.relative_to(PACKAGE)))
    assert not violations, "\n".join(violations)


@pytest.mark.parametrize(
    "source",
    [
        "import infamous_audio.adapters.cloud.x",
        "from infamous_audio.adapters.cloud import x",
        "from infamous_audio.adapters import cloud",
        "from ..adapters.cloud import x",
        "from ..adapters import cloud",
    ],
)
def test_cloud_import_guard_flags_every_import_form(source):
    assert imports_cloud_adapters(source, "infamous_audio.ui")


@pytest.mark.parametrize(
    "source",
    [
        "from infamous_audio.adapters.storage import local",
        "from infamous_audio.adapters import storage",
        "from ..adapters import storage",
    ],
)
def test_cloud_import_guard_allows_other_adapters(source):
    assert not imports_cloud_adapters(source, "infamous_audio.ui")
