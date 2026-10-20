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

Add to the `tests` module of `engine.rs`. The real names are used here: `EffectKind` is a
newtype over a `String`, but the domain owns the spelling of a plugin kind —
`EffectKind::clap(&PluginId(id))` builds it from `infamous_domain::CLAP_KIND_PREFIX` — and
`EffectKind::plugin_id` is the parsing helper that goes with it. `EffectState::new(Vec<u8>)`,
`SlotId(u32)` and `stem(id, key, channels, frames)` (from `crate::testing`) are as the plan
says.

```rust
    /// A plugin slot: its kind names a CLAP plugin, so `EffectKind::plugin_id` finds it.
    fn clap_slot(id: u32, plugin: &str, params: &[(&str, f32)]) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind::clap(&PluginId(plugin.to_owned())),
            bypassed: false,
            state: None,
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
        let a = stem_with(vec![clap_slot(1, "com.example.fake", &[("Gain", 0.1)])]);
        let mut changed = clap_slot(1, "com.example.fake", &[("Gain", 0.9)]);
        changed.state = Some(EffectState::new(vec![1, 2, 3]));
        let b = stem_with(vec![changed]);
        assert!(same_effects(&a, &b));
    }

    #[test]
    fn a_plugin_slot_that_is_bypassed_added_or_re_kinded_is_a_different_chain() {
        let base = stem_with(vec![clap_slot(1, "com.example.fake", &[])]);
        let mut bypassed = base.clone();
        bypassed.insert_slots[0].bypassed = true;
        assert!(!same_effects(&base, &bypassed));
        assert!(!same_effects(
            &base,
            &stem_with(vec![
                clap_slot(1, "com.example.fake", &[]),
                clap_slot(2, "com.example.fake", &[])
            ])
        ));
        let mut other_kind = base.clone();
        other_kind.insert_slots[0].kind = EffectKind::clap(&PluginId("com.example.other".into()));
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
        assert!(same_effects(
            &stem_with(vec![slot(1.0)]),
            &stem_with(vec![slot(1.0)])
        ));
        assert!(!same_effects(
            &stem_with(vec![slot(1.0)]),
            &stem_with(vec![slot(2.0)])
        ));
    }
```

`fake_clap_engine(plugin) -> (NativeEngine<FakeBackend>, GraphSpec)`: add next to `fake_engine` —
a copy that calls `registry.register_resolver("clap:", Arc::new(FakeResolver(plugin)))` and uses
the kind `clap:com.example.fake`, returning the engine after the first `load` together with the
spec it loaded.

**DEVIATION (found while doing this task)** — the plan's own helper took the state as an
argument and the plan's bypass assertion expected the plugin to be *created* again
(`created.len() == 2`). A bypassed slot is skipped when the chain is compiled
(`ChainRuntime::build_collecting` filters `!s.bypassed`), so the plugin is *removed* from the
chain, not re-created: the count stays. The chain is nevertheless compiled again, and that is
what has to be shown. The helper therefore takes the plugin id (the re-kinded case needs a
second one) and the state is set in the test that needs it, and the stem carries a second
plugin slot — the *witness* — which is created again whenever the chain is compiled again:

**DEVIATION (round 2)** — the witness slot holds the *same* plugin as the slot under test. With
two different plugins a move would be caught by the kinds alone, so the test would not pin the
*order*; with two instances of one plugin only the ids and the order tell them apart, and a
comparison that compared kinds and flags alone would miss the move.

