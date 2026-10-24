# Task 0 — Verify the repo; Vizia and old-format inventory

> Task 0 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** – · **Can run in parallel with:** none · **Shared files:** none

No product code. Two deliverables: the integration branch exists on a verified base, and
`api-inventory.md` records the facts later tasks build on, each with the file and line it was read
from.

**Files:**
- Create: `docs/superpowers/plans/2026-10-20-waveform-editor/api-inventory.md`
- Modify: this plan's task files, only where a fact below contradicts them (one line each, noted in
  the inventory's "Plan corrections" section)

**Interfaces:**
- Consumes: nothing.
- Produces: `api-inventory.md` with the sections named in Step 3.

- [ ] **Step 1: Stop unless sub-project 4 is merged**

```sh
git fetch --all --prune 2>/dev/null; git log --oneline -1 design/rust-rewrite
git merge-base --is-ancestor feat/app-shell design/rust-rewrite && echo MERGED || echo NOT-MERGED
```

Expected: `MERGED`. If `NOT-MERGED`, STOP and report: "sub-project 4 (feat/app-shell) is not merged
into design/rust-rewrite".

- [ ] **Step 2: Verify the integration branch and run the gate**

The branch `feat/waveform-editor` already exists (created by the orchestrator from
`design/rust-rewrite`); do **not** run `git switch -c`. Verify it and run the gate:

```sh
git rev-parse feat/waveform-editor                         # 97626b9a…, the sub-project-4 merge
git log --oneline -1 design/rust-rewrite
mise run rs-check
mise run desktop-headless
```

Expected: `feat/waveform-editor` is the sub-project-4 merge commit `97626b9`, an ancestor of
`design/rust-rewrite` (which has since advanced with docs-only commits — verify with
`git diff --stat 97626b9..design/rust-rewrite` that only `docs/` files differ), and both gate
commands green. A red gate on the untouched base is a STOP: report it.

- [ ] **Step 3: Write `api-inventory.md`**

Read each source named below and record what it says, with `path:line`. Write only what you read.

```markdown
# Sub-project 5 — API inventory

**Base:** design/rust-rewrite at <hash> · **Vizia:** <git rev from Cargo.lock>

## 1. Vizia custom drawing
- `View::draw(&self, cx: &mut DrawContext, canvas: &Canvas)` — <path:line>
- The path and paint types (`vg::Path`, `vg::Paint`, or `skia_safe` types?) and their import path.
- `DrawContext::bounds()`, `scale_factor()`, `font_color()`, `background_color()`, `border_color()`:
  which return the CSS value of the view (so a token set in CSS reaches the drawing).
- How a view asks to be redrawn after its data changed (`cx.needs_redraw()`?).

## 2. Vizia pointer and wheel input
- `WindowEvent::MouseScroll(x, y)` units (lines or pixels) and sign — <path:line>
- How modifiers are read inside `event` (`cx.modifiers()`), and the names of Ctrl, Cmd, Shift.
- `WindowEvent::MouseDown/Up/Move` coordinates: window-absolute or view-relative.
- `cx.capture()` / `cx.release()` for drags; double-click (`MouseDoubleClick`?).
- What the test `Harness` can route: does `Harness::route` deliver `MouseScroll`? Copy its signature.

## 3. Vizia `Textbox`
- Constructor over a signal (`Textbox::new(cx, value: R)`), `on_submit(cx, value, enter: bool)`
  (the callback is `Fn(&mut EventContext, T, bool)`, value is the parsed `T`), `on_cancel`, `on_blur`
  — <path:line> (`crates/vizia_core/src/views/textbox.rs`).
- How focus is visible to the rest of the app (an event on focus in/out, or `cx.focused()`).
- The use already in `apps/desktop/src/ui/projects.rs` (copy the snippet).

## 4. The desktop shell as built by sub-project 4
- `apps/desktop/src/ui/mod.rs` `build_tree`: the current region layout (copy the `gui::row` block).
- Where the mixer strip's name label is built (`ui/mixer.rs`, `strip_view`). There is **no `M ▾`
  rack selector in sub-project 4** — the rack is always the third shell region (`ui/mod.rs`); the
  `M ▾` effects selector is a Task 19 feature.
- `model::AppModel::apply` and `rebuild` (the arms that a new event must join).
- How the pump hands a `TelemetrySnapshot` to the model, and its playhead field.
- `shortcuts.rs`: the key table and how a key event reaches `UiAction`.

## 5. The old v0.11.0 files (read with `git show v0.11.0:<path>`)
- `regions.json` (`src/infamous_audio/ui/regions.py`): field names and types; that it is a JSON
  array at the project root (`ui/projects.py`).
- What a region's `stems` entries are: `ui/waveform_routes.py` builds lanes with
  `stem=item.stem.name` — confirm it is the **file name with extension** (`drums.wav`).
- `beats.json` (`src/infamous_audio/adapters/audio/beats_json.py`): keys `files`, `sample_rate`,
  `duration`, `median_bpm`, `beats` (seconds, 5 decimals).
- Which beat times the waveform page converted a region with on the "original" source: the raw
  `beats` of `beats.json`, or `smooth_beats(...)`? Read `ui/waveform_routes.py` (the `beats` field of
  the page data) and `ui/static/waveform.js` (`beatToSeconds`). Record the answer and the lines.
- The palette (`PALETTE` in `ui/regions.py`): the eight hex colours in order.

## 6. Names this plan uses (verify each exists, or record the real name)
- `infamous_application`: `JobKind`, `JobOutput`, `JobSpec`, `ExportJob`, `RenderMixRequest`,
  `RenderRequest`, `MixExporter`, `ProjectRepository`, `LegacyPlan`, `SessionHandler::{snapshot,
  commit_edit, apply_project, project_changed, start, runner}` (all `pub(super)`, crate-internal),
  `History::{begin_gesture, end_gesture, in_gesture}` (`pub(crate)`, not exported; `in_gesture`
  exists only on `History`, not on `SessionHandler`), the fakes `FakeJobRunner::run_next`,
  `FakeMixExporter::jobs`, `FakeProjectRepository::{cache_dir_calls, calls}` (`cache_dir` is the
  `ProjectRepository` trait method, not a fake accessor).
- `infamous_dsp::FinalizeMode`, `finalize_gain`.
- `infamous_adapter_engine::OfflineEngine::render` (the public entry). `Voice::restart(start,
  loop_region)` and `StemInput::restart` exist with that signature but are `pub(crate)` inside the
  adapter — not callable from other crates.
- `infamous_adapter_storage::format::FORMAT_VERSION` and `convert::{to_file, from_file, check_supported}`.
- `infamous_adapter_audio_files::FileSourceCache` and the file name of a cache entry (`<key>` plus
  which extension?) — the peak file sits next to it as `<key>.peaks`.

## Plan corrections
(one line per task file you changed, and why)
```

- [ ] **Step 4: Commit**

```sh
git add docs/superpowers/plans/2026-10-20-waveform-editor
git commit -m "docs(waveform-editor): API inventory and verified base for sub-project 5"
```
