# Task 16 — Desktop: the strip menu, the consent screen, the status line

> Task 16 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 15 · **Can run in parallel with:** – · **Shared files:** **D** (`ui/mod.rs`,
> `ui/state.rs`, `ui/mixer.rs`), `apps/desktop/src/shortcuts.rs`

Spec section 6 (the entry point and the modal panel) and section 8 (the jobs line). One new menu on a
strip, one modal panel, and one line of the status bar. Every click goes through `run_action` — the
menu and the panel emit `ShellEvent::Action`, never a command.

**Files:**
- Modify: `apps/desktop/src/shortcuts.rs` (`SeparateStem`, `ConfirmSeparation`, `CancelSeparation`)
- Modify: `apps/desktop/src/ui/state.rs` (`Signals.separation`, `Ui::set_separation_pending`)
- Modify: `apps/desktop/src/ui/mod.rs` (`Screen::SeparationConsent`, the three `run_action` arms,
  `ShellEvent::CloseScreen` clears the pending stem, the jobs line, mounting the panel, its tests)
- Create: `apps/desktop/src/ui/separation_consent.rs`
- Modify: `apps/desktop/src/ui/mixer.rs` (the `⋯` menu on a strip that has audio)

**Interfaces:**
- `UiAction::SeparateStem(StemId)`, `UiAction::ConfirmSeparation`, `UiAction::CancelSeparation`
  (none of them is a chord: `opens_a_dialog` stays as it is, the chord table is untouched)
