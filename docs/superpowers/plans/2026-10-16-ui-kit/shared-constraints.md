# ui-kit — Shared Constraints

Every task in this plan assumes the constraints below. Read this file once, then work through
`README.md` (the index) task by task. The design is
[`../../specs/2026-10-16-ui-kit-design.md`](../../specs/2026-10-16-ui-kit-design.md) (decisions U1-U17);
the umbrella is
[`../../specs/2026-10-15-rust-architecture-overview-design.md`](../../specs/2026-10-15-rust-architecture-overview-design.md).

## Global Constraints

- Rust `1.99.0`, edition `2024`; workspace lints from the root `Cargo.toml` apply to every crate
  (`unwrap`, `expect`, `panic`, `todo`, `dbg_macro`, `print_stdout` denied outside tests;
  `unsafe_code` forbidden; every public item documented, `missing_docs` is a warning that CI turns
  into an error).
- Layer rules (`cargo xtask arch-check`): `crates/ui-kit` may depend on **nothing of ours**; `plugins/*`
  and `apps/*` may depend on it; `units`, `domain`, `dsp`, `mir`, `application` and `adapters/*` may
  not. `apps/gallery` is a composition root. Vizia is an external library, so `ui-kit` depends on
  `vizia_core` (not on `vizia`, decision U6) and `thiserror`, and on no workspace crate.
- **Headless first (U7).** Everything outside `src/gui/` compiles without the `gui` feature and
  contains no Vizia type. `mise run ui-kit-headless` must stay green: it runs
  `cargo test -p infamous-ui-kit --no-default-features` and fails if `cargo tree --no-default-features
  -e normal,dev,build` mentions `vizia` or `skia`. Never add a dev-dependency on `vizia` to `ui-kit`
  (a dev-dependency is built even with `--no-default-features`); the gallery is `apps/gallery`.
- **No logging, no audio thread (U14).** `ui-kit` has no `tracing` dependency and never calls the
  audio thread. Binding errors go to the `Controller`'s error handler; composition roots log them with
  the fields `ui.widget`, `ui.param.id`, `ui.gesture` (`begin`/`set`/`end`), `ui.value.normalized`,
  `ui.theme`, `error.type`.
- **Gestures are paired.** Every code path that produces `Effect::Begin` must eventually produce
  `Effect::End` (release, idle, key completion, disabling, dropping the widget). New input handling
  that opens a gesture needs a test for each way it can end.
- **Host values never fight the user.** `set_host_value` is ignored while a gesture is open; a sync
  tick never writes to the binding (no echo).
- **CSS contract (U13).** `widgets.css` has no literal colour; every colour is `var(--ui-...)` from
  `tokens-dark.css` / `tokens-light.css`; both token files define the same names
  (`tests/theme_contract.rs`).
- Clippy in edition 2024: `clippy::all` includes `collapsible_if`, which also fires on an `if let`
  nested in an `if`/`if let`; write let chains. `clippy::type_complexity` fires on
  `Option<Rc<dyn Fn(&E)>>`: name the type (`ErrorHandler`). `clippy.toml` exempts `#[test]`
  functions and `#[cfg(test)]` modules from `unwrap_used`/`expect_used`/`panic`, not helper
  functions of integration tests (`tests/*.rs`): such files start with an inner `#![allow(...)]` for
  exactly the lints they need.
- Licences: only MIT/Apache/BSD/ISC/Zlib/CC0/Unicode/BSL-1.0 and MPL-2.0 (unmodified);
  `cargo deny check` must pass after every dependency change (licences, bans, sources and advisories; Task 2 records the five accepted `unmaintained` advisories `RUSTSEC-2025-0057`, `RUSTSEC-2026-0192`, `RUSTSEC-2026-0370`, `RUSTSEC-2026-0371` and `RUSTSEC-2026-0372` — the last three added 2026-10-18 after Task 0's probe, all via accesskit's Linux accessibility (AT-SPI) chain in apps and the gallery, human-approved as part of U1 — nothing else may be ignored without the human). New dependencies and their pins:
  `vizia_core =0.4.0` (no default features), `vizia =0.4.0` (only in `apps/gallery`, features
  `winit x11 wayland accesskit`), `thiserror` (already in the workspace). Never enable the
  `clipboard` or `markdown` features of Vizia (they bring `BSL-1.0` crates beyond the allowed one and
  `Unicode-DFS-2016`). Fonts are assets, not crates: Task 25 records them in `THIRD_PARTY.md`.
- Commits: Conventional Commits; the commitizen hook runs; never `--no-verify`; never commit to
  `main` or `design/rust-rewrite`; work on `feat/ui-kit`; never push.
