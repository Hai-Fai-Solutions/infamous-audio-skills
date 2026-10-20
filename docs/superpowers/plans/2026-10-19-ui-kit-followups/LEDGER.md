# ui-kit follow-ups — progress ledger

One row per task. **Append only** — never rewrite or delete a row; this file is what survives a crash, an
interruption or a context loss. Read it first to find where to resume. **Only the orchestrator writes
here**, after merging a task into `feat/ui-kit-followups` (workers report a one-line note instead), so
parallel workers never conflict on this file.

**Plan:** `docs/superpowers/plans/2026-10-19-ui-kit-followups/`
**Integration branch:** `feat/ui-kit-followups`
**Worktrees:** `../infamous-audio-skills-wt/task-NN` on `feat/ui-kit-followups-task-NN` (shared directory: touch only your own `task-NN` and `target/`)
**Start point:** `design/rust-rewrite` at `2aaba24` or later; never `main`
**Started:** –

Statuses: `pending` · `in-progress` · `done` · `blocked`. To record progress append a line to the **Log**
(task, status, commit, note) — the table is the initial state only.

| Task | Findings | Round | Status | Commit | Note |
|---|---|---|---|---|---|
| 0 | baseline, probes V1–V5 | 1 | pending | | |
| 1 | I4 (harness) | 2 | pending | | |
| 2 | M4, M1 (range) | 2 | pending | | |
| 3 | M11, M14 | 2 | pending | | |
| 4 | M13 | 2 | pending | | |
| 5 | M3, M5, I5b | 3 | pending | | |
| 6 | I5a/c/d | 3 | pending | | |
| 7 | I7 | 3 | pending | | |
| 8 | M6, M7 | 3 | pending | | |
| 9 | I2, I6, M2, M8, I4 (dial) | 4 | pending | | |
| 10 | I6, M2, M8, I4 (slider) | 4 | pending | | |
| 11 | I1, M8, P7 | 4 | pending | | |
| 12 | M8, M9 | 4 | pending | | |
| 13 | M1 (meter), M10, I8 (range) | 5 | pending | | |
| 14 | I3 (dial), I8 (arc, show_value) | 5 | pending | | |
| 15 | I3 (slider) | 5 | pending | | |
| 16 | I3 (toggle, selector) | 5 | pending | | |
| 17 | I8 (spacer) | 6 | pending | | |
| 18 | M12, M6 (install), P2, P3, P6 | 7 | pending | | |
| 19 | D8, M15 (dead_code) | 6 | pending | | |
| 20 | P1, P8 | 6 | pending | | |
| 21 | M15, closure | 8 | pending | | |

## Log

