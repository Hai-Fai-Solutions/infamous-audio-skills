# Task 0 — Verify the repository and pin the Vizia API

> This is Task 0 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 0: Verify the repository and pin the Vizia API

**Files:**
- Create: `docs/superpowers/plans/2026-10-16-ui-kit/API-NOTES.md`

No product code. This task proves that the facts the later tasks rely on are true *in your
checkout and in the registry source*, and records the result. Every later task may assume
`API-NOTES.md` says `PASS` for the line it uses; a `DIFF` line means the plan is wrong there and
you stop and report (see "When a check fails").

**Interfaces:**
- Consumes: the repository at `design/rust-rewrite`; crates.io (network); `~/.cargo`.
- Produces: `API-NOTES.md` with one `PASS`/`DIFF` line per check below, the Vizia version
  (`0.4.0`), and the output of the licence probe.

- [ ] **Step 1: Branch and baseline**

```bash
git status --short                      # expect: no output (clean tree)
git switch -c feat/ui-kit               # work happens on this branch; never on main or design/rust-rewrite
mise run rs-check                       # expect: every step passes
```

If `rs-check` is not green before you touch anything, stop: the baseline is broken and that is not
this plan's job.

- [ ] **Step 2: Confirm the layer rules already know `ui-kit`**

```bash
grep -n "UiKit" xtask/src/arch.rs
test ! -e crates/ui-kit && echo "crates/ui-kit does not exist yet"
grep -n "ui-kit" Cargo.toml || echo "ui-kit is not a workspace member yet"
```

Expected: `UiKit` appears in the `Layer` enum, in `Layer::of` (`["crates", "ui-kit"]`), and in
`may_depend_on` (`Self::Units | Self::UiKit | Self::Tool => false`, and `Self::Plugin` accepts
`UiKit`). `crates/ui-kit` does not exist and is not a member. Record whether `Layer::PluginSdk`
exists too (sub-project 2 may or may not have landed): `grep -n PluginSdk xtask/src/arch.rs`.

- [ ] **Step 3: Download Vizia and its tree**

```bash
mkdir -p "${TMPDIR:-/tmp}/ui-kit-probe" && cd "${TMPDIR:-/tmp}/ui-kit-probe"
cargo init --name probe --lib -q
cargo add vizia_core@=0.4.0 --no-default-features -q
cargo fetch
cargo info vizia_core | head -12
cargo tree --prefix none -e normal | sort -u | wc -l       # expect about 105 crates
```

Expected: `vizia_core` version `0.4.0`, licence `MIT`, `rust-version: 1.85`, features
`clipboard markdown rayon serde wayland x11` and none enabled by default. Skia is a dependency
(`skia-safe 0.93.1`); its `skia-bindings` build script **downloads a prebuilt Skia archive**, so the
first build needs network access and a few hundred MB of disk (a debug build of the probe plus
tests used about 3.5 GB of target directory in the experiment; use a target directory with room).

- [ ] **Step 4: Licence probe against the repository policy**

```bash
cp <repo>/deny.toml .                     # the repository's deny.toml, unchanged
cargo deny check licenses bans 2>&1 | grep -E "^error|license = |^(licenses|bans)"
```

Expected on 2026-10-16: the only rejected licence is `BSL-1.0` on `xxhash-rust v0.8.19`
(`vizia_core -> qfilter -> xxhash-rust`); no GPL; `bans ok`. (The probe crate itself reports
"unlicensed"; ignore that line.) If anything other than `BSL-1.0` is rejected, or a GPL licence
appears, stop and report: decision U1 in the spec only covers `BSL-1.0`.

Then the advisory check, on a probe that also has the winit backend (`cargo add vizia@=0.4.0
--no-default-features --features winit,x11,wayland,accesskit` in the same probe):

```bash
cargo deny check advisories 2>&1 | grep -E "^error|ID:|^advisories"
```

Expected on 2026-10-16: exactly two `unmaintained` advisories and no vulnerability:
`RUSTSEC-2025-0057` (`fxhash`, pulled in by `vizia_core` and `vizia_style`, unavoidable) and
`RUSTSEC-2026-0192` (`ttf-parser`, pulled in through `winit` -> `sctk-adwaita` -> `ab_glyph`: the
window decorations of the Wayland backend, so only apps and the gallery, never the headless core).
Any other advisory, and especially any vulnerability or `unsound` entry, is a stop-and-ask: decision
U1 covers only `BSL-1.0` and unmaintained-class advisories (at the time: these two; three more of
the same class appeared on 2026-10-16/17 and were folded into U1 on 2026-10-18 — see API-NOTES.md).

- [ ] **Step 5: Verify every Vizia API the plan uses**

Save this script outside the repository as `verify-vizia-api.sh` and run it with `bash`:

