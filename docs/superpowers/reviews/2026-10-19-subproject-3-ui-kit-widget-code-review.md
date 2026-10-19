# Sub-project 3 — ui-kit: code review of the merged widget library

**Sub-project:** 3 — ui-kit (`crates/ui-kit`, `apps/gallery`, ui-kit parts of `xtask/src/arch.rs`, `deny.toml`, `mise.toml`, `.github/workflows/ci.yml`, `ARCHITECTURE.md`)
**Spec:** [`../specs/2026-10-16-ui-kit-design.md`](../specs/2026-10-16-ui-kit-design.md) (decisions U1–U17)
**Plan:** [`../plans/2026-10-16-ui-kit/`](../plans/2026-10-16-ui-kit/README.md) (tasks 0–26, `LEDGER.md`, `shared-constraints.md`, `EDITOR-SPIKE.md`)
**Reviewed:** branch `design/rust-rewrite` at `2aaba24` (merge of `feat/ui-kit`), 2026-10-19
**Earlier review:** a light pass (arch-check, clippy, 123+6 tests, `cargo deny`) — not repeated here
**Method:** read spec, plan and every file in scope; read the Vizia 0.4.0 / vizia_reactive / skia-bindings registry sources
wherever behaviour depended on them; ran `cargo test -p infamous-ui-kit` (123 unit + 6 contract, green),
`--no-default-features` (96 + 6, green), clippy `--no-default-features --all-targets -D warnings` (clean),
`cargo doc -D warnings` with and without `gui` (clean), `cargo tree -i` for all five ignored advisories, an
out-of-tree probe crate (scratchpad, not in the repo) for numeric edge cases, and **10 copy-edit mutation checks**
(section "Mutation checks"; every edit restored from a backup copy, `git status` clean afterwards).
**Findings are verified in code unless marked "source-read only" (Vizia behaviour read but not run) or listed under "Not verified".**

## Verdict

No critical defects. The headless core is clean, small and well tested (value mapping, gesture pairing, stepped
dial maths, meter ballistics all hold up under adversarial probing except for the NaN/overflow cases in M1/M2),
the layering holds, there is no `unsafe`, no production `unwrap`/`expect`/`panic!`, no hard-coded colour in Rust, and
the five RUSTSEC ignores are justified exactly as `deny.toml` says. The **views are the weak half**: the
interaction path that real users exercise (pointer drag, press/release capture, double-click, DPI, disabling, lost
release, accessibility actions) is either untested or wrong, and the test harness cannot see Vizia's own event
pre-processing, which is why **I1** (toggle swallows the second of two quick clicks) shipped. Nothing here blocks
sub-project 4 from starting, but **I1, I2, I5, I6, I7 should be fixed before the app or any plugin editor builds on
the widgets**, and the decisions in "Decisions needed" (D2, D6, D7 especially) are cheapest *now*, while the only
consumer of the public API is the gallery.

## Strengths

- Clean two-layer split holds: `--no-default-features` builds and tests 96 + 6 tests with no Vizia/Skia in the tree.
- Gesture pairing is modelled correctly at three levels (`GestureTracker`, per-model `set_enabled`, `Controller::drop`);
  failed `begin_gesture` aborts the gesture and reports once (`controller.rs:56–77`); wheel gesture cannot be ended by a
  stray idle while a press is open (tested in both dial and slider).
- Stepped dial sends the *host-normalised* step value, not the index fraction, and tests discriminate the two
  (`stepped_tests.rs`).
- No per-event work in the models beyond a small `Vec<Effect>`; nothing in the crate touches an audio thread, locks,
  logs or does I/O (only `install` reads the user CSS path, once per reload).
- `Signal::set` is guarded by compare-then-set in every view, so an idle window does no binding re-runs at 30 Hz.
- Theme scoping by root class is verified end-to-end in a headless Vizia context (`gui/theme.rs` tests), including
  user-CSS ordering and reload.
- Font embedding is pinned by SHA-256 (`THIRD_PARTY.md` hashes re-computed: match) and parsed in a test.
- The deny ignores are *true*: `fxhash` reaches `ui-kit`'s `gui` feature via `vizia_core`/`vizia_style`; `ttf-parser`,
  `zvariant`, `zvariant_derive`, `zbus_names` appear only under `infamous-gallery -> vizia -> vizia_winit` (apps), never in
  `ui-kit`'s own tree (`cargo tree -p infamous-ui-kit -i <crate>` fails to find them). Consequence worth recording:
  **plugin editors inherit `RUSTSEC-2025-0057` (`fxhash`)** through `vizia_core`.

## Corrections to the earlier reviewer's beliefs

- *"`mise run ui-kit-headless` is not wired into CI."* **Wrong for CI, right for `rs-check`.** `ci.yml:80–83` runs the
  same two commands inline (Linux leg only); `mise.toml` `rs-check` does not include `ui-kit-headless`. The inline copy is
  weaker than the mise task (see M11).
- *"LEDGER `done` claims."* Test counts (123+6, 96+6) are true. "Task 23 screenshot-verified" cannot be verified without a
  display (see Not verified). All 154 task checkboxes in the task files are still `- [ ]`; the ledger is the only progress record.

## Conformance table

Legend: **present** / **partial** / **missing** / **n.v.** (not verifiable here).

