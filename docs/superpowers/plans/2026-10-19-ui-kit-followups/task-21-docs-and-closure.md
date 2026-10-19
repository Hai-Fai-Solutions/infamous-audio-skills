# Task 21 — M15 and closure: spec amendments, doc drift, the closure table

> Task 21 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** all · **Can run in parallel with:** nothing (round 8) · **Shared files:** documents only
> **Only documents change** — if you find a code defect, report it; do not fix it here.

**The gaps (M15).** `ARCHITECTURE.md:97–101` cites `EDITOR-SPIKE.md` for the timer defect (it is only in
`shared-constraints.md`); `ARCHITECTURE.md` says nothing about Vizia needing the process main thread on macOS
(spec §6 defers it to sub-project 4) nor the U2 outcome (floating generic panel in v1); spec §7 still says
tokens live "on `:root`" (code and plan are class-scoped) and "F5 reloads in debug builds" (V4: all builds);
spec §3 attributes the dropped-widget guarantee to `GestureTracker` (it is `Controller::drop`); 0 of 154
checkboxes of the original plan are ticked (the ledger is the record).

**Files:**
- Modify: `docs/superpowers/specs/2026-10-16-ui-kit-design.md`, `ARCHITECTURE.md`
- Modify: `docs/superpowers/plans/2026-10-16-ui-kit/README.md` (a note, not 154 ticks), `…/EDITOR-SPIKE.md` (timer rule pointer)
- Modify: `docs/superpowers/reviews/2026-10-19-subproject-3-ui-kit-widget-code-review.md` (closure table, appended)
- Create: `docs/superpowers/plans/2026-10-19-ui-kit-followups/api-inventory.md` is **already there** from Task 0 — append the final state
- Modify: `docs/superpowers/plans/2026-10-18-app-shell/README.md` (prerequisites: the new type shapes)

- [ ] **Step 1: Verify before writing.** For each claim you are about to put in a document, check it against
the merged code (`git grep`, `cargo doc`). Docs that describe code which does not exist are the bug this task
fixes; do not create new ones.

- [ ] **Step 2: Spec amendments** (add a dated "Amendments after the 2026-10-19 review" section and fix the
inline text): §5 — the vertical meter is deferred to sub-project 5; bipolar arc, `show_value`, `spacer` and the
meter range are delivered (and the bipolar arc draws from the centre only for symmetric ranges — Task 14);
§7 — tokens are class-scoped (`ThemeId::class()`), F5 reloads in all builds; §3 — `Controller::drop` closes
an open gesture, `GestureTracker` pairs effects; §10 — `BindingFailure` carries `param_id`, `widget`, `phase`;
new decisions D1–D9 of this plan, one line each, referencing the README.

- [ ] **Step 3: `ARCHITECTURE.md`.** Replace the timer paragraph with the real rule and its remedy ("use
`gui::Ticker`; never `add_timer`", and the upstream status: draft, **not filed** unless the user has filed
it); add that Vizia on macOS needs the process main thread (spec §6) next to the existing plugin-main-thread
rule; record the U2 outcome; list `ParamBinding`'s read-your-writes rule and `binding::conformance::check`.

- [ ] **Step 4: Closure table in the review.** Append "Closure (date)" with one row per finding: id → task →
commit hash (from the ledger) → status `fixed | accepted | deferred`. Required accepted/deferred rows: P4
(per-tick allocation), P5 (Shift re-anchor, pinned by a test), P9, P10, the vertical meter (deferred),
`BindingError::Gesture(String)` allocation, `ParamKind::Choice(Vec<String>)` clone. Required "Not verified"
carry-over: everything under the review's "Not verified" that this plan did not change — visual/interactive
checks, macOS/Wayland/fractional scaling, a real binding, plugin-editor threading and the per-open signal
leak, assistive-technology runs, CI never executed on a runner, the Skia download integrity.

- [ ] **Step 5: Plan hygiene.** Original plan README: add a note "checkboxes were not ticked; `LEDGER.md` and
the follow-ups ledger are the record". Do not tick them.

- [ ] **Step 6: App-shell prerequisites.** In the app-shell README's prerequisites list the new shapes from the
"Sub-project 4 / 5 gates" table of this plan's README, as the sub-project 2 closure did.

- [ ] **Step 7: Open items for the user** (end of your report, not in a file): whether to file the upstream
draft (Task 7), where a Skia mirror would live (Task 3), the date to flip `continue-on-error` (Task 3), and
whether to merge `feat/ui-kit-followups` into `design/rust-rewrite`.

- [ ] **Step 8: Commit**

```bash
git add docs ARCHITECTURE.md
git commit -m "docs(ui-kit): close the widget review — spec amendments, architecture rules, closure table"
```
