"""Playwright browser tests for the infamous-audio web UI.

Requires Playwright browsers:
    uv run playwright install --with-deps chromium

Run:
    uv run pytest tests/e2e/ -v

All audio-processing routes (analyze, stretch, drums, bass) use the
``mock_processing`` fixture — no real audio files needed, fully CI-safe.
"""

from __future__ import annotations

import json
import os
import re
import wave
from pathlib import Path

from fastapi import FastAPI
from playwright.sync_api import Page, expect

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _seed_project(
    projects_root: Path,
    name: str,
    *,
    beats: bool = False,
    stems: list[str] | None = None,
) -> Path:
    """Create a project directory with optional pre-built outputs."""
    proj = projects_root / name
    proj.mkdir(parents=True, exist_ok=True)
    if beats:
        doc = {
            "files": ["/fake/drums.wav"],
            "sample_rate": 44100,
            "duration": 30.0,
            "median_bpm": 120.0,
            "beats": [round(i * 0.5, 3) for i in range(60)],
        }
        (proj / "beats.json").write_text(json.dumps(doc))
    if stems:
        stems_dir = proj / "stems"
        stems_dir.mkdir(exist_ok=True)
        for s in stems:
            (stems_dir / s).write_bytes(b"\x00" * 44)
    return proj


def _seed_full_project(projects_root: Path, name: str) -> Path:
    """Create a project with beats, warped stems, and MIDI files."""
    proj = _seed_project(projects_root, name, beats=True)
    warped = proj / "warped"
    warped.mkdir()
    (warped / "drums_120bpm.wav").write_bytes(b"\x00" * 44)
    midi = proj / "midi"
    midi.mkdir()
    (midi / "drums.mid").write_bytes(b"\x4d\x54\x68\x64\x00\x00\x00\x06")
    (midi / "bass.mid").write_bytes(b"\x4d\x54\x68\x64\x00\x00\x00\x06")
    return proj


# ---------------------------------------------------------------------------
# Home page
# ---------------------------------------------------------------------------


