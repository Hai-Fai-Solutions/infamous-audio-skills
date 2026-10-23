# Task 21 — `desktop`: region strip, export dialog, stem rename

> Task 21 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) and sections 3 and 4 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 17, 20 · **Can run in parallel with:** none · **Shared files:** **D** (`ui/mod.rs`, `ui/state.rs`, `model/mod.rs`, `shortcuts.rs`, `assets/shell.css`), `ui/mixer.rs`, `ui/editor.rs`

The last UI pieces (spec section 6, W13):

1. **Region strip** under the lanes, for the selected region: name (`TextField`), eight colour
   swatches, a "loop" flag (the export default), ⟲ (loop playback over it), one toggle per stem,
   Export…, delete.
2. **Region export dialog** (a modal screen like the others of sub-project 4): Mixdown | Stems,
   repetitions 1–16 (preset 4 for a looping region, else 1), Export. Format, mode, target and
   ceiling come from the export settings.
3. **Stem rename:** double-click a lane name or a mixer strip name → `TextField` → `RenameStem`.
4. **Keys:** Delete removes the selected region; **every shortcut is suspended while a text field
   has focus** (Review Focus 7).

**Files:**
- Create: `apps/desktop/src/region_strip.rs` (headless), `apps/desktop/src/ui/region_strip.rs`, `apps/desktop/src/ui/region_export.rs`
- Modify: `apps/desktop/src/lib.rs`, `apps/desktop/src/model/mod.rs` (`text_focus`), `apps/desktop/src/shortcuts.rs` (`Delete`, suspension)
- Modify: `apps/desktop/src/ui/mod.rs` (`Screen::RegionExport`, `ShellEvent::{RegionStrip(StripMsg), ExportRegion(RegionExportDraft), TextFocus(bool)}`, key mapping for Delete, `TextFieldFocus` → `TextFocus`)
- Modify: `apps/desktop/src/ui/editor.rs` (strip under the lanes, rename in the lane header), `apps/desktop/src/ui/mixer.rs` (rename in the strip header)
- Modify: `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: Task 17 (`TextField`, `TextFieldFocus`), Task 9 (`RegionExportRequest`, `RegionExportKind`, `MAX_REPETITIONS`), Task 18 (`RegionView`, `selected_region`).
- Produces (headless, `region_strip.rs`):
  - `StripMsg::{Rename(String), Colour(u8), Looping(bool), LoopPlayback, ToggleStem(StemId), Delete, OpenExport}`
  - `strip_command(msg: &StripMsg, region: &RegionView, stems: &[StemId]) -> Option<Command>` (`OpenExport` → `None`; the window opens the dialog)
  - `stem_ticked(region: &RegionView, stem: StemId) -> bool` — an empty set shows every stem ticked
  - `RegionExportDraft { pub region: RegionId, pub kind: RegionExportKind, pub repetitions: u8 }` with
    `RegionExportDraft::for_region(&RegionView) -> Self` and
    `request(&self, settings: &ExportSettings) -> Command` (repetitions clamped to `1..=MAX_REPETITIONS`)
- `AppModel.text_focus: bool`
- `KeyName::Delete`; `action_for` returns `None` for every chord while `model.text_focus`, and
  `Run(RemoveRegion(id))` for `Delete` with a selected region

**Toggle rule for the stems** (W10): with an empty set every stem shows ticked. Unticking stem *s*
then sets the set to "all stems but *s*". Ticking the last unticked stem gives the empty set
again (all). Unticking the only ticked stem is refused (`None`): a region always exports something.

- [x] **Step 1: Write the failing tests**

`apps/desktop/src/region_strip.rs`:

```rust
//! What the region strip and the export dialog decide, headless.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use infamous_application::{Command, RegionExportKind};
    use infamous_domain::{AppSettings, LoopRegion, RegionId, StemId};
    use infamous_units::FrameCount;

    use super::*;
    use crate::model::RegionView;

    fn region(stems: &[u32], looping: bool) -> RegionView {
        RegionView {
            id: RegionId(2),
            name: "Verse".into(),
            colour: 1,
            start: FrameCount(100),
            end: FrameCount(200),
            looping,
            stems: stems.iter().map(|s| StemId(*s)).collect(),
        }
    }

    const ALL: [StemId; 3] = [StemId(1), StemId(2), StemId(3)];

    #[test]
    fn an_empty_set_shows_every_stem_ticked() {
        assert!(ALL.iter().all(|s| stem_ticked(&region(&[], false), *s)));
        assert!(!stem_ticked(&region(&[1], false), StemId(2)));
    }

    #[test]
    fn unticking_from_all_keeps_the_others() {
        assert_eq!(
            strip_command(&StripMsg::ToggleStem(StemId(2)), &region(&[], false), &ALL),
            Some(Command::SetRegionStems { region: RegionId(2), stems: BTreeSet::from([StemId(1), StemId(3)]) })
        );
    }

    #[test]
    fn ticking_the_last_one_means_all_again() {
        assert_eq!(
            strip_command(&StripMsg::ToggleStem(StemId(3)), &region(&[1, 2], false), &ALL),
            Some(Command::SetRegionStems { region: RegionId(2), stems: BTreeSet::new() })
        );
    }

    #[test]
    fn the_only_ticked_stem_cannot_be_unticked() {
        assert_eq!(strip_command(&StripMsg::ToggleStem(StemId(1)), &region(&[1], false), &ALL), None);
    }

    #[test]
    fn the_other_strip_messages_become_their_commands() {
        let r = region(&[], false);
        assert_eq!(strip_command(&StripMsg::Rename("Chorus".into()), &r, &ALL),
            Some(Command::RenameRegion { region: RegionId(2), name: "Chorus".into() }));
        assert_eq!(strip_command(&StripMsg::Looping(true), &r, &ALL),
            Some(Command::SetRegionLooping { region: RegionId(2), looping: true }));
        assert_eq!(strip_command(&StripMsg::LoopPlayback, &r, &ALL),
            Some(Command::SetLoop(Some(LoopRegion::new(FrameCount(100), FrameCount(200)).unwrap()))));
        assert_eq!(strip_command(&StripMsg::Delete, &r, &ALL), Some(Command::RemoveRegion(RegionId(2))));
        assert!(matches!(strip_command(&StripMsg::Colour(5), &r, &ALL), Some(Command::SetRegionColour { .. })));
        assert_eq!(strip_command(&StripMsg::Colour(9), &r, &ALL), None, "not a palette colour");
        assert_eq!(strip_command(&StripMsg::OpenExport, &r, &ALL), None);
    }

    #[test]
    fn a_looping_region_presets_four_repetitions() {
        assert_eq!(RegionExportDraft::for_region(&region(&[], true)).repetitions, 4);
        assert_eq!(RegionExportDraft::for_region(&region(&[], false)).repetitions, 1);
    }

    #[test]
    fn the_request_takes_the_export_settings_and_clamps_the_repetitions() {
        let settings = AppSettings::default().export;
        let mut draft = RegionExportDraft::for_region(&region(&[], false));
        draft.kind = RegionExportKind::Stems;
        draft.repetitions = 40;
        let Command::ExportRegion(request) = draft.request(&settings) else { panic!("not an export") };
        assert_eq!(request.repetitions, 16);
        assert_eq!(request.kind, RegionExportKind::Stems);
        assert_eq!((request.format, request.mode), (settings.format, settings.mode));
    }
}
```

`apps/desktop/src/shortcuts.rs` tests:

```rust
    #[test]
    fn shortcuts_are_suspended_while_a_field_has_focus() {
        let mut m = AppModel::new(AppSettings::default());
        m.text_focus = true;
        let space = Chord { code: KeyName::Space, ctrl_or_cmd: false, shift: false };
        assert_eq!(action_for(space, &m), None);
        assert_eq!(action_for(ctrl(KeyName::Z), &m), None);
        let delete = Chord { code: KeyName::Delete, ctrl_or_cmd: false, shift: false };
        m.selected_region = Some(RegionId(4));
        assert_eq!(action_for(delete, &m), None);
        m.text_focus = false;
        assert_eq!(action_for(delete, &m), Some(UiAction::Run(Command::RemoveRegion(RegionId(4)))));
    }

    #[test]
    fn delete_without_a_selected_region_does_nothing() {
        let m = AppModel::new(AppSettings::default());
        let delete = Chord { code: KeyName::Delete, ctrl_or_cmd: false, shift: false };
        assert_eq!(action_for(delete, &m), None);
    }
