# Task 16 — The engine effect API and the fakes

> This is Task 16 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 16: the engine effect API and the fakes

**Files:**
- Modify: `crates/domain/src/stem.rs`, `crates/domain/src/graph.rs`,
  `crates/application/src/lib.rs`, `crates/application/src/engine_ports.rs`,
  `crates/application/src/fakes.rs`, and — compiler-driven — every remaining `EffectSlot` struct
  literal in the workspace (mostly `crates/adapters/engine` test helpers and benches)

**Interfaces:**
- Consumes: `infamous_application::PortError` (exists since sub-project 1); Task 11's
  `infamous_domain::{EffectState, PluginId}` and its `EffectKind::clap` /
  `EffectKind::plugin_id` helpers; Task 11's `infamous_application` plugin ports —
  `PluginCatalog`, `PluginLocator`, `PluginInfo`, `PluginLocation`, `PluginOrigin`,
  `PluginStatus` and `LocateError` in `plugin_ports.rs` — which the catalog fake of this task
  implements.
- Produces (`infamous_domain`): `EffectSlot` gains a fifth field `pub state: Option<EffectState>`
  (the `EffectState` type itself is Task 11's).
- Produces (`infamous_application`): `EffectParam { id: u32, name, module: String, min, max,
  default, value: f64, text: String, stepped: bool }`; `LoadedEffect { slot: SlotId, plugin:
  Option<PluginId>, name: String, latency: u32, available: bool }`; four new `AudioEngine`
  methods: `effect_params(SlotId) -> Result<Vec<EffectParam>, PortError>`,
  `set_effect_param(SlotId, u32, f64) -> Result<EffectParam, PortError>`,
  `effect_state(SlotId) -> Result<EffectState, PortError>`,
  `loaded_effects(&mut self) -> Vec<LoadedEffect>`.

**Read this before you start.** `EffectSlot` currently has **four** fields and no `state`. After
you add the fifth, the compiler will enumerate every `EffectSlot` struct literal that needs
`state: None` — let it list them (`cargo check --workspace --all-targets`) and fix exactly what it
names; do not grep for them. One thing stays deliberately broken after this task: `NativeEngine` in
`crates/adapters/engine/src/engine.rs` does not yet implement the four new `AudioEngine` methods.
Task 17 implements them with the real control plumbing; do not stub them here.

- [ ] **Step 1: Write the failing tests**

Append this test module to the end of `crates/application/src/fakes.rs` (it tests the catalog fake
of Step 3; it needs the `plugin_ports` imports of Step 3, which is part of the red):

```rust
#[cfg(test)]
mod plugin_catalog_tests {
    use super::*;
    use crate::plugin_ports::PluginOrigin;

    fn info(id: &str, status: PluginStatus) -> PluginInfo {
        PluginInfo {
            id: PluginId(id.to_owned()),
            name: id.to_owned(),
            vendor: "v".into(),
            version: "1.0".into(),
            description: None,
            features: vec![],
            origin: PluginOrigin::FirstParty,
            status,
        }
    }

    #[test]
    fn only_enabled_plugins_can_be_located() {
        let catalog = FakePluginCatalog::with_plugins(vec![
            info("on", PluginStatus::Enabled),
            info("off", PluginStatus::Disabled),
            info("new", PluginStatus::Available),
        ]);
        assert!(catalog.locate(&PluginId("on".into())).is_ok());
        assert_eq!(
            catalog.locate(&PluginId("off".into())),
            Err(LocateError::Disabled(PluginId("off".into())))
        );
        assert_eq!(
            catalog.locate(&PluginId("new".into())),
            Err(LocateError::NotInstalled(PluginId("new".into())))
        );
        assert_eq!(
            catalog.locate(&PluginId("missing".into())),
            Err(LocateError::NotInstalled(PluginId("missing".into())))
        );
    }

    #[test]
    fn install_enable_and_uninstall_walk_the_life_cycle() {
        let catalog = FakePluginCatalog::with_plugins(vec![info("p", PluginStatus::Available)]);
        let id = PluginId("p".into());
        catalog.install(&id).unwrap();
        assert_eq!(catalog.list()[0].status, PluginStatus::Disabled);
        catalog.set_enabled(&id, true).unwrap();
        assert_eq!(catalog.list()[0].status, PluginStatus::Enabled);
        catalog.uninstall(&id).unwrap();
        assert_eq!(catalog.list()[0].status, PluginStatus::Available);
        assert_eq!(catalog.calls().len(), 3);
    }

    #[test]
    fn failures_are_reported_and_not_recorded() {
        let catalog = FakePluginCatalog::default();
        catalog.fail_with("disk full");
        assert_eq!(
            catalog.rescan().unwrap_err(),
            PortError("disk full".to_owned())
        );
        assert!(catalog.calls().is_empty());
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-domain -p infamous-application`.
Expected: `domain` compiles and passes unchanged; `application` FAILS to compile — `fakes.rs`
reports `FakePluginCatalog` and `CatalogCall` not found, and the new test module reports
`PluginStatus`, `PluginInfo` and `LocateError` not in scope (the `plugin_ports` imports of Step 3
are part of the red).

- [ ] **Step 3: Implement**

`crates/domain/src/stem.rs`: add `use crate::plugin::EffectState;` after the `infamous_units::Db`
import, and give `EffectSlot` its fifth field (the whole struct, unchanged fields and all):

```rust
/// One effect in a chain.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectSlot {
    /// Graph-wide unique id.
    pub id: SlotId,
    /// Effect to instantiate.
    pub kind: EffectKind,
    /// Skipped when true.
    pub bypassed: bool,
    /// Construction parameters of a built-in effect.
    pub params: BTreeMap<String, f32>,
    /// Saved state of a plugin effect, loaded right after the plugin is created.
    pub state: Option<EffectState>,
}
```

`crates/domain/src/graph.rs` test module: the `slot(id)` helper gains `state: None,` after
`bypassed: false,`. That is the first entry of the compiler-driven sweep — fix the rest exactly as
the compiler lists them, one `state: None,` each, mostly in `crates/adapters/engine` test helpers
and benches.

`crates/application/src/engine_ports.rs`: widen the `infamous_domain` import to
`{EffectState, GraphSpec, LoopRegion, PluginId, SlotId, StemId, StemMix}`, add these two structs
after `EngineHealth`, and add the four trait methods to `AudioEngine` after `set_loop` (before
`health`):

```rust
/// One parameter of an effect, as the plugin describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectParam {
    /// Stable id inside the plugin.
    pub id: u32,
    /// Display name.
    pub name: String,
    /// Group path such as `Filter/Envelope`; empty for top-level parameters.
    pub module: String,
    /// Lowest value in the plugin's own units (CLAP `min_value`).
    pub min: f64,
    /// Highest value.
    pub max: f64,
    /// Default value.
    pub default: f64,
    /// Current value.
    pub value: f64,
    /// The current value as the plugin shows it, for example `-18.0 dB`.
    pub text: String,
    /// True for parameters that only take whole steps.
    pub stepped: bool,
}

/// An effect that is part of the running graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedEffect {
    /// The slot it runs in.
    pub slot: SlotId,
    /// The plugin, for plugin effects.
    pub plugin: Option<PluginId>,
    /// Display name.
    pub name: String,
    /// Latency in frames that is compensated on the other stems.
    pub latency: u32,
    /// False when the plugin could not be loaded and the slot passes audio through.
    pub available: bool,
}
```

```rust
    /// The parameters of the plugin effect in `slot`, with their current values.
    fn effect_params(&mut self, slot: SlotId) -> Result<Vec<EffectParam>, PortError>;
    /// Changes one parameter (in the plugin's own units) and returns it as it now stands. Takes
    /// effect at the next audio block without a click.
    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<EffectParam, PortError>;
    /// The saved state of the plugin effect in `slot`, for the project file.
    fn effect_state(&mut self, slot: SlotId) -> Result<EffectState, PortError>;
    /// Every plugin effect of the running graph.
    fn loaded_effects(&mut self) -> Vec<LoadedEffect>;
```

`crates/application/src/lib.rs`: change the `engine_ports` re-export to
`pub use engine_ports::{AudioEngine, EffectParam, EngineHealth, LoadedEffect, OfflineRenderer,
RenderRequest, RenderSink};`.

`crates/application/src/fakes.rs`. First the imports: the `engine_ports` import gains `EffectParam`
and `LoadedEffect`, add `use crate::plugin_ports::{LocateError, PluginCatalog, PluginInfo,
PluginLocation, PluginLocator, PluginStatus};`, and the `infamous_domain` import becomes
`{CacheKey, Channels, EffectState, GraphSpec, LoopRegion, PluginId, SlotId, StemId, StemMix}`.
Then, inside `fakes.rs`, the `EngineCall` enum gains:

```rust
    /// `set_effect_param`
    SetEffectParam {
        /// The slot.
        slot: SlotId,
        /// The parameter id.
        param: u32,
        /// The value asked for.
        value: f64,
    },
```

`FakeEngine` gains three fields (`effect_params`, `effect_states`, `loaded`), three builders and
the four `AudioEngine` methods; the whole change is:

```rust
    calls: Rc<RefCell<Vec<EngineCall>>>,
    failure: Rc<RefCell<Option<String>>>,
    health: Rc<RefCell<EngineHealth>>,
    effect_params: Rc<RefCell<HashMap<SlotId, Vec<EffectParam>>>>,
    effect_states: Rc<RefCell<HashMap<SlotId, Vec<u8>>>>,
    loaded: Rc<RefCell<Vec<LoadedEffect>>>,
```

```rust
            effect_params: Rc::default(),
            effect_states: Rc::default(),
            loaded: Rc::default(),
        }
    }

    /// Makes `slot` look like a plugin effect with these parameters.
    pub fn with_effect_params(self, slot: SlotId, params: Vec<EffectParam>) -> Self {
        self.effect_params.borrow_mut().insert(slot, params);
        self
    }

    /// Makes `slot` save `state`.
    pub fn with_effect_state(self, slot: SlotId, state: Vec<u8>) -> Self {
        self.effect_states.borrow_mut().insert(slot, state);
        self
    }

    /// Replaces the list of loaded effects.
    pub fn set_loaded_effects(&self, effects: Vec<LoadedEffect>) {
        *self.loaded.borrow_mut() = effects;
    }
```

```rust
    fn effect_params(&mut self, slot: SlotId) -> Result<Vec<EffectParam>, PortError> {
        self.effect_params
            .borrow()
            .get(&slot)
            .cloned()
            .ok_or_else(|| PortError(format!("slot {} has no plugin effect", slot.0)))
    }
    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<EffectParam, PortError> {
        self.record(EngineCall::SetEffectParam { slot, param, value })?;
        let mut all = self.effect_params.borrow_mut();
        let known = all
            .get_mut(&slot)
            .and_then(|params| params.iter_mut().find(|p| p.id == param))
            .ok_or_else(|| PortError(format!("slot {} has no parameter {param}", slot.0)))?;
        known.value = value.clamp(known.min, known.max);
        known.text = known.value.to_string();
        Ok(known.clone())
    }
    fn effect_state(&mut self, slot: SlotId) -> Result<EffectState, PortError> {
        self.effect_states
            .borrow()
            .get(&slot)
            .map(|bytes| EffectState::new(bytes.clone()))
            .ok_or_else(|| PortError(format!("slot {} has no plugin effect", slot.0)))
    }
    fn loaded_effects(&mut self) -> Vec<LoadedEffect> {
        self.loaded.borrow().clone()
    }
```

Then append the catalog fake (before the `plugin_catalog_tests` module of Step 1; the `locked`
helper at the bottom of the existing fakes already exists):

```rust
/// One call received by [`FakePluginCatalog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogCall {
    /// `rescan`
    Rescan,
    /// `install`
    Install(PluginId),
    /// `uninstall`
    Uninstall(PluginId),
    /// `set_enabled`
    SetEnabled(PluginId, bool),
}

/// `PluginCatalog` over an in-memory list; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakePluginCatalog {
    plugins: Arc<Mutex<Vec<PluginInfo>>>,
    calls: Arc<Mutex<Vec<CatalogCall>>>,
    failure: Arc<Mutex<Option<String>>>,
}