### Spec requirements

| Spec | Requirement | Status | Evidence / gap |
|---|---|---|---|
| §Goal 1 | Dial continuous + stepped: drag, fine, scroll, keys, double-click, a11y labels | partial | all input present in `input/dial`; a11y is name/value only (I3); pixel constants not DPI-scaled (I2) |
| §Goal 2 | LabeledSlider: title, margin labels, live status | present | `gui/slider.rs::labeled_slider` |
| §Goal 3 | Behaviour testable without Vizia | present | 96 + 6 headless tests |
| §Goal 4 | One `ParamBinding` for CLAP and app, begin/set/end | present (contract gaps) | `binding/traits.rs`; no real implementer exists yet (I5, M3, M4) |
| §Goal 5 | CSS themes: dark, light, overrides, reload | present | `gui/theme.rs`; token/contract gaps (M6, M7) |
| §Goal 6 | Linux + macOS CI, gallery under Xvfb | partial | `ci.yml` written; **never run** (CI-NOTES); smoke steps `continue-on-error`; macOS smoke has no wall-clock guard (M11) |
| §Goal 7 | No GPL; `cargo deny` green | present | prior pass + `cargo tree -i` checks |
| U5 | `vizia =0.4.0` pinned | present | root `Cargo.toml:68–69` |
| U6 | ui-kit on `vizia_core`, not `vizia` | present, **unenforced** | nothing in `arch-check` or CI fails if `vizia` is added (M13) |
| U7 | Headless core + default `gui` feature | present | `Cargo.toml` features |
| U8 | Models → `Effect` → `Controller` → binding; views thin | present, views not thin enough | pointer translation lives in views and is untested (I4) |
| U9 | No workspace deps, no tracing | present | `Cargo.toml` |
| U10 | Pull model, one 30 Hz tick | present | `gui/sync.rs`; timer hazard (I7); stale-read flicker risk (I5) |
| U11 | Begin on press, End on release; wheel 400 ms idle; keys/double-click complete | present | models; but gestures can be left open (I6) |
| U12 | Stepped positions index-based, even | present | `steps.rs::position`, tested |
| U13 | Colours only via tokens, contract test | present, with holes | M6 |
| U14 | Never logs, never touches audio thread | present | grep: no `tracing`, no `print`; errors via `ErrorHandler` |
| U15/U16/U17 | No dropdown / text entry; gallery is an app | present | |
| §3 | `ParamMeta` fields; `Rc<dyn ParamBinding>`; Begin/End paired; failing begin aborts; errors to `on_error` | present | |
| §3 | "`GestureTracker` closes a gesture if the widget is dropped or disabled" | partial | it is `Controller::drop` + `set_enabled`; disabling is only noticed on the next window event (I6) |
| §4 | `Normalized`, `ValueRange` (Linear/Log/Power), `Steps`, `ValueFormat` | present | tests incl. NaN/inf; extreme spans overflow (M1) |
| §5 Dial | arc from min **or from centre for bipolar ranges** | **missing** | `ArcTrack::new(.., false, ..)` always (`dial.rs:61`); `ValueRange::is_bipolar` has no non-test caller |
| §5 Dial | value text hidden with `.show_value(false)` | **missing** | not implemented anywhere (LEDGER row 22 flags it as "deferred, no task owns it") |
| §5 Dial | role, name, numeric value, text value, `navigable` | partial | set, but no min/max/step and no action handling (I3) |
| §5 Slider | press jumps, fine drag relative, scroll/keys/reset, vertical bare track | present | |
| §5 Meter | horizontal **or vertical**; ranges; ballistics; clip click; role Meter | partial | horizontal only; range fixed to -60..0 / 0..24 (`Meter::new` has no range/orientation) (I8) |
| §5 Toggle/Bypass | click or Space/Enter, `Begin Set End`, bypass class | present, **buggy** | fast second click swallowed (I1) |
| §5 Selector | segments ≤5 else arrows; click/keys/scroll | present | a11y thin (M9) |
| §5 Layout | `panel`, `row`, `column`, **`spacer`** | **partial** | `spacer` missing (I8) |
| §5 ParamPanel | kind → control mapping | present | `gui/panel.rs`, tested |
| §6 | GUI-thread only; wait-free meter source; no main-thread assumption | present | nothing in the crate checks the thread; Vizia's own runtime does (see Not verified) |
| §7 | Three CSS files, class-scoped tokens, `install`, `ThemeEvent::{Select,Reload}`, user CSS last | present | spec text says tokens "on `:root`", code is class-scoped (amended in plan only; M15) |
| §7 | "F5 reloads in debug builds" | inaccurate | Vizia handles F5 in **all** builds (`event_manager.rs:553`) |
| §8 | Bundled Inter, `add_font_mem` | present | SemiBold is registered but no CSS rule uses a weight (P2) |
| §9 | Test plan rows | partial | views: pointer path, dial/slider/meter a11y, disabled, stepped dial view not covered (I4) |
| §9 | Headless guard in `mise` and CI | partial | mise yes, CI yes (weak), **not in `rs-check`** (M11) |
| §10 | Logging fields `ui.widget`, `ui.param.id`, `ui.gesture`, `error.type` | **not achievable** | `BindingError` carries none of widget/param/gesture (M3) |
| §11 | CI matrix | n.v. | workflow never executed |
| §12 | Licences | present | |

