# Task 19 — `desktop`: bottom area with Editor and Rack tabs

> Task 19 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) and section 4 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 18 · **Can run in parallel with:** none · **Shared files:** **D** (`ui/mod.rs`, `ui/state.rs`, `assets/shell.css`)

The window layout of W5: the top area holds the transport and the mixer, the bottom area holds two
tabs — **Editor** (Task 20 fills it) and **Rack** (the existing rack panel, unchanged). Picking a
stem's effects in the mixer (`ShellEvent::SelectStem`) shows the Rack tab. A splitter between the
two areas is not part of this task: the bottom area takes 45 % of the window height, at least
220 px.

**Files:**
- Create: `apps/desktop/src/ui/bottom.rs`
- Modify: `apps/desktop/src/ui/mod.rs` (`build_tree`, `ShellEvent::ShowTab`, the `SelectStem` arm)
- Modify: `apps/desktop/src/ui/state.rs` (`Ui.editor: Rc<RefCell<EditorState>>`, `Signals.bottom_tab`)
- Modify: `apps/desktop/src/editor.rs` (`EditorState::show(tab)`, `EditorState::stem_selected()`)
- Modify: `apps/desktop/src/ui/mixer.rs` (the `M ▾` control of a strip, which opens its effects)
- Modify: `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: Task 18 (`EditorState`, `BottomTab`).
- Produces:
  - `ShellEvent::ShowTab(BottomTab)`
  - `Signals.bottom_tab: Signal<BottomTab>` (written by the heartbeat from `EditorState.tab`)
  - `ui::bottom::build(cx, signals, ui) -> Handle<VStack>` — a tab row (`bottom-tabs`, two buttons
    `bottom-tab`, the active one with class `active`) above a content area that shows the editor
    placeholder (`editor-panel`, an empty `VStack` Task 20 fills) or the existing `rack::build`
  - `EditorState::show(&mut self, tab: BottomTab)`; `EditorState::stem_selected(&mut self)` → `tab = Rack`
  - the mixer strip's `M ▾` button (`strip-effects-open`), which sends `ShellEvent::SelectStem`
    exactly like the strip's name — the `SelectStem` arm opens the Rack tab

- [x] **Step 1: Write the failing tests**

In `apps/desktop/src/editor.rs` tests:

```rust
    #[test]
    fn picking_a_stems_effects_shows_the_rack() {
        let mut e = EditorState::new();
        assert_eq!(e.tab, BottomTab::Editor, "the editor is the default tab");
        e.stem_selected();
        assert_eq!(e.tab, BottomTab::Rack);
        e.show(BottomTab::Editor);
        assert_eq!(e.tab, BottomTab::Editor);
    }
```

In `apps/desktop/tests/css_contract.rs`, run the existing tests: the contract derives
the classes from the view sources and the stylesheet itself (there is no list to
extend); it asserts that every colour is a `--ui-` token and that the rule and view
class sets are equal, and the new rules below use only tokens and only classes the new
views set.

- [x] **Step 2: Run the test to see it fail**

Run: `cargo test -p infamous-desktop --no-default-features picking_a_stems_effects`
Expected: FAIL to compile — `stem_selected` and `show` not found.

- [x] **Step 3: Implement**

`editor.rs`: the two methods.

`ui/state.rs`: `Ui` gets `editor: Rc<RefCell<EditorState>>` (created in `Ui::new`) with
`pub fn editor(&self) -> std::cell::RefMut<'_, EditorState>`; `Signals` gets `bottom_tab`, written in
the same heartbeat that writes the other signals (`Shell::refresh`).

`ui/mod.rs` `build_tree` becomes:

```rust
    gui::column(cx, move |cx| {
        toolbar::build(cx, signals);
        // The row closure captures `ui` by move, so it gets its own clone: the
        // bottom area below still needs `ui` for the rack inside the Rack tab.
        let top_ui = ui.clone();
        gui::row(cx, move |cx| {
            capture_transport.set(transport::build(cx, signals, top_ui.clone()).entity());
            mixer::build(cx, signals, top_ui.clone()).class("shell-region");
        })
        .class("shell-top");
        bottom::build(cx, signals, ui.clone()).class("shell-bottom");
        capture.set(statusbar::build(cx, signals));
    })
```

(Keep the order and the captures exactly as the current code has them; only the rack
moves. The plan's original snippet had the row closure capture `ui` and then used `ui`
again for `bottom::build` — a use after move, which does not compile; the row gets its
own `top_ui` clone.)

Root `event`: `ShellEvent::ShowTab(tab) => self.ui.editor().show(*tab)`, and the `SelectStem` arm
also calls `self.ui.editor().stem_selected()`. No arm refreshes by itself — like every other arm,
the change reaches the views through the heartbeat, whose `Shell::refresh` writes
`EditorState.tab` into `signals.bottom_tab`.

