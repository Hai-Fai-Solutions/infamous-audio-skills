"""Playwright tests verifying DaisyUI component styling is correctly applied.

These tests catch CSS load-order regressions where Tailwind's generated styles
override DaisyUI's component rules — the most common symptom being buttons
that render as plain unstyled text with a transparent background.
"""

from __future__ import annotations

from pathlib import Path

from playwright.sync_api import Page, expect

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _computed(page: Page, selector: str, prop: str) -> str:
    return page.locator(selector).first.evaluate(f"el => getComputedStyle(el).{prop}")


def _css_var(page: Page, name: str) -> str:
    return page.evaluate(
        f"getComputedStyle(document.documentElement).getPropertyValue('{name}').trim()"
    )


# ---------------------------------------------------------------------------
# DaisyUI theme variables
# ---------------------------------------------------------------------------


def test_theme_css_variables_are_defined(page: Page, e2e_server: tuple[str, Path]) -> None:
    """DaisyUI themes must define their CSS variables; empty means the CDN didn't load."""
    base_url, _ = e2e_server
    page.goto(base_url)
    for var in ("--color-base-100", "--color-base-200", "--color-primary"):
        value = _css_var(page, var)
        assert value, f"CSS variable {var} is not defined — DaisyUI theme may not be loading"


# ---------------------------------------------------------------------------
# .btn
# ---------------------------------------------------------------------------


def test_btn_display_is_flex(page: Page, e2e_server: tuple[str, Path]) -> None:
    """DaisyUI .btn is inline-flex (computed flex as a flex item); anything else means it lost."""
    base_url, _ = e2e_server
    page.goto(base_url)
    display = _computed(page, "button.btn", "display")
    assert display in ("inline-flex", "flex"), (
        f"button.btn display should be flex-based, got '{display}' — "
        "Tailwind preflight may be overriding DaisyUI .btn styles"
    )


def test_btn_background_not_transparent(page: Page, e2e_server: tuple[str, Path]) -> None:
    """Tailwind preflight resets button backgrounds to transparent; DaisyUI must win."""
    base_url, _ = e2e_server
    page.goto(base_url)
    bg = _computed(page, "button.btn", "backgroundColor")
    assert bg not in ("transparent", "rgba(0, 0, 0, 0)"), (
        f"button.btn backgroundColor is '{bg}' — "
        "Tailwind preflight is overriding DaisyUI button background"
    )


def test_btn_cursor_is_pointer(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    cursor = _computed(page, "button.btn", "cursor")
    assert cursor == "pointer", f"button.btn cursor should be 'pointer', got '{cursor}'"


def test_btn_font_weight_is_semibold(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    fw = _computed(page, "button.btn", "fontWeight")
    assert fw == "600", f"button.btn fontWeight should be '600', got '{fw}'"


def test_btn_has_nonzero_height(page: Page, e2e_server: tuple[str, Path]) -> None:
    """Height comes from DaisyUI's --size-field; zero means variables aren't resolving."""
    base_url, _ = e2e_server
    page.goto(base_url)
    height = _computed(page, "button.btn", "height")
    assert height not in ("0px", "auto", ""), (
        f"button.btn height is '{height}' — DaisyUI size variables may not be resolving"
    )


# ---------------------------------------------------------------------------
# .card and .navbar
# ---------------------------------------------------------------------------


def test_card_background_not_transparent(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    bg = _computed(page, ".card", "backgroundColor")
    assert bg not in ("transparent", "rgba(0, 0, 0, 0)"), (
        f".card backgroundColor is '{bg}' — DaisyUI card styles may not be loading"
    )


def test_navbar_background_not_transparent(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    bg = _computed(page, ".navbar", "backgroundColor")
    assert bg not in ("transparent", "rgba(0, 0, 0, 0)"), (
        f".navbar backgroundColor is '{bg}' — DaisyUI navbar styles may not be loading"
    )


# ---------------------------------------------------------------------------
# Theme switching applies to components
# ---------------------------------------------------------------------------


def test_theme_switch_changes_btn_background(page: Page, e2e_server: tuple[str, Path]) -> None:
    """Switching theme must actually change component colors, not just data-theme."""
    base_url, _ = e2e_server
    page.goto(base_url)

    bg_dark = _computed(page, "button.btn", "backgroundColor")

    page.select_option("#theme-switcher", "light")
    page.wait_for_timeout(100)  # let CSS recalculate

    bg_light = _computed(page, "button.btn", "backgroundColor")

    assert bg_dark != bg_light, (
        f"Button background did not change on theme switch "
        f"(dark='{bg_dark}', light='{bg_light}') — "
        "data-theme changes may not be affecting CSS variables"
    )


def test_idle_htmx_spinner_takes_no_space(page: Page, e2e_server: tuple[str, Path]) -> None:
    """An idle spinner inside a button must not push the label off-center."""
    base_url, projects_root = e2e_server
    (projects_root / "spin").mkdir(parents=True, exist_ok=True)
    (projects_root / "spin" / "stems").mkdir(exist_ok=True)
    (projects_root / "spin" / "stems" / "a.wav").write_bytes(b"\x00" * 44)
    page.goto(f"{base_url}/projects/spin/tempo")
    display = _computed(page, "#analyze-spinner", "display")
    assert display == "none", f"idle spinner display is '{display}', should be 'none'"


# ---------------------------------------------------------------------------
# Project sidebar layout
# ---------------------------------------------------------------------------


def test_sidebar_visible_with_background_on_desktop(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, projects_root = e2e_server
    (projects_root / "side-style").mkdir(parents=True, exist_ok=True)
    page.set_viewport_size({"width": 1280, "height": 800})
    page.goto(f"{base_url}/projects/side-style")
    sidebar = page.locator("#project-sidebar")
    expect(sidebar).to_be_visible()
    bg = sidebar.evaluate("el => getComputedStyle(el.parentElement).backgroundColor")
    assert bg not in ("transparent", "rgba(0, 0, 0, 0)"), (
        f"sidebar container backgroundColor is '{bg}' — DaisyUI/Tailwind styles may not be loading"
    )


def test_no_horizontal_scroll_on_mobile(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    proj = projects_root / "mobile-scroll"
    (proj / "stems").mkdir(parents=True, exist_ok=True)
    (proj / "stems" / "a_rather_long_stem_file_name_for_overflow_testing.wav").write_bytes(
        b"\x00" * 44
    )
    page.set_viewport_size({"width": 375, "height": 800})
    for suffix in ("", "/files", "/tempo", "/transcribe/drums", "/transcribe/bass", "/outputs"):
        page.goto(f"{base_url}/projects/mobile-scroll{suffix}")
        overflow = page.evaluate(
            "document.documentElement.scrollWidth - document.documentElement.clientWidth"
        )
        assert overflow <= 0, f"horizontal scroll of {overflow}px at 375px on '{suffix or '/'}'"
