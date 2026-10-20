# ui-kit follow-ups — baseline and re-probed Vizia facts

> Created by Task 0. Head hash at start: `c52a36d` on `design/rust-rewrite`
> (the review was written at `2aaba24`; the branch moved forward).

## Re-probed facts

| Fact | Verdict | One-sentence finding | Source |
|---|---|---|---|
| V1 | confirmed | On a second left `MouseDown` within `double_click_interval` at the same pixel, `event_manager.rs` increments `cx.clicks`, calls `meta.consume()`, and emits `MouseDoubleClick`; the outer `events` loop then skips the consumed event at lines 101–103 and 113–116. | `vizia_core-0.4.0/src/events/event_manager.rs:343–359` and `:113–116` |
| V2 | confirmed | `winit` emits `CursorMoved` with `PhysicalPosition<f64>`, `vizia_winit` forwards it as `WindowEvent::MouseMove(position.x as f32, position.y as f32)` unchanged, so `cx.mouse.cursor_x/y` are physical pixels and `cx.scale_factor()` is the factor used to reach logical units. | `vizia_winit-0.4.0/src/application.rs:671–675` |
| V3 | confirmed (run) | `Context::modify_timer` loops `while let Some(next) = running_timers.peek()` and only pops when `next.id == timer`; with two running timers, calling `modify_timer` on the non-head timer busy-loops forever. A headless `Context::default()` reproduces the hang when `t1` is started, time is allowed to pass, and `t2` is then started (`timeout 3 cargo run` exits 124). | `vizia_core-0.4.0/src/context/mod.rs:743–754` |
| V4 | confirmed | The key-down handler reloads styles unconditionally when `*code == Code::F5` with no debug-gate or feature-gate. | `vizia_core-0.4.0/src/events/event_manager.rs:553–555` |
| V5 | confirmed | `ScrollView::handle_event` on `MouseScroll` computes a logical delta and, when the view has overflow in that axis, emits `ScrollEvent` and calls `meta.consume()`, preventing ancestor scrollviews from seeing the wheel event. | `vizia_core-0.4.0/src/views/scrollview.rs:416–437` |

## Baseline counts

```text
cargo test -p infamous-ui-kit
    test result: ok. 123 passed; 0 failed; 0 ignored
    test result: ok. 6 passed; 0 failed; 0 ignored

cargo test -p infamous-ui-kit --no-default-features
    test result: ok. 96 passed; 0 failed; 0 ignored
    test result: ok. 6 passed; 0 failed; 0 ignored

cargo clippy -p infamous-ui-kit --all-targets -- -D warnings
    Finished `dev` profile (clean)

cargo xtask arch-check
    arch-check: ok
```

## Final state (2026-10-20, after Task 21)

Recorded after the last round merged (Task 18, `dbe00c1`; the merge `db6c003`). The counts below
were measured in the Task 21 worktree, not taken from the ledger.

### Test counts

```text
cargo test -p infamous-ui-kit
    test result: ok. 260 passed; 0 failed          (unit tests)
    test result: ok. 12 passed; 0 failed           (tests/theme_contract.rs)

cargo test -p infamous-ui-kit --no-default-features
    test result: ok. 159 passed; 0 failed          (unit tests)
    test result: ok. 12 passed; 0 failed           (tests/theme_contract.rs)

cargo test -p infamous-ui-kit --features test-support --test harness_export
    test result: ok. 1 passed; 0 failed
```

Baseline for comparison: 123 + 6 and 96 + 6 (the "Baseline counts" section above).

### The public API that changed shape

These are the shapes a consumer (the app, a plugin editor) must use; the app-shell plan's
"Sub-project 3 prerequisites" list repeats them.

| Where | Before | After | Task |
|---|---|---|---|
| `binding::ParamMeta` | public fields (`meta.id`, `meta.name`, `meta.kind`, `meta.range`, `meta.default_plain`, `meta.format`) | private fields; `id()`, `name()`, `kind()`, `range()`, `default_plain()`, `format()`; `continuous`/`stepped`/`toggle`/`choice` return `Result<ParamMeta, MetaError>` | 2 (`abca8e2`) |
| `binding::` errors | `BindingError` at the handler boundary | `BindingFailure { param_id, widget, phase, error }` with `GesturePhase::{Begin, Set, End}` | 5 (`9dd3cd7`) |
| `input::ErrorHandler` | - | `Rc<dyn Fn(&BindingFailure)>`; `Controller::on_error` and `Controller::with_error_handler` | 5 (`9dd3cd7`) |
| `input::Controller` | - | `Controller::widget(&'static str)` names the widget in the report; `is_unavailable()` tells the view the binding is gone | 5 (`9dd3cd7`) |
| `binding::ParamBinding` | "current value as seen by the host" | read-your-writes contract, documented; `binding::conformance::check` verifies it | 6 (`f3e76a4`) |
| `gui::start_sync` | starts a timer, not idempotent | idempotent; installs the `gui::Ticker` scheduler (`Ticker::every`, `Ticker::after`, `Ticker::cancel`) | 7 (`a2aa453`) |
| `gui::install` | `install(cx, theme, user_css)` | `install(cx, theme, user_css) -> Result<(), ThemeError>`; also puts the `ui-surface` class on the window root | 18 (`dbe00c1`) |
| `gui::` layout | `panel`, `row`, `column` | plus `spacer` | 17 (`9581af5`) |
| `gui::Dial` | - | `.show_value(false)` hides the value label; the bipolar arc is drawn from the centre for a symmetric range | 14 (`5d00d43`) |
| `gui::Meter` | `Meter::new(cx, source, kind, name)` | plus `Meter::with_range(cx, source, kind, name, floor_db, ceiling_db) -> Result<_, MeterError>`; the vertical orientation is **deferred** to sub-project 5 | 13 (`9c05536`) |
| `gui::testing::Harness` | `#[cfg(test)] pub(crate)` | exported behind the Cargo feature `test-support` | 19 (`21565ec`) |
| `value::ValueRange`, `model::MeterBallistics` | infallible constructors | `ValueRange::new` and `ValueRange::linear` return `Result<_, RangeError>` and `MeterBallistics::new` returns `Result<_, MeterError>`; non-finite bounds are rejected | 2, 13 |
| `input::` re-exports | `pub use continuous::*` | an explicit list; `SCROLL_PER_NOTCH` stays public by decision | 20 (`3544a31`) |

### What is *not* in the API

- The vertical meter (deferred to sub-project 5, decision D1).
- An upstream fix for `Context::modify_timer`: the report is a **draft that has not been filed**
  (`docs/upstream/vizia-modify-timer.md`).
- A read-only/automation-only state on the widgets: only `disabled` exists (P10, accepted).