### Plan tasks 0–26

| Tasks | Deliverable | Status |
|---|---|---|
| 0–3 | API inventory, arch rules, licence policy, crate skeleton | present; `arch.rs` tests present; layer arrays hand-maintained (M13) |
| 4–6 | `Normalized`/`ValueRange`, `Steps`, `ValueFormat` | present |
| 7–9 | binding, controller, shared constants | present |
| 10–14 | dial (both modes), slider, meter, toggle, selector models | present |
| 15–16 | tokens, contract test, sync, harness, `install` | present; `Harness` is `#[cfg(test)] pub(crate)` so downstream crates cannot reuse it (D8) |
| 17–22 | dial, slider, meter, toggle, selector views; layout; `param_panel` | present except spec items in I8; view tests thin (I4) |
| 23 | gallery | present; shows vertical slider; `--seconds 0` never exits (M12) |
| 24 | CI + mise | present, unproven on a runner, partly non-gating (M11) |
| 25 | bundled fonts | present, hash-pinned |
| 26 | editor spike | present; matches code (the usage guide is in `ARCHITECTURE.md`); the "live host test" was not run (recorded as such); `ARCHITECTURE.md` points to EDITOR-SPIKE for the timer defect, which it does not mention (M15) |
| all | task checkboxes | **0 of 154 ticked**; ledger says done (M15) |

## Important

Group A (view input path): I1, I2, I4, I6 share one root cause — the views translate window events with no testable seam. Fix I4 first (it enables regression tests for the rest).
Group B (binding contract): I5, M3, M4, M5 (decide D2, D6, D7 together).

**I1. A toggle ignores the second of two quick clicks (source-read only).** `gui/toggle.rs:99–102` activates on `WindowEvent::MouseDown`.
Vizia's event manager, on a second press within `double_click_interval` (500 ms) at the same pixel, emits `MouseDoubleClick`
and then calls `meta.consume()` on the `MouseDown` (`vizia_core event_manager.rs:343–359`), and consumed events are skipped
(`:113–116`). The toggle has no `MouseDoubleClick` arm, and its comment (`toggle.rs:97`) claims "two presses net to zero".
*Failure:* click Bypass on, click again within half a second: it stays on. The selector is unaffected (it uses `on_press`, which
fires from `Press`). `Harness::send` uses `emit_to`, which skips `internal_state_updates`, so no test can see this (see I4).
*Fix:* activate on `WindowEvent::Press` (use `.on_press` like the selector, which also gives press-release-on-same-target semantics
and ignores disabled), keep Space/Enter on `KeyUp`; add a test that drives a real `EventManager` with two `MouseDown`/`MouseUp` pairs
(needs a window-origin event or a `Press` test). *Size:* S. *Depends on:* none (benefits from I4).

**I2. Drag sensitivity is in physical pixels, not logical (source-read only).** `cx.mouse().cursor_y` and `WindowEvent::MouseMove(x, y)`
are `PhysicalPosition` values (`vizia_winit application.rs:671–675`); `DRAG_PER_PIXEL = 1/200` and `STEPPED_PIXELS_PER_STEP = 24`
(`input/continuous.rs:6,16`) are applied raw (`gui/dial.rs:153,159`). `grep scale_factor crates/ui-kit/src` finds nothing.
*Failure:* on a 2× display (every Retina Mac, the stated target) a full-range drag is 100 logical px and a stepped step is 12 logical px,
half the intended travel; fine mode (×0.1) likewise. The slider is unaffected (it uses `bounds()`, same unit as the pointer).
*Fix:* in `Dial::event` divide the y delta (or y) by `cx.scale_factor()` before building `DialInput`, so models stay in logical pixels;
unit-test the conversion as a pure function. *Size:* S. *Depends on:* I4 (testable seam).

**I3. Accessibility is half-done: values without range, no actions.** Spec §5 and Review Focus 7 require role, name, numeric and text
value *and* keyboard reach. Delivered: roles/names/values (`dial.rs:88–93`, `slider.rs:93`, `meter.rs:70`, `toggle.rs`, `selector.rs:84`).
Missing, compared with Vizia's own `Knob`/`Slider` (`views/knob.rs:145–200`, `slider.rs:209–226`): no `View::accessibility` override, so no
`min_numeric_value`/`max_numeric_value`/step (a screen reader gets "slider 33.3" with no range); no `WindowEvent::ActionRequest` handling
(`Increment`, `Decrement`, `SetValue`, `Click`), so VoiceOver/Orca cannot operate dial, slider, toggle (Switch) or selector; the vertical
slider sets no orientation; the segmented selector is a `RadioGroup` whose children are plain labels with no `selected`/role, and the `<`/`>`
arrows have no accessible name. Dial, slider and meter a11y are not asserted in any test (only toggle and selector read `tree_updates`).
*Fix:* add `accessibility()` overrides (0..100 and step), map `ActionRequest` to the existing `Input` enums (so gestures stay paired),
set orientation, give segments `Role::RadioButton` + `selected`, name the arrows; assert via `process_tree_updates`. *Size:* M.

