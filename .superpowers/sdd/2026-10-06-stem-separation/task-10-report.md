# Task 10 report

RED: tests/test_separation_install_routes.py failed at collection (ModuleNotFoundError: infamous_audio.ui.separation_consent).
GREEN: 22 passed in the new file; full non-e2e suite 1019 passed; ruff check/format clean; mypy --strict clean.

Design: UiContainer gains installer_factory, consents (ConsentRegistry), install_jobs, update_cache (UpdateCache, injectable clock).
All consent/install responses carry HX-Retarget #separation-consent-slot + HX-Reswap innerHTML (single slot in base.html), so no duplicate ids.
Running separation card (Task 6 carry-over) now retargets to #separation-job-<id> with outerHTML.
Existing tests in test_separation_routes.py now switch offline mode on (the stub path now offers a download and would otherwise use the network).

Concerns: the manifest has no changelog field, so the banner has no "what's new" text (Update opens the consent listing). Retarget to a card that is absent from the page (user navigated away) does nothing in htmx.
