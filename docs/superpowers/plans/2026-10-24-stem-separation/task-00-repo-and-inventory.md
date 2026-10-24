# Task 0 — Verify the repo; inventory; toolchain; licences

> Task 0 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** – · **Can run in parallel with:** – · **Shared files:** none

Nothing is built yet. This task establishes the baseline every later task relies on, and writes
[`api-inventory.md`](api-inventory.md): the real names of the seams the plan borrows. **No
placeholder names survive this task** — if a name in the plan is wrong, correct the plan files.

**Files:**
- Create: `docs/superpowers/plans/2026-10-24-stem-separation/api-inventory.md`
- Modify: the plan's task files where a borrowed name is wrong (same commit)

- [ ] **Step 1: Confirm the branch and the baseline**

```bash
git status --short --branch
git log --oneline -1
rustc --version && cargo --version
mise run rs-check
cargo deny check
```

Expected: a clean tree on `feat/stem-separation` (or `design/rust-rewrite` if 6a/6b are not merged
yet — record which), and `rs-check` green. Note the commit hash: every task's "the code disagrees"
correction is relative to it. If `rs-check` is already red, stop and report — do not start from a
red baseline.

- [ ] **Step 2: Record the toolchain and the machine**

```bash
gh --version; python3 --version
vulkaninfo --summary 2>&1 | head -30 || echo "no vulkaninfo"
lspci 2>/dev/null | grep -Ei 'vga|3d|display' || true
nvidia-smi --query-gpu=name,memory.total --format=csv 2>/dev/null || true
free -g
```

Record: is a Vulkan (or Metal) adapter present, which GPU, how much RAM, whether `gh` is
authenticated (`gh auth status`). Task 2 needs the GPU; Task 1 needs `gh` to publish the asset.

- [ ] **Step 3: Inventory the seams the plan borrows**

Open each file and record the **real** item name, file and line in `api-inventory.md`. Write the
facts, not prose:

```markdown
# API inventory — sub-project 8

Baseline: `feat/stem-separation` at <hash>, `rs-check` green.

## Application seams
- `JobKind`, the existing variants, and `JobKind::new`/`JobKind(&'static str)` — `job_ports.rs:<line>`
- `JobOutput` variants and its derives — `job_ports.rs:<line>`
- `JobEvent` variants; `JobContext` fields and `new` — `job_ports.rs:<line>`
- `JobSpec` fields; `start()` / `start_for()` signatures — `<file>:<line>`
- `JobRunner` trait (`submit`, `poll`, `cancel`) — `<file>:<line>`
- `StemImporter` trait and its two implementors — `job_ports.rs`, `audio-files/src/importer.rs`
- `ImportedStem` fields — `job_ports.rs:<line>`
- `ProjectRepository::{audio_dir, cache_dir, resolve_audio, remove_audio}` — `<file>:<line>`
- `AppError` variants (`NoProject`, `ReadOnly`, `Port`, `Storage`) — `error.rs:<line>`
- `SessionHandler::{new, with_jobs, with_exporter, with_peaks, commit_edit, apply_project}` — `session/mod.rs`
- `InFlight` fields (is `kind` there?) — `session/mod.rs:<line>`
- `SessionHandler::finish` and the three `JobEvent` matches — `session/{}`:<line>
- `Event::StemAdded`, `Event::ProjectChanged`, `Event::JobFinished`, `Event::JobFailed` — `event.rs`
- `Command::CancelJob` and the `kind()` arm — `command.rs:<line>`
- `FakeJobRunner`'s event sink type; how a fake job is submitted in tests — `fakes.rs:<line>`

## Desktop seams
- `Paths` fields and `for_os`/`under`/`sandboxed`/`none`; `XdgDirs` — `apps/desktop/src/paths.rs`
- `Options` fields and `to_bootstrap` — `options.rs`; the `--data-dir` path — `lib.rs`
- `bootstrap::{build, assemble, Parts, Runtime}`; `scan_helper` and `bundled_dir` — `bootstrap.rs`
- `Pump::{new, tick, drain_jobs}`; `AppModel::apply` and its exhaustive arms — `pump.rs`, `model/mod.rs`
- `JobView` fields; where the job row's text is formatted — `model/mod.rs:<line>`, `ui/mod.rs:<line>`
- `AppModel` construction sites (count them) — `model/mod.rs:<line>`
- `StemView`, `StripKey` and **every** construction literal — `model/project.rs`, `model/mod.rs`,
  `ui/mixer.rs`, `ui/region_strip.rs`
- `UiAction` (which file?), `run_action`'s arms, `Screen`, `Signals`, `Ui::{with_model, dialogs,
  select_stem, send}`, `PopupEvent` usage in `ui/toolbar.rs` — `shortcuts.rs`, `ui/{mod,state}.rs`
- The mixer strip's popup/`M ▾` implementation — `ui/mixer.rs:<line>`

## Jobs adapter
- `JobContext::new` and where the events are sent — `adapters/jobs/src/runner.rs:<line>`
- The runner tests' `terminal()` helper — `runner.rs:<line>`

## External
- `demucs-core` commit hash, its `Cargo.toml` (features, burn version), `Demucs::from_bytes`,
  `separate_with_listener`, the listener trait, `StemId::as_str`, `num_chunks`, `warmup`,
  `ModelOptions`' four-stem variant, the device type — from the checkout Task 1 makes
- `ureq` version and its rustls feature; `sha2` (is it already a workspace dep?); `serde_json`;
  `symphonia` feature list used by `audio-files`; `hound`
- `xtask arch-check`'s crate tables

## Workspace
- `[workspace] members` and `default-members` — root `Cargo.toml`
- `deny.toml`'s `allow-git`, licence allow-list
```

If a name in any task file does not exist, **fix that task file now** and say so in the commit.

- [ ] **Step 4: Note the licence and packaging facts**

Record in the same file: `demucs-rs`'s licence (read its `LICENSE`/`Cargo.toml`), Burn's and wgpu's
(both MIT/Apache-2.0), `ureq`'s, the `apps/separate` binary size expectation, and how the AppImage/`.dmg`
is packaged today (`xtask` or CI — record the file). Task 1 needs the checkpoint's licence; that is
its own gate.

- [ ] **Step 5: Commit**

```bash
git add docs/superpowers/plans/2026-10-24-stem-separation/
git commit -m "docs(stem-separation): task 0 — repo baseline, toolchain and API inventory"
```
