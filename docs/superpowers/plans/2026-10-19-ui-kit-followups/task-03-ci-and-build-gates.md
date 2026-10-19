# Task 3 — M11, M14: CI and `rs-check` gates, `default-members`, the Skia download

> Task 3 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** Tasks 1, 2, 4 · **Shared files:** none (CI, mise, root `Cargo.toml` — no other task edits them in this plan except Task 19's `mise.toml` line)

**The gaps.** (M11a) `rs-check` omits `ui-kit-headless`; the inline CI copy (`ci.yml:80–83`) is weaker than the
mise task — `! cargo tree … | grep …` exits 0 when `cargo tree` itself fails (verified with `bash -e` for a
nonexistent package). (M11c) the macOS gallery smoke has no wall-clock guard. (M11d) the `rust` job runs on
`pull_request` only, so a push to `main` runs no UI build or test. (M11f) `cargo-deny-action@v2` is unpinned
while `mise.toml` pins `cargo-deny 0.20.2`. (M11b/e) the gallery smoke steps are `continue-on-error: true`
and the workflow has never run on a runner. (M14) `skia-bindings` downloads a prebuilt Skia tarball with no
content hash; `gui` is a default feature and `apps/gallery` a default workspace member.

**Decision recorded here (D4).** `continue-on-error` **stays** on the two smoke steps. This task adds a dated
review marker instead of flipping it; flipping is a follow-up after one green run on a real runner.

**Files:**
- Modify: `.github/workflows/ci.yml`, `mise.toml`, root `Cargo.toml`
- Modify: `ARCHITECTURE.md` is **not** touched (Task 21 owns docs)

- [ ] **Step 1: Read the current wiring**

Read `ci.yml` (job `rust`, the deny step, the smoke steps), `mise.toml` (`rs-check`, `ui-kit-headless`), root
`Cargo.toml` `[workspace]`. Check whether CI installs `mise` (`jdx/mise-action`). Check the mise version's
syntax for calling a task from a task list (`{ task = "ui-kit-headless" }`).

- [ ] **Step 2: Prove the current CI step is weak**

```bash
bash -e -c '! cargo tree -p no-such-package --no-default-features | grep -i vizia'; echo "exit=$?"
```

Expected `exit=0` (the bug). Keep this one-liner for the commit body.

- [ ] **Step 3: `rs-check` runs the headless guard**

Add `ui-kit-headless` to the `rs-check` list (so the local gate and CI agree) and make the CI step call the
same task (`mise run ui-kit-headless`) when CI uses mise, otherwise inline the *same two commands* including
the `|| exit 1` form of the mise task. Run `mise run ui-kit-headless` and `mise run rs-check` locally only if
the machine is otherwise idle (rs-check compiles Skia); otherwise run the headless task alone and say so.

- [ ] **Step 4: Workflow hardening**

- Trigger: add `push: branches: [main]` to the workflow `on:` so the `rust` job also runs after a merge to
  `main` (leave the plugin-validate job's `pull_request`-only condition alone).
- macOS smoke: add `timeout-minutes: 5` to the step (step-level; `timeout` is not on macOS runners).
- `cargo-deny`: make CI use the version `mise.toml` pins (`cargo-deny 0.20.2`), by whichever mechanism the
  workflow already uses for other tools — do not leave `@v2` floating.
- Above both smoke steps add a comment: `# REVIEW BY 2026-11-19: remove continue-on-error once this step has passed on a real runner` and
  record the same date in your report (the orchestrator puts it into the ledger).

- [ ] **Step 5: `default-members`**

Add `default-members` to root `[workspace]` listing every member **except** `apps/gallery`. Verify with
`cargo metadata --no-deps --format-version 1 | jq '.workspace_default_members'`. **State the limit in the
commit body:** `--workspace` (used by `rs-check` and the CI test step) still builds the gallery and therefore
Skia; `default-members` only helps bare `cargo build|test|clippy`. Do not claim more.

- [ ] **Step 6: Skia download**

Find where `skia-bindings` keeps the archive it downloads (look in the build script's `OUT_DIR` under the
shared target dir, and `SKIA_BINARIES_URL`/`SKIA_BINARIES_KEY` handling in
`build_support/binary_cache/env.rs`). Write what you found, with paths, as a comment block above the `rust`
job's cache step. If `Swatinem/rust-cache` already covers that directory, say so; if not, add the narrowest
cache step that does. **Do not** create a mirror or change `SKIA_BINARIES_URL`: hosting an archive is an
outward action. Report "needs the user: where should a Skia mirror live, and who verifies its hash?".

- [ ] **Step 7: Verify locally what can be verified**

`actionlint .github/workflows/ci.yml` if installed (else `yamllint` or a Python `yaml.safe_load`); `cargo test
-p infamous-ui-kit --no-default-features`; `mise run ui-kit-headless`. The workflow itself cannot run here —
say "not run on a runner".

- [ ] **Step 8: Commit**

```bash
git add .github/workflows/ci.yml mise.toml Cargo.toml
git commit -m "ci(ui-kit): gate the headless core in rs-check and CI, pin deny, guard the macOS smoke (review M11, M14)"
```