- `Screen::SeparationConsent` (no payload: the stem lives in the view's `pending`)
- `Signals.separation: Signal<Option<SeparationView>>`
- `Ui::set_separation_pending(&self, stem: Option<StemId>)` — writes the view's `pending`
- `ui::separation_consent::build(cx, signals)`

- [ ] **Step 1: Write the failing tests**

`ui/mixer.rs` (`#[cfg(all(test, feature = "gui-tests"))]`; it already has `app`, `shell`,
`mixer_of`, `with_class`, `Recorder`). First widen its fixture, because `StripKey` gained `has_audio`
in Task 15:

```rust
/// The strips of `count` stems; `ready` and `has_audio` are the only fields a test varies.
fn strips_of(count: usize, ready: bool, has_audio: bool) -> Vec<StripKey> {
    (0..count)
        .map(|number| StripKey {
            id: StemId(number as u32 + 1),
            name: format!("stem {number}"),
            ready,
            has_audio,
            inserts: Vec::new(),
        })
        .collect()
}
```

`strips(count)` becomes `strips_of(count, false, true)` so every existing test keeps its meaning.

```rust
/// A strip that has a file but is not decoded yet is still separable: the menu is there
/// and its one item asks the window for that stem (spec section 6).
#[test]
fn a_strip_with_audio_offers_separation_before_it_is_ready() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = shell();
    let ui = app(dir.path());
    let root = mixer_of(&mut harness, &ui, strips_of(1, false, true));

    let more = with_class(&mut harness, root, "strip-more");
    assert_eq!(more.len(), 1, "the ⋯ button is there");
    press(&mut harness, root, "strip-more", 0, 0.0);

    assert_eq!(with_class(&mut harness, root, "strip-separate").len(), 1, "the menu is open");
    let seen = recorder(&mut harness, root);
    press(&mut harness, root, "strip-separate", 0, 0.0);
    assert_eq!(*seen.borrow(), vec![ShellEvent::Action(UiAction::SeparateStem(StemId(1)))]);
}

/// A stem without a file has nothing to separate: no button at all.
#[test]
fn a_strip_without_audio_offers_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = shell();
    let ui = app(dir.path());
    let root = mixer_of(&mut harness, &ui, strips_of(1, true, false));
    assert_eq!(with_class(&mut harness, root, "strip-more").len(), 0);
}
```

`press` is `region_export.rs`'s helper (`targets[which]` laid out at `x0`, then `harness.click_at`).
`recorder(&mut harness, root)` is three lines over `Recorder` (`widgets`-free): `let seen =
Rc::new(RefCell::new(Vec::new())); Recorder { seen: Rc::clone(&seen) }.build(harness.cx()); seen`.

The flow tests go in the same module (it owns `app`, the fixture that builds a real runtime):

```rust
/// A missing model asks first, and the panel knows which stem it is for.
#[test]
fn a_missing_model_opens_the_consent_screen_with_the_stem() {
    let dir = tempfile::tempdir().unwrap();
    let ui = app(dir.path());
    let signals = Signals::new();
    crate::ui::run_action(&ui, &signals, UiAction::SeparateStem(StemId(3)));

    assert_eq!(signals.screen.get(), Screen::SeparationConsent);
    assert_eq!(signals.separation.get().and_then(|view| view.pending), Some(StemId(3)));
    assert!(ui.with_model(|model| model.jobs.is_empty()), "nothing is sent before consent");
}

/// Cancel (and Escape, which sends `CloseScreen`) clears the stem and closes the panel.
#[test]
fn cancelling_forgets_the_stem() {
    let dir = tempfile::tempdir().unwrap();
    let ui = app(dir.path());
    let signals = Signals::new();
    crate::ui::run_action(&ui, &signals, UiAction::SeparateStem(StemId(3)));
    crate::ui::run_action(&ui, &signals, UiAction::CancelSeparation);

    assert_eq!(signals.screen.get(), Screen::None);
    assert_eq!(ui.with_model(|model| model.separation.as_ref().and_then(|v| v.pending)), None);
}
```

The `Confirm` button's command is `flows::separation_choice`'s `Send` (Task 15's tests), and the job
it starts is Task 13's test; here the panel only has to hand the action to the window. That split is
deliberate: a click that cannot be tested without a project is a click that cannot be tested.

`ui/separation_consent.rs` (its own `#[cfg(all(test, feature = "gui-tests"))]` module, built like
`region_export.rs`'s `dialog` helper):

```rust
/// The panel states the pinned facts before anything is downloaded, and its only two
/// buttons ask the window — Cancel downloads nothing (spec section 6).
#[test]
fn the_panel_states_the_size_the_licence_and_the_url() {
    let mut harness = Harness::new();
    let seen = panel(&mut harness, missing_view(false));

    assert_eq!(with_class(&mut harness, "separation-consent-size")[0]
        .get_element().text(), "81 MiB");   // 84_000_000 bytes, rounded up by `size_mib`
    assert_eq!(with_class(&mut harness, "separation-consent-licence")[0]
        .get_element().text(), "Licence: MIT");
    assert!(with_class(&mut harness, "separation-consent-url")[0]
        .get_element().text().contains("htdemucs.safetensors"));

    press(&mut harness, "separation-consent-download", 0, 0.0);
    press(&mut harness, "separation-consent-cancel", 0, 60.0);
    assert_eq!(*seen.borrow(), vec![
        ShellEvent::Action(UiAction::ConfirmSeparation),
        ShellEvent::Action(UiAction::CancelSeparation),
    ]);
}

/// A repair says so: the first consent is remembered, the file is not.
#[test]
fn a_repair_is_explained() {
    let mut harness = Harness::new();
    panel(&mut harness, missing_view(true));
    assert_eq!(with_class(&mut harness, "separation-consent-repair").len(), 1);
}
```

`missing_view(consent)` builds `SeparationView { info: ModelInfo { size: 84_000_000, licence: "MIT",
url: "…/htdemucs.safetensors", .. }, status: Missing, consent, models_dir: "…", pending: Some(StemId(1)) }`.
The harness reads a label's text as the neighbouring panel tests do (find the first `Label` under the
classed entity; if the harness has no `text()` helper, assert on the entity's classed subtree as
`region_export.rs` does).

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop --features gui-tests`;
  FAIL to compile.

- [ ] **Step 3: Implement**

`shortcuts.rs`:

```rust
/// Open the separation flow for this stem (the strip's `⋯` menu).
SeparateStem(StemId),
/// Agree to the download the consent panel explains; the only way one starts.
ConfirmSeparation,
/// Decline it: nothing is downloaded, nothing is sent.
CancelSeparation,
```

`ui/state.rs`:

```rust
/// The separation view, as the last heartbeat found it (`None` before the first pump tick).
/// A modal panel can open before the next tick, so `run_action` refreshes it too.
pub separation: Signal<Option<SeparationView>>,
```

`Signals::new` adds `separation: Signal::new(None)`; the heartbeat that writes `strips` adds
`signals.separation.set(model.separation.clone());` beside it. `Ui` gains:

```rust
/// The stem a consent panel is open for; `None` when it is closed (spec section 6).
pub fn set_separation_pending(&self, stem: Option<StemId>) {
    if let Some(view) = self.pump.borrow_mut().model_mut().separation.as_mut() {
        view.pending = stem;
    }
}
```

`ui/mod.rs`:

```rust
    /// The consent panel for the separation model's download.
    SeparationConsent,
```

```rust
UiAction::SeparateStem(stem) => match ui.with_model(|model| flows::separation_choice(model, stem)) {
    flows::SeparationChoice::Send(command) => {
        ui.send(command);
    }
    flows::SeparationChoice::Consent => {
        ui.set_separation_pending(Some(stem));
        // The panel is drawn before the next heartbeat: refresh the signal now.
        signals.separation.set(ui.with_model(|model| model.separation.clone()));
        signals.screen.set(Screen::SeparationConsent);
    }
},
UiAction::ConfirmSeparation => {
    let pending = ui.with_model(|model| model.separation.as_ref().and_then(|view| view.pending));
    if let Some(stem) = pending {
        // Consent was given by the click itself; the panel is the only path here.
        ui.send(Command::SeparateStem { stem, allow_model_download: true });
    }
    ui.set_separation_pending(None);
    signals.separation.set(ui.with_model(|model| model.separation.clone()));
    signals.screen.set(Screen::None);
}
UiAction::CancelSeparation => {
    ui.set_separation_pending(None);
    signals.separation.set(ui.with_model(|model| model.separation.clone()));
    signals.screen.set(Screen::None);
}
```

`ShellEvent::CloseScreen` (the scrim, and Escape) also clears the stem, so closing the panel by any
path leaves no pending stem behind:

```rust
ShellEvent::CloseScreen => {
    ui.set_separation_pending(None);
    signals.separation.set(ui.with_model(|model| model.separation.clone()));
    signals.screen.set(Screen::None);
}
```

(The existing arm's body is exactly the `screen.set`; add the two lines in front.)

Mount the panel beside `region_export::build(cx, signals)`; add `pub mod separation_consent;` to the
module list.

The jobs line (`ui/mod.rs`, the heartbeat's `jobs` string) shows the phase instead of the percentage:

```rust
.map(|job| match job.status.as_deref() {
    Some(status) => format!("{} {status}", job.label),
    None => format!("{} {} %", job.label, (job.fraction * 100.0).round() as i32),
})
```

`ui/separation_consent.rs` — `region_export.rs`'s scrim plus a `Binding` on `signals.screen` and
another on `signals.separation`:

```rust
pub fn build(cx: &mut Context, signals: Signals) {
    super::widgets::scrim(cx, signals, |screen| matches!(screen, Screen::SeparationConsent))
        .class("separation-consent-scrim");
    Binding::new(cx, signals.screen, move |cx| {
        if signals.screen.get() != Screen::SeparationConsent {
            return;
        }
        let Some(view) = signals.separation.get() else { return };
        let stem = view.pending
            .and_then(|id| signals.strips.get().into_iter().find(|strip| strip.id == id));
        panel(cx, stem.map(|strip| strip.name), &view);
    });
}
```

`panel(cx, name: Option<String>, view: &SeparationView)` draws, in a column classed
`separation-consent-panel`:

- the title `Separate “{name}” into 4 stems` (or `Separate into 4 stems` when the stem is unknown),
  class `separation-consent-title`;
- "Drums, bass, vocals and other, made by HTDemucs v4", class `separation-consent-kinds`;
- `format!("{} MiB", view.size_mib())`, class `separation-consent-size`;
- `format!("Licence: {}", view.info.licence)`, class `separation-consent-licence`;
- the URL, class `separation-consent-url` (a dim label);
- `format!("Downloaded once, then kept in {}", view.models_dir.display())`;
- only when `view.consent && view.status == ModelStatus::Missing`: "The model file is missing; it will
  be downloaded again.", class `separation-consent-repair`;
- two buttons:

```rust
Button::new(cx, |cx| Label::new(cx, "Download and separate"))
    .class("separation-consent-download")
    .on_press(|cx| { cx.emit(ShellEvent::Action(UiAction::ConfirmSeparation)); });
Button::new(cx, |cx| Label::new(cx, "Cancel"))
    .class("separation-consent-cancel")
    .on_press(|cx| { cx.emit(ShellEvent::Action(UiAction::CancelSeparation)); });
```

`ui/mixer.rs` — after the `M ▾` button and **before** the `!ready` early return (a file that is not
yet decoded is separable; a stem with no file is not), and only when `strip.has_audio`:

```rust
// The `⋯` menu: what the stem can become (spec section 6). A Vizia `Dropdown`, like the
// toolbar's overflow, so it needs no second OS window.
if strip.has_audio {
    Dropdown::new(
        cx,
        move |cx| {
            Button::new(cx, |cx| Label::new(cx, "⋯"))
                .class("strip-more")
                .on_press(|cx| { cx.emit(PopupEvent::Switch); });
        },
        move |cx| {
            Label::new(cx, "Separate into 4 stems…")
                .class("strip-separate")
                .on_press(move |cx| {
                    cx.emit(ShellEvent::Action(UiAction::SeparateStem(id)));
                    cx.emit(PopupEvent::Close);
                });
        },
    )
    .class("strip-more-menu");
}
```

The two closures are the `Dropdown`'s (button, menu). Copy the toolbar's construction
(`ui/toolbar.rs`, the overflow) if a class or a field differs; `PopupEvent::Switch` on the button and
`PopupEvent::Close` on the item are what opens and closes it.

`strip_view` already copies its fields at the top (`let id = strip.id; …`): add `let has_audio =
strip.has_audio;` and use `if has_audio {` — `StripKey` is moved into the closures, so the flag must
be copied first.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-desktop --features gui-tests`; expect PASS.
  Then `cargo test -p infamous-desktop` (headless) and `mise run rs-check`.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src
git commit -m "feat(desktop): separate a stem from its strip, with the model's facts in front"
```