impl FakePluginCatalog {
    /// A catalog that lists `plugins`.
    pub fn with_plugins(plugins: Vec<PluginInfo>) -> Self {
        Self {
            plugins: Arc::new(Mutex::new(plugins)),
            ..Self::default()
        }
    }

    /// Calls received so far.
    pub fn calls(&self) -> Vec<CatalogCall> {
        locked(&self.calls).clone()
    }

    /// Makes every later call fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *locked(&self.failure) = Some(message.to_owned());
    }

    fn start(&self, call: CatalogCall) -> Result<(), PortError> {
        if let Some(message) = locked(&self.failure).clone() {
            return Err(PortError(message));
        }
        locked(&self.calls).push(call);
        Ok(())
    }

    fn change(
        &self,
        id: &PluginId,
        apply: impl FnOnce(&mut PluginInfo) -> Result<(), PortError>,
    ) -> Result<(), PortError> {
        let mut plugins = locked(&self.plugins);
        let plugin = plugins
            .iter_mut()
            .find(|p| &p.id == id)
            .ok_or_else(|| PortError(format!("unknown plugin {}", id.0)))?;
        apply(plugin)
    }
}

impl PluginLocator for FakePluginCatalog {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        let plugins = locked(&self.plugins);
        let plugin = plugins
            .iter()
            .find(|p| &p.id == id)
            .ok_or_else(|| LocateError::NotInstalled(id.clone()))?;
        match &plugin.status {
            PluginStatus::Enabled => Ok(PluginLocation {
                path: PathBuf::from(format!("/plugins/{}.clap", id.0)),
                version: plugin.version.clone(),
            }),
            PluginStatus::Available => Err(LocateError::NotInstalled(id.clone())),
            PluginStatus::Disabled => Err(LocateError::Disabled(id.clone())),
            PluginStatus::Broken { reason } => Err(LocateError::Unusable {
                id: id.clone(),
                reason: reason.clone(),
            }),
            PluginStatus::NeedsConfirmation => Err(LocateError::Unusable {
                id: id.clone(),
                reason: "was active during a crash".to_owned(),
            }),
        }
    }
}