```

(The module's `the_bound_keys_are_the_ones_the_shortcut_table_names` test in `ui/mod.rs` lists
the bound keys: add `Delete` there and to `key_name`.)

- [x] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-desktop --no-default-features region_strip shortcuts`
Expected: FAIL to compile — `StripMsg`, `RegionExportDraft`, `KeyName::Delete`, `text_focus` not found.

- [x] **Step 3: Implement the headless part**

```rust
use std::collections::BTreeSet;

use infamous_application::{Command, MAX_REPETITIONS, RegionExportKind, RegionExportRequest};
use infamous_domain::{ExportSettings, LoopRegion, RegionColour, RegionId, StemId};

use crate::model::RegionView;

/// What the region strip asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum StripMsg {
    /// A new name was committed.
    Rename(String),
    /// A palette colour was picked.
    Colour(u8),
    /// The export-default loop flag.
    Looping(bool),
    /// Loop playback over the region.
    LoopPlayback,
    /// A stem's toggle was clicked.
    ToggleStem(StemId),
    /// Remove the region.
    Delete,
    /// Open the export dialog.
    OpenExport,
}

/// Whether `stem` shows ticked; an empty set ticks every stem.
pub fn stem_ticked(region: &RegionView, stem: StemId) -> bool {
    region.stems.is_empty() || region.stems.contains(&stem)
}

/// The command a strip message sends, if any.
pub fn strip_command(msg: &StripMsg, region: &RegionView, stems: &[StemId]) -> Option<Command> {
    let id = region.id;
    match msg {
        StripMsg::Rename(name) => Some(Command::RenameRegion { region: id, name: name.clone() }),
        StripMsg::Colour(index) => RegionColour::new(*index).ok().map(|colour| Command::SetRegionColour { region: id, colour }),
        StripMsg::Looping(looping) => Some(Command::SetRegionLooping { region: id, looping: *looping }),
        StripMsg::LoopPlayback => LoopRegion::new(region.start, region.end).ok().map(|l| Command::SetLoop(Some(l))),
        StripMsg::Delete => Some(Command::RemoveRegion(id)),
        StripMsg::OpenExport => None,
        StripMsg::ToggleStem(stem) => {
            let mut ticked: BTreeSet<StemId> = stems.iter().copied().filter(|s| stem_ticked(region, *s)).collect();
            if ticked.contains(stem) {
                if ticked.len() == 1 { return None; }
                ticked.remove(stem);
            } else {
                ticked.insert(*stem);
            }
            let all: BTreeSet<StemId> = stems.iter().copied().collect();
            let set = if ticked == all { BTreeSet::new() } else { ticked };
            Some(Command::SetRegionStems { region: id, stems: set })
        }
    }
}

/// What the export dialog holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionExportDraft {
    /// The region to export.
    pub region: RegionId,
    /// Mixdown or stems.
    pub kind: RegionExportKind,
    /// How many times the region is rendered.
    pub repetitions: u8,
}

impl RegionExportDraft {
    /// The dialog's start for `region`: a mixdown, 4 repetitions when it loops, else 1.
    pub fn for_region(region: &RegionView) -> Self {
        Self { region: region.id, kind: RegionExportKind::Mixdown, repetitions: if region.looping { 4 } else { 1 } }
    }

    /// The command that runs the export with the export settings.
    pub fn request(&self, settings: &ExportSettings) -> Command {
        Command::ExportRegion(Box::new(RegionExportRequest {
            region: self.region,
            kind: self.kind,
            repetitions: self.repetitions.clamp(1, MAX_REPETITIONS),
            format: settings.format,
            mode: settings.mode,
            target_lufs: settings.target_lufs,
            ceiling_db: settings.ceiling_db,
        }))
    }
}
```

