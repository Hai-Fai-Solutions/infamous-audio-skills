# Task 23 — M16 (part 1): the old plan's documents say what the code does

> Task 23 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Documentation only; the one code-adjacent edit is a comment in `mise.toml`.
>
> **Depends on:** Tasks 1–22 (the Review Focus mapping refers to tests those tasks add) · **Can run in parallel with:** Task 24 only after this one · **Shared files (append conflicts possible):** `docs/superpowers/plans/2026-10-16-plugin-sdk/{shared-constraints,LEDGER}.md`, `mise.toml`
> **Gates sub-project 4:** no

**The drift (review M16).**
1. The old plan's `shared-constraints.md` Review Focus names tests that do not exist
   (`processing_a_block_allocates_nothing` in the engine, `a_full_parameter_queue_does_not_allocate`,
   `a_first_party_plugin_whose_hash_does_not_match_is_rejected`, `saved_state_restores_the_plugin`, …). A
   reviewer who greps for them finds nothing and concludes the focus is untested.
2. The old `LEDGER.md` rows for Tasks 20 and 21 (and the 2026-10-17 log entries) say the test fixture is
   packaged by default; commit `d8c72bf` (2026-10-18) made that opt-in (`--include-test-fixtures`). The ledger
   is append-only, so the correction is an **erratum entry**, not an edit of the rows.
3. `mise.toml`'s `plugin-validate` comment says `param-fuzz-basic` "crashed clap-validator itself"; the old
   ledger's Task 21 entry says `param-fuzz-basic` *failed* at permutation 9 and that **`param-fuzz-bounds`**
   is the one that then crashed on the validator's own bug (it reuses basic's diagnostic file). The comment
   and the ledger disagree about which of the six excluded tests crashed.

**Files:**
- Modify: `docs/superpowers/plans/2026-10-16-plugin-sdk/shared-constraints.md` (Review Focus lines ~72–95)
- Modify (append only): `docs/superpowers/plans/2026-10-16-plugin-sdk/LEDGER.md` (one erratum entry at the end of the Log)
- Modify: `mise.toml` (the comment inside `[tasks.plugin-validate]`, lines ~47–57)

**Interfaces:** none.

- [ ] **Step 1: Verify every test name you are about to write**

The mapping below was read from the tree at `8e67782` plus the tests added by Tasks 5, 17 and 18 of this plan.
Check each name exists before relying on it (fish):

```fish
for name in a_bundle_that_cannot_be_scanned_is_listed_as_broken a_hanging_helper_is_killed_after_the_timeout a_crashing_helper_is_an_error_not_a_crash a_failing_plugin_passes_audio_through_and_reports_the_failure_once repeated_process_failures_are_counted_and_reported_once_per_batch a_plugin_process_failure_reaches_engine_health processing_with_parameter_changes_never_allocates a_failing_plugin_does_not_allocate_either a_plugin_flooding_output_events_does_not_allocate flushing_changes_while_not_processing_never_allocates a_change_that_does_not_fit_is_left_in_the_queue processing_a_block_allocates_nothing the_plugin_owns_the_value_after_it_is_applied a_restart_request_rebuilds_the_slot_and_keeps_its_state a_rebuild_that_cannot_snapshot_carries_the_current_parameters a_bundle_that_does_not_match_the_manifest_is_broken_and_cannot_be_installed an_installed_copy_that_changed_is_broken a_bundle_that_changes_after_the_scan_is_refused_by_locate a_saved_state_restores_the_parameters_in_a_new_instance
    echo "== $name"; grep -rn "fn $name" crates plugins xtask apps --include='*.rs'
end
```

Every name must print at least one `fn` line. If one prints nothing, a task of this plan renamed it or was
not merged: use the real name (and say so in the ledger note).

- [ ] **Step 2: Rewrite the Review Focus test references**

In `plans/2026-10-16-plugin-sdk/shared-constraints.md` replace the `Test:`/`Tests:` clause of each of the
seven items (keep the item text; the new clauses):