`ui/bottom.rs`:

```rust
//! The bottom area: the Editor and Rack tabs.

use vizia::prelude::*;

use super::state::{Signals, Ui};
use super::{ShellEvent, rack};
use crate::editor::BottomTab;

/// Builds the tab row and the content of the active tab.
pub fn build(cx: &mut Context, signals: Signals, ui: Ui) -> Handle<'_, VStack> {
    VStack::new(cx, move |cx| {
        HStack::new(cx, move |cx| {
            for (tab, title) in [(BottomTab::Editor, "Editor"), (BottomTab::Rack, "Rack")] {
                // This Vizia revision has no `Handle::toggle_class`: the class goes on
                // the button itself through the view context inside its content
                // closure — the pattern `rack.rs` uses inside `gui::row`.
                let active = Memo::new(move |_| signals.bottom_tab.get() == tab);
                Button::new(cx, move |cx| {
                    cx.toggle_class("active", active);
                    Label::new(cx, title)
                })
                .class("bottom-tab")
                .on_press(move |cx| cx.emit(ShellEvent::ShowTab(tab)));
            }
        })
        .class("bottom-tabs");
        let ui = ui.clone();
        Binding::new(cx, signals.bottom_tab, move |cx| {
            match signals.bottom_tab.get() {
                BottomTab::Editor => {
                    VStack::new(cx, |_| {}).class("editor-panel");
                }
                BottomTab::Rack => {
                    rack::build(cx, signals, ui.clone());
                }
            }
        });
    })
}
```

(The plan's original snippet called `.toggle_class("active", …)` on the button's
`Handle` — this Vizia revision has no such method; only `ViewContext::toggle_class`
(`context/mod.rs:537`, `applied: impl Res<bool>`) and `EventContext::toggle_class`
(`event.rs:670`, `applied: bool`) exist, so the class is set inside the button's content
closure as above.)

`shell.css` — `.shell-regions` is **removed** (no view sets it any more), and its row
layout moves to `.shell-top`:

```css
.shell-top { layout-type: row; gap: 8px; width: 1s; height: 1s; min-height: 200px; }
.shell-bottom { layout-type: column; height: 0.82s; min-height: 220px; width: 1s; background-color: var(--ui-panel); }
.bottom-tabs { height: 28px; background-color: var(--ui-surface); }
.bottom-tab { background-color: var(--ui-surface); color: var(--ui-text-dim); }
.bottom-tab.active { background-color: var(--ui-panel); color: var(--ui-text); }
.editor-panel { width: 1s; height: 1s; }
.strip-effects-open { /* the M ▾ button of a strip; sizing, colours from tokens */ }
```

