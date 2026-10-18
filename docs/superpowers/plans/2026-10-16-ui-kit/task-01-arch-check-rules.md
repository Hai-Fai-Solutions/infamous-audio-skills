# Task 1 — Pin the `ui-kit` layer rules in `xtask arch-check`

> This is Task 1 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 1: Pin the `ui-kit` layer rules in `xtask arch-check`

**Files:**
- Modify: `xtask/src/arch.rs` (tests only), `ARCHITECTURE.md`

**Interfaces:**
- Consumes: `xtask/src/arch.rs` as it stands: `enum Layer` (with `UiKit`), `Layer::of(&Path) ->
  Option<Layer>`, `Layer::may_depend_on(self, Layer) -> bool`, `check(&Workspace) -> Vec<Violation>`,
  and the test helper `krate(name: &str, dir: &str, deps: &[&str]) -> Crate`.
- Produces: tests that fix the rules for `ui-kit`:
  - `crates/ui-kit` classifies as `Layer::UiKit`, `apps/gallery` as `Layer::App`.
  - `UiKit` may depend on no other layer (Vizia is an external library, not a workspace crate).
  - `Plugin` and `App` may depend on `UiKit`; `Units`, `Domain`, `Dsp`, `Mir`, `Application` and
    `Adapter` may not.
  No production code changes: the rules already exist, this task makes them regression-proof
  before the crate appears.

- [ ] **Step 1: Check which layers exist**

```bash
grep -n "^    [A-Z][A-Za-z]*,$" xtask/src/arch.rs | head -20
```

Note whether `PluginSdk` is in the enum (sub-project 2, Task 1). The tests below list the layers
explicitly; if `PluginSdk` exists, add `Layer::PluginSdk` to **both** arrays (`everything` and
`inner`) — the "every layer" premise is the point of both tests.

- [ ] **Step 2: Write the tests**

Add to `mod tests` in `xtask/src/arch.rs`, after the last existing test:

```rust
    #[test]
    fn ui_kit_and_the_gallery_are_classified() {
        assert_eq!(Layer::of(Path::new("crates/ui-kit")), Some(Layer::UiKit));
        assert_eq!(Layer::of(Path::new("apps/gallery")), Some(Layer::App));
    }

    #[test]
    fn ui_kit_depends_on_nothing_of_ours() {
        // Update when a Layer variant is added: this array must list every layer.
        let everything = [
            Layer::Units,
            Layer::Domain,
            Layer::Dsp,
            Layer::Mir,
            Layer::Application,
            Layer::Adapter,
            Layer::App,
            Layer::Plugin,
            Layer::Tool,
        ];
        for target in everything {
            assert!(!Layer::UiKit.may_depend_on(target), "ui-kit must not depend on {target:?}");
        }
    }

    #[test]
    fn only_plugins_and_apps_may_use_ui_kit() {
        assert!(Layer::Plugin.may_depend_on(Layer::UiKit));
        assert!(Layer::App.may_depend_on(Layer::UiKit));
        // Update when a Layer variant is added: this array must list every other layer.
        let inner = [
            Layer::Units,
            Layer::Domain,
            Layer::Dsp,
            Layer::Mir,
            Layer::Application,
            Layer::Adapter,
            Layer::Tool,
        ];
        for layer in inner {
            assert!(!layer.may_depend_on(Layer::UiKit), "{layer:?} must not depend on ui-kit");
        }
    }

    #[test]
    fn a_ui_kit_crate_that_depends_on_a_workspace_crate_is_a_violation() {
        let ws = Workspace {
            crates: vec![
                krate("infamous-units", "crates/units", &[]),
                krate("infamous-ui-kit", "crates/ui-kit", &["infamous-units"]),
                krate("infamous-adapter-engine", "crates/adapters/engine", &["infamous-ui-kit"]),
            ],
        };
        let violations = check(&ws);
        assert_eq!(violations.len(), 2);
        assert!(violations.iter().any(|v| matches!(
            v,
            Violation::ForbiddenEdge { from, to, .. }
                if from == "infamous-ui-kit" && to == "infamous-units"
        )));
        assert!(violations.iter().any(|v| matches!(
            v,
            Violation::ForbiddenEdge { from, to, .. }
                if from == "infamous-adapter-engine" && to == "infamous-ui-kit"
        )));
    }
```

- [ ] **Step 3: Run**

Run: `cargo test -p xtask`
Expected: the four new tests PASS (the rules exist already). A guard test that has never failed
proves nothing, so do the mutation check next.

- [ ] **Step 4: Mutation check**

Temporarily remove `| Self::UiKit` from the `Self::Plugin => matches!(...)` arm in
`Layer::may_depend_on`, run `cargo test -p xtask`, and expect `only_plugins_and_apps_may_use_ui_kit`
to FAIL. Then put `| Self::UiKit` back exactly as it was (do not use `git checkout`: the new tests
are not committed yet) and run `cargo test -p xtask` again to see everything green.

- [ ] **Step 5: Document the rule**

In `ARCHITECTURE.md`, add this row to the crate table after `crates/mir`/`crates/application` rows
(keep the table's column format; add the row for `plugins/*` only if it is not there yet):

```markdown
| `crates/ui-kit` | reusable Vizia components, themes, parameter binding | nothing of ours |
| `apps/gallery` | widget gallery (composition root) | like `apps/*`: everything (additionally exercises `ui-kit`) |
```

and add this paragraph below the table:

```markdown
`ui-kit` has a headless core (value mapping, input state machines, binding trait, theme data) and,
behind the default `gui` feature, the Vizia views. It never logs and never touches the audio
thread; hosts and applications implement its `ParamBinding` trait. `plugins/*` and `apps/*` may
depend on it; nothing else may.
```

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add xtask/src/arch.rs ARCHITECTURE.md
git commit -m "test(xtask): pin the ui-kit layer rules before the crate exists"
```

**Expected output:** `rs-check` green; four new `xtask` tests; one commit.