`shortcuts.rs`: `KeyName::Delete`; at the top of `action_for`: `if model.text_focus { return None; }`;
the arm `(KeyName::Delete, false, false) => model.selected_region.map(|id| UiAction::Run(Command::RemoveRegion(id))),`.

- [x] **Step 4: Implement the views**

- `ui/region_strip.rs`: an `HStack` (class `region-strip`) bound to the selected region: a
  `TextField` (max 64) whose commit emits `ShellEvent::RegionStrip(StripMsg::Rename(text))`; eight
  swatch buttons (`swatch c0` … `swatch c7`, the active one `active`); a "loop" `Toggle`-style
  button; ⟲; one small toggle per stem with its name (`stem_ticked`); "Export…"; a delete button.
  Hidden when no region is selected.
- `ui/region_export.rs`: the modal screen `Screen::RegionExport` with the two-option selector
  (ui-kit `Selector`, segmented), a repetitions slider 1–16 (ui-kit `labeled_slider` stepped, or a
  − / value / + row if a stepped slider is not at hand), Cancel and Export; Export emits
  `ShellEvent::ExportRegion(draft)` and closes.
- Root: `RegionStrip(msg)` → `strip_command` with the selected region and the stem ids, then
  `ui.send`; `OpenExport` sets `Screen::RegionExport` with `RegionExportDraft::for_region`;
  `ExportRegion(draft)` sends `draft.request(&model.settings.export)`; `TextFieldFocus(f)` from any
  field → `model.text_focus = f`.
