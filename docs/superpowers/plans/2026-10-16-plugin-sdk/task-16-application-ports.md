# Task 16 — Application plugin ports, the engine effect API, fakes

> This is Task 16 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 16: Application plugin ports, the engine effect API, fakes

**Files:**
- Create: `crates/domain/src/plugin.rs`, `crates/application/src/plugin_ports.rs`
- Modify: `crates/domain/src/lib.rs`, `crates/domain/src/stem.rs`, `crates/domain/src/graph.rs`,
  `crates/application/src/lib.rs`, `crates/application/src/engine_ports.rs`,
  `crates/application/src/fakes.rs`, and — compiler-driven — every remaining `EffectSlot` struct
  literal in the workspace (mostly `crates/adapters/engine` test helpers and benches)

**Interfaces:**
- Consumes: `infamous_application::PortError` (exists since sub-project 1); `thiserror` in
  `application` (already a dependency).
- Produces (`infamous_domain`): `PluginId(pub String)`; `EffectState(Arc<[u8]>)` with
  `EffectState::new(Vec<u8>)` and `as_bytes(&self) -> &[u8]`;
  `EffectKind::clap(&PluginId) -> EffectKind` producing the kind `clap:<plugin id>`;
  `EffectKind::plugin_id(&self) -> Option<PluginId>`; `EffectSlot` gains a fifth field
  `pub state: Option<EffectState>`.
- Produces (`infamous_application`): `PluginOrigin::{FirstParty, ThirdParty}`;
  `PluginStatus::{Available, Disabled, Enabled, Broken { reason }, NeedsConfirmation}`;
  `PluginInfo { id, name, vendor, version, description, features, origin, status }`;
  `PluginLocation { path, version }`; `LocateError::{NotInstalled, Disabled, Unusable}`;
  `trait PluginLocator: Send + Sync { fn locate(&self, &PluginId) -> Result<PluginLocation,
  LocateError> }`; `trait PluginCatalog: PluginLocator { list, rescan, install, uninstall,
  set_enabled }`; `EffectParam { id: u32, name, module: String, min, max, default, value: f64,
  text: String, stepped: bool }`; `LoadedEffect { slot: SlotId, plugin: Option<PluginId>, name:
  String, latency: u32, available: bool }`; four new `AudioEngine` methods:
  `effect_params(SlotId) -> Result<Vec<EffectParam>, PortError>`,
  `set_effect_param(SlotId, u32, f64) -> Result<EffectParam, PortError>`,
  `effect_state(SlotId) -> Result<EffectState, PortError>`,
  `loaded_effects(&mut self) -> Vec<LoadedEffect>`.

**Read this before you start.** `EffectState` is `Arc<[u8]>`: `EffectSlot` derives `PartialEq` and
graphs are cloned and diffed on every `load`, so states stay cheap to copy and compare.
`crates/domain` gaining a module is fine under the layer rules: domain depends on `units` only,
and `plugin.rs` uses nothing but `std` and `crate::stem::EffectKind`. The `clap:` kind prefix
written by
`EffectKind::clap` is the seam the next task hangs a resolver on: kinds are plain strings, so the
engine keeps resolving built-ins from its registry and routes `clap:*` to the plugin host without
domain ever learning about CLAP.

`EffectSlot` currently has **four** fields and no `state`. After you add the fifth, the compiler
will enumerate every `EffectSlot` struct literal that needs `state: None` — let it list them
(`cargo check --workspace --all-targets`) and fix exactly what it names; do not grep for them.
One thing stays deliberately broken after this task: `NativeEngine` in
`crates/adapters/engine/src/engine.rs` does not yet implement the four new `AudioEngine` methods.
Task 17 implements them with the real control plumbing; do not stub them here.

- [ ] **Step 1: Write the failing tests**

Create `crates/domain/src/plugin.rs` with **only** its `#[cfg(test)]` module, and declare the
module in `crates/domain/src/lib.rs` (`mod plugin;` after `mod graph;` and
`pub use plugin::{EffectState, PluginId};` after the `graph` re-export):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clap_kind_round_trips_to_its_plugin_id() {
        let id = PluginId("com.hai-fai.infamous.compressor".into());
        let kind = EffectKind::clap(&id);
        assert_eq!(kind.0, "clap:com.hai-fai.infamous.compressor");
        assert_eq!(kind.plugin_id(), Some(id));
    }

    #[test]
    fn built_in_and_empty_kinds_name_no_plugin() {
        assert_eq!(EffectKind("gain".into()).plugin_id(), None);
        assert_eq!(EffectKind("clap:".into()).plugin_id(), None);
    }

    #[test]
    fn states_compare_by_content_and_clone_cheaply() {
        let a = EffectState::new(vec![1, 2, 3]);
        assert_eq!(a, EffectState::new(vec![1, 2, 3]));
        assert_ne!(a, EffectState::new(vec![1]));
        assert_eq!(a.clone().as_bytes(), &[1, 2, 3]);
    }
}
```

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

Run: `cargo test -p infamous-domain -p infamous-application`
Expected: FAIL to compile. `domain` reports `EffectKind::clap` and `PluginId` not found in the new
`plugin` module; `application` reports `FakePluginCatalog`, `CatalogCall`, `LocateError`,
`PluginCatalog`, `PluginInfo`, `PluginLocation`, `PluginStatus` and `PluginOrigin` not found in
`fakes.rs`.

- [ ] **Step 3: Implement**

`crates/domain/src/plugin.rs`, above the tests:

```rust
//! Identity of plugins and the saved state of an effect.