impl PluginCatalog for FakePluginCatalog {
    fn list(&self) -> Vec<PluginInfo> {
        locked(&self.plugins).clone()
    }

    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError> {
        self.start(CatalogCall::Rescan)?;
        Ok(self.list())
    }

    fn install(&self, id: &PluginId) -> Result<(), PortError> {
        self.start(CatalogCall::Install(id.clone()))?;
        self.change(id, |p| {
            if p.status != PluginStatus::Available {
                return Err(PortError(format!("{} is not available", id.0)));
            }
            p.status = PluginStatus::Disabled;
            Ok(())
        })
    }

    fn uninstall(&self, id: &PluginId) -> Result<(), PortError> {
        self.start(CatalogCall::Uninstall(id.clone()))?;
        self.change(id, |p| {
            p.status = PluginStatus::Available;
            Ok(())
        })
    }

    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError> {
        self.start(CatalogCall::SetEnabled(id.clone(), enabled))?;
        self.change(id, |p| {
            p.status = if enabled {
                PluginStatus::Enabled
            } else {
                PluginStatus::Disabled
            };
            Ok(())
        })
    }
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-domain -p infamous-application`.
Expected: PASS — the four `plugin_catalog_tests` and every existing test of both crates.

Then run `cargo check --workspace --all-targets`. Fix each `EffectSlot` struct literal the compiler
lists with `state: None,` (there are no saved states anywhere yet), and re-run. Expected: the
**only** remaining error in the workspace is `NativeEngine` in
`crates/adapters/engine/src/engine.rs` missing `effect_params`, `set_effect_param`, `effect_state`
and `loaded_effects`. That red is deliberate: it is Task 17's implementation, and it is exactly
what this task's new tests cannot cover.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy -p infamous-domain -p infamous-application --all-targets --all-features`
with `-D warnings`, then `cargo fmt --all --check && cargo xtask arch-check`.
Expected: clean. (The full `mise run rs-check` goes green again in Task 17, once `NativeEngine`
implements the new methods; everything this task touched is lint-clean now.)

```bash
git add crates/domain crates/application crates/adapters/engine
git commit -m "feat(application): add the engine effect API and the catalog fake"
```
