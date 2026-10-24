# Task 16 — Desktop: popup, consent screen, status text

> Task 16 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 15 · **Can run in parallel with:** – · **Shared files:** **D** (`shortcuts.rs`,
> `ui/mod.rs`, `ui/state.rs`, `ui/mixer.rs`)

Spec sections 6 and 8. Two entry points and one modal panel: the strip's `⋯` menu, the consent
screen that states the model's real size, licence and URL before anything is downloaded, and the
jobs line that shows the phase instead of a percentage. Every click goes through `run_action` — the
shortcut table and the buttons never carry their own copy of the flow.

**Files:**
- Modify: `apps/desktop/src/shortcuts.rs` (`UiAction::SeparateStem`, `UiAction::AllowModelDownload`)
- Modify: `apps/desktop/src/ui/mod.rs` (`Screen::SeparationConsent`, the `run_action` arms, mounting
  the panel)
- Modify: `apps/desktop/src/ui/state.rs` (`Signals.separation`, refreshed from the model)
- Create: `apps/desktop/src/ui/separation_consent.rs`
- Modify: `apps/desktop/src/ui/mixer.rs` (the `⋯` menu on each strip)
- Modify: `apps/desktop/src/ui/mod.rs` tests (the new action's dispatch)

**Interfaces:**
- `Screen::SeparationConsent(StemId)`
- `UiAction::SeparateStem(StemId)`, `UiAction::AllowModelDownload(StemId)`
- `Signals.separation: Signal<Option<SeparationView>>`
- `ui::separation_consent::build(cx, signals)`

- [ ] **Step 1: Write the failing tests**

`ui/mixer.rs`'s UI tests (the harness already builds a real runtime with `Paths::under`, so the
store is present and **Missing** — the consent path — without touching the network):

```rust
#[test]
fn every_ready_strip_offers_separation() {
    // Build the mixer with three ready strips, open the first strip's `⋯` Dropdown
    // (PopupEvent::Switch), and assert one entity of class `strip-separate` whose label
    // is "Separate into 4 stems…"; assert an unready strip has no `⋯` button at all.
}

#[test]
fn the_menu_item_asks_the_window_for_the_stem() {
    // Press the `strip-separate` item with the Recorder in place; assert
    // ShellEvent::Action(UiAction::SeparateStem(id)) and PopupEvent::Close.
}
```

`ui/mod.rs`'s action tests (the file already tests `run_action` with a `Ui` over a fake pump; follow
it):

```rust
#[test]
fn a_missing_model_opens_the_consent_screen_and_sends_nothing() {
    // model: one ready stem, separation view Missing (the test harness's real store is Missing)
    run_action(&ui, &signals, UiAction::SeparateStem(stem));
    assert_eq!(signals.screen.get(), Screen::SeparationConsent(stem));
    assert!(ui.with_model(|m| m.jobs.is_empty()), "no job before consent");
}

#[test]
fn allowing_the_download_starts_the_job_and_closes_the_screen() {
    // the same model, then UiAction::AllowModelDownload(stem)
    assert_eq!(signals.screen.get(), Screen::None);
    assert!(ui.with_model(|m| m.jobs.iter().any(|j| j.kind == JobKind::SEPARATE)));
}
```

`ui/separation_consent.rs`:

```rust
#[test]
fn the_panel_states_the_size_the_licence_and_the_source() {
    // build the panel with a SeparationView { size: 84_000_000, licence: "MIT", url: "…" };
    // assert the rendered labels include "80 MiB", "MIT" and the URL.
}

#[test]
fn declining_closes_the_screen_and_starts_nothing() {
    // press Cancel; assert Screen::None and no job.
}
```

Use the harness helpers the neighbouring panels use (`widgets::harness`, `with_class`, `Recorder`);
do not invent a new fixture.

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop`; FAIL to compile.

- [ ] **Step 3: Implement**

`shortcuts.rs`:

```rust
/// Open the separation flow for this stem (the strip's `⋯` menu).
SeparateStem(StemId),
/// Agree to the model download (the consent panel's only way to start one).
AllowModelDownload(StemId),
```

Neither is a keyboard shortcut: the chord table stays unchanged (spec S6 — the action lives on the
strip, not on a key).

`ui/state.rs`: `Signals.separation: Signal<Option<SeparationView>>`; in the heartbeat's model refresh
(the same closure that writes `strips` and `selected_stem`):

```rust
signals.separation.set(model.separation.clone());
```

`ui/mod.rs`:

```rust
Screen::SeparationConsent(StemId),
```

```rust
UiAction::SeparateStem(stem) => match ui.with_model(|model| flows::separation_intent(model, stem)) {
    Some(flows::SeparationIntent::Start(command)) => { ui.send(command); }
    Some(flows::SeparationIntent::AskConsent) => signals.screen.set(Screen::SeparationConsent(stem)),
    None => {}   // the model says it cannot: the menu item is not the place to explain why
},
UiAction::AllowModelDownload(stem) => {
    ui.send(Command::SeparateStem { stem, allow_model_download: true });
    signals.screen.set(Screen::None);
}
```

Mount the panel beside `region_export::build(cx, signals)`.

`ui/separation_consent.rs` — copy `region_export.rs`'s scrim + `Binding::new(cx, signals.screen, …)`
shaped layer:

```rust
pub fn build(cx: &mut Context, signals: Signals) {
    super::widgets::scrim(cx, signals, |screen| matches!(screen, Screen::SeparationConsent(_)))
        .class("separation-consent-scrim");
    gui::row(cx, move |cx| {
        gui::column(cx, move |cx| {
            Binding::new(cx, signals.screen, move |cx| {
                let Screen::SeparationConsent(stem) = signals.screen.get() else { return };
                if let Some(view) = signals.separation.get() {
                    panel(cx, stem, view);
                }
            });
        })
        .class("separation-consent-layer-inner");
    })
    .class("separation-consent-layer")
    .position_type(PositionType::Absolute);
}
```

`panel` shows: title "Separate “<stem name>” into 4 stems"; a line "Drums, bass, vocals and other,
made by HTDemucs v4"; the facts — `"{size} MiB"`, `"Licence: {licence}"`, and the URL as a dim label;
the sentence "Downloaded once, then kept in the cache."; when `view.consent_given && view.status ==
Missing`, "The model file is missing; it will be downloaded again."; two buttons:

```rust
Button::new(cx, |cx| Label::new(cx, "Download and separate"))
    .class("separation-consent-download")
    .on_press(move |cx| { cx.emit(ShellEvent::Action(UiAction::AllowModelDownload(stem))); });
Button::new(cx, |cx| Label::new(cx, "Cancel"))
    .class("separation-consent-cancel")
    .on_press(|cx| { cx.emit(ShellEvent::CloseScreen); });
```

The **Cancel** button is the only other path: it sends no command.

`ui/mixer.rs`, after the `M ▾` button (and before the `!ready` early return, so an unready strip
shows neither):

```rust
// The `⋯` menu: what the stem can become. A `Dropdown` of the window itself, like the
// toolbar's overflow, so it needs no second OS window.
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
```

The actions' class names are new; the stylesheet may style them like `shell-overflow` (Task 17's
walk checks they are visible).

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-desktop`; expect PASS. Then `mise run
  rs-check`.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src
git commit -m "feat(desktop): separate a stem from its strip, with the model's facts in front"
```