```rust
    /// An engine over one mono stem whose insert chain holds two plugin slots: slot 1 is
    /// the one under test, slot 2 is the witness that shows whether the chain was compiled
    /// again. The resolver is registered under the `clap:` prefix, so the slots are plugin
    /// slots (`EffectKind::plugin_id`).
    ///
    /// Both slots hold the *same* plugin: only their ids and their order tell them apart,
    /// so a comparison that looked at the kinds alone would mistake a move for the same
    /// chain.
    fn fake_clap_engine(plugin: FakePlugin) -> (NativeEngine<FakeBackend>, GraphSpec) {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let opener: Arc<dyn SourceOpener> =
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.2; 10_000])]));
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver(CLAP_KIND_PREFIX, Arc::new(FakeResolver(plugin)));
        let mut e = NativeEngine::new(
            EngineConfig::default(),
            Arc::new(registry),
            opener,
            backend.clone(),
        );
        let mut spec = one_stem(10_000);
        spec.stems[0].insert_slots = vec![
            clap_slot(1, "com.example.fake", &[]),
            clap_slot(2, "com.example.fake", &[]),
        ];
        e.load(&spec).unwrap();
        (e, spec)
    }

    /// How often the plugin of `slot` was created.
    fn creations(created: &Arc<std::sync::Mutex<Vec<EffectSlot>>>, slot: SlotId) -> usize {
        created
            .lock()
            .unwrap()
            .iter()
            .filter(|entry| entry.id == slot)
            .count()
    }

    /// A graph load must not restart a running plugin just because its values changed.
    #[test]
    fn a_second_load_with_new_plugin_values_does_not_rebuild_the_plugin() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, spec) = fake_clap_engine(plugin);
        assert_eq!(creations(&created, SlotId(1)), 1, "the plugin was created");

        let mut changed = spec.clone();
        changed.stems[0].insert_slots[0].params.insert("Gain".into(), 0.9);
        e.load(&changed).unwrap();
        assert_eq!(
            creations(&created, SlotId(1)),
            1,
            "the plugin was rebuilt because its values changed"
        );

        changed.stems[0].insert_slots[0].state = Some(EffectState::new(vec![1, 2, 3]));
        e.load(&changed).unwrap();
        assert_eq!(
            creations(&created, SlotId(1)),
            1,
            "the plugin was rebuilt because its state changed"
        );
    }

    /// Only the values are ignored: a slot that is bypassed, added, removed or re-kinded
    /// still compiles its chain again.
    #[test]
    fn a_bypassed_added_removed_or_re_kinded_plugin_slot_rebuilds_the_chain() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, spec) = fake_clap_engine(plugin);
        // The witness plugin is created again whenever the chain is compiled again.
        let witness = SlotId(2);
        assert_eq!(creations(&created, witness), 1, "the witness was created");

        let mut bypassed = spec.clone();
        bypassed.stems[0].insert_slots[0].bypassed = true;
        e.load(&bypassed).unwrap();
        assert_eq!(creations(&created, witness), 2, "a bypass does not rebuild the chain");

        let mut added = spec.clone();
        added.stems[0].insert_slots.push(clap_slot(3, "com.example.third", &[]));
        e.load(&added).unwrap();
        assert_eq!(creations(&created, witness), 3, "an added slot does not rebuild the chain");

        let mut removed = spec.clone();
        removed.stems[0].insert_slots.remove(0);
        e.load(&removed).unwrap();
        assert_eq!(creations(&created, witness), 4, "a removed slot does not rebuild the chain");

        let mut re_kinded = spec.clone();
        re_kinded.stems[0].insert_slots[0].kind =
            EffectKind::clap(&PluginId("com.example.other".into()));
        e.load(&re_kinded).unwrap();
        assert_eq!(creations(&created, witness), 5, "a re-kinded slot does not rebuild the chain");
    }

    /// A chain whose slots were *moved* is a different chain: the plugins sit in another
    /// order now, so the chain has to be compiled again. A comparison that looked at the
    /// kinds and the flags alone would miss the move and leave the old order playing.
    #[test]
    fn a_reordered_plugin_chain_is_rebuilt() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, spec) = fake_clap_engine(plugin);
        // The witness plugin is created again whenever the chain is compiled again.
        let witness = SlotId(2);
        assert_eq!(creations(&created, witness), 1, "the witness was created");

        let mut reordered = spec.clone();
        reordered.stems[0].insert_slots.swap(0, 1);
        assert!(
            !same_effects(&spec.stems[0], &reordered.stems[0]),
            "a moved slot must be a different chain"
        );
        e.load(&reordered).unwrap();
        assert_eq!(creations(&created, witness), 2, "a reordered chain is not rebuilt");
    }
```

The master chain is compared the same way (see Step 3), so it gets the matching test:

```rust
    /// The master chain is compared the same way: a plugin's values alone must not restart
    /// it either.
    #[test]
    fn a_second_load_with_new_master_plugin_values_does_not_rebuild_the_master_chain() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, mut spec) = fake_clap_engine(plugin);
        spec.master.slots = vec![
            clap_slot(3, "com.example.master", &[]),
            clap_slot(4, "com.example.master", &[]),
        ];
        e.load(&spec).unwrap();
        let witness = SlotId(4);
        let before = creations(&created, witness);
        assert_eq!(before, 1, "the master plugin was created");

        let mut changed = spec.clone();
        changed.master.slots[0].params.insert("Gain".into(), 0.9);
        e.load(&changed).unwrap();
        assert_eq!(
            creations(&created, witness),
            before,
            "the master chain was rebuilt because its plugin's values changed"
        );

        // A bypass is not a value: the master chain is compiled again.
        let mut bypassed = changed.clone();
        bypassed.master.slots[0].bypassed = true;
        e.load(&bypassed).unwrap();
        assert_eq!(
            creations(&created, witness),
            before + 1,
            "a bypass does not rebuild the master chain"
        );
    }
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-engine --lib` — Expected: the first test and the last two FAIL
(`same_effects` currently compares `params`/`state`, and the master chain is compared with `!=`);
the others pass.

- [ ] **Step 3: Implement**

Replace `same_effects` and extend its doc comment with the reasoning above:

```rust
/// True when both specs describe the same effect chain — the same slots in the same order,
/// ignoring the values of plugin slots — so the compiled latency is the same.
///
/// `running.spec` is the *caller's baseline* — the last spec given to `load`, plus engine-side
/// mix edits — and is never overwritten with live plugin values: those belong to the running
/// instances. That is what lets a caller resend an unchanged spec without rebuilding its
/// plugins, and why device recovery (`poll`) builds its instances from a snapshot of the
/// controls but restores the baseline afterwards (review finding I1).
///
/// The slots themselves are compared by [`same_slot`], which ignores the values of a plugin
/// slot: a plugin owns its values once it runs (the app moves them with `set_effect_param`),
/// so a load that only carries new values must not restart it.
///
/// Residual, closed by the caller: the first `apply_diff` that re-compiles a stem for
/// another reason (bypass toggled, slot added, removed or moved) re-creates its plugins from
/// the *caller's* values. A caller that edits plugin parameters through `set_effect_param`
/// must therefore keep those values in the spec it passes — the app shell records them in its
/// `Project` (`sync_params`) and captures the live state before a rebuild (`capture_states`,
/// app-shell Task 8).
fn same_effects(a: &StemSpec, b: &StemSpec) -> bool {
    a.channels == b.channels
        && same_slots(&a.input_slots, &b.input_slots)
        && same_slots(&a.insert_slots, &b.insert_slots)
}

/// True when two slots build the same effect.
///
/// A plugin slot is identified by its id, its kind and the bypass flag: its `params` and
/// `state` are the values its instance was *built* with, and the plugin owns them from then
/// on — the app moves them with `set_effect_param` and records them in its `Project`. A
/// built-in effect is constructed from its `params`, so those are compared as well.
fn same_slot(a: &EffectSlot, b: &EffectSlot) -> bool {
    a.id == b.id
        && a.kind == b.kind
        && a.bypassed == b.bypassed
        && (a.kind.plugin_id().is_some() || (a.params == b.params && a.state == b.state))
}

/// True when two chains hold the same slots in the same order.
fn same_slots(a: &[EffectSlot], b: &[EffectSlot]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_slot(x, y))
}
```

**The master chain was compared with `==`** — `apply_diff` had
`if old.master.slots != spec.master.slots {`, which compares the whole slots, `params` and
`state` included. It is routed through the same comparison, and the master test above covers it:

```rust
        if !same_slots(&old.master.slots, &spec.master.slots) {
```

- [ ] **Step 4: Run to verify they pass** — `cargo test -p infamous-adapter-engine` — Expected: all pass, including the existing restart and diff tests.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add -A crates
git add docs/superpowers/plans/2026-10-18-app-shell/task-16-engine-plugin-diff.md
git commit -m "fix(engine): a graph load no longer rebuilds plugins whose only difference is their values"
```