- Disk and time: the first build of `skia-bindings` downloads a prebuilt Skia and a debug build of the
  crate with tests uses about 3.5 GB of target directory. Use a target directory with room and run
  `cargo clean -p infamous-ui-kit` rather than `cargo clean` between tasks if space is tight.

## Verified Vizia 0.4.0 facts (the plan was written against these)

Task 0 re-checks each against the registry source. They were verified on 2026-10-16.

| Fact | Consequence |
|---|---|
| `vizia 0.4.0` (crates.io, MIT) is signal-based (`Signal`, `Memo`, `Res`), not lens-based | Widget state is `Signal<T>`; `Signal::set`/`get` need no context |
| `vizia_core 0.4.0` has no default features; `vizia` adds the winit backend | `ui-kit` uses `vizia_core`; `apps/gallery` uses `vizia` |
| `vizia_baseview` and `vizia-plug` are not on crates.io; Vizia's workspace pins a git baseview fork (true for the 0.4.0 tag) — **2026-10-19, Task 26:** `baseview` itself is on crates.io since 2026-05 (MIT OR Apache-2.0, RustAudio) and Vizia's default branch pins `baseview =0.2.2` from the registry | Plugin editors are decision U2 / Task 26; see EDITOR-SPIKE.md |
| `View::event(&mut self, &mut EventContext, &mut Event)`, `View::element()` names the CSS element | Views are thin shells over the models |
| `EventContext::{modifiers(), mouse(), bounds(), capture(), release(), is_disabled()}` are public; `cx.mouse.cursor_y` is read through `mouse()` | Fine modifier is `cx.modifiers().shift()` |
| `WindowEvent::MouseScroll(x, y)`: lines for a wheel; pixel deltas are divided by 20 by the winit backend | `y` is used as notches unchanged |
| `ArcTrack::new(.., center, radius, span, angle_start, angle_end, mode).value(signal)` and `Ticks::new(.., KnobMode::Discrete(n))` exist; angles in degrees from 3 o'clock, so the 300-degree sweep is `-240..60` | The dial composes these instead of drawing |
| `Context::add_stylesheet` is append-only; no public removal; `EventContext::reload_styles` re-reads file-backed sheets | Themes are class-scoped token sets, not swapped sheets |
| `Context::toggle_class` does nothing on the root entity; `EventContext::toggle_class` works | `install` activates the theme via `EventContext` |
| A headless `Context` + `BackendContext` + `events::EventManager::flush_events` delivers events and resolves styles without a window | `gui::testing::Harness` |
| Properties used in `widgets.css` (`width`, `height`, `background-color`, `color`, `corner-radius`, `border-width`, `border-color`, `alignment`, `layout-type`, `gap`, `padding`, `font-size`, `text-align`, `opacity`, `outline-*`, pseudo-classes `:checked :disabled :hover :focus-visible`) appear in Vizia's own themes | Whether `var()` works for lengths is unverified: tokens are colours only |
| `Context::start_timer` routes through `modify_timer`, whose `while let` re-peeks a non-matching head without ever advancing — starting a *second* timer while another one runs busy-loops one core at 100 % before the window is even created (found 2026-10-19 by core dump, registry source confirmed) | A window may run at most ONE started timer; compose other periodic work on the `SyncTick` timer (Task 23's `CloseAfterTicks` closes the smoke test on it) |

## Design decisions

The decisions U1-U17 live in the spec. The ones a worker meets most:

| # | Decision |
|---|---|
| U5 | Vizia is pinned to `=0.4.0` |
| U7 | One crate, headless core plus `gui` feature |
| U8 | Models (pure) -> `Effect`s -> `Controller` -> `ParamBinding`; views only translate events and draw |
| U10 | Pull model: a 30 Hz `SyncTick` re-reads bindings and meters |
| U11 | Gesture `Begin` on press, `End` on release; wheel: `End` after 400 ms idle; keys and double click: complete gestures |
| U12 | A stepped dial's positions are index-based and even |
| U13 | Colours only from tokens; themes are root-class-scoped |
| U15/U16 | No dropdown, no text entry in v1 |
| U17 | The gallery is `apps/gallery` |

## Review Focus

1. **Gesture pairing.** Every `Begin` is followed by an `End`, also when the widget is disabled
   mid-drag, dropped, or the binding fails. Tests: `controller` (`a_failed_begin_aborts_the_whole_gesture_and_reports_once`,
   `dropping_mid_gesture_ends_it`), the dial and slider `disabling` tests.
2. **No empty edits.** A key press or reset that changes nothing emits no effects (an empty
   gesture would create an undo step in the application). Tests: `keys_are_complete_gestures_and_clamp_silently`,
   `next_and_previous_stop_at_the_ends_without_empty_gestures`.
3. **The stepped dial rests on a step and sends the host-normalised value** of that step, not its
   index fraction. Tests in `stepped_tests.rs`.
4. **No echo, no fight.** Host values do not overwrite the value during a gesture; a sync tick never
   calls the binding. Tests: `host_values_are_ignored_while_the_user_holds_the_dial`,
   `a_sync_tick_follows_the_host_value`.
5. **The headless core stays headless.** `mise run ui-kit-headless` and the absence of Vizia types
   outside `gui/`.
6. **The CSS contract** and that no widget needs a colour that is not a token.
7. **Accessibility.** Each widget sets role, name, numeric/text value; keyboard reaches every action
   a mouse can.
8. **Licences and pins.** `deny.toml` changes are only `BSL-1.0` and the five documented advisory ignores (U1 as extended 2026-10-18); Vizia stays `=0.4.0`; no new
   dependency beyond the three named above.

## File Structure

```
Cargo.toml  deny.toml  mise.toml                  members, pins, BSL-1.0, tasks      (Tasks 2, 3, 23, 24)
xtask/src/arch.rs  ARCHITECTURE.md                ui-kit layer tests, usage guide    (Tasks 1, 26)
crates/ui-kit/
  Cargo.toml                                      features default=[gui]             (Task 3)
  assets/themes/{tokens-dark,tokens-light,widgets}.css                                (Tasks 15, 17-22)
  assets/fonts/{Inter-Regular.ttf,Inter-SemiBold.ttf,LICENSE-OFL.txt}                 (Task 25, optional)
  src/lib.rs
  src/value/{normalized,range,steps,format}.rs    Normalized, ValueRange, Steps, ValueFormat   (Tasks 4-6)
  src/binding/{error,meta,traits,memory}.rs       ParamBinding, ParamMeta, MemoryBinding        (Task 7)
  src/input/{effect,gesture,controller}.rs        Effect, GestureTracker, Controller            (Task 8)
  src/input/continuous.rs                         shared constants, ControlKey, key_target      (Task 9)
  src/input/dial/{mod,mode,continuous,stepped}.rs DialModel and its two strategies              (Tasks 10, 11)
  src/input/slider.rs                             SliderModel, track_fraction                   (Task 12)
  src/model/{meter,toggle,selector}.rs            MeterBallistics, ToggleModel, SelectorModel   (Tasks 13, 14)
  src/theme/mod.rs                                ThemeId, token scanning                       (Task 15)
  src/gui/{sync,testing,theme}.rs                 SyncTick, Harness, install/ThemeManager       (Task 16)
  src/gui/{dial,slider,meter,toggle,selector}.rs  the views                                     (Tasks 17-21)
  src/gui/{layout,panel,fonts}.rs                 layout helpers, param_panel, fonts            (Tasks 22, 25)
  tests/theme_contract.rs                         the CSS contract                              (Tasks 15, 22)
apps/gallery/{Cargo.toml,src/{main,options}.rs}   the widget gallery                            (Task 23)
.github/workflows/ci.yml                          UI build, headless guard, smoke tests         (Task 24)
docs/superpowers/plans/2026-10-16-ui-kit/{API-NOTES,CI-NOTES,EDITOR-SPIKE,LEDGER}.md          (Tasks 0, 24, 26)
THIRD_PARTY.md                                                    font provenance + OFL    (Task 25)
```

## How this plan was verified (and what that does not prove)

Tasks 4-23 contain the full source of the crate. On 2026-10-16, before the plan was written, that
source was compiled and tested in a scratch crate **outside this repository** (a verification of the
snippets, not a copy of the product): 95 unit tests and 4 contract tests passed, `cargo clippy
--all-targets -- -D warnings` was clean under rustc 1.95, the headless build (`--no-default-features`)
did not pull in Vizia, and the gallery compiled and passed clippy. What that does **not** prove:

- it ran with rustc 1.95, not 1.99, and outside the workspace lint table (the same lints were copied);
- the views were never *seen*: layout, arc direction and colours are unverified until the gallery
  runs on a machine with a display (Task 23) and under Xvfb in CI (Task 24);
- nothing was run on macOS or under Wayland;
- `var()` for lengths, `font-weight`, and the exact Linux package list are unverified.

Where the plan and the real code or Vizia differ, **the plan is wrong**: fix the plan file in the
same commit as the code, and note the difference in the ledger.

## Known follow-ups (not part of this plan)

- **Plugin editors** (decision U2): Task 26 ends in a recommendation; the implementation belongs to
  sub-project 2's follow-up ("Plugin GUIs") and needs the human's answer.
- **The app's binding adapter** (commands through `Application::execute`) is sub-project 4.
- **Text entry, dropdown, XY pad, waveform/spectrum views, localisation** (spec non-goals).
- **Pixel goldens** if a regression ever slips past the model tests and the gallery (U4).