(`1s` / `0.82s` stretch factors give the bottom area about 45 % of the height. The
original snippet gave `.shell-top` only a height — but it replaces `.shell-regions` as
the row that holds the transport and the mixer, so it needs the row layout — and it had
no `.editor-panel` rule, which `css_contract`'s rule↔class test rejects because
`bottom.rs` sets the class. `.strip-effects-open` is the `M ▾` control's rule below.)

`ui/mixer.rs`: the **`M ▾` control** — the walkthrough of this plan clicks "a stem's
effects (M ▾) in the mixer", and api-inventory §4 records that no such control exists
before this task, so this task builds it. It sits under the strip's name and sends the
same event the name sends:

```rust
        // The `M ▾` control: it opens the stem's effects — the Rack tab shows the
        // stem's chain (spec W5).
        let open = Button::new(cx, |cx| Label::new(cx, "M ▾")).class("strip-effects-open");
        open.on_press(move |cx| {
            cx.emit(ShellEvent::SelectStem(id));
        });
```

- [x] **Step 4: Run the tests and look at it**

Run: `cargo test -p infamous-desktop --all-features`
Expected: PASS. *(Round-11 review note, Finding 4, amended by Task 22: the earlier text
ran `--no-default-features` plus `css_contract`, which skipped the `gui-tests`-gated
modules — the `ui/bottom.rs` and `ui/mixer.rs` gui tests only run under `--all-features`,
the same gate `mise run rs-check` uses.)*

Manual walkthrough — **observed 2026-10-22** while implementing this task. The window ran
on the developer's Wayland session as
`infamous-audio-desktop --fake-audio --data-dir <temp> --project <project>` — `--project`
instead of a bare `--fake-audio` so the mixer has strips to click; the project (two stems,
`snare` and `kick`) was made headlessly with `Command::NewProject` +
`Command::ImportStems` + `Command::SaveProject` through the same `bootstrap::build` the
tests use. Screenshots with `grim`:

- The window shows the toolbar, the top area (transport left, mixer right with the
  snare/kick strips, their `M ▾` buttons under the names, and the master strip), the
  bottom area — the `Editor | Rack` tab row with **Editor** open (its panel empty, Task 20
  fills it) and **Rack** dimmed — and the status bar (`dsp 0 % T19`) below. Exactly the
  W5 layout.
- At the default tiled size (niri, 1274×1388 logical) both areas are fully usable; the
  split measures ≈ 45–48 % for the bottom area, the `1s`/`0.82s` stretch with the
  220 px minimum. A resize to 900×600 could not be performed: this session has no
  pointer-injection tool (no xdotool/ydotool; `wtype` is keyboard-only, and this Vizia
  revision gives buttons no keyboard activation), so the window could neither be clicked
  nor resized from outside.
- The click steps were therefore driven through the ui-kit's window-less `Harness`
  (which synthesises the same hover/press events) in the three `gui-tests` of
  `ui/bottom.rs`: `pressing_a_tab_button_asks_for_that_tab` (pressing the Rack tab
  button emits `ShellEvent::ShowTab(Rack)`, the Editor button `ShowTab(Editor)`),
  `the_open_tab_decides_what_the_bottom_area_shows` (the rack replaces the editor's
  panel and back — no stacking) and
  `the_tab_row_offers_the_editor_and_the_rack_with_one_open` (two tabs, one active, the
  editor panel showing). The `M ▾` → `SelectStem` → Rack-tab chain is the headless
  `picking_a_stems_effects_shows_the_rack` plus the `SelectStem` arm the strip's name
  already used — the live window shows the `M ▾` buttons rendering in both strips.

Re-observed the same day from the resumed session, with a bare
`infamous-audio-desktop --fake-audio --data-dir <temp> --seconds 25` (no `--project`, so an
empty mixer): the window opened, showed the same W5 layout — toolbar, transport and the
master strip on top, the `Editor | Rack` row with **Editor** active over the empty panel,
status bar below — logged no warning and no error, and closed itself on the timer with
exit 0. The same limits apply: no click and no resize from outside, so the interactive
steps rest on the tests above.

- [x] **Step 5: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): a bottom area with Editor and Rack tabs; picking a stem's effects shows the rack"
```

## Plan corrections

Each line below is a place where this task file disagreed with the real code when Task
19 was implemented (the plan's rule: where plan and code differ, the plan is wrong and
gets fixed in the same commit):

- **Step 3 — `build_tree` snippet does not compile.** The row closure captured `ui` by
  move (`transport::build(…, ui.clone())`, `mixer::build(…, ui.clone())`) and the
  snippet then used `ui` again for `bottom::build` — a use after move. The row gets its
  own `top_ui` clone. Fixed above.
- **Step 3 — `Handle::toggle_class` does not exist.** This Vizia revision
  (`a644494`) has `ViewContext::toggle_class(name, impl Res<bool>)`
  (`vizia_core/src/context/mod.rs:537`) and `EventContext::toggle_class(name, bool)`
  (`event.rs:670`), but no `Handle::toggle_class`, and `Res` has no `.map`. The active
  class is set inside the button's content closure with a `Memo` — the pattern
  `ui/rack.rs` already uses inside `gui::row`. Fixed above.
- **Step 3 — the `shell.css` snippet fails `css_contract`.** The contract's
  rule↔class test requires a rule for every class a view sets: the snippet had none for
  `editor-panel`. It also left the now-unused `.shell-regions` rule in place (no view
  sets that class once the rack moves into the bottom area, which fails the same test
  the other way round), and `.shell-top` needs the row layout that `.shell-regions`
  had. Fixed above.
- **Step 4 — the walkthrough's `M ▾` control does not exist.** The walkthrough says
  "click a stem's effects (M ▾) in the mixer", and api-inventory §4 records that
  sub-project 4 built no such control (it is Task 19's own feature), but the Files
  list did not include `apps/desktop/src/ui/mixer.rs`. Task 19 builds the control: a
  `M ▾` button per strip (`strip-effects-open`) that sends `ShellEvent::SelectStem`,
  which — like the strip's name — opens the Rack tab. Files, Interfaces and Step 3
  above fixed.
- **Step 3 — "followed by the refresh the other arms do".** No event arm refreshes in
  the current code: every change reaches the views through the heartbeat, whose
  `Shell::refresh` writes the signals. `bottom_tab` is written there, like the rest.
  Fixed the wording.
- **Step 1 — `css_contract` has no class list to extend.** The contract derives the
  class sets from the view sources and the stylesheet; nothing had to be added to it.
  Fixed the wording.
- **Step 5 — `git add apps/desktop` leaves this file behind.** The plan's rule is that
  the corrections above land "in the same commit", and the task file carries them:
  Task 18's commit (`ba96896`) includes its own plan file for the same reason. The
  commit adds this file beside the `apps/desktop` changes.