```bash
#!/usr/bin/env bash
# Prints PASS or DIFF for each fact the ui-kit plan relies on. Run after `cargo fetch`.
set -u
R=$(ls -d "$HOME"/.cargo/registry/src/*/ | head -1)
CORE="$R/vizia_core-0.4.0/src"
WINIT="$R/vizia_winit-0.4.0/src"
check() { # file, fixed-string pattern
  if grep -qF -- "$2" "$1" 2>/dev/null; then echo "PASS  $2"; else echo "DIFF  $2   ($1)"; fi
}
check "$CORE/view.rs"                    "pub trait View: 'static + Sized"
check "$CORE/view.rs"                    "fn event(&mut self, cx: &mut EventContext, event: &mut Event)"
check "$CORE/view.rs"                    "fn element(&self) -> Option<&'static str>"
check "$CORE/views/knob.rs"              "pub struct ArcTrack"
check "$CORE/views/knob.rs"              "pub struct Ticks"
check "$CORE/views/knob.rs"              "Discrete(usize)"
check "$CORE/views/knob.rs"              "pub fn value<R: Res<f32>>(self, value: R) -> Self"
check "$CORE/context/mod.rs"             "pub fn add_stylesheet(&mut self, style: impl IntoCssStr)"
check "$CORE/context/mod.rs"             "pub fn add_timer("
check "$CORE/context/mod.rs"             "pub fn start_timer("
check "$CORE/context/mod.rs"             "impl Default for Context"
check "$CORE/context/event.rs"           "pub fn reload_styles(&mut self)"
check "$CORE/context/event.rs"           "pub fn modifiers(&self) -> &Modifiers"
check "$CORE/context/event.rs"           "pub fn mouse(&self) -> &MouseState<Entity>"
check "$CORE/context/event.rs"           "pub fn bounds(&self) -> BoundingBox"
check "$CORE/context/event.rs"           "pub fn capture(&mut self)"
check "$CORE/context/event.rs"           "pub fn is_disabled(&self) -> bool"
check "$CORE/context/event.rs"           "pub fn background_color(&mut self) -> Color"
check "$CORE/context/event.rs"           "pub fn toggle_class(&mut self, class_name: &str, applied: bool)"
check "$CORE/context/event.rs"           "fn emit_custom(&mut self, event: Event)"
check "$CORE/context/backend.rs"         "pub struct BackendContext"
check "$CORE/context/backend.rs"         "pub fn send_event(&mut self, event: Event)"
check "$CORE/context/backend.rs"         "pub fn process_style_updates(&mut self)"
check "$CORE/context/backend.rs"         "pub fn modifiers(&mut self) -> &mut Modifiers"
check "$CORE/context/backend.rs"         "pub fn context(&mut self) -> &mut Context"
check "$CORE/events/event_manager.rs"    "pub struct EventManager"
check "$CORE/events/event_manager.rs"    "pub fn flush_events("
check "$CORE/events/event.rs"            "Subtree,"
check "$CORE/events/event.rs"            "pub fn propagate(mut self, propagation: Propagation)"
check "$CORE/window/window_event.rs"     "MouseScroll(f32, f32)"
check "$CORE/window/window_event.rs"     "MouseDoubleClick(MouseButton)"
check "$CORE/window/window_event.rs"     "KeyDown(Code, Option<Key>)"
check "$CORE/window/window_event.rs"     "WindowClose"
check "$CORE/lib.rs"                     "pub use super::context::backend::BackendContext;"
check "$CORE/modifiers/accessibility.rs" "fn role(mut self, role: Role) -> Self"
check "$CORE/modifiers/accessibility.rs" "fn numeric_value<U: Into<f64>>(mut self, value: impl Res<U>) -> Self"
check "$CORE/modifiers/accessibility.rs" "fn text_value<U: ToStringLocalized>(mut self, value: impl Res<U>) -> Self"
check "$CORE/modifiers/abilities.rs"     "fn navigable<U: Into<bool>>(mut self, state: impl Res<U>) -> Self"
check "$CORE/modifiers/style.rs"         "fn checked<U: Into<bool>>(mut self, state: impl Res<U>) -> Self"
check "$CORE/modifiers/actions.rs"       "fn on_press<F>(self, action: F) -> Self"
check "$WINIT/application.rs"            "pos.y as f32 / 20.0"
check "$R/vizia_core-0.4.0/resources/themes/default_theme.css" "*:focus-visible {"
grep -q 'baseview' "$R/vizia-0.4.0/Cargo.toml" && echo "DIFF  vizia 0.4.0 now lists baseview in Cargo.toml (plan expects none)" || echo "PASS  vizia 0.4.0 has no baseview feature or dependency"
```

Copy the output into `API-NOTES.md`. Every line must read `PASS`.

- [ ] **Step 6: Record the editor-embedding facts (they feed Task 25 and decision U2)**

```bash
for n in vizia-plug vizia_baseview nih_plug_vizia; do
  printf '%s: ' "$n"; curl -s -H "User-Agent: ui-kit-plan" "https://crates.io/api/v1/crates/$n" | head -c 120; echo
done
grep -n "baseview" "$(ls -d ~/.cargo/registry/src/*/vizia-0.4.0)/Cargo.toml.orig"
```

Expected on 2026-10-16: the three names do not exist on crates.io (`"crate ... does not exist"`), and
`Cargo.toml.orig` lists `vizia_baseview` as a path member and `baseview` as a git dependency on
`github.com/vizia/baseview` at a pinned revision. If any of the three now exists on crates.io,
note its version in `API-NOTES.md`: it changes decision U2 in the spec to "use the published crate",
which Task 25 then evaluates.

- [ ] **Step 7: Write `API-NOTES.md` and commit**

`API-NOTES.md` has these sections: date and Vizia version; baseline result (Step 1); the layer-rule
facts (Step 2, including whether `PluginSdk` exists); the licence probe output (Step 4); the
check script output (Step 5); the embedding facts (Step 6); the machine's free disk space and
toolchain (`rustc --version`, `df -h` of the target directory).

```bash
git add docs/superpowers/plans/2026-10-16-ui-kit/API-NOTES.md
git commit -m "docs(plan): record the verified Vizia 0.4.0 API and licence probe for ui-kit"
```

### When a check fails

A `DIFF` means Vizia (or the repo) differs from what the plan was written against. Do not improvise
in later tasks. Write the finding into `API-NOTES.md`, fix the plan task that uses that API in the
same commit if the fix is obvious and local (a renamed method), and otherwise stop and report.

**Expected output:** `API-NOTES.md` committed, all lines `PASS`, tree clean.
