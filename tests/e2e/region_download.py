"""Drive the region "Download…" dialog (``#wf-dl-dialog``) from the e2e tests.

The waveform page replaced the inline source select, embed checkbox and Export button with a
modal dialog that opens from each region's "Download…" button. The dialog remembers the
"Embed markers" choice only when Download is pressed.
"""

from __future__ import annotations

from typing import Literal

from playwright.sync_api import Locator, Page, Response, expect

DIALOG = "#wf-dl-dialog"


def open_dialog(page: Page, item: Locator) -> Locator:
    item.get_by_role("button", name="Download…").click()
    dialog = page.locator(DIALOG)
    expect(dialog).to_be_visible()
    return dialog


def embed_checkbox(dialog: Locator) -> Locator:
    return dialog.get_by_label("Embed markers")


def cancel_dialog(page: Page, dialog: Locator) -> None:
    dialog.get_by_role("button", name="Cancel").click()
    expect(page.locator(DIALOG)).not_to_be_visible()


def download_region(
    page: Page,
    item: Locator,
    *,
    source: str | None = None,
    embed: bool | None = None,
    loops: int | None = None,
    kind: Literal["stems", "mix"] = "stems",
) -> Response:
    """Open the dialog, apply the options, press Download and return the server response.

    ``loops`` sets the Repetitions field, which the dialog only shows for looping regions
    (it defaults to 4 there; 1 is the plain single-pass export).
    """
    dialog = open_dialog(page, item)
    if kind == "mix":
        dialog.get_by_label("Mixdown").check()
    if source is not None:
        dialog.locator("select").select_option(source)
    if embed is not None:
        embed_checkbox(dialog).set_checked(embed)
    repetitions = dialog.locator("input[type=number]")
    if loops is not None and repetitions.is_visible():
        repetitions.fill(str(loops))
    suffix = "/export" if kind == "stems" else "/mixdown"
    with page.expect_response(lambda r: r.url.endswith(suffix)) as info:
        dialog.get_by_role("button", name="Download", exact=True).click()
    return info.value