**I4. The pointer path of dial and slider is untested; the harness cannot exercise Vizia's event pre-processing.** No gui test sends
`MouseDown`/`MouseMove`/`MouseUp` to a dial or slider track (grep: pointer events appear only in toggle/meter tests). Mutation checks
that **survived the full suite**: changing the dial's `MouseMove` handler to pass `y: 0.0` (X1), inverting the vertical slider's
`track_fraction` flag (X2), deleting `set_host_value` from `Dial::sync` (X7; the test named `a_sync_tick_follows_the_host_value`
only asserts "no echo", never "follows"). The LEDGER (rows 17/18) records the pointer path as "exercised nowhere at view level".
Root cause: `Harness::send` uses `emit_to` (no capture, no hover, no `internal_state_updates`, no cursor position, no bounds).
*Fix:* (a) extract the event→input translation into pure functions (`fn dial_input(&WindowEvent, mouse_y, scale, fine) -> Option<DialInput>`,
same for slider with bounds) and table-test them; (b) extend `Harness` with `set_cursor`, `set_bounds` and a "real routing" send that goes
through `EventManager` with a window origin, so I1/I6-style behaviour can be asserted; (c) rename or strengthen the misnamed sync test.
*Size:* M. *Unblocks:* I1, I2, I6 regression tests.

**I5. The binding contract is silent on read-your-writes, mid-gesture failure and parameter-info change.** (`binding/traits.rs`, `input/controller.rs`)
(a) After `End` the next 30 Hz tick adopts `binding.normalized()` (`dial.rs:119`). For the planned app binding (commands through
`Application::execute`, `normalized()` fed from engine `Event`s — spec §3) the value read right after release can still be the *old* one
for one or more ticks, so the dial would snap back and then forward. The trait says only "current value as seen by the host or the
application". *Fix (decision D2):* either require optimistic read-your-writes in the trait docs plus a conformance test helper, or add a
short settle window in the models (`set_host_value` ignored for ~250 ms after `End` unless it equals the last written value).
(b) A failing `set_normalized` is reported once per call and the gesture continues: probed 5 effects → 4 reports; during a drag against a
binding that returns `Unavailable` the handler fires at mouse-move rate (log flood). No widget ever learns the binding is gone.
*Fix:* latch one report per gesture in `Controller`, expose `Unavailable` to the view (disable the control).
(c) `meta()` is cloned once at build (`dial.rs:43`, `slider.rs:55`, …); CLAP parameter-info changes (rescan) never reach a widget. *Fix:* document as static,
or add `fn meta_revision(&self) -> u32` and rebuild on change. (d) `normalized()` modulation semantics (plain vs modulated) unspecified.
*Verification gap:* no real binding exists (compressor does not use ui-kit), so implementability by nice-plug's `ParamSetter` and by the
app is **reasoned, not proven** — the trait is `&self`, GUI-thread-only, `Rc`-held, which fits `Arc<dyn GuiContext>` + per-call
`ParamSetter::new`. *Size:* M (code), S (docs). *Related:* M3.

**I6. Gestures can be left open.** (`gui/dial.rs:96–180`, `slider.rs`, `toggle.rs`, `selector.rs`, `sync.rs`)
(a) `set_enabled(!cx.is_disabled())` runs only inside the window-event branch; `sync()` never reconciles it. Disabling a widget mid-drag or
mid-wheel (e.g. the app disables the control while the engine restarts) leaves `Begin` open on the host until some later window event
reaches that widget; `set_host_value` stays blocked meanwhile. (b) There is no recovery when the release is lost (window deactivated by the
keyboard mid-drag): no `FocusOut`/`MouseLeave` arm and `MouseMove` never checks `cx.mouse().left.state`, so a later hover move keeps dragging
a dial the user has released. (c) The wheel gesture is ended only by the `SyncTick` check `last_scroll.elapsed() >= 400 ms`: if `start_sync`
is not called (nothing enforces it; it is a documented convention) a wheel gesture never ends and the host sees a permanent touch.
*Fix:* in `sync()` call `set_enabled(...)` and apply its effects; in `MouseMove`, treat "button not pressed" as `PointerUp`; end any open
gesture on `FocusOut`; end the scroll gesture from a per-widget deadline checked on every event too, and debug-assert that a sync tick has been seen.
Test with the I4 harness. *Size:* S–M. *Reasoned from code; not reproduced on a real window.*

