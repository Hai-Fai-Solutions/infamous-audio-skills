# API-NOTES — ui-kit Task 0 (repo and Vizia API inventory)

- **Date:** 2026-10-18 (probe executed); plan facts originally verified 2026-10-16.
- **Vizia version:** `vizia_core 0.4.0` / `vizia 0.4.0` (crates.io, MIT).
- **Branch:** `feat/ui-kit` (created from detached `8025568`).
- **Probe location:** `/tmp/ui-kit-probe` (outside the repository; `${TMPDIR:-/tmp}/ui-kit-probe`,
  `TMPDIR` unset on this machine).

## Baseline (Step 1)

- `git status --short` before branching: one **untracked** file,
  `docs/superpowers/plans/2026-10-16-ui-kit/LEDGER.md` (the plan's progress ledger, created by the
  orchestrator before Task 0; it is committed by this task). No tracked modifications.
- `git switch -c feat/ui-kit` — OK.
- `mise run rs-check`:
  - **First run FAILED** on one timing-sensitive test:
    `live_changes_tests::set_loop_within_a_pending_swap_updates_its_region`
    (`crates/adapters/engine/src/live_changes_tests.rs:416`: `played frame 21990, position 20048
    (expected 19991), drift 1999`) — 127 passed, 1 failed.
  - The test **passed in isolation** on immediate re-run.
  - Two subsequent full `mise run rs-check` runs were green (`EXIT=0`, ending in
    `advisories ok, bans ok, licenses ok, sources ok`). Baseline recorded as **PASS (with one
    flaky-test observation)**: the failure is load-sensitive, not a broken baseline.

## Layer-rule facts (Step 2)

| Check | Result |
|---|---|
| `grep -n "UiKit" xtask/src/arch.rs` → `Layer` enum | PASS — `26: UiKit` |
| `Layer::of` | PASS — `48: ["crates", "ui-kit"] => Some(Self::UiKit)` |
| `may_depend_on` | PASS — `60: Self::Units \| Self::UiKit \| Self::Tool => false` |
| `Self::Plugin` accepts `UiKit` | PASS — `74-76: Self::Plugin => matches!(..., Self::UiKit, ...)` |
| `crates/ui-kit` does not exist | PASS — `crates/ui-kit does not exist yet` |
| `ui-kit` not a workspace member | PASS — `ui-kit is not a workspace member yet` |
| `PluginSdk` exists? | **Yes** — sub-project 2 has landed: `28: PluginSdk`, `49: ["crates", "plugin-sdk"] => Some(Self::PluginSdk)`, `71: Self::PluginSdk => matches!(target, Self::Units \| Self::Dsp)`, and `Self::Plugin`/`Self::App` accept `PluginSdk`. |

## Registry download (Step 3)

```
vizia_core 0.4.0, license: MIT, rust-version: 1.85
features: clipboard comrak copypasta markdown rayon serde wayland x11
(no `default` feature defined → none enabled by default; probe pins default-features = false)
cargo tree --prefix none -e normal | sort -u | wc -l → 105   (expect ~105)   PASS
skia-safe v0.93.1 ← vizia_core (skia-bindings downloads a prebuilt Skia at build time)          PASS
```

Note (non-blocking): the plan lists features `clipboard markdown rayon serde wayland x11`;
the registry also exposes the internal `comrak` and `copypasta` optional-dependency features.
No plan task enables them; `clipboard`/`markdown` remain off as required (decision U1).

## Licence probe (Step 4)

`cp <repo>/deny.toml .` (unchanged), then `cargo deny check licenses bans` on the
`vizia_core`-only probe, and repeated after adding `vizia =0.4.0` with
`--features winit,x11,wayland,accesskit` (the set Task 2 will carry). Both runs identical:

```
error[unlicensed]: probe = 0.1.0 is unlicensed            # the probe crate itself — ignored per plan
error[rejected]: failed to satisfy license requirements
42 │ license = "BSL-1.0"
   ├ BSL-1.0 - Boost Software License 1.0:
   ├   - OSI approved
   ├   - FSF Free/Libre
   ├ xxhash-rust v0.8.19
     └── qfilter v0.2.5
         └── vizia_core v0.4.0
             └── probe v0.1.0
bans ok, licenses FAILED
```