use std::sync::Arc;

use crate::stem::EffectKind;

/// Prefix of an [`EffectKind`] that names a CLAP plugin: `clap:<plugin id>`.
const CLAP_KIND_PREFIX: &str = "clap:";

/// The CLAP id of a plugin, for example `com.hai-fai.infamous.compressor`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PluginId(pub String);

/// The saved state of one effect: the opaque bytes its plugin wrote.
///
/// Cloning is cheap (shared bytes), so graphs that carry states stay cheap to copy and compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectState(Arc<[u8]>);

impl EffectState {
    /// A state made of `bytes`.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes.into())
    }

    /// The saved bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl EffectKind {
    /// The kind of an effect that is the CLAP plugin `id`.
    pub fn clap(id: &PluginId) -> Self {
        Self(format!("{CLAP_KIND_PREFIX}{}", id.0))
    }

    /// The plugin this kind names, if it names one (built-in kinds return `None`).
    pub fn plugin_id(&self) -> Option<PluginId> {
        self.0
            .strip_prefix(CLAP_KIND_PREFIX)
            .filter(|id| !id.is_empty())
            .map(|id| PluginId(id.to_owned()))
    }
}
```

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

Create `crates/application/src/plugin_ports.rs` in full (no `#[cfg(test)]` module of its own; its
behaviour is tested through the catalog fakes and the catalog adapter):

```rust
//! Ports for finding, installing and enabling plugins.

use std::path::PathBuf;

use infamous_domain::PluginId;

use crate::ports::PortError;

/// Who made a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginOrigin {
    /// Ships with the app and is verified by hash.
    FirstParty,
    /// Found in a system plugin folder; only usable with the experimental setting.
    ThirdParty,
}

/// Where a plugin is in its life cycle (spec section 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginStatus {
    /// Ships with the app but is not installed yet.
    Available,
    /// Installed and switched off; not loaded.
    Disabled,
    /// Installed and ready to load.
    Enabled,
    /// Cannot be used; the reason is shown to the user.
    Broken {
        /// Why.
        reason: String,
    },
    /// Was active during a crash; enabling it again asks for confirmation first.
    NeedsConfirmation,
}

/// What the catalog knows about one plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    /// CLAP id.
    pub id: PluginId,
    /// Display name.
    pub name: String,
    /// Vendor.
    pub vendor: String,
    /// Version string of the installed or available file.
    pub version: String,
    /// One-line description.
    pub description: Option<String>,
    /// CLAP feature tags.
    pub features: Vec<String>,
    /// First or third party.
    pub origin: PluginOrigin,
    /// Life-cycle state.
    pub status: PluginStatus,
}

/// The file to load for a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginLocation {
    /// The CLAP bundle.
    pub path: PathBuf,
    /// Version of the file at `path`.
    pub version: String,
}

/// Why a plugin cannot be loaded right now.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LocateError {
    /// No such plugin is installed.
    #[error("plugin {0:?} is not installed")]
    NotInstalled(PluginId),
    /// The plugin is installed but switched off.
    #[error("plugin {0:?} is disabled")]
    Disabled(PluginId),
    /// The plugin is installed but unusable (failed verification, scan failure, crash suspect).
    #[error("plugin {id:?} cannot be used: {reason}")]
    Unusable {
        /// The plugin.
        id: PluginId,
        /// Why.
        reason: String,
    },
}

/// Finds the file of an enabled plugin. Used by the audio engine when it creates an effect.
pub trait PluginLocator: Send + Sync {
    /// The file to load for `id`, or why there is none.
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError>;
}

/// The plugin catalog: what exists, what is installed and what is enabled.
pub trait PluginCatalog: PluginLocator {
    /// Every known plugin.
    fn list(&self) -> Vec<PluginInfo>;
    /// Looks at the plugin folders again and returns the new list.
    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError>;
    /// Installs an available plugin into the app-managed folder (disabled until enabled).
    fn install(&self, id: &PluginId) -> Result<(), PortError>;
    /// Removes an installed plugin; first-party plugins become available again.
    fn uninstall(&self, id: &PluginId) -> Result<(), PortError>;
    /// Enables or disables an installed plugin. Enabling a crash suspect confirms it.
    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError>;
}
```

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

`crates/application/src/lib.rs`: add `mod plugin_ports;` after `mod pipeline;`, change the
`engine_ports` re-export to
`pub use engine_ports::{AudioEngine, EffectParam, EngineHealth, LoadedEffect, OfflineRenderer,
RenderRequest, RenderSink};`, and add:

```rust
pub use plugin_ports::{
    LocateError, PluginCatalog, PluginInfo, PluginLocation, PluginLocator, PluginOrigin,
    PluginStatus,
};
```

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

Run: `cargo test -p infamous-domain -p infamous-application`
Expected: PASS — the three `plugin.rs` tests, the four `plugin_catalog_tests` and every existing
test of both crates.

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
git commit -m "feat(application): add the plugin catalog ports, the engine effect API and fakes"
```