**I7. `start_sync` is a loaded gun, and the kit has turned an upstream bug into an app-wide rule.** Confirmed in the registry source:
`Context::modify_timer` (`vizia_core context/mod.rs:743–754`) loops `while let Some(next) = peek()` without popping when the head is another
timer, i.e. an infinite loop; starting any second timer while one runs busy-loops one core. `start_sync` (`sync.rs:27`) is not idempotent and
cannot see timers the app starts, so (1) calling it twice, or (2) sub-project 4 using any `add_timer`/`start_timer` (autosave, level polling,
animations) hangs the window at 100 % CPU *before it is created*. `ARCHITECTURE.md:97–101` documents the rule but cites EDITOR-SPIKE.md, which
does not mention it (M15). *Fix:* make `start_sync` idempotent via a marker model; provide a tick-based scheduler (`SyncTick` counting helper,
the gallery's `CloseAfterTicks` generalised) so consumers never need a second timer; file/patch the upstream bug and record the plan (decision D3).
*Size:* S (guard + helper), L (upstream). *Blocks:* sub-project 4 design.

**I8. Spec §5 items neither delivered nor amended.** Missing: bipolar arc from centre (`ValueRange::is_bipolar` is dead outside tests; dial hard-codes
`ArcTrack::new(.., false, ..)`), `Dial::show_value(false)`, `spacer`, vertical meter orientation, configurable meter range (`Meter::new(cx, source,
kind, name)` only offers the two default ranges; `MeterBallistics::new` takes any range but see M1). The ledger (row 22) flags `spacer`/`show_value`
as "for the human" and nobody answered; the others were never in a task (`task-19` does not mention orientation). *Fix:* decide D1, then
either implement (S each; bipolar needs the normalised position of zero) or amend spec §5 with the deferral and delete dead API. *Size:* M overall.

## Minor

**M1. Public numeric constructors accept values that panic or produce garbage (probed).**
`MeterBallistics::new(Level, f32::NAN, 0.0)` and `new(Level, 0.0, -3000.0)` **panic** in `advance` (`meter.rs:75`, `f32::clamp` with NaN/inverted bounds);
`new(.., -10.0, -10.0)` gives `fill() == 1` (division by zero, `meter.rs:134`); inverted range gives `-0`. `ValueRange::linear(-3e38, 3e38)` is accepted and
`to_plain(0.5) == inf`, `to_normalized(0) == 0` (span overflows); `new(1e-38, 3e38, Logarithmic)` gives `to_plain(0.5) == inf`; `Power(1e-30)`/`Power(1e30)`
break the round trip (`to_plain(0.5)=1` vs `to_normalized(0.5)=0`). Only the gallery calls these today, so no user-visible failure yet.
*Fix:* `MeterBallistics::new -> Result` (finite, floor < ceiling); `ValueRange::new` additionally requires `(max-min).is_finite()`, `(max/min).is_finite()` for log, and a sane exponent band
(say 1e-3..1e3); add the probed cases as tests. *Size:* S.

**M2. NaN/inf pointer and scroll input slam values (probed).** `DialInput::PointerMove { y: NaN }` yields `Set(0.0)` because `Normalized::offset(NaN)` goes through
`Normalized::new(NaN) = 0` (`normalized.rs:28`); the NaN is stored as `drag_last_y`, so every later move is NaN until release. In stepped mode a NaN permanently poisons
`drag_travel` (`stepped.rs:40–44`; `NaN as i32 == 0`, `travel -= NaN`) for the rest of the drag. `SliderInput::PointerDown { fraction: NaN }` sets the slider to its minimum
(`track_fraction` returns NaN for a NaN pointer, `slider.rs:54–60`, `NaN.clamp()` stays NaN). `SelectorModel::Scroll` already guards non-finite input (`selector.rs:101`) — the dial/slider do not.
Real winit does not send NaN, but the models are public API driven by other toolkits. *Fix:* make `offset` return `self` for non-finite deltas, drop non-finite inputs at the model boundary, guard `take_whole`. *Size:* S.

**M3. Error reporting cannot satisfy spec §10 and has no per-gesture discipline.** `BindingError` has no param id, widget or gesture phase, so a root cannot log `ui.param.id`, `ui.widget`,
`ui.gesture` (the `param_panel` doc admits it, `panel.rs:12–22`); `Gesture(String)` allocates; one report per failing call (I5b); a second `Begin` that fails while open leaves the host with
`Begin, Begin, End` (probed; only reachable by bypassing the tracker, but `Controller::apply` is public). *Fix:* handler receives `BindingFailure { param_id, widget, phase, error }`;
`Controller` tracks `faulted` per gesture. Breaking change, cheap now (D6). *Size:* S–M. *Related:* I5.

**M4. `ParamMeta` invariants are not enforced (public fields).** (`binding/meta.rs:20–36`) A hand-built meta can disagree with itself: `Stepped(steps)` with a range that is not first..last collapses all steps (`range.to_normalized` clamps);
`Selector` ignores `meta.range` and assumes `0..n-1` (`selector.rs:48`, `model/selector.rs:70`); `DialModel::new` silently treats `Toggle`/`Choice` as continuous (`dial/mod.rs:73`); `default_plain` is never validated;
`ParamMeta::choice` returns `RangeError::Bounds` ("range bounds must be finite and min < max") for a one-option list — misleading (`meta.rs:90–103`). *Fix:* private fields + accessors, validated constructor, a `MetaError`,
and have `Selector::new`/`param_panel` return/accept errors instead of `None`/silent skip (`panel.rs:46–52`) (D7). *Size:* M.

**M5. `Controller` tests miss the double-End regression (mutation X3 survived).** Removing `self.open = false` from `finish` (`controller.rs:80–86`) keeps all tests green, although `Drop` would then send a second `end_gesture` after every completed gesture.
No test asserts calls *after* dropping a controller that finished cleanly, or a `Begin End Begin End` sequence. Also document that `Drop` calls into the binding during window teardown. *Size:* S.

**M6. The theme contract does not pin what it claims.** Mutations: `color: grey;` in `widgets.css` passes all 6 contract tests (the keyword list has 17 names and omits `grey`, `orange`, `cyan`, …, and the functional list omits `hwb(`, `lab(`, `lch(`, `oklab(`, `color(`, `currentcolor`);
renaming `.ui-theme-light` to `.ui-theme-lite` in `tokens-light.css` passes the headless contract and is only caught by a `gui` test (X6a/X6b); renaming a rule's class so it never matches a view (`.ui-togglee:checked`) passes everything (X10) — no test cross-checks classes the views set against selectors in `widgets.css`;
a CSS syntax error is swallowed by `install` (`theme.rs:22–26`, `.ok()`) and only caught incidentally by the theme probe tests (X9). `strip_comments` exists three times (`theme/mod.rs`, `tests/theme_contract.rs` twice). *Fix:* switch the literal-colour rule to an allow-list (a colour-valued property must be `var(--ui-*)` or `inherit`/`none`), assert each token file declares exactly its `ThemeId::class()` scope, collect `class("…")`/`toggle_class("…")` literals from `src/gui` and compare with `.ui-*` selectors both ways, return a `Result` from `install`. *Size:* S–M.

**M7. Contrast is unchecked and some pairs fail WCAG (computed from the token hexes).** Dark: text on accent (`.ui-toggle:checked`, `.ui-selector-segment:checked`) **2.11:1**, text on warn (`.ui-toggle.bypass:checked`) **1.65:1**.
Light: text on accent 3.71, on warn 4.23, accent status text on surface 4.17 (13 px). The rest are fine (text on surface 13.7/15.5; dim on panel 4.65/5.8). *Fix:* add `--ui-on-accent`/`--ui-on-warn` tokens (both themes) used by those rules, add a contrast assertion over
(foreground, background) pairs to `theme_contract.rs`. *Size:* S.

**M8. Views never consume the events they handle (source-read only).** `Dial`/`SliderTrack`/`Selector` act on `MouseScroll` and arrow/page keys but never call `meta.consume()`; both bubble. Inside a Vizia `ScrollView` with overflow (`scrollview.rs:416–437`) the wheel scrolls the page *and* turns the dial;
arrow keys bubble to ancestors. `param_panel` has no scroll container today, but sub-project 4 will put panels in scrollable strips. *Fix:* consume handled scroll/key/press events. *Size:* S.

**M9. Selector details.** Wheel residue is never reset (the dial resets it on idle; `scroll_accumulated`, `model/selector.rs:107`, lives until the next notch, so 0.5 notch today + 0.5 notch next week steps); `SelectorModel::new` returns `Option` while everything else returns `Result`; no Home/End/Page; the a11y points are in I3. *Size:* S.

**M10. Meter view smaller points.** The hot threshold `HOT_DB = -6` makes a gain-reduction meter permanently `hot` and relies on CSS rule order to show the warn colour (`meter.rs:14,112`, `widgets.css` `.ui-meter.gain-reduction`); a click clears the latch but a 30 Hz numeric a11y value changes every tick (screen-reader chatter); the 2 px hold marker is positioned at `left: hold%` so at 100 % it overhangs the track (layout unverified visually). *Fix:* set `hot` only for `MeterKind::Level`; update a11y value on change thresholds. *Size:* S.

**M11. Build gates are weaker than they look.**
(a) `rs-check` (`mise.toml:19–26`) omits `ui-kit-headless`; CI has an inline copy (`ci.yml:80–83`) that is **not** the same logic: `! cargo tree … | grep …` passes when `cargo tree` itself fails (verified with `bash -e`: step exit 0 for a nonexistent package), whereas the mise task has `|| exit 1`. The LEDGER already admits the weaker grep form.
(b) Both gallery smoke steps are `continue-on-error: true` and stay that way "until it has passed once"; no one owns removing it.
(c) The macOS smoke (`ci.yml:110–113`) has no wall-clock guard; the gallery closes itself only by counting `SyncTick`s, so if ticks stop it runs until the 45-minute job timeout.
(d) The `rust` job runs on `pull_request` only (`ci.yml:32`): a push to `main` runs no UI build or test.
(e) The workflow has never run (CI-NOTES "nothing here has been proven by an actual GitHub Actions run"); Skia download, GL package list and Xvfb are all unproven.
(f) `cargo-deny-action@v2` is unpinned while `mise.toml` pins `cargo-deny 0.20.2`.
*Fix:* CI step `run: mise run ui-kit-headless`; add the task to `rs-check`; `timeout 120` (or `gtimeout`) around the macOS smoke; remove `continue-on-error` after the first green run (put a dated TODO in the workflow); trigger on `push` to `main`; pin the action's cargo-deny version. *Size:* S.

**M12. Gallery can hang CI and hides construction errors.** `--seconds 0` parses to `Some(0)`, `CloseAfterTicks` returns early when `ticks_left == 0` (`main.rs:57–60`) and the window never closes; `--seconds soon` silently means "run forever" (`options.rs:27`). The close is counted in ticks, not wall-clock, so a stalled event loop stretches "2 s" indefinitely. The Linux step is safe only because of the shell `timeout 60`. `ValueRange::…unwrap_or(ValueRange::UNIT)` (`main.rs:87,95,…`) would hide a broken range as a wrong-looking widget. No test builds the gallery's view tree. The screenshot is taken after a fixed `sleep 4`. *Fix:* reject `--seconds 0`/unparsable with an error exit, close on `Instant` deadline as well as ticks, `expect` with message is forbidden by lints so return a `Result`. *Size:* S.

**M13. Architecture rules do not protect the UI boundary.** `xtask/src/arch.rs` forbids `clack-*`/`nice-plug*` below the adapters (`:184–186`) but has no rule for `vizia*`/`skia*`/`winit*`: U6 ("ui-kit depends on `vizia_core`, not `vizia`") and "no UI toolkit in domain/dsp/mir/units/application/adapters/plugin-sdk" are conventions only.
The layer arrays in the tests (`everything`, `inner`, `:599–630`) are hand-maintained ("Update when a Layer variant is added"), i.e. they can silently go stale. *Fix:* a `ForbiddenUiToolkit` violation (allowed only in `ui-kit` and `apps/*`; `ui-kit` allowed `vizia_core` only), `Layer::ALL` with an exhaustive match test. *Size:* S.

**M14. Supply chain and build cost.** `skia-bindings` downloads a prebuilt Skia tarball from `github.com/rust-skia/skia-binaries` at build time (`build_support/binary_cache/env.rs:18–23`); `download.rs` contains no content hash, so integrity rests on TLS and the release tag, outside what `cargo deny` and `Cargo.lock` see. `gui` is a default feature and `apps/gallery` is a default workspace member (no `default-members`), so `cargo build|test|clippy --workspace` — and therefore every `rs-check` — needs network and compiles Skia; plugin cdylibs that enable `gui` (default) will too. *Fix (decision D4):* set `default-members` without the gallery, mirror the Skia archive via `SKIA_BINARIES_URL` in CI or pre-warm the cache, document it. Record that plugin editors inherit `RUSTSEC-2025-0057`. *Size:* S–M.

**M15. Doc and plan drift.** `ARCHITECTURE.md:97–101` cites EDITOR-SPIKE.md for the timer defect (it is only in `shared-constraints.md`); `ARCHITECTURE.md` says nothing about Vizia needing the process main thread on macOS (spec §6 defers it to sub-project 4) nor the U2 outcome (floating generic panel in v1); spec §7 still says tokens live "on `:root`" (code and plan are class-scoped) and "F5 in debug builds" (it is all builds); spec §3 attributes the dropped-widget guarantee to `GestureTracker` (it is `Controller::drop`);
`gui/testing.rs:37–48` carries `#[allow(dead_code)]` with comments saying "until the widget tests land" (they have); 0/154 plan checkboxes ticked. *Fix:* one docs commit. *Size:* S.

## Polish

- **P1.** `DialModel` and `SliderModel` duplicate `set_host_value`, `set_enabled`, `move_to`, double-click and key handling; the views duplicate the 70-line event translation. Extract a shared pointer-gesture core after I4.
- **P2.** `Inter-SemiBold.ttf` (420 KB) is embedded and registered but `widgets.css` never sets a `font-weight`; either use it for titles or drop it (`fonts.rs:5–10`).
- **P3.** The root must carry class `ui-surface` for font and background; `install` already toggles theme classes on the root and could add it.
- **P4.** Per-tick allocation: every widget formats and clones a `String` each 33 ms (`model.text()` + `Signal::get`), `tick_positions()`/`is_stepped()` build a `Vec`, `handle()` returns a `Vec<Effect>` per event. GUI thread only, not a real-time issue; trivial at 100 widgets.
- **P5.** Releasing Shift mid slider-drag makes the value jump to the pointer (`slider.rs::PointerMove` re-anchor only in the fine direction) — pinned by a test, so intentional; revisit if it feels wrong.
- **P6.** Tests with no assertion or a misleading name: `the_labelled_composite_builds_with_default_and_custom_margin_labels` (`slider.rs:~330`) asserts nothing; `a_sync_tick_follows_the_host_value` (dial) only asserts no echo (see I4); `gui/theme.rs` tests use predictable `temp_dir()/ui-kit-*-<pid>` paths and leak them on panic.
- **P7.** `Toggle` activates on any `KeyUp` of Space/Enter even if the matching `KeyDown` happened elsewhere (focus arrived mid-press).
- **P8.** Glob re-export `pub use continuous::*` exposes tuning constants and `fine_factor` as API; `ParamKind::Choice(Vec<String>)` clones option lists per widget.
- **P9.** `ValueFormat::Hz` renders 999.6 as "1000 Hz" (documented and tested); a `Percent` is unclamped.
- **P10.** No read-only/automation-only state besides `disabled`; `param_panel` silently skips an invalid `Choice` and has no scroll container.

## Mutation checks

All edits applied to a copy of the working tree file, run with `cargo test -p infamous-ui-kit`, restored from a scratchpad backup; `git status` was empty after every run and at the end.

| # | Edit | Result | Verdict |
|---|---|---|---|
| X1 | `dial.rs:159` pass `y: 0.0` in `PointerMove` | 123+6 pass | **gap** (I4) |
| X2 | `slider.rs:127` vertical `track_fraction(.., false)` | pass | **gap** (I4) |
| X3 | `controller.rs:81` remove `self.open = false` in `finish` | pass | **gap** (M5) |
| X4 | `steps.rs` tie `<` → `<=` | `nearest_snaps_and_breaks_ties_downwards` fails | killed |
| X5 | `widgets.css` `color: grey;` | pass | **gap** (M6) |
| X6a | `tokens-light.css` class renamed, `--no-default-features` | pass | **gap** headless (M6) |
| X6b | same, default features | `the_root_class_selects_which_token_set_a_widget_sees` fails | killed (gui only) |
| X7 | delete `set_host_value` from `Dial::sync` | pass | **gap** (I4) |
| X8 | meter click no longer resets the clip latch | `a_sync_tick_pulls_a_reading_into_the_bar` fails | killed |
| X9 | break a closing brace in `widgets.css` | three `gui::theme` tests fail | killed incidentally (not by the contract) |
| X10 | `.ui-toggle:checked` → `.ui-togglee:checked` | pass | **gap** (M6) |

## Dependencies between findings

- I4 → I1, I2, I6 (regression tests need the seam) ; I2, I6 touch the same event closures — do them in one change.
- I3 builds on I4's seam (ActionRequest → existing `*Input` enums).
- I5 ↔ M3 ↔ M4 are all breaking changes to `binding/`; do together (D2, D6, D7), before any real binding is written.
- I7 should land before sub-project 4 designs periodic work.
- I8 depends on D1; bipolar arc also wants M1-style validation (position of zero must be finite).
- M6, M7 both extend `tests/theme_contract.rs`; M11 and M13 are independent S items that fit one CI/xtask change.

Suggested order for the plan: **(1)** I4 harness/seam → I1, I2, I6, M8 together; **(2)** binding contract batch (I5, M3, M4, M5) after D2/D6/D7; **(3)** I7 guard + scheduler; **(4)** I3 a11y; **(5)** I8 per D1; **(6)** M1, M2, M6, M7, M9, M10; **(7)** M11–M15 gates/docs; polish as time allows.

## Decisions needed

| # | Question | Recommendation |
|---|---|---|
| D1 | Spec §5 items not delivered (bipolar arc, `show_value`, `spacer`, vertical meter, meter range): implement now or amend the spec and defer? | Implement bipolar arc, `show_value`, `spacer`, meter range (S each); defer vertical meter to sub-project 5 and amend the spec |
| D2 | Who owns read-your-writes: the binding (optimistic `normalized()`) or the kit (settle window after `End`)? | Both: document it as a trait requirement and add a 250 ms settle window as defence |
| D3 | The one-timer rule: guard + tick scheduler only, or also invest in an upstream fix/patch of `modify_timer`? | Guard + scheduler now; open the upstream issue/PR; no vendoring |
| D4 | Keep `gui` as a default feature and the gallery as a default member (every workspace build compiles Skia), and how to treat the unhashed Skia download? | Keep U7; add `default-members` without the gallery; mirror/cache the Skia archive in CI |
| D5 | Accessibility depth for v1: full actions + ranges (I3) or documented limitation? | Implement; the Vizia primitives already exist |
| D6 | Change `BindingError`/handler to a context-carrying `BindingFailure` (breaking)? | Yes, now; no consumer besides the gallery |
| D7 | Make `ParamMeta` fields private with a validated builder (breaking)? | Yes, same window |
| D8 | Export `gui::testing::Harness` (feature `test-support`) so plugins and the app can test their own panels? | Yes, after the I4 extension |
| D9 | Toggle semantics: activate on press (current) or on release (`Press`, standard, cancellable)? | On `Press` (also fixes I1) |

## Not verified

- **Anything visual or interactive on a real window.** No display was used (rule); the gallery was not run. Layout, arc direction, thumb at 0 %, hold-marker overhang, focus ring, fonts as rendered, the LEDGER's "screenshot-verified" decisions (vertical fill direction) are unconfirmed.
- **macOS, Wayland, XWayland, fractional scaling**; I2's effect on a real HiDPI display (derived from winit/Vizia source).
- **Vizia runtime behaviour read only from source:** I1 (double-click `MouseDown` consumption), M8 (scroll bubbling), the `modify_timer` infinite loop (read, not run).
- **CI:** `ci.yml` and the Skia download were never executed on a runner; build-time and disk numbers are not measured (the target directory was already warm).
- **A real binding:** no nice-plug or app `ParamBinding` exists; I5's implementability claims are by reading the trait and nice-plug's documented `ParamSetter` model, not by compiling one.
- **Plugin-editor threading:** `vizia_reactive` keeps its runtime thread-local and, once `Runtime::init_on_ui_thread` has run (it does in the winit `Application`), pins one process-global UI thread (`runtime.rs:30–45,95–125`) and panics on another; whether the baseview backend does the same, and how a DAW that creates editors on different threads behaves, is untested. Also, widgets built outside a `Binding`/`List` scope put their `Signal`s in the thread's root reactive scope, which (by reading `vizia_reactive`) is never disposed when the window closes — a small per-open leak in a long-lived host; not measured.
- **Assistive technology:** no screen reader or AT-SPI client was run; I3 compares node properties with Vizia's own widgets.
- **Not re-run:** `cargo xtask arch-check`, `cargo deny check` (taken from the earlier pass); the `nice-plug`/clap-validator side; the spec's headless claim "`cargo tree … must not mention vizia or skia`" was re-run by the mise logic and by `cargo tree -p infamous-ui-kit -i`, not by CI.
- The probe crate and scratch workspace used for edge-case checks live in the session scratchpad, not in the repository.
