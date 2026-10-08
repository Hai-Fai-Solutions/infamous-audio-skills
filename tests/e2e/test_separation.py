"""Playwright e2e tests for stem separation: consent, install, run, cancel, update, offline.

Everything is real except the separator itself: the helper is ``tests/fake_helper.py`` served
from a local http.server with a signed test manifest (see ``separation_fixtures``).
"""

from __future__ import annotations

import re
import sys

import pytest
from playwright.sync_api import Page, expect

from .separation_fixtures import LICENSE, PROJECT, SeparationEnv

pytestmark = pytest.mark.skipif(
    sys.platform == "win32", reason="the fake helper is a shebang script (macOS/Linux only)"
)

JOB_CARD = '[id^="separation-job-"]'
TIMEOUT = 20_000
KINDS = ("drums", "bass", "vocals", "other")


def _files_page(page: Page, sep: SeparationEnv) -> None:
    page.goto(f"{sep.base_url}/projects/{PROJECT}/files")


def _choose(page: Page, entry: str) -> None:
    """Open the stem's Separate… dropdown and pick an entry."""
    page.get_by_role("heading", name="Project Files").click()  # closes any menu left open
    page.get_by_text("Separate…", exact=True).click()
    page.get_by_role("button", name=entry).click()


def _ready(sep: SeparationEnv) -> None:
    sep.install_now("1.0.0", activate="1.0.0", model=True)


def test_first_use_consent_then_install_then_separate(page: Page, sep: SeparationEnv) -> None:
    sep.hold_helper()
    _files_page(page, sep)

    _choose(page, "Separate into stems")
    consent = page.locator("#separation-consent")
    expect(consent).to_be_visible(timeout=TIMEOUT)
    expect(consent).to_contain_text("Separator 1.0.0")
    expect(consent).to_contain_text("bytes")  # download size
    expect(consent).to_contain_text(f"{sep.site.base}/helper-1.0.0")  # source URL
    expect(consent).to_contain_text(LICENSE)
    expect(consent).to_contain_text(str(sep.separation_dir))  # install location
    expect(consent).to_contain_text(str(sep.models_dir))

    consent.get_by_role("button", name="Cancel").click()
    expect(consent).to_have_count(0)
    assert sep.files_under(sep.separation_dir) == []
    assert sep.files_under(sep.models_dir) == []

    _choose(page, "Separate into stems")
    page.locator("#separation-consent").get_by_role("button", name="Download").click()
    card = page.locator("#separation-install-card")
    expect(card).to_contain_text("Done.", timeout=TIMEOUT)
    expect(card).to_contain_text("installed and activated")
    expect(card).to_contain_text("model htdemucs r1 was installed")

    _choose(page, "Separate into stems")
    job = page.locator(JOB_CARD)
    expect(job).to_have_count(1, timeout=TIMEOUT)
    expect(job.locator("progress")).to_be_visible()
    expect(job).to_contain_text("Separate into stems")
    sep.release_gate()
    expect(job).to_contain_text("Done. Created:", timeout=TIMEOUT)
    for kind in KINDS:
        listed = job.locator("li", has_text=re.compile(rf"__htdemucs__{kind}\.wav$"))
        expect(listed).to_have_count(1)

    _files_page(page, sep)
    names = page.locator("#project-files li span.font-mono")
    for kind in KINDS:
        stem = names.filter(has_text=re.compile(rf"^mix__htdemucs__{kind}\.wav$"))
        expect(stem).to_have_count(1)


def test_remove_instrument_appears_in_outputs_mixdowns(page: Page, sep: SeparationEnv) -> None:
    _ready(sep)
    _files_page(page, sep)

    _choose(page, "▸ bass")
    job = page.locator(JOB_CARD)
    expect(job).to_contain_text("Remove bass", timeout=TIMEOUT)
    expect(job).to_contain_text("Done. Created:", timeout=TIMEOUT)
    expect(job).to_contain_text("no_bass.wav")

    page.goto(f"{sep.base_url}/projects/{PROJECT}/outputs")
    expect(page.get_by_role("heading", name="Mixdowns")).to_be_visible()
    row = page.locator("[data-artifact*='no_bass']")
    expect(row).to_have_count(1)
    expect(row).to_contain_text("Mixdown")
    assert (sep.project / "mixdowns" / "mix__htdemucs__no_bass.wav").is_file()


