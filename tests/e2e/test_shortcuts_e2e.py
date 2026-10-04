"""Playwright e2e tests for the Shortcuts settings tab and its effect on the Waveforms page."""

from __future__ import annotations

import re
from collections.abc import Iterator
from pathlib import Path

import pytest
from playwright.sync_api import Locator, Page, expect

from .test_waveforms import _open, _seed_audio_project

DEFAULTS = {
    "play_pause": "Space",
    "stop": "Enter",
    "locator_start": "Home",
    "metronome": "M",
    "region_tool": "R",
    "follow": "F",
    "zoom_in": "+",
    "zoom_out": "-",
    "zoom_fit": "0",
}


def _row(page: Page, action: str) -> Locator:
    return page.locator(f"tr[data-action={action}]")


def _keys_json(page: Page, base_url: str) -> list[tuple[str, str]]:
    res = page.request.get(f"{base_url}/settings/shortcuts.json")
    assert res.ok
    return [(row["action"], row["key"]) for row in res.json()]


def _remap(page: Page, action: str, key: str) -> None:
    _row(page, action).locator(".shortcut-key").click()
    page.keyboard.press(key)


def _save(page: Page) -> None:
    page.click("#shortcuts-save")


def _open_waveforms(page: Page, base_url: str, name: str) -> None:
    _open(page, base_url, name)
    page.wait_for_function("window.waveformApp.shortcuts.ready === true")


@pytest.fixture(autouse=True)
def _restore_shortcuts(e2e_server: tuple[str, Path], page: Page) -> Iterator[None]:
    base_url, _ = e2e_server
    yield
    page.request.post(f"{base_url}/settings/shortcuts", form={"reset": "all"})


