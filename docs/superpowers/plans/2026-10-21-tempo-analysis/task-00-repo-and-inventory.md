# Task 0 — Verify the repo; inventory of sub-project 5's names; golden environment

> Task 0 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** – · **Can run in parallel with:** none · **Shared files:** none

No product code. The integration branch exists on a verified base; `api-inventory.md` records the
names later tasks use, the Python environment for the goldens, and the rehearsal excerpt.

**Files:**
- Create: `docs/superpowers/plans/2026-10-21-tempo-analysis/api-inventory.md`
- Modify: task files of this plan, only where a fact contradicts them (one line each, listed in the
  inventory's "Plan corrections")

- [ ] **Step 1: Stop unless sub-project 5 is merged**

```sh
git log --oneline -1 design/rust-rewrite
git merge-base --is-ancestor feat/waveform-editor design/rust-rewrite && echo MERGED || echo NOT-MERGED
```

Expected: `MERGED`. Otherwise STOP: "sub-project 5 (feat/waveform-editor) is not merged into
design/rust-rewrite".

- [ ] **Step 2: Ask for the rehearsal excerpt**

STOP and ask the human for the path of a rehearsal excerpt (20–30 s, full band, WAV or FLAC, may be
committed to the repository under the project licence). Record the path and the human's consent to
commit it. Without it, continue with the three synthetic clips only and record that the fourth
golden is missing (Task 1 then skips it and the review lists it).

- [ ] **Step 3: Create the integration branch and run the gate**

```sh
git switch -c feat/tempo-analysis design/rust-rewrite
mise run rs-check
mise run desktop-headless
```

Expected: both green; a red gate on the untouched base is a STOP.

- [ ] **Step 4: Check the golden environment**

```sh
git worktree add /tmp/ia-v0110 v0.11.0
cd /tmp/ia-v0110 && uv run --python 3.11 --with librosa==0.11.0 --with numpy --with soundfile \
  python -c "import librosa, numpy; print(librosa.__version__, numpy.__version__)"
```

Expected: `0.11.0 …`. Record the exact command that worked (Python version, packages) — Task 1
uses it. Remove the worktree afterwards (`git worktree remove /tmp/ia-v0110`).

- [ ] **Step 5: Write `api-inventory.md`**

```markdown
# Sub-project 6a — API inventory

**Base:** design/rust-rewrite at <hash>

## 1. Golden environment
- command: <the uv command of Step 4>
- rehearsal excerpt: <path> (consent to commit: yes/no)

## 2. Sub-project 5 names (path:line for each)
- `infamous_ui_kit::timeline::{Viewport, Drag, DragOutcome, Hit, RegionBox, ticks, format_time}`
- `infamous_ui_kit::gui::{Ruler, RegionBar, Playhead, TimelineEvent, Waveform}`; how `Ruler` builds its tick labels
- `apps/desktop/src/editor.rs`: `EditorState`, `Gesture`, `commands_for`, `sync`, `lane_views`
- `AppModel` fields for regions and waveforms; `TransportView`
- the pump's `Clock` trait and the test clock used in `pump.rs` tests
- `infamous_adapter_storage::format::FORMAT_VERSION` (expected 2) and the `RegionDto` shape
- `FolderRepository::save` — where `plugin-state/` blobs are written; `resolve_inside`
- `JobKind` constants; `SessionHandler::{start_for, request_peaks}` signatures after sub-project 5
- `FileSourceCache` reader API (`open`, `read`, `info`)

## 3. Plan corrections
(one line per task file changed, and why)
```

- [ ] **Step 6: Commit**

```sh
git add docs/superpowers/plans/2026-10-21-tempo-analysis
git commit -m "docs(tempo-analysis): API inventory and verified base for sub-project 6a"
```
