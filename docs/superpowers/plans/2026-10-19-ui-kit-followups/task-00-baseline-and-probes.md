# Task 0 — branch, baseline, re-probe the source-read claims

> Task 0 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** nothing · **Can run in parallel with:** nothing (round 1) · **Shared files:** none (documents only)

**Why.** The review read Vizia's source for V1–V5 but did not run them. Later tasks build on those claims, so
the orchestrator-run Task 0 confirms or corrects them *before* anything is built, and records the baseline
test counts that every later task compares against.

**Files:**
- Create: branch `feat/ui-kit-followups`
- Create: `docs/superpowers/plans/2026-10-19-ui-kit-followups/api-inventory.md` (answers V1–V5, baseline counts)
- Modify: `LEDGER.md` is **not** touched by the worker; report the answers instead.

- [ ] **Step 1: Create the branch**

```bash
cd /home/chris/develop/hai-fa-solutions/infamous-audio-skills
git switch design/rust-rewrite && git status --short     # must be clean
git switch -c feat/ui-kit-followups
```

If `design/rust-rewrite` has moved, note the head hash in your report; the review was written at `2aaba24`.

- [ ] **Step 2: Baseline**

```bash
export CARGO_TARGET_DIR=/home/chris/develop/hai-fa-solutions/infamous-audio-skills-wt/target
cargo test -p infamous-ui-kit 2>&1 | grep "test result"
cargo test -p infamous-ui-kit --no-default-features 2>&1 | grep "test result"
cargo clippy -p infamous-ui-kit --all-targets -- -D warnings
cargo xtask arch-check
```

Expected: 123 + 6 tests with `gui`, 96 + 6 without; clippy and arch-check clean. Record the counts. If they
differ, record the real numbers; later tasks compare against *these*.

- [ ] **Step 3: Re-probe V1, V2, V4, V5 in the registry source**

Locate the vendored crates (`cargo metadata --format-version 1 | grep -o '"manifest_path":"[^"]*vizia_core[^"]*"'`).
For each fact in `shared-constraints.md` (V1, V2, V4, V5) open the cited lines and write one sentence of what
they actually do, with the real line numbers. If a claim is wrong, say so plainly: a later task depends on it
(V1 → Task 11, V2 → Task 9, V5 → Tasks 9–12).

- [ ] **Step 4: Probe V3 (the one-timer busy loop) by running it**

In your scratchpad (not the repo) create a throw-away crate depending on `vizia_core =0.4.0`
(`default-features = false`), build a headless `Context::default()` as `gui/testing.rs` does, add two timers
with `add_timer` and start both, and drive `cx.modify_timer`/the timer tick path from a thread that is killed
after 2 s. Record: hangs (confirmed) / does not hang (V3 wrong → Task 7 shrinks to the idempotence guard). If a
headless context cannot reach the timer code, say "not reproducible headless" and keep V3 as source-read.

- [ ] **Step 5: Write `api-inventory.md` and commit**

One table row per fact: `V1 … confirmed|corrected|not reproducible — <one sentence> — <file:line>`; then the
baseline counts and the head hash.

```bash
git add docs/superpowers/plans/2026-10-19-ui-kit-followups/api-inventory.md
git commit -m "docs(ui-kit): record the baseline and the re-probed Vizia facts for the follow-ups"
```

Report V1–V5 verdicts in one line each.
