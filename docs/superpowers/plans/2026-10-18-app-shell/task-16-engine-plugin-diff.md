# Task 16 — Engine: live plugin values survive a graph load

> Task 16 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Independent of every application task: it only changes `crates/adapters/engine`.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 1, 2 · **Shared files (append conflicts possible):** crates/adapters/engine/src/engine.rs

`NativeEngine::apply_diff` decides per stem whether its effect chains changed with
`same_effects(a, b)` (`engine.rs`), which compares the slots **including `params` and `state`**. For a
CLAP plugin those two fields are the *initial* values used to build the instance; once it runs, the
plugin owns its values and the app changes them through `set_effect_param`. The app records every
change in its `Project` (Task 8), so the project's slot differs from the engine's stored spec after the
first knob move — and the next `load` (a new stem, an unrelated edit, an undo) would rebuild every
stem that has a plugin, restarting the plugin and glitching the audio.

Fix: for plugin slots (`kind.plugin_id().is_some()`) the comparison ignores `params` and `state`;
built-in effects (whose `params` are their construction parameters) compare fully as before. A
chain still rebuilds when a slot is added, removed, moved, re-kinded or **bypassed**; the app captures
the live state first (Task 8) so that rebuild loses nothing.

**Files:**
- Modify: `crates/adapters/engine/src/engine.rs` (`same_effects` and its tests)

**Interfaces:**
- Consumes: `EffectSlot`, `EffectKind::plugin_id`.
- Produces: no public change. Private `fn same_slot(a: &EffectSlot, b: &EffectSlot) -> bool`.

- [ ] **Step 1: Write the failing tests**

Add to the `tests` module of `engine.rs`:

```rust
    fn clap_slot(id: u32, params: &[(&str, f32)], state: Option<Vec<u8>>) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("clap:com.example.fake".into()),
            bypassed: false,
            state: state.map(infamous_domain::EffectState::new),
            params: params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        }
    }

    fn stem_with(slots: Vec<EffectSlot>) -> StemSpec {
        let mut s = stem(1, "a", Channels::Mono, 1_000);
        s.insert_slots = slots;
        s
    }

    #[test]
    fn plugin_slots_that_differ_only_in_values_count_as_the_same_chain() {
        let a = stem_with(vec![clap_slot(1, &[("Gain", 0.1)], None)]);
        let b = stem_with(vec![clap_slot(1, &[("Gain", 0.9)], Some(vec![1, 2, 3]))]);
        assert!(same_effects(&a, &b));
    }

    #[test]
    fn a_plugin_slot_that_is_bypassed_added_or_re_kinded_is_a_different_chain() {
        let base = stem_with(vec![clap_slot(1, &[], None)]);
        let mut bypassed = base.clone();
        bypassed.insert_slots[0].bypassed = true;
        assert!(!same_effects(&base, &bypassed));
        assert!(!same_effects(&base, &stem_with(vec![clap_slot(1, &[], None), clap_slot(2, &[], None)])));
        let mut other_kind = base.clone();
        other_kind.insert_slots[0].kind = EffectKind("clap:com.example.other".into());
        assert!(!same_effects(&base, &other_kind));
    }

    #[test]
    fn built_in_effects_still_compare_their_construction_parameters() {
        let slot = |db: f32| EffectSlot {
            id: SlotId(1),
            kind: EffectKind("gain".into()),
            bypassed: false,
            state: None,
            params: std::collections::BTreeMap::from([("db".to_owned(), db)]),
        };
        assert!(same_effects(&stem_with(vec![slot(1.0)]), &stem_with(vec![slot(1.0)])));
        assert!(!same_effects(&stem_with(vec![slot(1.0)]), &stem_with(vec![slot(2.0)])));
    }

    #[test]
    fn a_second_load_with_new_plugin_values_does_not_rebuild_the_plugin() {
        // Same set-up as `a_rebuild_that_cannot_snapshot_carries_the_current_parameters`
        // (`fake_engine`), but the resolver is registered under the `clap:` prefix and the slot
        // kind is `clap:com.example.fake`, so it is a plugin slot.
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, spec) = fake_clap_engine(plugin);
        assert_eq!(created.lock().unwrap().len(), 1);
        let mut changed = spec.clone();
        changed.stems[0].insert_slots[0].params.insert("Gain".into(), 0.9);
        e.load(&changed).unwrap();
        assert_eq!(created.lock().unwrap().len(), 1, "the plugin was rebuilt");
        let mut bypassed = changed.clone();
        bypassed.stems[0].insert_slots[0].bypassed = true;
        e.load(&bypassed).unwrap();
        assert_eq!(created.lock().unwrap().len(), 2, "a bypass change does rebuild the chain");
    }
```

`fake_clap_engine(plugin) -> (NativeEngine<FakeBackend>, GraphSpec)`: add next to `fake_engine` — a copy
that calls `registry.register_resolver("clap:", Arc::new(FakeResolver(plugin)))` and uses the kind
`clap:com.example.fake`, returning the engine after the first `load` together with the spec it loaded.

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-engine same_effects plugin_slots a_second_load` — Expected: the
first and last tests FAIL (`same_effects` currently compares `params`/`state`); the others pass.

- [ ] **Step 3: Implement**

Replace `same_effects` and extend its doc comment with the reasoning above:

```rust
/// Whether two slots build the same effect. A plugin owns its values once it runs, so only the
/// identity, kind and bypass flag matter for it; a built-in effect is constructed from `params`.
fn same_slot(a: &EffectSlot, b: &EffectSlot) -> bool {
    a.id == b.id
        && a.kind == b.kind
        && a.bypassed == b.bypassed
        && (a.kind.plugin_id().is_some() || (a.params == b.params && a.state == b.state))
}

fn same_slots(a: &[EffectSlot], b: &[EffectSlot]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_slot(x, y))
}

fn same_effects(a: &StemSpec, b: &StemSpec) -> bool {
    a.channels == b.channels
        && same_slots(&a.input_slots, &b.input_slots)
        && same_slots(&a.insert_slots, &b.insert_slots)
}
```

(Check `apply_diff`'s master-chain comparison too: if the master chain is compared with `==` anywhere
in `engine.rs`, route it through `same_slots` the same way, and add the matching master test.)

- [ ] **Step 4: Run to verify they pass** — `cargo test -p infamous-adapter-engine` — Expected: all pass, including the existing restart and diff tests.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "fix(engine): a graph load no longer rebuilds plugins whose only difference is their values"
```