- Only rejected licence: **`BSL-1.0` on `xxhash-rust v0.8.19`** (`vizia_core -> qfilter ->
  xxhash-rust`) — exactly the expected line. **PASS**
- No GPL anywhere in the output (grep count: 0). **PASS**
- `bans ok`. **PASS**

### Advisory probe (`cargo deny check advisories`, with winit backend)

Expected: exactly `RUSTSEC-2025-0057` (`fxhash`) and `RUSTSEC-2026-0192` (`ttf-parser`).
Observed: **five `unmaintained` advisories; no vulnerability, no `unsound`, no yanked crate:**

```
error[unmaintained]: fxhash - no longer maintained
    ├ ID: RUSTSEC-2025-0057
error[unmaintained]: `ttf-parser` is unmaintained
    ├ ID: RUSTSEC-2026-0192
error[unmaintained]: `zbus_names` is unmaintained
    ├ ID: RUSTSEC-2026-0371
error[unmaintained]: `zvariant` is unmaintained
    ├ ID: RUSTSEC-2026-0370
error[unmaintained]: `zvariant_derive` is unmaintained
    ├ ID: RUSTSEC-2026-0372
advisories FAILED
```

**DEVIATION (recorded, now resolved at the U1 gate):** `RUSTSEC-2026-0370`, `RUSTSEC-2026-0371`,
`RUSTSEC-2026-0372` are three `unmaintained` advisories beyond the two the plan documents.
They were published **2026-10-16/17** — after (or on) the day the plan was written — which is why
the 2026-10-16 expectation saw exactly two. Dependency chain (dependency → dependent, all three):

```
vizia v0.4.0 → vizia_winit v0.4.0 → accesskit_winit v0.32.2 → accesskit_unix v0.21.1
  → accesskit_atspi_common v0.18.1 → zbus v5.19.0 → zvariant v5.15.1 / zbus_names / zvariant_derive
```

All three are the same advisory class as the two already expected (`unmaintained`; "No safe
upgrade is available"), they only appear with the winit/accesskit backend (never the headless
core), and accepting any advisory beyond the documented two requires the human (decision U1 —
shared-constraints: "nothing else may be ignored without the human"). **This was the stop-and-ask
item for Task 2's U1 gate, not a licence rejection, GPL, vulnerability or `unsound` entry.**
**RESOLVED 2026-10-18: the human folded all three into U1.** `task-02-licence-policy.md` and
`shared-constraints.md` were updated in the same commit to expect five ignores. If a future probe
finds a sixth, that is again a stop-and-ask. The two plan-documented advisories are present exactly
as expected: `RUSTSEC-2025-0057` (fxhash, via vizia_core/vizia_style) and `RUSTSEC-2026-0192`
(ttf-parser, via winit → sctk-adwaita → ab_glyph).

## Check script (Step 5)

`verify-vizia-api.sh` saved outside the repository at `/tmp/ui-kit-probe/verify-vizia-api.sh`
and run with `bash` after `cargo fetch`. **43 lines, 43 PASS, 0 DIFF:**

