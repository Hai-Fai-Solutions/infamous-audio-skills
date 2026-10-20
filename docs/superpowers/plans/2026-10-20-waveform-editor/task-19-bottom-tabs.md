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

- [ ] **Step 1: Write the failing tests**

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

In `apps/desktop/tests/css_contract.rs`, add the new classes to whatever list the contract checks
(it asserts that every colour is a `--ui-` token; the new rules below use only tokens, so the
existing tests cover them — run them).

- [ ] **Step 2: Run the test to see it fail**

Run: `cargo test -p infamous-desktop --no-default-features picking_a_stems_effects`
Expected: FAIL to compile — `stem_selected` and `show` not found.

- [ ] **Step 3: Implement**

`editor.rs`: the two methods.

`ui/state.rs`: `Ui` gets `editor: Rc<RefCell<EditorState>>` (created in `Ui::new`) with
`pub fn editor(&self) -> std::cell::RefMut<'_, EditorState>`; `Signals` gets `bottom_tab`, written in
the same heartbeat that writes the other signals (`Shell::refresh`).

`ui/mod.rs` `build_tree` becomes:

```rust
    gui::column(cx, move |cx| {
        toolbar::build(cx, signals);
        gui::row(cx, move |cx| {
            capture_transport.set(transport::build(cx, signals, ui.clone()).entity());
            mixer::build(cx, signals, ui.clone()).class("shell-region");
        })
        .class("shell-top");
        bottom::build(cx, signals, ui.clone()).class("shell-bottom");
        capture.set(statusbar::build(cx, signals));
    })
```

(Keep the order and the captures exactly as the current code has them; only the rack moves.)

Root `event`: `ShellEvent::ShowTab(tab) => self.ui.editor().show(*tab)`, and the `SelectStem` arm
also calls `self.ui.editor().stem_selected()`. Both are followed by the refresh the other arms do.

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
                Button::new(cx, move |cx| Label::new(cx, title))
                    .class("bottom-tab")
                    .toggle_class("active", signals.bottom_tab.map(move |t| *t == tab))
                    .on_press(move |cx| cx.emit(ShellEvent::ShowTab(tab)));
            }
        })
        .class("bottom-tabs");
        let ui = ui.clone();
        Binding::new(cx, signals.bottom_tab, move |cx| match signals.bottom_tab.get() {
            BottomTab::Editor => {
                VStack::new(cx, |_| {}).class("editor-panel");
            }
            BottomTab::Rack => {
                rack::build(cx, signals, ui.clone());
            }
        });
    })
}
```

(Use the signal/`toggle_class` API the inventory records for this Vizia revision.)

`shell.css`:

```css
.shell-top { height: 1s; min-height: 200px; }
.shell-bottom { height: 0.82s; min-height: 220px; background-color: var(--ui-panel); }
.bottom-tabs { height: 28px; background-color: var(--ui-surface); }
.bottom-tab { background-color: var(--ui-surface); color: var(--ui-text-dim); }
.bottom-tab.active { background-color: var(--ui-panel); color: var(--ui-text); }
```

(`1s` / `0.82s` stretch factors give the bottom area about 45 % of the height.)

- [ ] **Step 4: Run the tests and look at it**

Run: `cargo test -p infamous-desktop --no-default-features && cargo test -p infamous-desktop --test css_contract`
Expected: PASS.

Manual walkthrough (write the result into your report): `cargo run -p infamous-desktop -- --fake-audio`;
the window shows transport + mixer on top, the tab row and an empty Editor panel at the bottom;
click Rack → the rack panel as before; click a stem's effects (M ▾) in the mixer while Editor is
shown → the Rack tab opens with that stem; resize to 900×600 → both areas stay usable.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): a bottom area with Editor and Rack tabs; picking a stem's effects shows the rack"
```
