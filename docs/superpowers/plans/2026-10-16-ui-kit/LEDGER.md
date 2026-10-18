# ui-kit — Progress Ledger

One row per task; update only your own row's Status/Commit/Note — never rewrite or delete a past
note. Status vocabulary: `pending` / `in-progress` / `done` / `blocked`. This file is what survives
context loss: after any crash, interruption or restart, read it and resume from the first task that
is not `done`.

| Task | Status | Commit | Note |
|---|---|---|---|
| 0 repo-and-api-inventory | done | 32a9d8b | 43/43 API checks PASS; licences BSL-1.0 only; 3 extra unmaintained advisories (RUSTSEC-2026-0370/71/72) need human acceptance at U1 |
| 1 arch-check-rules | done | 3a2a7d8 | 4 new tests; mutation check: `only_plugins_and_apps_may_use_ui_kit` fails when `\| Self::UiKit` is removed from the `Plugin` arm; added missing `plugins/*` row to ARCHITECTURE.md table; review fixes in eac7667 (PluginSdk added to both arrays, Tool assert, gallery-row wording) |
| 2 licence-policy | done | f63ead4 | U1 answered: allow BSL-1.0, ack FIVE unmaintained advisories (RUSTSEC-2025-0057, -2026-0192, -0370, -0371, -0372; last three added 2026-10-18 after Task 0 probe). Task file + shared-constraints already updated. Step 1 probe reproduced exactly BSL-1.0 rejection + the five ids, nothing else. |
| 3 crate-skeleton | done | 5bacc9d | Guard first: failed with cargo 1.99's `cannot specify features for packages outside of workspace` (plan's expected message corrected in this commit); bite-proof passes only with `gui` emptied too (`dep:` rejected for a non-optional dep — plan corrected); `Cargo.lock` (88 new packages: vizia/skia tree) staged with the task commit; `git add` line fixed later (b236bda); guard hardened against `cargo tree` failure (0a7097c) |
| 4 normalized-and-range | done | 53c58de | Red step reproduced the planned errors (`unresolved import 'normalized::Normalized'`, unresolved `range::{RangeError, Scale, ValueRange}`, `cannot find type ...`); green: 10 tests (3 normalized, 7 range); `rs-check` and `ui-kit-headless` exit 0; no plan deviations |
| 5 steps | done | d83f97b | Red step reproduced the planned error (E0433 ``cannot find type `Steps` in this scope``); green: 15 tests (10 from Task 4 + 5 new); `rs-check` and `ui-kit-headless` green; no plan deviations; semantics locked for Task 11: `value(i)` is the plain value of step i, `nearest(plain)` returns the step index (ties to the lower step), `position(i) = i / (len - 1)` even on the dial (U12); review fix landed in 50e0368: `nearest` clamps `plain` into `[first, last]` before the scan (far-out/+inf snap to the last step, NaN to the first; in-range ties still go down), docs cross-referenced, plan snippets synced |
| 6 value-format | done | b155236 | Red step reproduced the planned error (E0433 ``cannot find type `ValueFormat` in this scope``); green: 21 tests, not the planned 20 — Task 5's review fix (50e0368) left 16 tests before these 5, so task-06's expected count was corrected in this commit; `rs-check` and `ui-kit-headless` exit 0; no code deviations. Review follow-up landed in 39e4f5a: C-locale rule and sub-1 Hz guidance documented, kHz boundary and negative-kHz assertions added, plan snippets synced. **Downstream counts fixed:** the +1 from 50e0368 was cascaded through task files 7-22 (task 7 now 28, … task 22 now 96) — a worker whose count is still off by one should fix its own expected count the same way |
| 7 param-binding | done | 4e41f48 | Red step reproduced the planned errors (E0433 ``cannot find type `ParamMeta` in this scope``, plus E0425/E0432 for `MemoryBinding`); green: 28 tests (21 value + 4 meta + 3 memory) as expected; `rs-check` and `ui-kit-headless` exit 0; no plan deviations. Review-focus docs added: the trait doc states host values are ignored mid-gesture (Controller enforces, focus 4) and `ParamMeta::display` documents that its argument is a value-space `range.to_normalized(plain)`, not `Steps::position(i)` |
| 8 effects-gesture-controller | done | 991d004 | Red reproduced the planned errors (E0433 ``cannot find type `GestureTracker` in this scope`` and ``cannot find type `Controller` in this scope``, plus the expected E0425/E0432 superset for `Rc`/`Effect`/`Normalized` while the impls were absent); green: 36 tests (28 + 4 gesture + 4 controller) as planned; `rs-check` and `ui-kit-headless` exit 0; no plan deviations — the Controller takes no clock (the 400 ms wheel idle belongs to the dial model, Task 10) and Focus 1's tests `a_failed_begin_aborts_the_whole_gesture_and_reports_once` + `dropping_mid_gesture_ends_it` both pass |
| 9 shared-input-constants | done | 876b499 | Red step reproduced the planned errors (E0433 ``cannot find type `ControlKey` in this scope``, E0425 ``cannot find function `key_target` in this scope``, plus the expected `Normalized` superset while the impl was absent); green: 40 tests (37 + 3) as expected; `rs-check` and `ui-kit-headless` exit 0. One ride-along: HEAD (a37cf20) was pre-existing `cargo fmt`-unclean in Task 8's `controller.rs` (a `vec![]` literal reflow, cosmetic only, verified by `git stash` + `fmt --check` exit 1 on HEAD) — rustfmt's canonical form included in this commit so rs-check could go green; no test semantics changed |
| 10 dial-model-continuous | done | 0d5db7c | Red reproduced the planned errors (E0433 ``cannot find type `DialModel` in this scope``, E0583 ``file not found for module `mode`/`continuous```), plus the expected E0425/E0432 superset for `DialInput`/`Effect`/`ControlKey`/`Normalized`; green: 49 tests (40 + 9 dial) as planned; `rs-check` and `ui-kit-headless` exit 0; `cargo fmt --all --check` clean; no plan deviations. The model has NO clock: U11's 400 ms wheel idle arrives as the `DialInput::ScrollIdle` input the view sends (Task 17), not an `elapsed`/`now` argument on the model. Bite checks (mutation, reverted): Focus 1 `a_disabled_dial_ignores_input_and_disabling_ends_the_gesture` fails when the disable path swallows the End; Focus 2 `keys_are_complete_gestures_and_clamp_silently` fails when `complete` drops its change guard; Focus 4 `host_values_are_ignored_while_the_user_holds_the_dial` fails when `set_host_value` inverts its gesture guard. Focus 2's `next_and_previous_stop_at_the_ends_without_empty_gestures` belongs to Task 14 (selector), not this task |
| 11 dial-model-stepped | pending | | |
| 12 slider-model | pending | | |
| 13 meter-model | pending | | |
| 14 toggle-and-selector-models | pending | | |
| 15 theme-assets-and-contract | pending | | |
| 16 gui-foundation-and-theme-install | pending | | |
| 17 dial-view | pending | | |
| 18 slider-views | pending | | |
| 19 meter-view | pending | | |
| 20 toggle-view | pending | | |
| 21 selector-view | pending | | |
| 22 layout-and-param-panel | pending | | |
| 23 gallery-app | pending | | |
| 24 ci-and-mise | pending | | Needs human to run CI |
| 25 bundled-fonts | pending | | Needs human decision U3 first (optional) |
| 26 editor-embedding-spike | pending | | Ends with human decision U2 |
