# Sub-project 3 - ui-kit

**Date:** 2026-10-16 · **Branch:** `design/rust-rewrite` · **Status:** draft
**Umbrella spec:** [`2026-10-15-rust-architecture-overview-design.md`](2026-10-15-rust-architecture-overview-design.md)
(decisions D3, D4, D11, D13, D14; sections 1, 3, 6, 8, 11 and the sub-project index). Sibling
specs: [`2026-10-15-audio-engine-design.md`](2026-10-15-audio-engine-design.md) (style reference).
The plan is [`../plans/2026-10-16-ui-kit/`](../plans/2026-10-16-ui-kit/README.md).

## Decisions needing the user

**Decided 2026-10-17:** the user delegated U1-U4; all four recommendations below are accepted.
The plan executes them as written.

Original questions (licence policy, third-party code, project direction):

| # | Question | Recommendation |
|---|---|---|
| U1 | **Dependency policy:** (a) allow `BSL-1.0` (Boost) in `deny.toml`: `xxhash-rust` (via `vizia_core` -> `qfilter`) is Boost-licensed and unavoidable; Boost is permissive, OSI approved, no copyleft. (b) Acknowledge `unmaintained` RustSec notices with `ignore` entries and a reason each. Originally two: `RUSTSEC-2025-0057` (`fxhash`, a hard dependency of `vizia_core` and `vizia_style`) and `RUSTSEC-2026-0192` (`ttf-parser`, through winit's window decorations: apps and the gallery only, never the headless core). **Extended 2026-10-18 (human-approved) after Task 0's probe found three more of the same class:** `RUSTSEC-2026-0370` (`zvariant`), `RUSTSEC-2026-0371` (`zbus_names`), `RUSTSEC-2026-0372` (`zvariant_derive`) — all via accesskit's Linux accessibility (AT-SPI) support (`accesskit_unix` -> `zbus` -> `zvariant`), so apps and the gallery only, never the headless core. None is a vulnerability; `cargo deny check` fails on all five without the ignores | Accept all. (a) is as permissive as MIT; (b) is a maintenance warning in the toolkit stack, no safe alternative exists within Vizia, and the entries carry reasons so they are reviewed when Vizia, winit or accesskit move on |
| U2 | **Plugin editor backend:** the published `vizia 0.4.0` has only the winit backend. `vizia_baseview` (needed for DAW-embedded editors) is **not on crates.io**; in Vizia's repo it depends on a git fork of baseview. Using it means a `git` dependency pinned to a commit (and `allow-git` entries in `deny.toml`), and every crate in the workspace must use the *same* `vizia_core` source or widgets built by `ui-kit` would not be the type the editor expects | **DECIDED 2026-10-19 (after the Task 26 spike):** plugins keep the generic floating-window path (D13) in v1 — no editor backend, no git dependencies; the committed route is a whole-workspace pin to one immutable Vizia git revision with a single `[patch.crates-io] vizia_core` line (verified to unify to one `vizia_core`) plus one `allow-git` entry, adopted by the "Plugin GUIs" follow-up and gated on a real compile + live-host test. Mixed registry+git Vizia in one workspace is impossible (`links = "skia"`). Full evidence: `docs/superpowers/plans/2026-10-16-ui-kit/EDITOR-SPIKE.md` (baseview itself is on crates.io since 2026-05, so only Vizia needs the git pin) |
| U3 | **Bundled fonts** (Inter, SIL OFL-1.1) so the UI looks the same on Linux and macOS. OFL is a font licence, not a crate licence, so `cargo deny` does not see it | Bundle Inter Regular and SemiBold, record them in `crates/ui-kit/assets/fonts/LICENSE-OFL.txt` and a `THIRD_PARTY.md` line |
| U4 | **Pixel golden tests in CI:** none (see section 9). Visual review is by the gallery plus a non-gating screenshot artifact | Accept; revisit if a regression slips through |

## Goal

A reusable Vizia component library, `crates/ui-kit`, used unchanged by the desktop app (sub-project 4)
and by CLAP plugin editors (sub-project 2 plugins, D4). It provides radial dials (free-running and
stepped), labelled sliders, meters, toggles and selectors, a parameter-binding abstraction that
lets one widget drive a CLAP parameter or an application value, and a CSS theme system. It knows
nothing about the application, the engine or CLAP.

Success criteria:

1. A `Dial` works in continuous and stepped mode (for example gain-reduction steps 1, 3, 7, 10 dB)
   with drag, fine-adjust modifier, scroll, keyboard, double-click reset and accessibility labels.
2. A `LabeledSlider` shows a title, left and right margin labels and a live status value.
3. All widget behaviour (value mapping, snapping, drag maths, gestures, meter ballistics) is
   implemented in plain Rust types that compile and are tested **without Vizia and without a window**.
4. The same widget drives a CLAP parameter or an app-model value through one `ParamBinding` trait
   with begin / set / end gesture semantics; widgets contain no CLAP or application code.
5. Look and feel is CSS: a default dark and a default light theme, user overrides, reload at runtime.
6. Builds and passes tests on Linux and macOS in CI; the gallery runs under Xvfb on Linux.
7. No GPL dependency; `cargo deny check` stays green.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| U5 | **Vizia `0.4.0`** (crates.io, MIT, `rust-version 1.85`), pinned exactly (`=0.4.0`). It is the signals-based API (`Signal`, `Memo`, `Res`), not the lens API older articles and the wiki describe | Verified in the registry source (plan Task 0). A pin protects against API churn; there are no stable releases promised |
| U6 | **`ui-kit` depends on `vizia_core`, not on `vizia`.** `vizia_core` is backend-free (no winit, no window); the app and the gallery depend on `vizia` (winit backend) themselves; plugin editors on a baseview backend. Features of `vizia_core` used: none of `clipboard`, `markdown`, `serde`, `rayon` | One widget library, any windowing backend. Also drops the `markdown` -> `comrak` -> `Unicode-DFS-2016` and `clipboard` -> `clipboard-win` (BSL-1.0) subtrees |
| U7 | **One crate, two layers inside**: a headless core (`value`, `binding`, `input`, `model`, `theme` modules, no Vizia) and a `gui` Cargo feature (default on) holding the Vizia views. `cargo test -p infamous-ui-kit --no-default-features` runs without Vizia or Skia | Fast, window-free tests; matches the overview's single `crates/ui-kit` and the existing `Layer::UiKit` rule. Splitting into two crates is a mechanical change later if needed |
| U8 | **Clean architecture inside the crate**: view-models (`DialModel`, `SliderModel`, ...) turn input events into `Effect`s (`Begin`, `Set`, `End`); a `Controller` applies effects to a `ParamBinding`; the Vizia view only translates window events to model input and draws from model output | Logic testable without a window; the view is thin; a different toolkit could reuse the core |
| U9 | **`ui-kit` depends on no other workspace crate** (overview table: "nothing of ours") and has no `units`/`tracing` dependency; values are `f32`, formatting is its own `ValueFormat` | Keeps plugins small and the arch rule trivial (`UiKit` may depend on nothing, already encoded in `xtask`) |
| U10 | **Pull model for host changes**: widgets own a `Signal<f32>` mirror refreshed from `ParamBinding::normalized()` by one 30 Hz timer per editor/window; user input writes through the binding and updates the mirror immediately | Works for CLAP (atomics in the plugin), the app model, and automation without any push plumbing in the toolkit |
| U11 | **Gesture on press/release, not on first change**: a drag is `Begin` at press, `Set`* while moving, `End` at release; a wheel burst is `Begin` at the first notch and `End` after 400 ms idle; a key press or double-click is a complete `Begin Set End` | Hosts need touch events for automation latch; the application coalesces `Begin..End` into one undo step (overview section 2); an empty gesture produces no edit |
| U12 | **Stepped dial positions are index-based and even** (index / (n-1) of the sweep) regardless of the plain values (1, 3, 7, 10 dB sit at equal angles) | Readable control; the plain value is looked up from the step list and converted to the binding's normalised value through its `ValueRange` |
| U13 | **CSS contract**: all colours, sizes and fonts come from CSS custom properties (tokens) defined in a theme file; widget CSS only references `var(--ui-...)`. A test fails if a widget stylesheet contains a literal colour | Theming by replacing one small file; no hard-coded look in Rust |
| U14 | **ui-kit never logs and never touches the audio thread** (overview section 3). Errors are returned; composition roots log them with the fields in section 10. Meters read a wait-free `MeterSource` snapshot (atomics owned by the engine/plugin) | Keeps the layer rules and the realtime rule enforceable |
| U15 | **Selector without popups in v1**: segmented buttons (up to 5 options) or previous/next arrows with the current label; no dropdown | Avoids depending on Vizia popup internals; covers the compressor presets. A dropdown is a follow-up |
| U16 | **No text entry in v1** (typing a value into a dial or slider) | Not in the old UI either; a follow-up widget |
| U17 | **The gallery is `apps/gallery`**, not a `ui-kit` example | A dev-dependency on `vizia` would be compiled even for `--no-default-features` and break the headless guarantee |

## Non-goals

XY pad, waveform and spectrum displays (sub-project 5), text entry, dropdown menus, drag-and-drop,
localisation, a plugin-specific editor layout (each plugin owns its layout), Windows, MIDI learn,
hosting a plugin GUI inside the app (D13: plugin editors are floating windows).

## 1. Crate layout

```
crates/ui-kit/
  Cargo.toml                 features: default = ["gui"], gui = ["dep:vizia_core"]
  assets/
    themes/{tokens-dark.css,tokens-light.css,widgets.css}
    fonts/{Inter-Regular.ttf,Inter-SemiBold.ttf,LICENSE-OFL.txt}
  src/
    lib.rs
    value/   normalized.rs  range.rs  steps.rs  format.rs                 # pure
    binding/ error.rs  meta.rs  traits.rs  memory.rs                      # pure
    input/   effect.rs  gesture.rs  controller.rs  continuous.rs          # pure
             dial/{mod,mode,continuous,stepped}.rs  slider.rs
    model/   meter.rs  toggle.rs  selector.rs                             # pure
    theme/   mod.rs                                                       # pure: ThemeId, token scanning
    gui/     (feature "gui")
      sync.rs  testing.rs  theme.rs  fonts.rs  dial.rs  slider.rs  meter.rs
      toggle.rs  selector.rs  layout.rs  panel.rs
  tests/                     headless integration tests (theme contract)
apps/gallery/                binary crate `infamous-gallery`: every widget, both themes (depends on `vizia`)
```

The gallery is an app, not an example of `ui-kit`: a dev-dependency is built for every test run,
even with `--no-default-features`, so `vizia` as a dev-dependency would defeat the headless build
(found by experiment on 2026-10-16). As an `apps/*` composition root it may depend on `ui-kit` and
`vizia`.

Layer rule (already in `xtask/src/arch.rs`): `ui-kit` may depend on nothing of ours; `plugins/*` and
`apps/*` may depend on it; adapters, `application`, `domain`, `dsp`, `mir` may not. Plan Task 1 pins
that with tests.

```
 plugin editor / app view  ─▶  ui-kit gui (Vizia views)  ─▶  ui-kit core (models, Controller)
                                                                    │ dyn ParamBinding
                          plugin: nice-plug ParamSetter  ◀──────────┤  (implemented OUTSIDE ui-kit)
                          app: Command via Application   ◀──────────┘
```

## 2. Vizia version and embedding

- **Standalone window (app, gallery):** `vizia = { version = "=0.4.0" }` with the default `winit`
  backend. winit 0.30 has native Wayland and X11 (`wayland`, `x11` features); macOS uses Cocoa.
  The app crate calls `Application::new(|cx| ...)` and installs the ui-kit theme and fonts in the
  closure (`ui_kit::gui::install(cx, ThemeId::Dark, user_css)` then `gui::start_sync(cx)`).
- **Plugin editor:** a baseview-based Vizia backend creates a child window inside the DAW's parent
  window handle and calls the same view-building closure. The widgets are identical because they only
  use `vizia_core` (U6). The backend crate is the open point U2: Vizia ships `vizia_baseview`
  unpublished with a git baseview fork; `vizia-plug` (Codeberg) wraps it for nice-plug. Plan Task 26
  is a verification spike with a written outcome, not an implementation.
- **Generic panel (overview section 6 fallback):** `ParamPanel` builds controls from `ParamMeta` for a
  list of bindings. The app uses it when a plugin editor cannot open; the same function is reused as
  the editor body of simple plugins.
- **Wayland and X11:** the app window is winit: native Wayland by default, X11 when
  `WAYLAND_DISPLAY` is unset. Baseview is believed X11-only on Linux, so plugin editors run through
  XWayland, may be blurry at fractional scaling, and are placed by the compositor (overview section
  11, D13). Task 26 records the actual status on GNOME and KDE. macOS: Cocoa for both paths.
  Skia rendering is GL on both winit and baseview (`glutin`); a software fallback is not provided.

## 3. Parameter binding

```rust
pub trait ParamBinding {
    fn meta(&self) -> &ParamMeta;
    fn normalized(&self) -> Normalized;                       // current host value, cheap
    fn begin_gesture(&self) -> Result<(), BindingError>;
    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError>;
    fn end_gesture(&self) -> Result<(), BindingError>;
}
```

All methods are called on the GUI thread only and take `&self` (implementations use interior
mutability); widgets hold `Rc<dyn ParamBinding>`. `ParamMeta` carries `id`, `name`, `kind`
(`Continuous`, `Stepped(Steps)`, `Toggle`, `Choice(Vec<String>)`), `range: ValueRange`,
`default_plain`, `format: ValueFormat`.

| Implementation | Where | Behaviour |
|---|---|---|
| `MemoryBinding` | `ui-kit` | Stores a value, records every call (gallery, tests) |
| nice-plug binding | each plugin crate | `begin_gesture` -> `ParamSetter::begin_set_parameter`, `set_normalized` -> `set_parameter_normalized`, `end_gesture` -> `end_set_parameter`; `normalized()` reads the plugin's own atomic param |
| app binding | `apps/desktop` | Sends `BeginGesture`, `SetParam`, `EndGesture` commands through `Application::execute` (overview section 2); `normalized()` reads the view model that is updated from `Event`s |

Guarantees: `Begin` and `End` are always paired (a `GestureTracker` closes a gesture if the widget is
dropped or disabled mid-drag); a failing `begin_gesture` aborts the gesture and no `Set` is issued;
errors are returned to an optional `on_error` callback, never swallowed or panicked.

## 4. Value model

`Normalized(f32)` is always in `[0, 1]` (NaN becomes 0). `ValueRange { min, max, scale }` converts
between plain and normalised values; `Scale` is `Linear`, `Logarithmic` (min > 0) or `Power(p)`.
dB values use `Linear` over the dB range (already logarithmic in amplitude); a fader taper uses
`Power`. Exact maths and tests: plan Tasks 4-6. `Steps` is an ascending list of plain values with
`nearest`, `step_by` and the even index position of U12. `ValueFormat` renders plain values for the
live status (`Db`, `Hz` with kHz switch at 1000, `Ms`, `Percent`, `Ratio` as `n:1`, `Number` with an
optional suffix, each
with precision and optional suffix) and is the single place that produces accessibility text.

## 5. Widget catalogue

All widgets expose CSS classes (section 7), set an accessibility role, name, numeric value and text
value, accept keyboard focus (`navigable`), and ignore input while disabled.

**Dial** - sweep 300 degrees (start -150, end +150 from 12 o'clock). Caption (meta name) above,
value text below (hidden with `.show_value(false)`).

| Input | Continuous | Stepped |
|---|---|---|
| Drag up/down | `1 / 200` normalised per pixel | one step per 24 px of travel, accumulated; snaps on each step |
| Fine modifier (Shift) | drag and scroll and key steps x 0.1 | 48 px per step; keys unchanged |
| Scroll | `0.01` per notch; the view passes Vizia's scroll `y` unchanged (lines; the winit backend divides pixel deltas by 20) | one step per notch (fractions accumulate) |
| Arrow keys | Up/Right `+0.01`, Down/Left `-0.01` | +-1 step |
| PageUp / PageDown | `+-0.1` | +-1 step |
| Home / End | min / max | first / last step |
| Double click | reset to `default_plain` | reset to the step nearest `default_plain` |
| Display | arc from min (or from centre for bipolar ranges) to the value; tick marks at step positions when stepped | head only sits on a step |

Stepped example: `Steps::new([1.0, 3.0, 7.0, 10.0])` with `ValueRange::new(1.0, 10.0, Linear)`; the
four steps sit at 0, 1/3, 2/3 and 1 of the sweep; the binding receives `(plain - 1) / 9`.

**LabeledSlider** - title (left), live status value (right, formatted, updates while dragging),
below it: left margin label, track with thumb, right margin label. Margin labels default to the
formatted min and max and can be overridden ("Soft", "Hard"). The composite is horizontal; the bare
`SliderTrack` also has a vertical orientation (faders). Press on the
track sets the value to the pointer position and the drag follows it; with the fine modifier held
the drag is relative at x 0.1 and does not jump. Scroll, keys (arrows 0.01, Page 0.1, Home/End) and
double-click reset as for the dial. The status value is also the accessibility text value.

**Meter** - `MeterSource { fn read(&self) -> MeterReading }` (peak in dBFS, wait-free). Horizontal or
vertical bar over a dB range (default -60..0). `MeterKind::Level` fills from the low end;
`MeterKind::GainReduction` fills from the top/left and shows reduction as positive dB (range 0..24).
Ballistics are pure (`MeterBallistics::advance(reading, dt)`): instant attack, fall 20 dB/s, peak
hold 1.5 s, clip latch at >= 0 dBFS cleared by a click. Role `Meter`, text value the held peak.

**Toggle / Bypass** - two states bound to normalised 0 / 1. Click or Space/Enter toggles
(`Begin Set End`). `Bypass` is a Toggle with class `bypass` whose *on* state means "bypassed" and is
styled with the warning token.

**Selector** - `Choice` parameters: segmented buttons for up to 5 options, previous/next arrows with
the label otherwise. Click, Up/Down/Left/Right keys, scroll (one option per notch) change the
selection; normalised value is `index / (n - 1)`.

**Layout helpers** - `panel(cx, title, content)`, `row`, `column`, `spacer`; they only attach
classes and set layout; spacing comes from tokens.

**ParamPanel** - builds a `Panel` of controls from bindings: `Continuous` -> `LabeledSlider`,
`Stepped` -> stepped `Dial`, `Toggle` -> `Toggle`, `Choice` -> `Selector`.

## 6. Realtime boundary and threads

- Everything in `ui-kit` runs on the GUI thread. The audio thread is never called, locked or
  waited on. `ParamBinding` implementations must not block: the plugin binding forwards to the host
  through nice-plug's thread-safe setter; the app binding sends a command on the main thread.
- Meters and any displayed audio-derived value come from wait-free snapshots (atomics) published by
  the engine or plugin; the 30 Hz sync timer reads them.
- Plugins: the editor's GUI thread is the host's (baseview) thread; nothing in `ui-kit` assumes it is
  the process main thread. The app must run Vizia on the process main thread (macOS requires it);
  that interacts with the sub-project 2 rule "the plugin main thread is the process main thread" and
  is for sub-project 4 to honour.

## 7. Theming

- Three files: `tokens-dark.css` and `tokens-light.css` (only `--ui-*` custom properties on `:root`),
  and `widgets.css` (class rules using `var(--ui-...)`). Tokens are colours only: surface, panel, text,
  text-dim, accent, accent-dim, warn, danger, track, tick, thumb, focus, meter-low/mid/high. Lengths
  (radius, spacing, sizes, fonts) are plain values in `widgets.css`; whether `var()` works for
  lengths in Vizia 0.4.0 is unverified, and a user restyles those through a class rule instead.
- Vizia's stylesheet list is append-only (no public removal), so themes are not swapped by replacing
  sheets. Both token sets are loaded once, scoped by a class: `.ui-theme-dark { --ui-...: ... }` and
  `.ui-theme-light { ... }`; the window root carries exactly one of the two classes. Verified in
  Vizia 0.4.0 by a headless test: a widget's `var(--ui-surface)` resolves per root class and
  changes when the class changes. Pitfall: `Context::toggle_class` does nothing on the root (it has
  no class list); use `EventContext::toggle_class` inside `with_current(Entity::root(), ..)`.
- `ThemeId` (name, root class, token CSS) and `widgets_css()` are pure data. `gui::install(cx,
  theme, user_css)` adds both token sheets, `widgets.css`, then the optional user file, then activates
  the class and builds the `ThemeManager` model, which understands `ThemeEvent::Select(ThemeId)` and
  `ThemeEvent::Reload` (Vizia's `reload_styles`, re-reading file-backed sheets; F5 does the same in
  debug builds).
- **How users override:** a CSS file in the settings folder (`<config>/infamous-audio/ui/user.css`),
  passed to `install` by the app and loaded last, so it can redefine tokens (`.ui-theme-dark {
  --ui-accent: #ff0066; }`) or restyle a class. It is read from disk, so edits need only `Reload`.
  A file added after startup is not supported (Vizia only exposes `add_stylesheet` on the build
  context).
- Dark is the default; light is selected through settings. Plugins default to dark and may follow the
  host theme later.
- `include_style!` reads files from disk in debug builds and embeds them in release builds; ui-kit
  uses `include_str!` for the shipped themes so a plugin bundle is self-contained.

## 8. Fonts and assets

Inter Regular and SemiBold (OFL-1.1, U3) are embedded with `include_bytes!` and registered by
`add_font_mem` in `install`; `.ui-surface` names `"Inter"` first in its `font-family` and falls
back to system fonts for layout. **Amended 2026-10-19 (Task 25):** there is no `--ui-font-family`
token (a plain `font-family` property on `.ui-surface`), and "a missing font never blocks start"
was wrong — `add_font_mem` unwraps the parse, so a corrupt font would panic at startup; the
bundled weights are pinned by SHA-256 in THIRD_PARTY.md and by a test that parses them through
`FontMgr` and checks the family name. No images are needed: dials, thumbs and meters are
drawn by CSS and Vizia's `ArcTrack`/`Ticks` views.

## 9. Testing

| Area | Tests |
|---|---|
| Value core | unit and property-style tests: normalise/denormalise round trip within 1e-4, monotonic mapping, clamp, NaN, log midpoint (20..20000 Hz -> 632.46), power law, steps snapping and index positions |
| Input logic | table tests per input (drag, fine, scroll, keys, reset, stepped accumulation), asserting exact `Effect` sequences including gesture pairing and disabled input |
| Binding | `MemoryBinding` call log; failing-begin aborts gesture; widget dropped mid-gesture closes it |
| Theme contract | pure test: `widgets.css` has no literal colour (`#`, `rgb(`, `oklch(`, named) and every `var(--ui-x)` it uses exists in both token files; both token files define the same set |
| Views (Vizia) | build each view in a headless `Context` (wrapped in `BackendContext`), deliver `WindowEvent`s with `EventManager::flush_events`, assert binding calls and signals. Confirmed working in 0.4.0 on 2026-10-16 (the plan's `testing::Harness`); pointer positions need layout and are covered by the pure `track_fraction` tests instead |
| Pixel goldens | **Not in CI** (U4). Skia text and anti-aliasing differ between Linux, macOS, GPU and software GL; a tolerance that survives that also hides real regressions. Instead: model-level snapshots (arc angles, tick positions, label strings as text goldens) plus the gallery |
| Gallery | `apps/gallery` shows every widget in either theme (`--light`); `--smoke-test` closes the window after two seconds. CI runs it under Xvfb and takes a screenshot of the X root window with ImageMagick `import` as a non-gating artifact (no screenshot code in the gallery) |
| Headless guard | `mise run ui-kit-headless` (also a CI step): `cargo test -p infamous-ui-kit --no-default-features` and `cargo tree -p infamous-ui-kit --no-default-features -e normal,dev,build` must not mention `vizia` or `skia` |

## 10. Logging fields

`ui-kit` does not depend on `tracing` and logs nothing (overview section 3). Composition roots that
implement `ParamBinding` or an `on_error` callback log with these OpenTelemetry-style fields, so a
user action can be followed from click to engine:

| Field | Value |
|---|---|
| `ui.widget` | `dial`, `slider`, `meter`, `toggle`, `selector` |
| `ui.param.id` | `ParamMeta::id` |
| `ui.gesture` | `begin`, `set`, `end` |
| `ui.value.normalized` | the value (set only, at `trace`) |
| `ui.theme` | `dark`, `light`, `user` (on theme change, `info`) |
| `error.type` | `BindingError` variant name |

## 11. CI and platforms

| Job | Linux (`ubuntu-latest`) | macOS (`macos-latest`) |
|---|---|---|
| `rs-check` steps (fmt, clippy, test, arch-check, deny) | yes (Skia prebuilt binaries are downloaded by `skia-bindings` at build time; system packages for X11/GL/fontconfig, exact list recorded by Task 24) | yes |
| Headless guard | yes | - |
| Gallery smoke under Xvfb | yes (non-gating until it has passed on CI once) | non-gating (a window may not be available on the runner) |
| Screenshot artifact | yes (ImageMagick `import`) | - |

Build cost: `skia-bindings` downloads a prebuilt Skia per target; the first build needs network
access, and a cache (`Swatinem/rust-cache`) keeps later runs short. An air-gapped build is not
supported.

## 12. Licences

Verified on 2026-10-16 with `cargo deny check licenses` against the repository `deny.toml`:
`vizia 0.4.0` with default features fails on `BSL-1.0` (`clipboard-win`, `error-code`,
`xxhash-rust`) and `Unicode-DFS-2016` (`finl_unicode` via `comrak`); with `default-features = false`
plus `winit`, `x11`, `wayland`, `accesskit` only `BSL-1.0` (`xxhash-rust`) remains. `vizia_core =0.4.0` alone
(105 crates in the normal tree, the choice of U6) fails only on `BSL-1.0` (`xxhash-rust`).
Advisories (`cargo deny check advisories`, same day): `vizia_core` brings `RUSTSEC-2025-0057` (`fxhash`
unmaintained); the winit backend of the gallery and the app adds `RUSTSEC-2026-0192` (`ttf-parser`
unmaintained, via `sctk-adwaita`). No vulnerability; with both ignored (U1) `advisories`, `bans`,
`licenses` and `sources` all pass. (2026-10-18 update: Task 0's probe found three more of the same
class — `RUSTSEC-2026-0370/0371/0372`, the zvariant chain via accesskit's Linux AT-SPI support —
folded into U1; five ignores total, see API-NOTES.md.) U1 asks to allow `BSL-1.0`. skia-safe,
vizia and winit are MIT or Apache-2.0; `tiny-skia` is BSD-3-Clause. No GPL crate appears. If a git
dependency becomes necessary (U2), `deny.toml` `[sources]` gains an `allow-git` entry for exactly
that repository.

## 13. Risks

| Risk | Mitigation |
|---|---|
| Vizia 0.4 is young and its API moves | Exact pin; all Vizia use confined to `gui/`; Task 0 records the verified signatures; widget views are thin |
| Embedded editors need an unpublished backend (U2) | Task 26 spike with a written result; app and gallery are unaffected |
| Skia/GL on macOS and under Xvfb | Gallery smoke on Linux; macOS build + headless tests gating, smoke non-gating |
| First CI build downloads Skia | Cache; documented |
| Two `vizia_core` copies (crates.io vs git) | Single workspace dependency entry; `cargo tree -d` check in Task 26 |

## Order of work (tasks of the implementation plan)

A. Skeleton: API verification, arch tests, crate, licences. B. Value core. C. Binding and input
logic. D. Theme. E. Widgets. F. Gallery, CI, editor spike and docs. Details and dependencies:
[`../plans/2026-10-16-ui-kit/README.md`](../plans/2026-10-16-ui-kit/README.md).