```
PASS  pub trait View: 'static + Sized
PASS  fn event(&mut self, cx: &mut EventContext, event: &mut Event)
PASS  fn element(&self) -> Option<&'static str>
PASS  pub struct ArcTrack
PASS  pub struct Ticks
PASS  Discrete(usize)
PASS  pub fn value<R: Res<f32>>(self, value: R) -> Self
PASS  pub fn add_stylesheet(&mut self, style: impl IntoCssStr)
PASS  pub fn add_timer(
PASS  pub fn start_timer(
PASS  impl Default for Context
PASS  pub fn reload_styles(&mut self)
PASS  pub fn modifiers(&self) -> &Modifiers
PASS  pub fn mouse(&self) -> &MouseState<Entity>
PASS  pub fn bounds(&self) -> BoundingBox
PASS  pub fn capture(&mut self)
PASS  pub fn is_disabled(&self) -> bool
PASS  pub fn background_color(&mut self) -> Color
PASS  pub fn toggle_class(&mut self, class_name: &str, applied: bool)
PASS  fn emit_custom(&mut self, event: Event)
PASS  pub struct BackendContext
PASS  pub fn send_event(&mut self, event: Event)
PASS  pub fn process_style_updates(&mut self)
PASS  pub fn modifiers(&mut self) -> &mut Modifiers
PASS  pub fn context(&mut self) -> &mut Context
PASS  pub struct EventManager
PASS  pub fn flush_events(
PASS  Subtree,
PASS  pub fn propagate(mut self, propagation: Propagation)
PASS  MouseScroll(f32, f32)
PASS  MouseDoubleClick(MouseButton)
PASS  KeyDown(Code, Option<Key>)
PASS  WindowClose
PASS  pub use super::context::backend::BackendContext;
PASS  fn role(mut self, role: Role) -> Self
PASS  fn numeric_value<U: Into<f64>>(mut self, value: impl Res<U>) -> Self
PASS  fn text_value<U: ToStringLocalized>(mut self, value: impl Res<U>) -> Self
PASS  fn navigable<U: Into<bool>>(mut self, state: impl Res<U>) -> Self
PASS  fn checked<U: Into<bool>>(mut self, state: impl Res<U>) -> Self
PASS  fn on_press<F>(self, action: F) -> Self
PASS  pos.y as f32 / 20.0
PASS  *:focus-visible {
PASS  vizia 0.4.0 has no baseview feature or dependency
```

## Editor-embedding facts (Step 6)

```
vizia-plug:     {"errors":[{"detail":"crate `vizia-plug` does not exist"}]}
vizia_baseview: {"errors":[{"detail":"crate `vizia_baseview` does not exist"}]}
nih_plug_vizia: {"errors":[{"detail":"crate `nih_plug_vizia` does not exist"}]}
```

- None of the three names exists on crates.io → decision U2 is unchanged (not "use the
  published crate"). **PASS**
- `vizia-0.4.0/Cargo.toml.orig`:
  - `48: vizia_baseview = { version = "0.4.0", path = "crates/vizia_baseview" }`
  - `57: baseview = { git = "https://github.com/vizia/baseview.git", rev = "77fec022db136fb771d5775ae13d088f4f166c04", features = ["opengl"] }`

  → path member + git dependency pinned to a revision, exactly as the plan expects. **PASS**

## Machine

- Toolchain: `rustc 1.99.0 (b940084d7 2026-09-28)`, `cargo 1.99.0 (5f94df478 2026-08-27)`.
- `df -h` of the target directory (workspace `target/` is on `/home`):
  `/dev/nvme1n1p2  928G  771G  155G  84%  /home` → **155 GB available** for the 3.5 GB
  skia-bindings build.
- `df -h /tmp`: `tmpfs 32G 29G 2.6G 92% /tmp` → **only 2.6 GB free**. The probe was never built
  (Steps 3-5 are fetch/metadata only), so no Skia archive was downloaded; builds must use the
  repository's `target/` on `/home`, not a `/tmp` target directory.
- Probe size: 196 KB (source metadata only).

## Summary

| Step | Result |
|---|---|
| 1 branch + baseline | PASS (first `rs-check` run flaked on one timing test; re-runs green) |
| 2 layer rules (`UiKit`, `PluginSdk`) | PASS |
| 3 registry download (0.4.0, MIT, 105 crates, skia-safe 0.93.1) | PASS |
| 4 licences + bans (BSL-1.0 only, no GPL) | PASS |
| 4 advisories | 2 expected present; **3 extra `unmaintained`** (`RUSTSEC-2026-0370/71/72`,
  published 2026-10-16/17) → **resolved 2026-10-18: folded into U1** (see DEVIATION above) |
| 5 API check script | PASS — 43/43, no DIFF |
| 6 editor-embedding facts | PASS |