def test_shortcuts_tab_lists_all_actions(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(f"{base_url}/settings")
    page.click("#settings-tab-shortcuts")
    page.wait_for_url(f"{base_url}/settings/shortcuts")
    rows = page.locator("tr[data-action]")
    assert rows.count() == 9
    for action, key in DEFAULTS.items():
        expect(_row(page, action).locator(".shortcut-key")).to_have_text(key)
    assert dict(_keys_json(page, base_url)) == DEFAULTS


def test_remap_play_pause(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "sc-remap")
    page.goto(f"{base_url}/settings/shortcuts")
    _remap(page, "play_pause", "P")
    expect(_row(page, "play_pause").locator(".shortcut-key")).to_have_text("P")
    _save(page)
    expect(page.locator("#shortcuts-result .alert-success")).to_be_visible()
    assert dict(_keys_json(page, base_url))["play_pause"] == "P"

    _open_waveforms(page, base_url, "sc-remap")
    expect(page.locator("#wf-play")).to_have_attribute("title", "Play from locator (P)")
    page.keyboard.press("Space")
    page.wait_for_timeout(500)
    assert page.evaluate("() => window.waveformApp.state.playing") is False
    page.keyboard.press("p")
    page.wait_for_function("window.waveformApp.state.playing === true", timeout=15_000)
    page.keyboard.press("p")
    page.wait_for_function("window.waveformApp.state.playing === false")

    page.goto(f"{base_url}/settings/shortcuts")
    page.click("#shortcuts-reset-all")
    expect(page.locator("#shortcuts-result .alert-success")).to_be_visible()
    assert dict(_keys_json(page, base_url)) == DEFAULTS
    _open_waveforms(page, base_url, "sc-remap")
    page.keyboard.press("Space")
    page.wait_for_function("window.waveformApp.state.playing === true", timeout=15_000)
    page.keyboard.press("Space")


def test_conflict_blocks_save(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(f"{base_url}/settings/shortcuts")
    before = _keys_json(page, base_url)
    _remap(page, "play_pause", "Enter")
    expect(_row(page, "play_pause")).to_have_class(re.compile("shortcut-conflict"))
    expect(_row(page, "stop")).to_have_class(re.compile("shortcut-conflict"))
    _save(page)
    expect(page.locator("#shortcuts-result .alert-error")).to_contain_text("Conflict")
    assert _keys_json(page, base_url) == before
    # resolving the conflict clears the marks
    _row(page, "play_pause").locator(".shortcut-reset").click()
    expect(_row(page, "stop")).not_to_have_class(re.compile("shortcut-conflict"))


def test_capture_rules(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "sc-capture")
    page.goto(f"{base_url}/settings/shortcuts")
    button = _row(page, "zoom_out").locator(".shortcut-key")
    button.click()
    expect(button).to_have_text("Press keys…")
    page.keyboard.press("Escape")
    expect(button).to_have_text("-")
    button.click()
    page.keyboard.press("Tab")
    page.keyboard.press("Shift")
    expect(button).to_have_text("Press keys…")
    page.keyboard.press("Escape")
    expect(button).to_have_text("-")

    zoom_in = _row(page, "zoom_in").locator(".shortcut-key")
    zoom_in.click()
    page.keyboard.press("Shift+Equal")
    expect(zoom_in).to_have_text("+")
    assert _row(page, "zoom_in").locator("input[name=key]").input_value() == "+"

    _open_waveforms(page, base_url, "sc-capture")
    zoom = "() => window.waveformApp.state.zoom"
    page.keyboard.press("Digit0")
    fit = float(page.evaluate(zoom))
    page.keyboard.press("Shift+Equal")
    page.wait_for_function("(z) => window.waveformApp.state.zoom > z + 1", arg=fit)
    after_plus = float(page.evaluate(zoom))
    page.keyboard.press("NumpadAdd")
    page.wait_for_function("(z) => window.waveformApp.state.zoom > z + 1", arg=after_plus)
    bigger = float(page.evaluate(zoom))
    page.keyboard.press("Minus")
    page.wait_for_function("(z) => window.waveformApp.state.zoom < z - 1", arg=bigger)
    page.keyboard.press("NumpadSubtract")
    page.keyboard.press("Digit0")
    page.wait_for_function("(z) => Math.abs(window.waveformApp.state.zoom - z) < 0.01", arg=fit)


def test_unbound_action_does_nothing(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "sc-unbound")
    page.goto(f"{base_url}/settings/shortcuts")
    _row(page, "zoom_in").locator(".shortcut-clear").click()
    expect(_row(page, "zoom_in").locator(".shortcut-key")).to_have_text("Unbound")
    _save(page)
    expect(page.locator("#shortcuts-result .alert-success")).to_be_visible()
    assert dict(_keys_json(page, base_url))["zoom_in"] == ""

    _open_waveforms(page, base_url, "sc-unbound")
    before = float(page.evaluate("() => window.waveformApp.state.zoom"))
    page.keyboard.press("Shift+Equal")
    page.keyboard.press("NumpadAdd")
    page.keyboard.press("Equal")
    page.wait_for_timeout(400)
    assert float(page.evaluate("() => window.waveformApp.state.zoom")) == before

    page.goto(f"{base_url}/settings/shortcuts")
    _row(page, "zoom_in").locator(".shortcut-reset").click()
    _save(page)
    expect(page.locator("#shortcuts-result .alert-success")).to_be_visible()
    assert dict(_keys_json(page, base_url)) == DEFAULTS


def test_saving_general_settings_keeps_shortcuts(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(f"{base_url}/settings/shortcuts")
    _remap(page, "metronome", "K")
    _save(page)
    expect(page.locator("#shortcuts-result .alert-success")).to_be_visible()
    assert dict(_keys_json(page, base_url))["metronome"] == "K"

    page.goto(f"{base_url}/settings")
    page.click("#settings-storage button[type=submit]")
    expect(page.locator("#settings-result .alert-success")).to_be_visible()
    assert dict(_keys_json(page, base_url))["metronome"] == "K"