def test_update_banner_appears_after_check_and_old_version_removal_frees_space(
    page: Page, sep: SeparationEnv
) -> None:
    sep.publish("0.8.0", "0.9.0", "1.0.0")
    sep.install_now("0.8.0", "0.9.0", "1.0.0", activate="1.0.0", model=True)
    sep.publish("2.0.0")

    page.goto(f"{sep.base_url}/settings/separation")
    page.get_by_role("button", name="Check for updates").click()
    banner = page.locator("#separation-update-banner")
    expect(banner).to_contain_text("Separator 2.0.0 available, you have 1.0.0", timeout=TIMEOUT)

    banner.get_by_role("button", name="Update").click()
    consent = page.locator("#separation-consent")
    expect(consent).to_contain_text("Separator 2.0.0", timeout=TIMEOUT)
    expect(consent).to_contain_text(f"{sep.site.base}/helper-2.0.0")
    consent.get_by_role("button", name="Download").click()
    expect(page.locator("#separation-install-card")).to_contain_text("Done.", timeout=TIMEOUT)

    page.reload()
    versions = page.locator("#separation-versions")
    expect(versions.locator("li", has_text="2.0.0")).to_contain_text("active", timeout=TIMEOUT)
    for version in ("1.0.0", "0.9.0", "0.8.0"):
        expect(versions.locator("li", has_text=version)).to_have_count(1)

    page.get_by_role("button", name="Remove old versions").click()
    expect(page.locator("#separation-versions")).to_contain_text(
        re.compile(r"Removed 2 old versions, freed [\d,]+ bytes"), timeout=TIMEOUT
    )
    remaining = page.locator("#separation-versions li")
    expect(remaining.filter(has_text="2.0.0")).to_have_count(1)
    expect(remaining.filter(has_text="1.0.0")).to_have_count(1)
    expect(remaining.filter(has_text="0.9.0")).to_have_count(0)
    expect(remaining.filter(has_text="0.8.0")).to_have_count(0)
    on_disk = sorted(
        p.name for p in sep.separation_dir.iterdir() if re.fullmatch(r"\d+\.\d+\.\d+", p.name)
    )
    assert on_disk == ["1.0.0", "2.0.0"]


def test_cancel_running_job_leaves_no_files(page: Page, sep: SeparationEnv) -> None:
    _ready(sep)
    before = sep.files_under(sep.project)
    sep.hold_helper()
    _files_page(page, sep)

    _choose(page, "Separate into stems")
    job = page.locator(JOB_CARD)
    expect(job.locator("progress")).to_be_visible(timeout=TIMEOUT)
    job.get_by_role("button", name="Cancel").click()
    expect(job).to_contain_text("Cancelling…")
    expect(job).to_contain_text("Cancelled. No files were changed.", timeout=TIMEOUT)

    sep.wait_idle()
    assert not list(sep.project.rglob(".separation-work*"))
    assert sep.files_under(sep.project) == before


def test_second_separate_click_while_running_shows_single_card(
    page: Page, sep: SeparationEnv
) -> None:
    _ready(sep)
    sep.hold_helper()
    _files_page(page, sep)

    _choose(page, "Separate into stems")
    expect(page.locator(JOB_CARD)).to_have_count(1, timeout=TIMEOUT)

    _choose(page, "Separate into stems")
    expect(page.locator(JOB_CARD)).to_contain_text(
        "A separation is already running for this project", timeout=TIMEOUT
    )
    expect(page.locator(JOB_CARD)).to_have_count(1)

    sep.release_gate()
    expect(page.locator(JOB_CARD)).to_contain_text("Done. Created:", timeout=TIMEOUT)
    expect(page.locator(JOB_CARD)).to_have_count(1)


def test_offline_mode_makes_no_network_calls(page: Page, sep: SeparationEnv) -> None:
    page.goto(f"{sep.base_url}/settings/separation")
    page.locator("#sep-offline").check()
    page.get_by_role("button", name="Save").click()
    expect(page.locator("#separation-result")).to_contain_text("Settings saved", timeout=TIMEOUT)

    page.get_by_role("button", name="Check for updates").click()
    expect(page.locator("#separation-banner")).to_contain_text(
        "Offline mode is on", timeout=TIMEOUT
    )
    assert sep.site.count() == 0