- Lane header (`ui/editor.rs`) and mixer strip header (`ui/mixer.rs`): the name label becomes a
  `TextField` on double-click (an `editing: Signal<Option<StemId>>`); commit sends
  `Command::RenameStem { stem, name }` and ends the edit; Esc ends it without a command.

`shell.css`: `.region-strip`, `.swatch` (size 16 px, `border-radius: 8px`), `.swatch.c0` …
`.swatch.c7` with `background-color: var(--ui-region-N)` written out, `.swatch.active` with a
`--ui-focus` border, the dialog's classes following the other screens.

> **Review note (round 3)** — A field that is **destroyed while it has focus** never reports
> focus loss, so Task 21 — not the widget — must clear the suspension:
> - The sequence: a rename commits → the editor rebuilds the strip/lanes → the focused
>   `TextField` entity is removed. Vizia then re-focuses the popped stack entry and queues
>   `FocusOut` at the removed box (`Context::remove` in `vizia_core`), but the entity is
>   detached before the queue drains, so no `TextEvent::EndEdit` — and no
>   `TextFieldFocus(false)` — ever leaves the field: `model.text_focus` stays `true` and every
>   shortcut stays suspended forever. (Harness run in `ui-kit`: after `cx.remove(field)` on a
>   focused field the collected reports are `[true]`, never `[true, false]`.)
> - **Task 21 must reset `text_focus` whenever a field disappears**, not only when
>   `TextFieldFocus(false)` arrives: wherever an edit ends because the view went away — the
>   strip or lanes rebuilt, the selected region changed, the lane header's `editing` signal
>   went back to `None`. That reset is the reliable path; waiting for the widget's report waits
>   for an event Vizia drops. Worth a test beside
>   `shortcuts_are_suspended_while_a_field_has_focus`: suspend, take the field away, and assert
>   a chord acts again.
> - A widget-side `WindowEvent::Destroyed` arm in `TextField` cannot carry this on its own. Vizia
>   *does* hand `Destroyed` to the view while it is still alive, but the
>   `cx.emit(TextFieldFocus(false))` that arm can make is queued against the very entity
>   `Context::remove` is detaching, and the report is dropped with it (verified: still `[true]`
>   with such an arm in place). Only `emit_to(<living ancestor>, …)` would reach a receiver, and
>   that stops at one entity instead of bubbling through the field's ancestors — a widget
>   contract change to agree on first, never a substitute for the reset above.

- [x] **Step 5: Run the tests and walk through it**

Run: `cargo test -p infamous-desktop --no-default-features && cargo test -p infamous-desktop --test css_contract && cargo build -p infamous-desktop`
Expected: PASS.

Manual walkthrough (results into your report): select a region → the strip shows it; rename it
(type a name with spaces — Space types, does not play); press Esc while typing → the old name; pick
a colour → the bar recolours; untick a stem, tick it again → "all"; ⟲ → the loop; Export… → Mixdown
×1 → `exports/<project>-<region>.wav` exists and plays the region; Stems ×4 → one file per ticked
stem, each four times the region long; export twice → the second file is `-2`; Delete with the
region selected → gone, Undo → back; double-click a lane name → rename the stem → the mixer strip
shows the new name; Undo → the old name.

