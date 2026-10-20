# Task 0 — Verify the repo and record the APIs this plan relies on

> Task 0 of the app shell plan (sub-project 4). Read [`shared-constraints.md`](shared-constraints.md)
> first. This task produces no Rust code.
>
> **Depends on:** nothing · **Can run in parallel with:** none · **Shared files (append conflicts possible):** none

The plan was written against `design/rust-rewrite` at `8025568` (sub-projects 0–2 merged) and against
the *plans* of sub-project 3, which has not been executed when this plan was written. Task 0 makes
sure the plan matches the code that exists when work starts. **Verify every line; where reality
differs, fix the task files that depend on it** (they are listed in the right-hand column).

**Files:**
- Create: `docs/superpowers/plans/2026-10-18-app-shell/api-inventory.md`
- Modify: any `task-*.md` that disagrees with reality

**Interfaces:**
- Consumes: nothing.
- Produces: `api-inventory.md`, the record of the code as found.

- [ ] **Step 1: Check the branch and the prerequisites**

```bash
git status --short                      # must be clean
git switch -c feat/app-shell            # from design/rust-rewrite
ls crates/ui-kit apps/gallery           # BOTH must exist (sub-project 3 merged). If not: STOP.
cargo xtask arch-check && cargo test --workspace --all-features 2>&1 | tail -3
```

If `crates/ui-kit` is missing, stop and report: sub-project 3 must be executed first (spec header).

- [ ] **Step 2: Confirm the application-layer signatures (left column must match the code)**

| Item | Where | Used by |
|---|---|---|
| `Application::execute(&mut self, Command) -> Result<Vec<Event>, AppError>` | `crates/application/src/app.rs` | every task |
| `trait CommandHandler { fn handle(&mut self, CommandId, &Command) -> Result<Vec<Event>, AppError> }` | `pipeline.rs` | 6–14 |
| `EngineHandler<E: AudioEngine>::new(engine)` holding `graph: Option<GraphSpec>` | `engine_handler.rs` | 6 |
| `RouterHandler<D, E, P>::new(diagnostics, engine, plugins)`, `Command::target() -> CommandTarget` | `router.rs`, `command.rs` | 6 |
| `AudioEngine` methods `load, set_mix, set_safety_limiter, play, pause, seek, set_loop, effect_params, set_effect_param, effect_state, loaded_effects, health` | `engine_ports.rs` | 7–9, 15 |
| `EffectParam { id: u32, name, module, min: f64, max: f64, default: f64, value: f64, text, stepped }` and `slot_key()` | `engine_ports.rs` | 8, 31 |
| `PrepareSource::new(&dyn AudioDecoder, &dyn ResamplerFactory, &dyn SourceCache).run(path, rate, &CancelToken, &mut dyn FnMut(u64)) -> Result<PreparedSource, PrepareError>` | `prepare_source.rs` | 11, 20 |
| `PreparedSource { key: CacheKey, info: SourceInfo, from_cache }`, `SourceInfo { frames, channels, sample_rate }` | `prepare_source.rs`, `source_ports.rs` | 3, 11 |
| `RenderMix::new(&dyn OfflineRenderer, &dyn OutputFileFactory).run(&RenderMixRequest, &CancelToken, &mut dyn FnMut(RenderPhase, FrameCount)) -> Result<RenderOutcome, RenderError>` | `render_mix.rs` | 12 |
| `PluginCatalog`, `PluginInfo`, `PluginStatus`, `PluginOrigin` | `plugin_ports.rs` | 26, 32 |
| `GraphSpec { sample_rate, mono_pan_compensation, stems, master }`, `StemSpec`, `MasterSpec`, `EffectSlot { id, kind, bypassed, params: BTreeMap<String,f32>, state: Option<EffectState> }`, `StemMix` | `crates/domain/src` | 3–5 |
| `Db(pub f32)`, `FrameCount(pub u64)`, `SampleRate(pub u32)` | `crates/units` | all |
| fakes: `FakeEngine` (`calls()`, `fail_with`, `with_effect_params`, `with_effect_state`), `FakePluginCatalog`, `FakeLogControl`, `FakeLogStore` — `Rc<RefCell<_>>` except `FakePluginCatalog` and `FakeSourceCache`, which are `Arc<Mutex<_>>`; the module is behind the `fakes` Cargo feature | `fakes.rs` | 6–14 |

