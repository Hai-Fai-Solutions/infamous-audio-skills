# Task 4 — M13: `arch-check` guards the UI toolkit boundary

> Task 4 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** Tasks 1, 2, 3 · **Shared files:** none (`xtask/src/arch.rs` only)

**The gap.** `arch-check` forbids `clack-*`/`nice-plug*`/`nih-plug*` below the adapters but has no rule for
`vizia*`/`skia*`/`winit*`: spec U6 ("ui-kit depends on `vizia_core`, not `vizia`") and "no UI toolkit in
domain/dsp/mir/units/application/adapters/plugin-sdk" are conventions. The test arrays `everything`/`inner`
(`arch.rs:599–630`) are hand-maintained ("Update when a Layer variant is added") and can go stale silently.

**Files:**
- Modify: `xtask/src/arch.rs` (rule, violation, tests)

**Interfaces (Produces):**

```rust
impl Layer { pub const ALL: [Layer; N]; }               // every variant; N = variant count
fn is_ui_toolkit_crate(name: &str) -> bool;              // vizia*, skia*, winit*, accesskit*, baseview*
Violation::UiToolkitOutsideUi { krate: String, layer: Layer, dependency: String }
```

Policy: a UI-toolkit **external** dependency is allowed in `Layer::UiKit` (only the exact crate `vizia_core`
or its transitive needs — check direct dependencies only, as the existing plugin-format rule does) and in
`Layer::App`; `Layer::Plugin` may use what `docs/superpowers/plans/2026-10-16-ui-kit/EDITOR-SPIKE.md`
prescribes for editors (read it; if it prescribes `vizia` through a baseview backend, allow exactly that and
write the reason as a comment). Everything else: violation. `ui-kit` depending on `vizia` (the umbrella
crate) is a violation of its own (`UiKitUsesUmbrella`) with a message naming U6.

- [ ] **Step 1: Read** how `check` walks dependencies and how `knows_no_plugin_format` / `is_plugin_format_crate`
are used; copy that shape (same function style, same violation reporting).

- [ ] **Step 2: Write the failing tests** next to the existing ones:
`a_vizia_dependency_in_the_domain_is_a_violation`, `ui_kit_may_use_vizia_core`,
`ui_kit_using_the_vizia_umbrella_is_a_violation`, `apps_may_use_vizia`, `a_plugin_crate_follows_the_spike`
(positive and negative), `skia_and_winit_are_ui_toolkit_crates`, and
`layer_all_lists_every_variant` which `match`es a `Layer` exhaustively (no wildcard arm) so that adding a
variant breaks compilation until `ALL` is updated:

```rust
#[test]
fn layer_all_lists_every_variant() {
    for layer in Layer::ALL {
        match layer { Layer::Units | Layer::Domain | Layer::Dsp | Layer::Mir | Layer::Application
            | Layer::Adapter | Layer::App | Layer::Plugin | Layer::PluginSdk | Layer::UiKit | Layer::Tool => {} }
    }
    assert_eq!(Layer::ALL.len(), 11);
}
```

Rewrite the two hand-maintained arrays in `ui_kit_depends_on_nothing_of_ours` and
`only_plugins_and_apps_may_use_ui_kit` to iterate `Layer::ALL` (filtering the layer under test).

- [ ] **Step 3: Run — expect FAIL** (missing items).

- [ ] **Step 4: Implement**, then `cargo test -p xtask` and `cargo xtask arch-check` on the real workspace
(must print `arch-check: ok`; if the real workspace violates the new rule, **report it** rather than loosening
the rule — a plugin crate that depends on `vizia` today is a finding).

- [ ] **Step 5: Mutation check.** Make `is_ui_toolkit_crate` return `false`; the "domain" test must fail.
Restore from the backup copy.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all && cargo clippy -p xtask --all-targets -- -D warnings && cargo test -p xtask && cargo xtask arch-check
git add xtask/src/arch.rs
git commit -m "feat(xtask): arch-check keeps UI toolkits inside ui-kit and the apps (review M13)"
```