- 2026-10-19 — Task 0 done at 90334b2: integration branch created from design/rust-rewrite@c52a36d; V1/V2/V4/V5 confirmed in registry source, V3 confirmed by running headless probe (exit 124 on timeout), baseline 123+6 / 96+6 tests passing, clippy and arch-check clean.
- 2026-10-19 — Round 2 merged at 977b535: Tasks 1-4 done; counts 138+6 (gui) / 106+6 (headless); fmt, clippy, xtask tests, arch-check, and mise run rs-check all pass. Notes: Task 1 used a window-registered harness root because Context::hovered is pub(crate); Task 2's StepsOutsideRange is unreachable from public stepped() constructor; Task 3 removed the rust job's pull_request-only condition because push:branches:[main] already existed; Task 4 added #[allow(dead_code)] on Layer::ALL for xtask binary.
- 2026-10-19 — Round 3 merged at 622f101: Tasks 5-8 done; counts 166+12 (gui) / 128+12 (headless); fmt, clippy, xtask tests, arch-check, and mise run rs-check all pass. Notes: Task 5 required cargo clean -p infamous-ui-kit to avoid stale theme_contract binaries from parallel Task 8 worktree; Task 6 worktree had leftover uncommitted code from prior session, red step observed via mutation checks instead; Task 6 ConformanceError derive Eq impossible due to f32, kept Debug/PartialEq/thiserror; Task 6 adjusted gui/slider.rs and gui/toggle.rs tests to settle contract; Task 7 idempotence test hangs (V3 busy-loop) instead of assertion failure; Task 7 task list lives in SyncMarker model because visit_entity removes handling model from map; Task 8 changed --ui-warn fill #b86e00 -> #a26200 to reach 4.5:1 contrast, new tokens --ui-on-accent/--ui-on-warn/--ui-accent-text added.
- 2026-10-19 — Round 4 merged at d59963b: Tasks 9-12 done; counts 209+12 (gui) / 141+12 (headless); fmt, clippy, xtask tests, arch-check, and mise run rs-check all pass (note: cached xtask binary in the shared target dir must be rebuilt after removing a worktree — cargo clean -p xtask). Notes: Task 9 scale_factor() returns f32 not f64; mid-drag disable test needs an extra flush (style-bound signal applied at end of flush); Task 10 slider default at 0.5 means midpoint press emits no Set (fixed by starting binding at host 0.25 in tests); Vizia Role::Label name in node.value() not node.label(); Task 12 SelectorError gained NotAChoice and param_panel returns (Handle, Vec<PanelIssue>); Task 12 panel issue path unconstructible through public API (Task 2 validates), asserts SelectorError fallback instead.
- 2026-10-19 — Round 5 merged at 2afbca6: Tasks 13-16 done; counts 243+12 (gui) / 150+12 (headless); fmt, clippy, xtask tests, arch-check, and mise run rs-check all pass. **Decision D10 (user, 2026-10-19): ui-kit may depend on accesskit** (gui-gated, same version vizia_core pins) — Task 4's rule had grouped accesskit* with rendering toolkits and forbidden it in Layer::UiKit, which made Tasks 14-16's ActionRequest handling unnameable (vizia_core re-exports only Action/Live/Role) and untestable. xtask now allows accesskit for Layer::UiKit only; ui-kit-headless guard rejects it alongside vizia/skia. Recorded as a5b1234 + e3221be. Notes: Task 13 hot-test asserts the rising edge (release is wall-clock, ~0s elapsed headlessly); hold-marker overhang at 100% left unverified (needs a display); Task 14 plan fixed in-commit (gui/mod.rs needed for DialModifiers re-export); show_value observed via layout bounds after process_visual_updates (Style.display is pub(crate)); Task 14 concern: Vizia 0.4.0 ArcTrack centre mode renders wrong for value<=0.5 (passes an absolute angle where skia arc_to expects a sweep) — a bipolar dial's lower half would draw a bogus arc; needs a vizia-side fix or an ui-kit-drawn arc before shipping a bipolar range; Task 15 orientation travels via .orientation() handle modifier (AccessNode has no set_orientation, node_builder is pub(crate)); Task 16 segments need a private Segment view (ActionRequest arrives .direct() at the segment, never bubbles); AccessNode has no set_selected but .selected() modifier is mapped onto the node.
- 2026-10-20 — Round 6 merged at 964efc2: Tasks 17, 19, 20 done; counts 256+12 (gui) / 159+12 (headless) / +1 harness_export integration test with test-support; fmt, clippy (default + test-support + headless), xtask tests, arch-check, and mise run rs-check all pass. Notes: Task 17 asserts laid-out bounds rather than computed style (Style.width/height are pub(crate) in vizia_core 0.4); Vizia creates an accesskit node for every entity, so the spacer's node is inert (Role::Unknown) rather than absent; Task 19 widened the public surface deliberately: gui::prelude and gui::backend re-exported because the harness API speaks in Vizia types; Task 20 extracted crate-private input::scalar::Scalar (P1) and narrowed `pub use continuous::*` to an explicit list (P8), keeping SCROLL_PER_NOTCH public because the task's keep-list names it explicitly even though no consumer outside the crate uses it. Environment: the shared target dir served several worktrees and produced three rustc ICEs / stale-binary failures (infamous-plugin-fixture, xtask reading a removed worktree's Cargo.toml, infamous-ui-kit lib test) — all cleared with `cargo clean -p <crate>`; no code defect found.
- 2026-10-20 — Round 7 merged at db6c003: Task 18 done (task commit dbe00c1); counts 260+12 (gui) / 159+12 (headless) / 7+3 gallery; fmt, clippy --workspace --all-features, arch-check, deny, and mise run rs-check all pass; `cargo run -p infamous-gallery -- --seconds 0` exits 2 at argument parsing with no window. Notes: install -> Result<(), ThemeError> (Read/Css), reads the user CSS itself, adds ui-surface to the root, and is atomic; Vizia's CSS parser recovers from rule-level errors, so install's real rejection is an unclosed block — detected with a witness stylesheet in a scratch window; SemiBold dropped (no font-weight rule anywhere), gallery binary 419 840 bytes smaller; gallery gained src/lib.rs with build_gallery(cx, &Options) -> Result<(), BuildError> and every unwrap_or(ValueRange::UNIT) is now ?; close uses Ticker::after plus a wall-clock Instant deadline; OptionsError gained UnknownArgument(String) beyond the plan's three variants.
- 2026-10-20 — Round 8 merged at 0b4cdff: Task 21 done (task commit 461a660) — documents only: spec amendments (dated section plus inline fixes to §3/§5/§7/§10), ARCHITECTURE.md (one-timer rule + gui::Ticker, macOS main thread, U2 outcome, read-your-writes + binding::conformance::check), the review's closure table with a row per finding, the original plan's "checkboxes were never ticked" note, EDITOR-SPIKE.md timer pointer, api-inventory.md final state, and the app-shell prerequisites. Follow-up commit b583efe: theme_contract.rs no longer allow-lists ui-surface (gui::install sets it, so the view scan finds it) and its stale "the composition root's class" comment is gone.
- 2026-10-20 — **Decision D11 (user): Vizia comes from our fork.** `Hai-Fai-Solutions/vizia` branch `fix/arc-track-centre-sweep` (commit `d41f465`) = the commit the crates.io 0.4.0 release was cut from (`51b9fc5`) plus the centred-arc fix. The fix: `ArcTrack`'s centred mode passed the value's absolute angle to `arc_to` where a *sweep* is expected, so a bipolar dial's lower half drew a wildly wrong arc; the geometry moved into a pure `active_arc` helper with six tests, four of which fail against the old behaviour. Upstream `main` was measured and rejected: it pulls skia-bindings 0.99.0, whose feature set (`gl-jpegd-jpege-pdf-svg-textlayout`) has **no** prebuilt release — the download 404s and all of Skia is compiled from source, which CI's 45 minute budget would not survive. The fork branch keeps skia-bindings at 0.93.1, so the prebuilt still downloads and the Cargo.lock diff is 9 insertions / 18 deletions. Our switch to the fork was a 2-line manifest change plus 1 line in deny.toml and no code change at all (the fork branch is the 0.4.0 code, so `add_font_mem` still exists). Locally cargo needed `[net] git-fetch-with-cli = true` because this machine's git config rewrites `https://github.com/` to SSH; CI uses plain anonymous HTTPS. D3 still holds: the `modify_timer` defect is **not** patched in the fork.