1. `Tests: catalog `a_bundle_that_cannot_be_scanned_is_listed_as_broken`; `ProcessScanner` (`process_scanner.rs`) `a_hanging_helper_is_killed_after_the_timeout`, `a_crashing_helper_is_an_error_not_a_crash`.`
2. `Tests: engine `a_failing_plugin_passes_audio_through_and_reports_the_failure_once` (`clap_lifecycle.rs`), `repeated_process_failures_are_counted_and_reported_once_per_batch` (`clap_engine.rs`); in health: `a_plugin_process_failure_reaches_engine_health` (follow-ups Task 5).`
3. `Tests (`clap_realtime.rs`, host wrapper only): `processing_with_parameter_changes_never_allocates`, `a_failing_plugin_does_not_allocate_either`, `a_plugin_flooding_output_events_does_not_allocate`, `flushing_changes_while_not_processing_never_allocates`; full queue: `a_change_that_does_not_fit_is_left_in_the_queue` (`clap/effect.rs`); the plugin's own code: `processing_a_block_allocates_nothing` in `plugins/compressor/src/plugin.rs` (follow-ups Task 17).`
4. `Test: `the_plugin_owns_the_value_after_it_is_applied` (`clap_params.rs`).`
5. `Tests: `a_restart_request_rebuilds_the_slot_and_keeps_its_state` (`clap_engine.rs`), `a_rebuild_that_cannot_snapshot_carries_the_current_parameters` (`engine.rs`).`
6. `Tests (catalog): `a_bundle_that_does_not_match_the_manifest_is_broken_and_cannot_be_installed`, `an_installed_copy_that_changed_is_broken`, `a_bundle_that_changes_after_the_scan_is_refused_by_locate`.`
7. `Test: `a_saved_state_restores_the_parameters_in_a_new_instance` (`clap_state.rs`).`

Add one sentence under the heading: "Test names were corrected on 2026-10-18 (conformance review M16);
the renamed-or-missing ones are listed in the follow-ups plan's Task 23."

- [ ] **Step 3: Append the ledger erratum**

Append to the end of `plans/2026-10-16-plugin-sdk/LEDGER.md` (after the last Log line; do not touch
existing rows):

```markdown
- 2026-10-18 — Erratum (conformance review M16; follow-ups plan Task 23). (a) The Task 20 row and the
  2026-10-17 Task 20/21 entries say `package-plugins` packages the compressor **and the test fixture** by
  default and that the output folder holds both. Since `d8c72bf` the default packages the shippable set
  only; the fixture needs `--include-test-fixtures`, which the `plugin-validate` mise task passes. (b) The
  Task 21 entry's six dropped fixture tests are `param-fuzz-basic` and `param-fuzz-sample-accurate`
  (fail knob), `param-set-events`, `param-set-no-cookies` and `param-fuzz-modulation` (latency knob), and
  `param-fuzz-bounds` (crashes the validator itself); `mise.toml`'s comment is corrected to match.
  (c) The fixes after Task 21 ("final review": Fix 1–3, L-1…L-6) and the earlier per-task review fixes
  (M1…M6 in code comments — not the numbering of the conformance review) are recorded in
  `docs/superpowers/reviews/2026-10-18-subproject-2-post-plan-fixes.md`.
```

- [ ] **Step 4: Settle the fuzz-test attribution**

If `clap-validator` is installed (`mise x -- clap-validator --version`), establish which test crashes:

```fish
cargo xtask package-plugins --include-test-fixtures
mise x -- clap-validator validate target/release/infamous-test-fixture.clap --include '^param-fuzz-'
```
Read the output: the test that prints the validator's own "This is a bug in the validator" message is the
crash. If it is `param-fuzz-bounds` (as the ledger says), edit the comment in `mise.toml`; if it is
another, put the observed name in both the comment and the erratum above. If the validator cannot be
installed here, edit the comment to follow the ledger and add "(per the 2026-10-17 ledger entry; not
re-run)" — never state it as verified.

Replace the last sentence of the comment inside `[tasks.plugin-validate]`
(`# … and 1 — param-fuzz-basic — crashed clap-validator itself on stale temp state, a validator artifact rather than a fixture failure.`) so the whole count reads:

```toml
    # design, not a regression); and 1 — param-fuzz-bounds — crashes clap-validator itself: it
    # reuses param-fuzz-basic's diagnostic file after that test failed, a validator bug
    # rather than a fixture failure. (param-fuzz-basic and param-fuzz-sample-accurate are the
    # two that fail from the `fail` knob.)
```
and fix the sentence before it so "2 fail from the `fail` knob" names those two tests.

- [ ] **Step 5: Commit**

```bash
mise run rs-check          # nothing but a comment changed; it must still be green
git add docs/superpowers/plans/2026-10-16-plugin-sdk mise.toml
git commit -m "docs(plans): correct the plugin SDK plan's test names, fixture packaging and fuzz attribution"
```
