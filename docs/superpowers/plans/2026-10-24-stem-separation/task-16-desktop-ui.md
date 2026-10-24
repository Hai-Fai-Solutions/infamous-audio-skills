# Task 16 — Desktop: the strip menu, the consent screen, the status line

> Task 16 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 15 · **Can run in parallel with:** – · **Shared files:** **D** (`ui/mod.rs`,
> `ui/state.rs`, `ui/mixer.rs`), `apps/desktop/src/shortcuts.rs`

Spec section 6 (the entry point and the modal panel) and section 8 (the jobs line). One new menu on a
strip, one modal panel, one line of the status bar. Every click goes through `run_action`: the menu
and the panel emit `ShellEvent::Action`, never a command.

**Files:**
- Modify: `apps/desktop/src/shortcuts.rs` (`SeparateStem`, `ConfirmSeparation`, `CancelSeparation`)
- Modify: `apps/desktop/src/ui/state.rs` (`Signals.separation`, `Ui::set_separation_pending`)
- Modify: `apps/desktop/src/ui/mod.rs` (`Screen::SeparationConsent`, the three `run_action` arms, the
  `CloseScreen` arm, the jobs line, mounting the panel, the heartbeat's `separation` write)
- Create: `apps/desktop/src/ui/separation_consent.rs`
- Modify: `apps/desktop/src/ui/mixer.rs` (the `⋯` menu on a strip that has audio)

**Interfaces:**
- `UiAction::SeparateStem(StemId)`, `UiAction::ConfirmSeparation`, `UiAction::CancelSeparation`
  (none is a chord: `opens_a_dialog` stays as it is, the chord table is untouched)
- `Screen::SeparationConsent` — a unit variant; the stem lives in the view's `pending`
- `Signals.separation: Signal<Option<SeparationView>>`
- `Ui::set_separation_pending(&self, stem: Option<StemId>)` — writes the view's `pending`
- `ui::separation_consent::{build, facts}`; `facts(&SeparationView) -> [(&'static str, String); 4]`

- [ ] **Step 1: Write the failing tests**

`ui/mixer.rs` (`#[cfg(all(test, feature = "gui-tests"))]`). Its fixtures are `app(root) -> Ui`,
`with_class(harness, entity, class) -> Vec<Entity>`, `mixer_of(harness, ui, count)`, `strips(count)`
and `Recorder { seen }` — read them at `mixer.rs:330`+ before writing. `StripKey` gained `has_audio`
in Task 15, so `strips(count)` must say what its strips are:

```rust
/// The strips of `count` stems, with audio and not yet decoded: the separable case.
fn strips(count: usize) -> Vec<StripKey> {
    strips_of(count, false, true)
}

/// The strips of `count` stems; `ready` and `has_audio` are what a test varies.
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

/// The mixer over an explicit strip list (`mixer_of` only takes a count).
fn mixer_with(harness: &mut Harness, ui: &Ui, strips: Vec<StripKey>) -> Entity {
    let signals = Signals::new();
    signals.strips.set(strips);
    build(harness.cx(), signals, ui.clone()).entity()
}

/// Records the shell events the views send, exactly as the test at `mixer.rs:478` does.
fn recorder(harness: &mut Harness) -> Rc<RefCell<Vec<ShellEvent>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorder = Recorder { seen: Rc::clone(&seen) };
    harness.cx().with_current(Entity::root(), |cx| recorder.build(cx));
    seen
}

/// Presses one view of `class` — the `which`-th of them — laid out at `x0`, so the view
/// under the cursor really is that one (the helper `region_export.rs:313` uses).
fn press(harness: &mut Harness, entity: Entity, class: &str, which: usize, x0: f32) {
    let targets = with_class(harness, entity, class);
    assert!(targets.len() > which, "the mixer has {class} number {which}: {} of them", targets.len());
    harness.set_bounds(targets[which], BoundingBox::from_min_max(x0, 0.0, x0 + 24.0, 24.0));
    harness.click_at(x0 + 12.0, 12.0);
}
```

`BoundingBox` comes from `vizia::prelude` (already glob-imported in that module).

```rust
/// A strip that has a file but is not decoded yet is still separable: the menu is there
/// and its one item asks the window for that stem (spec section 6).
#[test]
fn a_strip_with_audio_offers_separation_before_it_is_ready() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = shell();
    let ui = app(dir.path());
    let root = mixer_with(&mut harness, &ui, strips_of(1, false, true));
    let seen = recorder(&mut harness);

    assert_eq!(with_class(&mut harness, root, "strip-more").len(), 1, "the ⋯ button is there");
    press(&mut harness, root, "strip-more", 0, 0.0);
    assert_eq!(with_class(&mut harness, root, "strip-separate").len(), 1, "the menu is open");

    press(&mut harness, root, "strip-separate", 0, 0.0);
    assert_eq!(*seen.borrow(), vec![ShellEvent::Action(UiAction::SeparateStem(StemId(1)))]);
}

/// A stem without a file keeps the button but not the item: present and disabled
/// (spec section 9), so the reason is visible instead of the feature vanishing.
#[test]
fn a_strip_without_audio_offers_a_disabled_item() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = shell();
    let ui = app(dir.path());
    let root = mixer_with(&mut harness, &ui, strips_of(1, true, false));
    let seen = recorder(&mut harness);

    assert_eq!(with_class(&mut harness, root, "strip-more").len(), 1);
    press(&mut harness, root, "strip-more", 0, 0.0);
    assert_eq!(with_class(&mut harness, root, "strip-separate").len(), 1);
    press(&mut harness, root, "strip-separate", 0, 0.0);
    assert!(seen.borrow().is_empty(), "a disabled item sends nothing");
}
```

The two flow tests live in the same module because `app()` — the fixture that builds a real
`Runtime` — lives there. `run_action` is `pub(crate)`: call it as `super::run_action`.

```rust
/// A missing model asks first, and the panel knows which stem it is for.
#[test]
fn a_missing_model_opens_the_consent_screen_with_the_stem() {
    let dir = tempfile::tempdir().unwrap();
    let ui = app(dir.path());
    let signals = Signals::new();
    super::run_action(&ui, &signals, UiAction::SeparateStem(StemId(3)));

    assert_eq!(signals.screen.get(), Screen::SeparationConsent);
    assert_eq!(signals.separation.get().and_then(|view| view.pending), Some(StemId(3)),
               "the frame gets the pending stem without waiting for a heartbeat");
    assert!(ui.with_model(|model| model.jobs.is_empty()), "nothing is sent before consent");
}

/// Cancel clears the stem and closes the panel.
#[test]
fn cancelling_forgets_the_stem() {
    let dir = tempfile::tempdir().unwrap();
    let ui = app(dir.path());
    let signals = Signals::new();
    super::run_action(&ui, &signals, UiAction::SeparateStem(StemId(3)));
    super::run_action(&ui, &signals, UiAction::CancelSeparation);

    assert_eq!(signals.screen.get(), Screen::None);
    assert_eq!(ui.with_model(|model| model.separation.as_ref().and_then(|view| view.pending)), None);
}
```

The confirm button's command is `flows::separate_command`'s `Send` (Task 15's tests) and the job it
starts is Task 13's test; here the panel only has to hand the action to the window.

`ui/separation_consent.rs` — a pure test of the strings (no window) plus a harness test of the
buttons. `Label` has no text accessor in the harness, so the strings are tested where they are made:

```rust
#[test]
fn the_panel_states_the_size_the_licence_and_the_url() {
    let facts = facts(&missing_view(false));
    assert_eq!(facts[0], ("separation-consent-size", "81 MiB".to_owned()));
    assert_eq!(facts[1], ("separation-consent-licence", "Licence: MIT".to_owned()));
    assert!(facts[2].1.ends_with("/htdemucs.safetensors"), "{}", facts[2].1);
    assert!(facts[3].1.contains("/cache/models"), "{}", facts[3].1);
}

#[test]
fn a_repair_is_explained() {
    let mut harness = Harness::new();
    let seen = panel(&mut harness, missing_view(true));
    assert_eq!(with_class(&mut harness, "separation-consent-repair").len(), 1);
    assert_eq!(with_class(&mut harness, "separation-consent-download").len(), 1);
    assert_eq!(with_class(&mut harness, "separation-consent-cancel").len(), 1);

    press(&mut harness, "separation-consent-download", 0, 0.0);
    press(&mut harness, "separation-consent-cancel", 0, 60.0);
    assert_eq!(*seen.borrow(), vec![
        ShellEvent::Action(UiAction::ConfirmSeparation),
        ShellEvent::Action(UiAction::CancelSeparation),
    ]);
}
```

`missing_view(consent)` and `panel(harness, view)` are three-line helpers of that module:

```rust
fn missing_view(consent: bool) -> SeparationView {
    SeparationView {
        info: ModelInfo {
            model: ModelRef { id: "htdemucs".to_owned() },
            url: "https://github.com/Hai-Fai-Solutions/infamous-audio-skills/releases/\
download/models-htdemucs-v1/htdemucs.safetensors"
                .to_owned(),
            size: 84_000_000, // 81 MiB once rounded up by `size_mib`
            licence: "MIT".to_owned(),
        },
        status: ModelStatus::Missing,
        consent,
        models_dir: "/cache/models".into(),
        pending: Some(StemId(1)),
    }
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop --features gui-tests`;
  FAIL to compile.

- [ ] **Step 3: Implement**

`shortcuts.rs`:

```rust
/// Open the separation flow for this stem (the strip's `⋯` menu).
SeparateStem(StemId),
/// Agree to the download the consent panel explains: the only way one starts.
ConfirmSeparation,
/// Decline it: nothing is downloaded, nothing is sent.
CancelSeparation,
```

`ui/state.rs`:

```rust
/// The separation view, as the last heartbeat found it (`None` before the first pump tick).
/// A modal can open and close between two ticks, so `run_action` also writes it.
pub separation: Signal<Option<SeparationView>>,
```

`Signals::new` adds `separation: Signal::new(None)`.

`ui/mod.rs`, the heartbeat — beside the strips block (`ui/mod.rs:531`), after it:

```rust
// The separation view changes only when a job did: compare before writing, as for the
// strips. The pending stem is part of the value, so this also carries a consent click
// that reached the model between two frames.
let separation = self.ui.with_model(|model| model.separation.clone());
set_if_changed(&self.signals.separation, separation);
```

`Ui` (`ui/state.rs`, beside `tick`/`with_model`):

```rust
/// The stem a consent panel is open for; `None` when it is closed (spec section 6).
pub fn set_separation_pending(&self, stem: Option<StemId>) {
    if let Some(view) = self.pump.borrow_mut().model_mut().separation.as_mut() {
        view.pending = stem;
    }
}
```

`ui/mod.rs`, the screen:

```rust
    /// The consent panel for the separation model's download.
    SeparationConsent,
```

and `run_action`:

```rust
UiAction::SeparateStem(stem) => {
    match ui.with_model(|model| flows::separate_command(model, stem)) {
        flows::SeparationChoice::Send(command) => {
            ui.send(command);
        }
        flows::SeparationChoice::Consent => {
            ui.set_separation_pending(Some(stem));
            // The panel is drawn before the next heartbeat: carry the stem now.
            signals.separation.set(ui.with_model(|model| model.separation.clone()));
            signals.screen.set(Screen::SeparationConsent);
        }
    }
}
UiAction::ConfirmSeparation => {
    let pending = ui.with_model(|model| model.separation.as_ref().and_then(|view| view.pending));
    if let Some(stem) = pending {
        // The click is the consent the spec asks for; nothing else reaches this arm.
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

The `CloseScreen` arm already clears the other per-screen signals (`ui/mod.rs:1021`); add the
separation two in front of them, so Escape and the scrim leave no pending stem behind:

```rust
ShellEvent::CloseScreen => {
    // The screen goes away and nothing waits for a click any more.
    self.ui.set_separation_pending(None);
    self.signals.separation.set(self.ui.with_model(|model| model.separation.clone()));
    self.signals.screen.set(Screen::None);
    self.signals.plugin_confirm.set(None);
    self.signals.pending.set(None);
    self.signals.locked.set(None);
}
```

Mount the panel beside `region_export::build(cx, signals)`; add `pub mod separation_consent;` to the
module list.

The jobs line (`ui/mod.rs:443`) shows the phase instead of the percentage when the job said one:

```rust
.map(|job| match job.status.as_deref() {
    Some(status) => format!("{} — {status}", job.label),
    None => format!("{} {} %", job.label, (job.fraction * 100.0).round() as i32),
})
```

`ui/separation_consent.rs` — `region_export.rs`'s scrim and layer, two bindings (screen, view) and a
pure `facts`:

```rust
/// What the panel states about the model, in display order: `(class, text)`.
///
/// A list, not four `Label`s built in place, because the facts are the part with words in
/// them and a window is the wrong place to test words.
pub(super) fn facts(view: &SeparationView) -> [(&'static str, String); 4] {
    [
        ("separation-consent-size", format!("{} MiB", view.size_mib())),
        ("separation-consent-licence", format!("Licence: {}", view.info.licence)),
        ("separation-consent-url", view.info.url.clone()),
        (
            "separation-consent-where",
            format!("Downloaded once, then kept in {}", view.models_dir.display()),
        ),
    ]
}

pub fn build(cx: &mut Context, signals: Signals) {
    super::widgets::scrim(cx, signals, |screen| screen == Screen::SeparationConsent)
        .class("separation-consent-scrim");
    gui::row(cx, move |cx| {
        gui::column(cx, move |cx| {
            Binding::new(cx, signals.screen, move |cx| {
                if signals.screen.get() != Screen::SeparationConsent {
                    return;
                }
                let Some(view) = signals.separation.get() else { return };
                let name = view
                    .pending
                    .and_then(|id| signals.strips.get().into_iter().find(|strip| strip.id == id))
                    .map(|strip| strip.name);
                panel(cx, name.as_deref(), &view);
            });
        })
        .class("separation-consent-layer");
    });
}

fn panel(cx: &mut Context, name: Option<&str>, view: &SeparationView) {
    gui::column(cx, |cx| {
        let title = match name {
            Some(name) => format!("Separate “{name}” into 4 stems"),
            None => "Separate into 4 stems".to_owned(),
        };
        Label::new(cx, title).class("separation-consent-title");
        Label::new(cx, "Drums, bass, vocals and other, made by HTDemucs v4")
            .class("separation-consent-kinds");
        for (class, text) in facts(view) {
            Label::new(cx, text).class(class);
        }
        if view.consent && view.status == ModelStatus::Missing {
            Label::new(cx, "The model file is missing; it will be downloaded again.")
                .class("separation-consent-repair");
        }
        gui::row(cx, |cx| {
            Button::new(cx, |cx| Label::new(cx, "Download and separate"))
                .class("separation-consent-download")
                .on_press(|cx| {
                    cx.emit(ShellEvent::Action(UiAction::ConfirmSeparation));
                });
            Button::new(cx, |cx| Label::new(cx, "Cancel"))
                .class("separation-consent-cancel")
                .on_press(|cx| {
                    cx.emit(ShellEvent::Action(UiAction::CancelSeparation));
                });
        })
        .class("separation-consent-buttons");
    })
    .class("separation-consent-panel");
}
```

`Label::new(cx, text)` takes the `String` by value; `cx.emit(ShellEvent::Action(..))` is the same
channel the region dialog uses.

`ui/mixer.rs` — after the `M ▾` button and **before** the `!ready` early return (a file that is not
decoded yet is separable; a stem with no file is not), and only when the strip has audio:

```rust
// The `⋯` menu: what the stem can become (spec section 6). A Vizia `Dropdown`, like the
// toolbar's overflow (`toolbar.rs:52`), so it needs no second OS window. The item is
// **disabled** without a file, not hidden: the reason stays visible (spec section 9).
let usable = Signal::new(has_audio);
Dropdown::new(
    cx,
    move |cx| {
        Button::new(cx, |cx| Label::new(cx, "⋯"))
            .class("strip-more")
            .on_press(|cx| {
                cx.emit(PopupEvent::Switch);
            });
    },
    move |cx| {
        Label::new(cx, "Separate into 4 stems…")
            .class("strip-separate")
            .disabled(usable.map(|value| !value))
            .on_press(move |cx| {
                if has_audio {
                    cx.emit(ShellEvent::Action(UiAction::SeparateStem(id)));
                }
                cx.emit(PopupEvent::Close);
            });
    },
)
.class("strip-more-menu");
```

`strip_view` copies its fields at the top (`let id = strip.id; let name = …; let ready = …;`): add
`let has_audio = strip.has_audio;` there — `StripKey` is moved into the closures, so the flag must be
copied before the first move. `Signal::new(has_audio)` is a bool signal on purpose: the item's
disabled state is fixed when the strip is rebuilt, and a stem that gains audio is a strip that is
rebuilt (`strips_rebuilds`).

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-desktop --features gui-tests`; expect PASS.
  Then `cargo test -p infamous-desktop` (headless) and `mise run rs-check`.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src
git commit -m "feat(desktop): separate a stem from its strip, with the model's facts in front"
```
