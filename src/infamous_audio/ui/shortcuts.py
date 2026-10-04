"""Registry of configurable keyboard shortcuts and key-string normalisation."""

from __future__ import annotations

from collections.abc import Iterable
from dataclasses import dataclass


@dataclass(frozen=True)
class ShortcutAction:
    id: str
    label: str
    group: str
    default: str


@dataclass(frozen=True)
class ShortcutBinding:
    action: str
    key: str


ACTIONS: tuple[ShortcutAction, ...] = (
    ShortcutAction("play_pause", "Play from locator / stop", "Transport", "Space"),
    ShortcutAction("stop", "Stop and return playhead to locator", "Transport", "Enter"),
    ShortcutAction("locator_start", "Set locator to start", "Transport", "Home"),
    ShortcutAction("metronome", "Toggle metronome", "Transport", "M"),
    ShortcutAction("region_tool", "Toggle region tool", "Regions", "R"),
    ShortcutAction("follow", "Toggle follow playhead", "View", "F"),
    ShortcutAction("zoom_in", "Zoom in", "View", "+"),
    ShortcutAction("zoom_out", "Zoom out", "View", "-"),
    ShortcutAction("zoom_fit", "Fit to window", "View", "0"),
)

MODIFIERS: tuple[str, ...] = ("Ctrl", "Alt", "Shift", "Meta")
NAMED_KEYS: frozenset[str] = frozenset(
    {
        "Space",
        "Enter",
        "Home",
        "End",
        "PageUp",
        "PageDown",
        "ArrowLeft",
        "ArrowRight",
        "ArrowUp",
        "ArrowDown",
        "Backspace",
        "Delete",
        *(f"F{n}" for n in range(1, 13)),
    }
)
_NAMED_BY_LOWER = {name.lower(): name for name in NAMED_KEYS}
_MODIFIER_BY_LOWER = {m.lower(): m for m in MODIFIERS} | {
    "control": "Ctrl",
    "option": "Alt",
    "cmd": "Meta",
    "command": "Meta",
}
_FORBIDDEN = {"tab": "Tab", "escape": "Escape", "esc": "Escape"}
_ACTION_IDS = frozenset(a.id for a in ACTIONS)


def is_known_action(action_id: str) -> bool:
    return action_id in _ACTION_IDS


def _split(text: str) -> list[str]:
    if text.endswith("++"):
        return [*text[:-2].split("+"), "+"] if text[:-2] else ["+"]
    if text == "+":
        return ["+"]
    return text.split("+")


def normalize_key(text: str) -> str:
    """Validate and canonicalise a key string; '' means unbound."""
    stripped = text.strip()
    if not stripped:
        return ""
    parts = [p.strip() for p in _split(stripped)]
    main = parts[-1]
    mods: set[str] = set()
    for part in parts[:-1]:
        mod = _MODIFIER_BY_LOWER.get(part.lower())
        if mod is None:
            raise ValueError(f"Unknown modifier '{part}' in '{text}'.")
        mods.add(mod)
    if not main:
        raise ValueError(f"Missing key in '{text}'.")
    if main.lower() in _MODIFIER_BY_LOWER:
        raise ValueError("A modifier key alone cannot be bound.")
    if main.lower() in _FORBIDDEN:
        raise ValueError(f"{_FORBIDDEN[main.lower()]} cannot be bound.")
    if main.lower() in _NAMED_BY_LOWER:
        main = _NAMED_BY_LOWER[main.lower()]
    elif len(main) == 1 and main.isprintable() and not main.isspace():
        main = main.upper()
    else:
        raise ValueError(f"Unsupported key '{main}'.")
    return "+".join([m for m in MODIFIERS if m in mods] + [main])


def effective_bindings(overrides: Iterable[ShortcutBinding]) -> list[ShortcutBinding]:
    by_action = {b.action: b.key for b in overrides}
    return [ShortcutBinding(a.id, by_action.get(a.id, a.default)) for a in ACTIONS]


def find_conflicts(bindings: Iterable[ShortcutBinding]) -> list[tuple[str, str]]:
    """Pairs of action ids sharing the same non-empty key (first holder, later holder)."""
    holders: list[ShortcutBinding] = []
    pairs: list[tuple[str, str]] = []
    for b in bindings:
        if not b.key:
            continue
        first = next((h for h in holders if h.key == b.key), None)
        if first is None:
            holders.append(b)
        else:
            pairs.append((first.action, b.action))
    return pairs
