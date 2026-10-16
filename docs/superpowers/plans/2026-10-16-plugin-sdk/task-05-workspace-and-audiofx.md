# Task 5 — Workspace wiring and retiring `rust/audiofx`

> This is Task 5 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 5: Workspace wiring and the fate of `rust/audiofx`

**Files:**
- Modify: `Cargo.toml`, `.github/workflows/ci.yml`, `mise.toml`, `.gitignore`, `ARCHITECTURE.md`
- Delete (branch A only): the directory `rust/audiofx`, and `rust/` with it — `rust/` holds
  nothing else, confirm that with `ls rust`, and take the untracked `rust/audiofx/target/` too
- Never touch: `CHANGELOG.md`, `xtask/src/arch.rs`, anything under `docs/` — they mention
  `audiofx` historically (or as a test fixture name) and must keep doing so
- `Cargo.lock` does not change in either branch: `rust/audiofx` was never a member

**Interfaces:**
- Consumes: the repo as Task 0 inventoried it — the `[workspace]` block of `Cargo.toml` with
  `exclude = ["rust/audiofx"]`, the `rust` job of `.github/workflows/ci.yml`, the `rs-check` list
  in `mise.toml`, the `# Rust build artifacts` block in `.gitignore`, and the paragraph after the
  layer table in `ARCHITECTURE.md`. Also the outputs of Tasks 2–4, which are what make the
  decision possible: `crates/dsp/src/compressor`, `crates/dsp/tests/golden/`,
  `crates/mir/src/preset_suggestion.rs`.
- Produces: a member list whose `exclude` is gone (branch A) or untouched (branch B), the
  workspace dependency `nice-plug = { version = "0.4", default-features = false }`, and a
  `ci.yml` / `mise.toml` / `.gitignore` / `ARCHITECTURE.md` quartet that is internally consistent
  with the branch taken.

**Review finding P6 — decide, then move every piece together.** The recovered reference dropped
`cargo test --manifest-path rust/audiofx/Cargo.toml` from *both* `.github/workflows/ci.yml` and
`mise.toml`, and dropped `rust/*/target/` from `.gitignore`, while `rust/audiofx` stayed in the
repository. The algorithm of record then ran in no check at all. There are exactly two correct
end states; the middle is the defect. Pick one branch and apply it as a unit.

**Branch A (recommended) — delete `rust/audiofx`.** Tasks 2 and 4 ported its behaviour into
`crates/dsp/src/compressor` (bit-identical tests plus the golden fixtures of Task 3, captured from
the `v0.11.0` tag) and `crates/mir/src/preset_suggestion.rs`, so a second copy of the algorithm
that CI never runs is worse than no copy. Review task G6 asks for exactly this. The golden capture
script is not a blocker: `crates/dsp/tests/golden/capture_compressor_v0_11_0.sh` exports the crate
with `git archive v0.11.0 rust/audiofx`, i.e. from the tag, so it keeps regenerating fixtures after
the working-tree copy is gone. Six edits, all or nothing:

1. `git rm -r rust` — after `ls rust` shows only `audiofx` — and then `rm -rf rust`: the Step 3
   test run leaves an untracked `rust/audiofx/target/`, which `git rm` does not take with it.
2. `Cargo.toml` — the comment and the `exclude` line.
3. `.github/workflows/ci.yml` — the whole `Test audiofx` step, name line and `run` line.
4. `mise.toml` — the `cargo test --manifest-path rust/audiofx/Cargo.toml` entry of `rs-check`.
5. `.gitignore` — the `rust/*/target/` line.
6. `ARCHITECTURE.md` — the sentence that promises a later split.

**Branch B — keep `rust/audiofx`.** Then items 2–5 of branch A must **not** happen: the crate stays
excluded from the workspace, CI keeps its `Test audiofx` step, `rs-check` keeps running its suite
and `.gitignore` keeps its target directory. Those four lines are one unit; removing any one of
them while the crate exists is P6 again. The only edit is `ARCHITECTURE.md`, whose sentence
"`rust/audiofx` is outside the workspace until it is split into `dsp` and a plugin" is already
false by now — Tasks 2–4 did the `dsp` half. Record the decision instead (Step 3). The cost is
that every commit compiles and tests the old crate as well.