- [ ] **Step 3: Confirm the adapter facts**

```bash
grep -n "impl<B: AudioBackend> AudioEngine for NativeEngine<B>" crates/adapters/engine/src/engine.rs
grep -n "pub fn new" crates/adapters/engine/src/engine.rs crates/adapters/audio-files/src/cache.rs
grep -n "pub struct EngineConfig" -A12 crates/adapters/engine/src/engine.rs
grep -n "pub fn poll" crates/adapters/engine/src/engine.rs
grep -n "pub struct FileSourceCache\|impl SourceOpener for\|impl SourceCache for" crates/adapters/audio-files/src/cache.rs
grep -n "pub fn\|pub struct" crates/adapters/logging/src/lib.rs | head -20
grep -n "pub struct FolderCatalog" -A5 crates/adapters/plugins/src/catalog.rs
grep -n "pub struct PluginDirs" -A12 crates/adapters/plugins/src/layout.rs
```

Record: `NativeEngine::new(config, registry: Arc<EffectRegistry>, opener: Arc<dyn SourceOpener>,
backend)`, `NativeEngine::poll() -> Vec<EngineEvent>`, whether `FileSourceCache` implements both
`SourceCache` and `SourceOpener`, how `CpalBackend`/`FakeBackend` are constructed, and how
`apps/cli/src/main.rs` builds the catalog (`PluginDirs::for_os`, `CatalogConfig`, `ProcessScanner`).
The desktop composition root (Task 25) copies that wiring.

- [ ] **Step 4: Record the ui-kit API the app uses (from the merged code, not from the plan)**

```bash
grep -n "pub use\|pub mod" crates/ui-kit/src/lib.rs
sed -n 1,80p apps/gallery/src/main.rs        # how a window, theme and the sync timer are set up
grep -rn "pub trait ParamBinding" -A12 crates/ui-kit/src
grep -rn "pub fn param_panel\|pub fn panel\|pub fn row\|pub fn column" crates/ui-kit/src
grep -rn "pub fn install\|pub struct ThemeManager\|pub enum ThemeId" crates/ui-kit/src
grep -rn "SyncTick" crates/ui-kit/src | head
```

Write down, with file and line: the widget constructors the app uses (`Dial`, `SliderTrack` and the
`labeled_slider` function, `Meter`, `Toggle`, `Selector`, layout helpers), their exact signatures, how a
`ParamBinding` is handed to a widget, the theme install/switch calls and the sync timer interval. Tasks 28–35 refer to this
file instead of guessing.

- [ ] **Step 5: Record the Vizia 0.4.0 facts the app needs**

Open `apps/gallery` and the vizia source. **The workspace builds against the fork, not the registry
copy**: the workspace consumes
`git+https://github.com/Hai-Fai-Solutions/vizia.git?branch=fix/arc-track-rendering` (root `Cargo.toml`),
so the checkout is under `~/.cargo/git/checkouts/vizia-*/<commit>/` — find it from `Cargo.lock`
(`source = "git+…#<commit>"`). The registry copy of 0.4.0 also exists under
`~/.cargo/registry/src/*/vizia-0.4.0`, but nothing in the workspace builds against it. Record the
fork's API (it is upstream 0.4.0's plus the fork's own fixes). Record, with one
code line each: creating an application and window (`Application::new`, title, size), reading the
close request, a repeating timer, keyboard shortcut handling, file drop events (`WindowEvent::Drop`
or the equivalent), opening a modal-like overlay inside the window (e.g. `Popup`/conditional `Binding`),
text labels bound to a signal, and a scrollable list. If an item does not exist, write "absent" and
the closest alternative; Tasks 28–35 are adapted before they run.

- [ ] **Step 6: Write `api-inventory.md`**

Sections: "As found" (Steps 2–3, any deviation marked **DEVIATION**), "ui-kit API" (Step 4),
"Vizia facts" (Step 5), "Plan corrections made". Keep it under 200 lines.

- [ ] **Step 7: Run the gates and commit**

```bash
mise run rs-check
git add docs/superpowers/plans/2026-10-18-app-shell
git commit -m "docs(app-shell): record the repository state and APIs the plan relies on"
```

Expected: `rs-check` green (no Rust file was touched).