def test_home_page_loads(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    expect(page.get_by_role("link", name="infamous-audio")).to_be_visible()
    expect(page.get_by_role("button", name="Create")).to_be_visible()


def test_home_shows_empty_state(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    expect(page.locator("text=No projects yet")).to_be_visible()


# ---------------------------------------------------------------------------
# Project CRUD
# ---------------------------------------------------------------------------


def test_create_project_navigates_to_detail(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    page.fill("input[name=name]", "my-session")
    page.click("button[type=submit]")
    page.wait_for_url(f"{base_url}/projects/my-session")
    expect(page.locator("h1")).to_contain_text("my-session")


def test_create_project_appears_on_home(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    page.fill("input[name=name]", "listed-project")
    page.click("button[type=submit]")
    page.goto(base_url)
    expect(page.get_by_role("link", name="listed-project")).to_be_visible()


def test_delete_project_removes_from_list(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "to-delete")
    page.goto(base_url)
    page.on("dialog", lambda d: d.accept())
    page.get_by_role("link", name="to-delete").click()
    page.wait_for_url(f"{base_url}/projects/to-delete")
    page.goto(base_url)
    page.on("dialog", lambda d: d.accept())
    delete_btn = page.locator("form[action='/projects/to-delete/delete'] button")
    delete_btn.click()
    page.wait_for_url(base_url + "/")
    expect(page.get_by_role("link", name="to-delete")).not_to_be_visible()


# ---------------------------------------------------------------------------
# Project pages
# ---------------------------------------------------------------------------

_MIDI_BYTES = b"\x4d\x54\x68\x64\x00\x00\x00\x06"


def _marker_state(page: Page, sidebar_page: str) -> str | None:
    return page.locator(f"#project-sidebar a[data-page={sidebar_page}] [data-state]").get_attribute(
        "data-state"
    )


def test_overview_shows_pipeline_steps(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "detail-test")
    page.goto(f"{base_url}/projects/detail-test")
    for step in ("files", "analyze", "stretch", "drums", "bass"):
        expect(page.locator(f"li[data-step={step}]")).to_be_visible()
    expect(page.locator("#outputs-link")).to_be_visible()


def test_sub_pages_show_forms(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "forms-test", beats=True, stems=["drums.wav", "bass.wav"])
    root = f"{base_url}/projects/forms-test"
    page.goto(f"{root}/tempo")
    expect(page.get_by_role("heading", name="Tempo Analyze")).to_be_visible()
    expect(page.get_by_role("heading", name="Tempo Stretch")).to_be_visible()
    expect(page.locator("form[hx-post$='/tempo/analyze']")).to_be_visible()
    expect(page.locator("form[hx-post$='/tempo/stretch']")).to_be_visible()
    page.goto(f"{root}/transcribe/drums")
    expect(page.get_by_role("heading", name="Drums → MIDI")).to_be_visible()
    expect(page.locator("form[hx-post$='/transcribe/drums']")).to_be_visible()
    page.goto(f"{root}/transcribe/bass")
    expect(page.get_by_role("heading", name="Bass → MIDI")).to_be_visible()
    expect(page.locator("form[hx-post$='/transcribe/bass']")).to_be_visible()


def test_files_page_has_upload_form(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "files-page")
    page.goto(f"{base_url}/projects/files-page/files")
    expect(page.locator("#stems-upload-form")).to_be_visible()
    expect(page.locator("#drop-zone")).to_be_visible()
    expect(page.locator("#stems-file-input")).to_be_attached()


def test_upload_lists_file_on_files_page(
    page: Page, e2e_server: tuple[str, Path], tmp_path: Path
) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "upload-test")
    wav = tmp_path / "kick.wav"
    # The uploader probes with soundfile and transcodes otherwise, so the
    # fixture must provide genuinely decodable audio (junk bytes get rejected).
    with wave.open(str(wav), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(8000)
        w.writeframes(b"\x00" * 800)
    page.goto(f"{base_url}/projects/upload-test/files")
    page.set_input_files("#stems-file-input", str(wav))
    page.wait_for_url(f"{base_url}/projects/upload-test/files")
    expect(page.locator("#project-files")).to_contain_text("kick.wav")
    assert (projects_root / "upload-test" / "stems" / "kick.wav").exists()


def test_header_shows_bpm_badge_after_analyze(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "prefill-test", beats=True, stems=["drums.wav"])
    page.goto(f"{base_url}/projects/prefill-test")
    expect(page.locator("#project-beats .badge:has-text('120.00 BPM')")).to_be_visible()


def test_header_has_no_bpm_without_analysis(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "no-bpm", stems=["drums.wav"])
    page.goto(f"{base_url}/projects/no-bpm")
    expect(page.locator("#project-beats .badge")).to_have_count(0)


def test_overview_rows_show_done_after_seeding(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    proj = _seed_full_project(projects_root, "done-badges")
    (proj / "stems").mkdir()
    (proj / "stems" / "drums.wav").write_bytes(b"\x00" * 44)
    page.goto(f"{base_url}/projects/done-badges")
    for step in ("files", "analyze", "stretch", "drums", "bass"):
        badge = page.locator(f"li[data-step={step}] .badge")
        expect(badge).to_have_attribute("data-state", "done")
    expect(page.locator("#next-step")).to_have_count(0)


def test_overview_next_step_goes_to_tempo(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "next-step", stems=["drums.wav"])
    page.goto(f"{base_url}/projects/next-step")
    next_step = page.locator("#next-step")
    expect(next_step).to_have_text("Next: Tempo Analyze")
    next_step.click()
    page.wait_for_url(f"{base_url}/projects/next-step/tempo")
    expect(page.get_by_role("heading", name="Tempo Analyze")).to_be_visible()


def test_overview_next_step_without_stems_is_files(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "next-files")
    page.goto(f"{base_url}/projects/next-files")
    expect(page.locator("#next-step")).to_have_text("Next: Files")


def test_download_link_when_midi_exists(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_full_project(projects_root, "midi-download")
    page.goto(f"{base_url}/projects/midi-download/transcribe/drums")
    link = page.locator("li[data-artifact='drums.mid']").get_by_role("link", name="Download")
    expect(link).to_be_visible()
    with page.expect_download() as info:
        link.click()
    assert info.value.suggested_filename == "drums.mid"


# ---------------------------------------------------------------------------
# Sidebar navigation and locked state
# ---------------------------------------------------------------------------

_PAGE_PATHS = {
    "files": "/files",
    "tempo": "/tempo",
    "drums": "/transcribe/drums",
    "bass": "/transcribe/bass",
    "outputs": "/outputs",
    "overview": "",
}


def test_sidebar_navigation_moves_active_link(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "sidebar-nav", beats=True, stems=["drums.wav"])
    root = f"{base_url}/projects/sidebar-nav"
    page.goto(root)
    expect(page.locator("#project-sidebar a.menu-active")).to_have_count(1)
    expect(page.locator("#project-sidebar a[data-page=overview]")).to_have_class(
        re.compile("menu-active")
    )
    for target in ("files", "tempo", "drums", "bass", "outputs", "overview"):
        page.locator(f"#project-sidebar a[data-page={target}]").click()
        page.wait_for_url(f"{root}{_PAGE_PATHS[target]}")
        expect(page.locator("#project-sidebar a.menu-active")).to_have_count(1)
        expect(page.locator(f"#project-sidebar a[data-page={target}]")).to_have_class(
            re.compile("menu-active")
        )


def test_drums_page_locked_before_analysis(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "locked-drums", stems=["drums.wav"])
    page.goto(f"{base_url}/projects/locked-drums/transcribe/drums")
    expect(page.locator("#locked-notice")).to_contain_text("Run Tempo Analyze first.")
    assert _marker_state(page, "drums") == "locked"
    assert _marker_state(page, "bass") == "locked"
    page.goto(f"{base_url}/projects/locked-drums/transcribe/bass")
    expect(page.locator("#locked-notice")).to_contain_text("Run Tempo Analyze first.")


def test_drums_page_unlocked_after_analysis(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "unlocked-drums", beats=True, stems=["drums.wav"])
    page.goto(f"{base_url}/projects/unlocked-drums/transcribe/drums")
    expect(page.locator("#locked-notice")).to_have_count(0)
    assert _marker_state(page, "drums") == "ready"


def test_export_url_redirects_to_outputs(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_full_project(projects_root, "export-redirect")
    page.goto(f"{base_url}/projects/export-redirect/export")
    page.wait_for_url(f"{base_url}/projects/export-redirect/outputs")
    expect(page.locator("#project-sidebar a[data-page=outputs]")).to_have_class(
        re.compile("menu-active")
    )


# ---------------------------------------------------------------------------
# Stale artifacts and deletion
# ---------------------------------------------------------------------------


def _make_stale(proj: Path, relative: str) -> None:
    target = proj / relative
    beats_mtime = (proj / "beats.json").stat().st_mtime
    os.utime(target, (beats_mtime - 100, beats_mtime - 100))


def test_stale_artifact_badge_and_overview_warning(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, projects_root = e2e_server
    proj = _seed_full_project(projects_root, "stale-test")
    _make_stale(proj, "midi/drums.mid")
    page.goto(f"{base_url}/projects/stale-test/transcribe/drums")
    row = page.locator("li[data-artifact='drums.mid']")
    expect(row.locator(".badge-warning")).to_have_text("stale")
    assert _marker_state(page, "drums") == "stale"
    page.goto(f"{base_url}/projects/stale-test")
    expect(page.locator("#stale-warning")).to_be_visible()
    expect(page.locator("li[data-step=drums] .badge")).to_have_attribute("data-state", "stale")
    # Fresh bass.mid is not stale
    page.goto(f"{base_url}/projects/stale-test/transcribe/bass")
    expect(page.locator("li[data-artifact='bass.mid'] .badge-warning")).to_have_count(0)


def test_no_stale_warning_for_fresh_project(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_full_project(projects_root, "fresh-test")
    page.goto(f"{base_url}/projects/fresh-test")
    expect(page.locator("#stale-warning")).to_have_count(0)


def test_delete_artifact_removes_row_and_file(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    proj = _seed_full_project(projects_root, "artifact-delete")
    page.on("dialog", lambda d: d.accept())
    page.goto(f"{base_url}/projects/artifact-delete/transcribe/drums")
    row = page.locator("li[data-artifact='drums.mid']")
    expect(row).to_be_visible()
    row.locator("form button[type=submit]").click()
    page.wait_for_url(f"{base_url}/projects/artifact-delete/transcribe/drums")
    expect(page.locator("li[data-artifact='drums.mid']")).to_have_count(0)
    assert not (proj / "midi" / "drums.mid").exists()
    assert (proj / "midi" / "bass.mid").exists()


def test_delete_artifact_from_outputs_returns_to_outputs(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, projects_root = e2e_server
    proj = _seed_full_project(projects_root, "outputs-delete")
    page.on("dialog", lambda d: d.accept())
    page.goto(f"{base_url}/projects/outputs-delete/outputs")
    page.locator("li[data-artifact='bass.mid'] form button[type=submit]").click()
    page.wait_for_url(f"{base_url}/projects/outputs-delete/outputs")
    expect(page.locator("li[data-artifact='bass.mid']")).to_have_count(0)
    assert not (proj / "midi" / "bass.mid").exists()


def test_delete_artifact_dismissed_keeps_file(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    proj = _seed_full_project(projects_root, "artifact-keep")
    page.on("dialog", lambda d: d.dismiss())
    page.goto(f"{base_url}/projects/artifact-keep/outputs")
    page.locator("li[data-artifact='bass.mid'] form button[type=submit]").click()
    expect(page.locator("li[data-artifact='bass.mid']")).to_be_visible()
    assert (proj / "midi" / "bass.mid").exists()


# ---------------------------------------------------------------------------
# HTMX interactions (with mocked backend)
# ---------------------------------------------------------------------------


def test_analyze_success_swaps_result(
    page: Page, e2e_server: tuple[str, Path], mock_processing: None
) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "analyze-htmx", stems=["drums.wav"])
    page.goto(f"{base_url}/projects/analyze-htmx/tempo")
    page.click("form[hx-post*='tempo/analyze'] button[type=submit]")
    expect(page.locator("#analyze-result")).to_contain_text("120.00 BPM", timeout=10_000)


def test_analyze_updates_header_and_sidebar_without_reload(
    page: Page, e2e_server: tuple[str, Path], mock_processing: None
) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "analyze-oob", stems=["drums.wav"])
    page.goto(f"{base_url}/projects/analyze-oob/tempo")
    page.evaluate("window.__marker = 'same-document'")
    expect(page.locator("#project-beats .badge")).to_have_count(0)
    assert _marker_state(page, "drums") == "locked"
    page.click("form[hx-post*='tempo/analyze'] button[type=submit]")
    expect(page.locator("#project-beats")).to_contain_text("120.00 BPM", timeout=10_000)
    expect(page.locator("#project-sidebar a[data-page=drums] [data-state=ready]")).to_be_attached()
    assert page.evaluate("window.__marker") == "same-document"


def test_analyze_error_shows_alert(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    # Fake stem bytes are not valid audio — the real analyzer will error
    _seed_project(projects_root, "analyze-error", stems=["drums.wav"])
    page.goto(f"{base_url}/projects/analyze-error/tempo")
    page.click("form[hx-post*='tempo/analyze'] button[type=submit]")
    page.locator("#analyze-result .alert-error").wait_for(state="visible", timeout=10_000)
    expect(page.locator("#analyze-result .alert-error")).to_be_visible()


def test_drums_success_shows_result(
    page: Page, e2e_server: tuple[str, Path], mock_processing: None
) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "drums-ok", beats=True, stems=["drums.wav"])
    page.goto(f"{base_url}/projects/drums-ok/transcribe/drums")
    page.locator("form[hx-post*='transcribe/drums'] input[type=checkbox][name=files]").first.check()
    page.click("form[hx-post*='transcribe/drums'] button[type=submit]")
    page.locator("#drums-result .alert-success").wait_for(state="visible", timeout=10_000)
    expect(page.locator("#drums-result .alert-success")).to_be_visible()


def test_drums_run_updates_artifacts_and_sidebar_without_reload(
    page: Page, e2e_server: tuple[str, Path], mock_processing: None
) -> None:
    base_url, projects_root = e2e_server
    proj = _seed_project(projects_root, "drums-oob", beats=True, stems=["drums.wav"])
    page.goto(f"{base_url}/projects/drums-oob/transcribe/drums")
    page.evaluate("window.__marker = 'same-document'")
    expect(page.locator("#artifacts-drums li[data-artifact]")).to_have_count(0)
    assert _marker_state(page, "drums") == "ready"
    page.locator("form[hx-post*='transcribe/drums'] input[type=checkbox][name=files]").first.check()
    page.click("form[hx-post*='transcribe/drums'] button[type=submit]")
    expect(page.locator("#artifacts-drums li[data-artifact='drums_gm.mid']")).to_be_visible(
        timeout=10_000
    )
    expect(page.locator("#project-sidebar a[data-page=drums] [data-state=done]")).to_be_attached()
    assert page.evaluate("window.__marker") == "same-document"
    assert (proj / "midi" / "drums_gm.mid").exists()


def test_bass_success_shows_result(
    page: Page, e2e_server: tuple[str, Path], mock_processing: None
) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "bass-ok", beats=True, stems=["bass.wav"])
    page.goto(f"{base_url}/projects/bass-ok/transcribe/bass")
    page.click("form[hx-post*='transcribe/bass'] button[type=submit]")
    page.locator("#bass-result .alert-success").wait_for(state="visible", timeout=10_000)
    expect(page.locator("#bass-result .alert-success")).to_be_visible()


def test_bass_run_updates_artifacts_and_sidebar_without_reload(
    page: Page, e2e_server: tuple[str, Path], mock_processing: None
) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "bass-oob", beats=True, stems=["bass.wav"])
    page.goto(f"{base_url}/projects/bass-oob/transcribe/bass")
    assert _marker_state(page, "bass") == "ready"
    page.click("form[hx-post*='transcribe/bass'] button[type=submit]")
    expect(page.locator("#artifacts-bass li[data-artifact='bass.mid']")).to_be_visible(
        timeout=10_000
    )
    expect(page.locator("#project-sidebar a[data-page=bass] [data-state=done]")).to_be_attached()


def test_drums_filename_includes_kit(
    page: Page, e2e_server: tuple[str, Path], mock_processing: None
) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "drums-kit", beats=True, stems=["drums.wav"])
    page.goto(f"{base_url}/projects/drums-kit/transcribe/drums")
    page.locator("form[hx-post*='transcribe/drums'] input[type=checkbox][name=files]").first.check()
    page.select_option("form[hx-post*='transcribe/drums'] select[name=kit]", "bfd3")
    page.click("form[hx-post*='transcribe/drums'] button[type=submit]")
    expect(page.locator("#drums-result")).to_contain_text("drums_bfd3.mid", timeout=10_000)
    expect(page.locator("#artifacts-drums li[data-artifact='drums_bfd3.mid']")).to_be_visible()


# ---------------------------------------------------------------------------
# Outputs / export
# ---------------------------------------------------------------------------


def test_outputs_page_renders_export_form(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_full_project(projects_root, "export-ui")
    page.goto(f"{base_url}/projects/export-ui/outputs")
    expect(page.get_by_role("heading", name="Export", exact=True)).to_be_visible()
    expect(page.locator("text=Warped stems (1 file(s))")).to_be_visible()
    expect(page.locator("text=MIDI files (2 file(s))")).to_be_visible()
    expect(page.locator("input[name=include_warped]")).to_be_checked()
    expect(page.locator("input[name=include_midi]")).to_be_checked()
    expect(page.locator("#artifacts-tempo li[data-artifact='drums_120bpm.wav']")).to_be_visible()
    expect(page.locator("#artifacts-drums li[data-artifact='drums.mid']")).to_be_visible()
    expect(page.locator("#artifacts-bass li[data-artifact='bass.mid']")).to_be_visible()


def test_export_copies_files(page: Page, e2e_server: tuple[str, Path], tmp_path: Path) -> None:
    base_url, projects_root = e2e_server
    _seed_full_project(projects_root, "export-copy")
    dest = tmp_path / "daw-export"
    page.goto(f"{base_url}/projects/export-copy/outputs")
    page.fill("input[name=destination]", str(dest))
    page.click("form[hx-post$='/outputs/export'] button[type=submit]")
    page.locator("#export-result .alert-success").wait_for(state="visible", timeout=10_000)
    expect(page.locator("#export-result .alert-success")).to_be_visible()
    assert (dest / "drums.mid").exists()
    assert (dest / "bass.mid").exists()
    assert (dest / "drums_120bpm.wav").exists()


def test_export_midi_only(page: Page, e2e_server: tuple[str, Path], tmp_path: Path) -> None:
    base_url, projects_root = e2e_server
    _seed_full_project(projects_root, "export-midi-only")
    dest = tmp_path / "midi-only"
    page.goto(f"{base_url}/projects/export-midi-only/outputs")
    page.fill("input[name=destination]", str(dest))
    page.uncheck("input[name=include_warped]")
    page.click("form[hx-post$='/outputs/export'] button[type=submit]")
    expect(page.locator("#export-result .alert-success")).to_be_visible(timeout=10_000)
    assert (dest / "drums.mid").exists()
    assert not (dest / "drums_120bpm.wav").exists()


# ---------------------------------------------------------------------------
# Theme switcher
# ---------------------------------------------------------------------------


def test_theme_switcher_changes_attribute(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    page.select_option("#theme-switcher", "synthwave")
    theme = page.evaluate("document.documentElement.getAttribute('data-theme')")
    assert theme == "synthwave"


def test_theme_persists_in_localstorage(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    page.select_option("#theme-switcher", "retro")
    stored = page.evaluate("localStorage.getItem('ia-theme')")
    assert stored == "retro"


def test_github_link_in_navbar(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(base_url)
    link = page.locator(".navbar a#github-link")
    expect(link).to_be_visible()
    expect(link).to_have_attribute(
        "href", "https://github.com/Hai-Fai-Solutions/infamous-audio-skills"
    )


def test_github_link_on_project_page(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "github-proj")
    page.goto(f"{base_url}/projects/github-proj")
    link = page.locator(".navbar a#github-link")
    expect(link).to_be_visible()
    expect(link).to_have_attribute(
        "href", "https://github.com/Hai-Fai-Solutions/infamous-audio-skills"
    )


def test_theme_switcher_on_project_page(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    _seed_project(projects_root, "theme-proj")
    page.goto(f"{base_url}/projects/theme-proj/tempo")
    page.select_option("#theme-switcher", "synthwave")
    assert page.evaluate("document.documentElement.getAttribute('data-theme')") == "synthwave"
    assert page.evaluate("localStorage.getItem('ia-theme')") == "synthwave"
    page.locator("#project-sidebar a[data-page=files]").click()
    page.wait_for_url(f"{base_url}/projects/theme-proj/files")
    assert page.evaluate("document.documentElement.getAttribute('data-theme')") == "synthwave"


def test_settings_link_opens_settings_page(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, projects_root = e2e_server
    page.goto(base_url)
    page.click("#settings-link")
    page.wait_for_url(f"{base_url}/settings")
    expect(page.get_by_role("heading", name="Settings")).to_be_visible()
    expect(page.locator("input[name=projects_root]")).to_have_value(str(projects_root))


def test_settings_change_projects_folder(
    page: Page, e2e_server: tuple[str, Path], tmp_path: Path
) -> None:
    base_url, projects_root = e2e_server
    new_root = tmp_path / "moved-projects"
    page.goto(f"{base_url}/settings")
    try:
        page.fill("input[name=projects_root]", str(new_root))
        page.click("#settings-storage button[type=submit]")
        expect(page.locator("#settings-result .alert-success")).to_contain_text(str(new_root))
        assert new_root.is_dir()
        page.goto(base_url)
        page.fill("input[name=name]", "in-new-root")
        page.click("button[type=submit]")
        page.wait_for_url(f"{base_url}/projects/in-new-root")
        assert (new_root / "in-new-root").is_dir()
    finally:
        page.request.post(f"{base_url}/settings", form={"projects_root": str(projects_root)})


def test_settings_rejects_relative_folder(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    page.goto(f"{base_url}/settings")
    page.fill("input[name=projects_root]", "relative/dir")
    page.click("#settings-storage button[type=submit]")
    expect(page.locator("#settings-result .alert-error")).to_contain_text("absolute")


def test_settings_choose_button_fills_path(
    page: Page, e2e_server: tuple[str, Path], tmp_path: Path
) -> None:
    from unittest.mock import patch

    from infamous_audio.ui import app as ui_app

    base_url, _ = e2e_server
    chosen = tmp_path / "from-picker"
    page.goto(f"{base_url}/settings")
    with patch.object(ui_app, "pick_folder", return_value=chosen):
        page.click("#pick-folder")
        expect(page.locator("input[name=projects_root]")).to_have_value(str(chosen))


def test_settings_choose_button_reports_unavailable(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    from unittest.mock import patch

    from infamous_audio.ui import app as ui_app
    from infamous_audio.ui.folder_picker import PickerUnavailable

    base_url, projects_root = e2e_server
    page.goto(f"{base_url}/settings")
    with patch.object(ui_app, "pick_folder", side_effect=PickerUnavailable("no dialog.")):
        page.click("#pick-folder")
        expect(page.locator("#pick-error")).to_contain_text("Type the path instead")
    expect(page.locator("input[name=projects_root]")).to_have_value(str(projects_root))


def test_export_choose_button_fills_and_registers_destination(
    page: Page, e2e_server: tuple[str, Path], e2e_app: FastAPI, tmp_path: Path
) -> None:
    from unittest.mock import patch

    from infamous_audio.ui import app as ui_app

    base_url, projects_root = e2e_server
    _seed_full_project(projects_root, "export-pick")
    page.goto(f"{base_url}/projects/export-pick/outputs")
    chosen = tmp_path / "picked-export"
    chosen.mkdir()
    with patch.object(ui_app, "pick_folder", return_value=chosen):
        page.click("#pick-export-folder")
        expect(page.locator("input[name=destination]")).to_have_value(str(chosen))
    assert os.path.realpath(chosen) in e2e_app.state.picked_export_roots


def test_export_rejects_destination_outside_allowed_roots(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, projects_root = e2e_server
    _seed_full_project(projects_root, "export-reject")
    page.goto(f"{base_url}/projects/export-reject/outputs")
    page.fill("input[name=destination]", "/etc/infamous-audio-test")
    page.click("form[hx-post$='/outputs/export'] button[type=submit]")
    expect(page.locator("#export-result")).to_contain_text("outside the allowed export folders")
