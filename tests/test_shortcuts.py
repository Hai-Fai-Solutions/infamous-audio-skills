"""Tests for the shortcut registry and key normalisation."""

from __future__ import annotations

import re
from pathlib import Path

import pytest

from infamous_audio.ui import shortcuts
from infamous_audio.ui.shortcuts import (
    ACTIONS,
    ShortcutBinding,
    effective_bindings,
    find_conflicts,
    normalize_key,
)

KEYS_JS = Path(shortcuts.__file__).parent / "static" / "keys.js"


def test_registry_ids_and_defaults_unique() -> None:
    assert len({a.id for a in ACTIONS}) == len(ACTIONS)
    assert len({a.default for a in ACTIONS}) == len(ACTIONS)
    assert [a.group for a in ACTIONS][0] == "Transport"
    assert {a.group for a in ACTIONS} == {"Transport", "Regions", "View"}


def test_defaults_are_valid_and_conflict_free() -> None:
    for a in ACTIONS:
        assert normalize_key(a.default) == a.default
    assert find_conflicts(effective_bindings(())) == []


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("k", "K"),
        ("  m ", "M"),
        ("space", "Space"),
        ("pageup", "PageUp"),
        ("f5", "F5"),
        ("", ""),
        ("shift+ctrl+k", "Ctrl+Shift+K"),
        ("Meta+Alt+Shift+Ctrl+Home", "Ctrl+Alt+Shift+Meta+Home"),
        ("control+option+cmd+x", "Ctrl+Alt+Meta+X"),
        ("=", "="),
        ("+", "+"),
        ("Ctrl++", "Ctrl++"),
        ("Shift+=", "Shift+="),
        ("Ctrl++", "Ctrl++"),
        ("+", "+"),
    ],
)
def test_normalize_key_accepts(text: str, expected: str) -> None:
    assert normalize_key(text) == expected


@pytest.mark.parametrize(
    "text",
    ["Tab", "Ctrl+Tab", "Escape", "esc", "Shift", "Ctrl+", "Foo+K", "F13", "AB", "Ctrl+Shift"],
)
def test_normalize_key_rejects(text: str) -> None:
    with pytest.raises(ValueError):
        normalize_key(text)


def test_effective_bindings_merge() -> None:
    result = effective_bindings([ShortcutBinding("metronome", "K"), ShortcutBinding("zoom_in", "")])
    by_action = {b.action: b.key for b in result}
    assert [b.action for b in result] == [a.id for a in ACTIONS]
    assert by_action["metronome"] == "K"
    assert by_action["zoom_in"] == ""
    assert by_action["play_pause"] == "Space"


def test_find_conflicts() -> None:
    bindings = [
        ShortcutBinding("a", "K"),
        ShortcutBinding("b", ""),
        ShortcutBinding("c", ""),
        ShortcutBinding("d", "K"),
    ]
    assert find_conflicts(bindings) == [("a", "d")]


def test_keys_js_defaults_match_registry() -> None:
    text = KEYS_JS.read_text()
    block = text[text.index("const DEFAULTS") : text.index("];", text.index("const DEFAULTS"))]
    rows = re.findall(
        r'action: "([^"]+)", key: "([^"]*)", label: "([^"]+)", group: "([^"]+)"', block
    )
    assert rows == [(a.id, a.default, a.label, a.group) for a in ACTIONS]