**Both branches:** `mise run rs-check` must be green before the commit. That gate is what proves
the new state is consistent, and it is the same gate every other task of this plan uses.

**What arrives later, so the workspace keeps building.** After this task the member list is
exactly what Task 0 recorded: `crates/domain`, `crates/application`, `crates/dsp`, `crates/units`,
`crates/mir`, `crates/adapters/logging`, `crates/adapters/audio-files`,
`crates/adapters/engine`, `apps/cli`, `xtask`. No new crate joins in this task, and nothing may be
pre-added: a `members` line whose directory does not exist makes `cargo metadata` fail for the
whole workspace, while a dependency line with no consumer hides which task owns it. In order:

- **This task:** `nice-plug = { version = "0.4", default-features = false }` in
  `[workspace.dependencies]`. Nothing consumes it until Task 6, so it stays out of `Cargo.lock`
  and out of `cargo deny` until then. It is declared here rather than in the next slice because
  `shared-constraints.md` assigns workspace dependencies to Task 5, and Tasks 7 and 8 both read
  it as "the `nice-plug` workspace dependency added in Task 5".
- **Task 6:** member `crates/plugin-sdk` and dependency `infamous-plugin-sdk`.
- **Task 7:** member `plugins/compressor` and dependency `infamous-plugin-compressor`.
- **Task 8:** member `plugins/test-fixture` and dependency `infamous-plugin-fixture`.
- **Task 9:** `clack-host = "0.2"`, `clack-extensions` 0.2 with features `clack-host`,
  `audio-ports`, `audio-ports-config`, `latency`, `params`, `state`, and `serde` 1 with `derive`.
- **Task 10:** member `crates/adapters/plugins`, dependency `infamous-adapter-plugins`, and
  `sha2 = "0.10"`.

- [ ] **Step 1: Write the failing tests**

This task changes wiring, not code: there is no Rust test to add, so the failing test is the
acceptance check that encodes P6. Run the block for the branch you are taking — paste it into the
shell, do not save it in the repository.

Branch A:

```bash
#!/bin/sh
set -eu
if [ -d rust/audiofx ]; then echo "FAIL: rust/audiofx still exists"; exit 1; fi
for f in Cargo.toml .gitignore mise.toml .github/workflows/ci.yml ARCHITECTURE.md; do
  if grep -qE 'audiofx|rust/\*/target/' "$f"; then
    echo "FAIL: $f still refers to rust/audiofx"
    exit 1
  fi
done
echo "OK: rust/audiofx is gone from the tree and from every check"
```

Branch B:

```bash
#!/bin/sh
set -eu
if [ ! -d rust/audiofx ]; then echo "FAIL: rust/audiofx is missing"; exit 1; fi
for f in Cargo.toml .gitignore mise.toml .github/workflows/ci.yml; do
  if ! grep -qE 'audiofx|rust/\*/target/' "$f"; then
    echo "FAIL: $f no longer refers to rust/audiofx"
    exit 1
  fi
done
if grep -q 'until it is split' ARCHITECTURE.md; then
  echo "FAIL: ARCHITECTURE.md still promises a split that Tasks 2 and 4 already did"
  exit 1
fi
echo "OK: rust/audiofx is kept and wired into CI, rs-check and .gitignore"
```

- [ ] **Step 2: Run to verify failure**

Run: the branch A check.
Expected: FAIL with `FAIL: rust/audiofx still exists`, exit status 1.

Run: the branch B check.
Expected: FAIL on the last guard with `FAIL: ARCHITECTURE.md still promises a split that Tasks 2
and 4 already did`, exit status 1. The four file guards before it already pass, and they must
still pass after the edit — that is precisely the half of the invariant the reference broke.

- [ ] **Step 3: Implement**

