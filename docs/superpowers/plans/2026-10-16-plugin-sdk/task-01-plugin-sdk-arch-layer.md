# Task 1 — `PluginSdk` layer and the `xtask arch-check` rules

> This is Task 1 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 1: `PluginSdk` layer and the `xtask arch-check` rules

**Files:**
- Modify: `xtask/src/arch.rs`, `ARCHITECTURE.md`

**Interfaces:**
- Consumes: `xtask/src/arch.rs` as it stands — `enum Layer`, `Layer::of(relative_dir: &Path)
  -> Option<Layer>`, `Layer::may_depend_on(self, target: Self) -> bool`,
  `check(workspace: &Workspace) -> Vec<Violation>`, and the test helper
  `krate(name: &str, dir: &str, deps: &[&str]) -> Crate`.
- Produces (`xtask`):
  - `Layer::PluginSdk` — the `crates/plugin-sdk` layer. The crate itself is created in Task 6.
  - `Layer::of(Path::new("crates/plugin-sdk")) == Some(Layer::PluginSdk)`.
  - `Layer::PluginSdk.may_depend_on(target)` is true for `Units` and `Dsp` and nothing else.
  - `Layer::Plugin.may_depend_on(target)` additionally accepts `PluginSdk`.
  - No other layer gains an edge to `PluginSdk`: adapters, `Application` and `Dsp` stay out of
    the SDK. That is the "The SDK is one-way" rule of `shared-constraints.md` — the host reaches
    plugins only through CLAP, and it is enforced here rather than by convention.

- [ ] **Step 1: Write the failing tests**

Add the three tests below to `mod tests` in `xtask/src/arch.rs`, directly after
`plugin_depending_on_application_is_a_violation` and before `unclassified_crate_is_a_violation`.

`crates/plugin-sdk` does not exist on disk yet — Task 6 creates it. That does not matter here:
`check` only ever sees the `Workspace` the test builds, so `krate("infamous-plugin-sdk",
"crates/plugin-sdk", …)` is pure data, and `Layer::of` classifies paths, not directories on
disk. Expect: test 1 fails to compile because `Layer::PluginSdk` has no variant yet, which also
stops the whole test binary; once it compiles, test 2 fails on the violation count (without the
`Layer::of` arm, `crates/plugin-sdk` is unclassified, so `check` returns two violations, not
one). Test 3 is a regression guard that is already green before the change — the unclassified
entry is itself the single violation — and must stay green after it.

```rust
    #[test]
    fn plugin_sdk_sits_between_dsp_and_the_plugins() {
        assert_eq!(
            Layer::of(Path::new("crates/plugin-sdk")),
            Some(Layer::PluginSdk)
        );
        assert!(Layer::PluginSdk.may_depend_on(Layer::Units));
        assert!(Layer::PluginSdk.may_depend_on(Layer::Dsp));
        assert!(!Layer::PluginSdk.may_depend_on(Layer::Domain));
        assert!(!Layer::PluginSdk.may_depend_on(Layer::Application));
        assert!(!Layer::PluginSdk.may_depend_on(Layer::Adapter));
        assert!(Layer::Plugin.may_depend_on(Layer::PluginSdk));
        assert!(Layer::App.may_depend_on(Layer::PluginSdk));
        // Nothing else may reach into the SDK: the host talks to plugins only through CLAP.
        assert!(!Layer::Adapter.may_depend_on(Layer::PluginSdk));
        assert!(!Layer::Application.may_depend_on(Layer::PluginSdk));
        assert!(!Layer::Dsp.may_depend_on(Layer::PluginSdk));
    }

    #[test]
    fn a_plugin_may_use_the_sdk_but_not_the_domain() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-dsp", "crates/dsp", &[]),
                krate(
                    "infamous-plugin-sdk",
                    "crates/plugin-sdk",
                    &["infamous-dsp"],
                ),
                krate(
                    "infamous-plugin-compressor",
                    "plugins/compressor",
                    &["infamous-dsp", "infamous-plugin-sdk"],
                ),
                krate("infamous-domain", "crates/domain", &[]),
                krate("infamous-plugin-bad", "plugins/bad", &["infamous-domain"]),
            ],
        };
        let violations = check(&ws);
        assert_eq!(violations.len(), 1);
        assert!(matches!(
            &violations[0],
            Violation::ForbiddenEdge { from, to, .. }
                if from == "infamous-plugin-bad" && to == "infamous-domain"
        ));
    }

    #[test]
    fn an_adapter_depending_on_the_sdk_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-plugin-sdk", "crates/plugin-sdk", &[]),
                krate(
                    "infamous-adapter-engine",
                    "crates/adapters/engine",
                    &["infamous-plugin-sdk"],
                ),
            ],
        };
        assert_eq!(check(&ws).len(), 1);
    }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p xtask`
Expected: FAIL to compile — `no variant or associated item named 'PluginSdk' found for enum
'Layer'`.

- [ ] **Step 3: Implement**

Three edits in `xtask/src/arch.rs`, plus the documentation in `ARCHITECTURE.md` (one table row
and one paragraph).

The enum gains a variant between `UiKit` and `App`; the doc comment states the directory the
variant classifies:

```rust
    /// `crates/ui-kit`
    UiKit,
    /// `crates/plugin-sdk`
    PluginSdk,
    /// `apps/*` (composition roots)
    App,
```

`Layer::of` gains one arm, in directory order after `ui-kit`:

```rust
            ["crates", "ui-kit"] => Some(Self::UiKit),
            ["crates", "plugin-sdk"] => Some(Self::PluginSdk),
            ["apps", _] => Some(Self::App),
```

`may_depend_on` gains the `PluginSdk` arm and the new `PluginSdk` edge. The `Plugin` arm becomes
`Units | Dsp | UiKit | PluginSdk`:

```rust
            Self::App => target != Self::Tool,
            Self::PluginSdk => matches!(target, Self::Units | Self::Dsp),
            Self::Plugin => matches!(
                target,
                Self::Units | Self::Dsp | Self::UiKit | Self::PluginSdk
            ),
        }
```

`ARCHITECTURE.md`: add a row to the layer table directly after the `crates/adapters/*` row —

```markdown
| `crates/plugin-sdk` | plugin SDK | `units`, `dsp` |
```

— and add this paragraph directly after the paragraph that begins "`cargo xtask arch-check`
enforces the table in CI":

```markdown
`crates/plugin-sdk` is one-way: only `plugins/*` and `apps/*` may depend on it. The host never
does — it reaches plugins through CLAP alone, which is what keeps a first-party plugin and a
third-party plugin indistinguishable to the engine.
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p xtask && cargo xtask arch-check`
Expected: PASS — every `xtask` test green, `arch-check` reports no violations (the real
workspace has no `crates/plugin-sdk` member yet, and no other layer's edges changed).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check`, then `cargo xtask arch-check`.
Expected: clean.

```bash
git add xtask/src/arch.rs ARCHITECTURE.md
git commit -m "feat(xtask): add the PluginSdk layer and its dependency rules"
```