- [x] **Step 6: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): the region strip, region export dialog and stem rename, with shortcuts paused while typing"
```

> **Where the task met the code** (the shared constraints' rule: where the task file and the real
> code disagree, the task file is wrong — corrected here in the same commit):
>
> - **`KeyName::Delete` already existed** — Task 20 added the key, its `key_name` mapping, the
>   `Run(RemoveRegion(id))` arm and the bound-keys test. This task did not duplicate any of it; it
>   only had to keep Delete suspended while a field has the keyboard, which
>   `shortcuts_are_suspended_while_a_field_has_focus` now pins together with Space and Ctrl+Z.
> - **The lane-header rename already existed** in `ui/editor.rs` (double-click → `TextField` →
>   `RenameStem`). This task kept it and moved its commit closure into `ui/widgets.rs` as the shared
>   `rename_commit`, which the mixer strip's name (double-click → `TextField` → `RenameStem`) now
>   uses as well.
> - **`action_for` already took a third `editing_text: bool`** (api-inventory §4, sub-project 4).
>   This task moved that flag into the model — `AppModel.text_focus`, two-argument `action_for`, as
>   the Interfaces above say — and updated api-inventory §4 to match.
> - **No `ShellEvent::TextFocus(bool)`.** The plan's `TextFieldFocus → TextFocus` mapping became the
>   root's own bookkeeping instead: `Root` maps the ui-kit's `TextFieldFocus` (and the plain
>   `TextEvent` of a `Textbox`) straight into `AppModel::set_text_focus`, remembers the entity that
>   claimed the keyboard, and releases the suspension whenever that entity is no longer the one that
>   has the keyboard — the round-3 reset, at the single place chords are decided. A shell event
>   nothing would emit is dead API, and the reset cannot be a *view's* obligation for the very
>   reason the round-3 note gives: the field's own report is dropped with the detached entity.
> - **`RegionExportDraft::for_region` takes the export settings as well** (`for_region(&RegionView,
>   &ExportSettings)`): the dialog offers the *format* (round 13 review: the citation of "spec
>   section 6's last rows" this note used was **wrong** — §6 named no format control; the format
>   selector is now in the spec, §6's dialog row and §7, by the round-13 decision recorded at the
>   end of this file), so the draft carries it, opened from the settings' format; `request()` takes
>   format from the draft and mode, target and ceiling from the settings. The plan's snippet had no
>   format field.
> - **Repetitions use the plan's `− / value / +` row** (Step 4's allowed alternative), with the
>   clamp in the headless `step_repetitions` and again in `RegionExportDraft::request`.
> - The dialog's kind/format/repetition edits live in **panel-local signals** the panel writes
>   itself; only `ExportRegion(draft)` and `CloseScreen` reach the root as events (the plan lists no
>   message for the dialog's own edits either way).
>
> **Round-7's note in `task-09-region-export.md`** (the `end = start + N · len` span overflow of a
> hand-edited region) is an application-layer decision this dialog does not touch: the repetitions
> are bounded to 1…16 here and clamped again by the application at command time; rejecting an
> overflowing span at command time remains Task 9's open decision.

> **Review note (round 12)** — A rename that is **mid-edit is silently reset** by any
> lane-list change: the rows are rebuilt from the model (`Binding` over `signals.lanes`),
> so when a peaks job finishes or a mute/solo toggle rebuilds the row, the open
> `TextField` is destroyed and the label with the *model's* name appears in its place —
> the characters typed so far are lost and the edit ends without a commit. The
> round-12 fix (`focus_open_field` + `Root::release_stale_text_focus`) makes the
> aftermath safe (the keyboard is released, no shortcut stays suspended), but keeping
> an in-flight edit alive across a rebuild — e.g. a lane-row key that reuses the open
> field — is deliberately not part of round 12 and is recorded here as a follow-up.

> **Review note (round 13) — decision: the export dialog keeps its format selector, and
> the spec now says so.** Step 2's "Format, mode, target and ceiling come from the export
> settings" and spec §7's "Format and, for the mixdown, finalise mode = the export
> settings" were both exceeded by the implementation: the dialog offers a `32-bit float |
> 24-bit PCM` selector (`ui/region_export.rs`), and the worker justified it by citing
> "spec section 6's last rows" — a citation the round-13 review checked and found **empty**:
> §6 contains no format control at all. Not a runtime bug (`RegionExportDraft::request`
> fills every field, the draft's format is clamped by nothing because it is a two-value
> enum, and the application re-validates the repetitions at command time), but scope the
> plan and the spec did not grant. The decision, on the record:
>
> - **The selector stays.** The format is the one export value a user reasonably wants
>   per export — a 24-bit PCM deliverable for a client next to a 32-bit float archive —
>   and without it every such export is a round trip through the settings screen that
>   then has to be undone. The dialog's note line already says exactly which values come
>   from the settings ("Mode, loudness target and ceiling come from the export
>   settings."), so the override is honest about what it is.
> - **The spec is amended, not the code**: §6 gains the export-dialog row (kind,
>   repetitions 1–16, file format; mode, target and ceiling stay the settings') and §7's
>   sentence now names the format as the settings' *default* with a per-export override.
>   The implementation was right; its justification was not, and the fix for that is the
>   spec, not a regression of a working, tested control
>   (`ui::region_export::tests::the_selectors_map_their_choice_onto_the_draft`,
>   `region_strip::tests::the_request_takes_the_export_settings_and_clamps_the_repetitions`).
> - **Round 13's other Task-21 findings** are fixed in the same round: the mixer's rename
>   field took the keyboard on the double-click like the lanes' own (`focus_open_field`
>   moved into `ui/widgets.rs`, beside the shared `rename_commit`; the mixer suite now
>   asserts `model.text_focus`), and the Root's region-strip/export glue — the join over
>   `selected_region_view` and `model.strips`, the draft written before the screen, and
>   `draft.request(&model.settings.export)` handed to the pump — is pinned by gui tests
>   through the real `Root`.