First confirm the precondition of review task G6. Run
`cargo test --manifest-path rust/audiofx/Cargo.toml`, `cargo test -p infamous-dsp` and
`cargo test -p infamous-mir`. All three must pass, and the golden tests of Task 3
(`crates/dsp/tests/golden_compressor.rs`) must be among them. If `rust/audiofx` is already gone,
or the port is not there, this task has partly run or Tasks 2–4 have not — stop and report rather
than guessing. Next run `git grep -n audiofx | grep -v '^docs/'`: every hit must be in
`.github/workflows/ci.yml`, `ARCHITECTURE.md`, `CHANGELOG.md`, `Cargo.toml`, `mise.toml`,
`xtask/src/arch.rs`, or under `rust/audiofx/` itself. Two of the outside files stay as they are:
the changelog is history, and the `audiofx` identifier in `xtask/src/arch.rs` is a synthetic name
inside the test `path_dependency_outside_the_workspace_is_a_violation`, not a dependency on this
crate. Any other hit is a surprise — stop and report it.

**Branch A — the six edits.** Remove the directory, tracked files first and leftovers second:

```bash
git rm -r rust   # the tracked files
rm -rf rust      # plus the untracked target/ the test run of Step 3 just built
```

`Cargo.toml` — delete these two lines between `]` and `[workspace.package]`:

```toml
# The audiofx crate keeps its own maturin/wasm-pack builds until sub-project 2 splits it.
exclude = ["rust/audiofx"]
```

`.github/workflows/ci.yml` — delete this step (and one of the two blank lines around it):

```yaml
      - name: Test audiofx (outside the workspace until sub-project 2)
        run: cargo test --manifest-path rust/audiofx/Cargo.toml
```

`mise.toml` — delete this entry from the `rs-check` list, leaving the commas of its neighbours
intact:

```toml
    "cargo test --manifest-path rust/audiofx/Cargo.toml",
```

`.gitignore` — delete this line from the `# Rust build artifacts` block:

```text
rust/*/target/
```

`ARCHITECTURE.md` — replace the three lines

```markdown
`cargo xtask arch-check` enforces the table in CI; `cargo deny check` enforces the licence
policy (no GPL). `rust/audiofx` is outside the workspace until it is split into `dsp` and a
plugin.
```

with these two:

```markdown
`cargo xtask arch-check` enforces the table in CI; `cargo deny check` enforces the licence
policy (no GPL).
```

**Branch B — one edit.** Replace the same three lines of `ARCHITECTURE.md` with:

```markdown
`cargo xtask arch-check` enforces the table in CI; `cargo deny check` enforces the licence
policy (no GPL). `rust/audiofx` stays outside the workspace as the v0.11.0 algorithm of record;
its port lives in `crates/dsp` and CI runs its suite directly.
```

Leave `Cargo.toml`, `.github/workflows/ci.yml`, `mise.toml`, `.gitignore` and `rust/` untouched.

- [ ] **Step 4: Run to verify they pass**

Run: the branch check from Step 1 again, then `mise run rs-check`.
Expected: the check prints its final `OK:` line and exits 0; `mise run rs-check` is green —
format, clippy, workspace tests, `cargo xtask arch-check` and `cargo deny check`. Branch A
additionally shows no `rust/` directory; branch B additionally still runs `cargo test
--manifest-path rust/audiofx/Cargo.toml` inside `rs-check`.

- [ ] **Step 5: Lint and commit**

Run: `mise run rs-check`.
Expected: green. It is the gate for both branches, and `cargo deny check` inside it covers the
workspace after this change. The commitizen hook runs on commit; never use `--no-verify`.

Branch A:

```bash
git add Cargo.toml .gitignore mise.toml .github/workflows/ci.yml ARCHITECTURE.md
git commit -m "chore(plugins): retire rust/audiofx now that its behaviour lives in crates/dsp"
```

Branch B:

```bash
git add ARCHITECTURE.md
git commit -m "docs(architecture): record why rust/audiofx stays outside the workspace"
```
