# API inventory — app shell (Task 0)

The code as found on `feat/app-shell` at `ef1480f` (sub-projects 0–3 merged). Every signature below
was read from the source; the file and line are given. **DEVIATION** marks a place where the plan
disagreed with the code. Tasks 6–35 copy from this file.

## As found

### Application layer — `crates/application`

| Item | Real signature | Where |
|---|---|---|
| `Application::execute` | `pub fn execute(&mut self, command: Command) -> Result<Vec<Event>, AppError>` | `src/app.rs:21` |
| `CommandHandler` | `fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError>` | `src/pipeline.rs:8` |
| `EngineHandler<E>` | `pub struct EngineHandler<E> { engine: E, graph: Option<GraphSpec> }`; `impl<E: AudioEngine> EngineHandler<E> { pub fn new(engine: E) -> Self }` | `src/engine_handler.rs:13`, `:27` |
| `RouterHandler<D, E, P>` | `pub fn new(diagnostics: D, engine: E, plugins: P) -> Self` (each `D`/`E`/`P`: `CommandHandler`) | `src/router.rs:17` |
| `Command::target` | `pub fn target(&self) -> CommandTarget`; `CommandTarget {Diagnostics, Engine, Plugins}` | `src/command.rs:126`, `:14` |
| `AudioEngine` | `load(&GraphSpec)`, `set_mix(StemId, &StemMix)`, `set_safety_limiter(bool)`, `play`, `pause`, `seek(FrameCount)`, `set_loop(Option<LoopRegion>)`, `effect_params(SlotId) -> Vec<EffectParam>`, `set_effect_param(SlotId, u32, f64) -> EffectParam`, `effect_state(SlotId) -> EffectState`, `loaded_effects() -> Vec<LoadedEffect>`, `health(&self) -> EngineHealth` — all `Result<_, PortError>` except the last two | `src/engine_ports.rs:96-128` |
| `EffectParam` | `id: u32`, `name: String`, `module: String`, `min/max/default/value: f64`, `text: String`, `stepped: bool`; `pub fn slot_key(&self) -> String` | `src/engine_ports.rs:40-59`, `:71` |
| `EngineHealth` | `dsp_load: f32`, `xruns/underruns/read_errors/plugin_failures: u64`, `sample_rate: SampleRate`, `buffer_frames: u32`, `resampling: bool`, `playing: bool`, `position: FrameCount` | `src/engine_ports.rs:11-33` |
| `PrepareSource` | `pub fn new(&'a dyn AudioDecoder, &'a dyn ResamplerFactory, &'a dyn SourceCache) -> Self`; `pub fn run(&self, path: &Path, project_rate: SampleRate, cancel: &CancelToken, progress: &mut dyn FnMut(u64)) -> Result<PreparedSource, PrepareError>` | `src/prepare_source.rs:52`, `:65` |
| `PreparedSource` | `{ key: CacheKey, info: SourceInfo, from_cache: bool }` | `src/prepare_source.rs:15` |
| `SourceInfo` | `{ frames: FrameCount, channels: Channels, sample_rate: SampleRate }` | `src/source_ports.rs:14` |
| `RenderMix` | `pub fn new(&'a dyn OfflineRenderer, &'a dyn OutputFileFactory) -> Self`; `pub fn run(&self, request: &RenderMixRequest<'_>, cancel: &CancelToken, progress: &mut dyn FnMut(RenderPhase, FrameCount)) -> Result<RenderOutcome, RenderError>` | `src/render_mix.rs:147`, `:152` |
| `RenderMixRequest` / `RenderPhase` / `RenderOutcome` / `RenderError` / `OutputFormat` | request: `{spec, start, end, path, format, mode, target_lufs, ceiling_db, block_frames}`; phase: `{Measure, Write}`; outcome: `{frames, integrated_lufs, true_peak_db, gain_db}`; error: `{Port, Cancelled}`; format: `{Float32, Pcm24}` | `src/render_mix.rs:46`, `:69`, `:78`, `:91`, `:18` |
| `PluginCatalog` / `PluginInfo` / `PluginStatus` / `PluginOrigin` | `PluginInfo { id, name, vendor, version, description: Option<String>, features: Vec<String>, origin, status, update_available: Option<String> }`; `PluginStatus {Available, Disabled, Enabled, Broken{reason}, NeedsConfirmation}`; `PluginOrigin {FirstParty, ThirdParty}`; `LocateError {NotInstalled, Disabled, Unusable{id, reason}}` | `src/plugin_ports.rs:103`, `:38`, `:20`, `:11`, `:71` |
| `GraphSpec` / `StemSpec` / `MasterSpec` | `{sample_rate, mono_pan_compensation, stems: Vec<StemSpec>, master}`; stem: `{id, name, source: CacheKey, channels, frames, output: BusId, mix: StemMix, input_slots, insert_slots, time_map}`; master: `{slots, safety_limiter, ceiling: Db}` | `crates/domain/src/graph.rs:67`, `:21`, `:46` |
| `EffectSlot` / `StemMix` | slot: `{id: SlotId, kind: EffectKind, bypassed: bool, params: BTreeMap<String, f32>, state: Option<EffectState>}`; mix: `{trim: Db, fader: Db, pan: f32, mute, solo, polarity_inverted}` | `crates/domain/src/stem.rs:62`, `:81` |
| `Db` / `FrameCount` / `SampleRate` | `Db(pub f32)`, `FrameCount(pub u64)`, `SampleRate(pub u32)` | `crates/units/src/lib.rs:8`, `:51`, `:72` |

**DEVIATION** — `EffectParam`'s numeric fields are `f64` (the plan's Step 2 table implies `f32`).
**DEVIATION** — the fakes are *not* all `Rc<RefCell<_>>`: `FakeEngine`, `FakeLogControl`, `FakeLogStore`
use `Rc<RefCell<_>>` (`src/fakes.rs:33`, `:77`, `:214`), but `FakePluginCatalog` (`src/fakes.rs:732`) and
`FakeSourceCache` (`src/fakes.rs:487`) use `Arc<Mutex<_>>`.
**Not in the plan** — the fakes live behind a Cargo feature: `fakes` (`crates/application/Cargo.toml:12`,
gated at `src/lib.rs:25`). A downstream crate that wants them needs
`infamous-application = { features = ["fakes"] }`.

Fakes: `FakeEngine::new()` `:225`, `with_effect_params(SlotId, Vec<EffectParam>)` `:248`,
`with_effect_state(SlotId, Vec<u8>)` `:254`, `calls() -> Vec<EngineCall>` `:265`,
`fail_with(&str)` `:270`; `FakePluginCatalog::with_plugins` `:741`, `calls()` `:748`, `fail_with` `:753`;
`FakeLogControl::new` `:42`, `fail_with` `:50`, `applied()` `:54`; `FakeLogStore::with_records` `:81`,
`queried_directories()` `:89`; `FakeDecoder` `:365`, `FakeResamplerFactory` `:440`, `FakeSourceCache` `:487`.

### Adapters

| Item | Real signature | Where |
|---|---|---|
| `NativeEngine::new` | `pub fn new(config: EngineConfig, registry: Arc<EffectRegistry>, opener: Arc<dyn SourceOpener>, backend: B) -> Self` | `crates/adapters/engine/src/engine.rs:585` |
| `NativeEngine::poll` | `pub fn poll(&mut self) -> Vec<EngineEvent>` | `crates/adapters/engine/src/engine.rs:939` |
| `EngineConfig` | `{buffer_frames: u32, ring_seconds: f32, reader_threads: usize, device: Option<String>}` | `crates/adapters/engine/src/engine.rs:73` |
| `EngineEvent` | `DeviceLost`, `DeviceRecovered{sample_rate, resampling}`, `RecoveryFailed(String)`, `UnderrunsIncreased(u64)`, `SourceReadErrors(u64)`, `XrunsIncreased(u64)`, `PluginStateChanged{slot}`, `PluginRestarted{slot}`, `PluginRestartFailed{slot, reason}`, `PluginProcessFailures{slot, count}` | `crates/adapters/engine/src/engine.rs:97-145` |
| `EffectRegistry` | `new()` `:80`, `with_builtin()` `:85`, `register` `:113`, `register_resolver` `:119` | `crates/adapters/engine/src/registry.rs` |
| `OfflineEngine::new` | `pub fn new(registry: EffectRegistry, opener: Arc<dyn SourceOpener>) -> Self` | `crates/adapters/engine/src/render.rs:28` |
| `CpalBackend` / `FakeBackend` | `CpalBackend::new()` (also `Default`); `FakeBackend::new(rates: Vec<u32>, default_rate: u32)` | `engine/src/backend/cpal_backend.rs:20`, `backend/fake.rs:30` |
| `FileSourceCache` | `pub fn new(directory: impl Into<PathBuf>) -> Self`; implements **both** `SourceCache` (`:131`) and `SourceOpener` (`:260`) | `crates/adapters/audio-files/src/cache.rs:120` |
| `PluginDirs::for_os` | `pub fn for_os(os: &str, home: &Path, xdg_data_home: Option<&Path>, xdg_config_home: Option<&Path>) -> Result<Self, UnsupportedPlatform>`; `PluginDirs {managed, state_file, third_party}` | `crates/adapters/plugins/src/layout.rs:31`, `:7` |
| `CatalogConfig` | `{bundled_dir: PathBuf, dirs: PluginDirs, allow_third_party: bool}` | `crates/adapters/plugins/src/catalog.rs:24` |
| `FolderCatalog` | `open(config, Box<dyn BundleScanner>) -> Result<Self, PortError>` `:385`; `open_read_only` `:424`; `open_read_only_scanning` `:450`; `shutdown(&self)` `:472`; `crash(self)` `:495` | `crates/adapters/plugins/src/catalog.rs` |
| `ProcessScanner` | `new(program: impl Into<PathBuf>)` `:36`; `with_leading_args(Vec<OsString>)` `:45` | `crates/adapters/plugins/src/process_scanner.rs` |
| Logging adapter | `StaticFields::new(session_id, service_version)` `:37`; `LoggingConfig::new(settings, fields)` `:71`; `.with_telemetry(telemetry)` `:81`; `build(&LoggingConfig) -> Result<(tracing::Dispatch, LoggingRuntime), LoggingError>` `:121`; `LoggingRuntime::status()` `:160`, `meter()` `:165`, `shutdown()` `:171` | `crates/adapters/logging/src/lib.rs` |

**DEVIATION** — `PluginDirs::for_os` takes **four** arguments (os, home, XDG data, XDG config); the
plan's Step 3 names it without a signature.

The CLI's wiring (the desktop composition root of Task 25 copies it):
`catalog_config(command, bundled_dir, allow_third_party)` builds `PluginDirs::for_os(std::env::consts::OS,
Path::new(&home), XDG_DATA_HOME, XDG_CONFIG_HOME)` → `CatalogConfig`
(`apps/cli/src/main.rs:276-309`); `resolve_layout` picks `<exe_dir>/plugins` and
`<exe_dir>/infamous-plugin-scan` (`:246`); the catalog is opened with
`FolderCatalog::open(config, Box::new(ProcessScanner::new(layout.helper.clone())))` (`:361-367`).

## ui-kit API

Widgets take a `Controller`, not a binding:
`Controller::new(Rc<dyn ParamBinding>)` (`crates/ui-kit/src/input/controller.rs:31`),
`.on_error(handler)` `:44`, `.with_error_handler(handler: ErrorHandler)` `:50`,
`.widget(name: &'static str)` `:56`. Each widget sets its own widget name (`"slider"`, `"dial"`,
`"toggle"`, `"selector"`). `ErrorHandler = Rc<dyn Fn(&BindingFailure)>` (`controller.rs:9`).

| Widget | Real constructor | Where |
|---|---|---|
| `Dial` | `pub fn new(cx: &mut Context, controller: Controller) -> Handle<'_, Dial>`; `DialModifiers::show_value(self, bool)` | `crates/ui-kit/src/gui/dial.rs:33`, `:332` |
| Slider track | `SliderTrack::new(cx, controller, orientation: Orientation, signals: SliderSignals) -> Handle<'_, SliderTrack>`; `SliderSignals::new(&SliderModel)`; `SliderLabels {left: Option<String>, right: Option<String>}`; `SliderEvent::ScrollIdle` | `crates/ui-kit/src/gui/slider.rs:52`, `:30`, `:303`, `:14` |
| Labelled slider | `pub fn labeled_slider(cx: &mut Context, controller: Controller, labels: SliderLabels) -> Handle<'_, VStack>` | `crates/ui-kit/src/gui/slider.rs:311` |
| `Meter` | `pub fn new(cx, source: Rc<dyn MeterSource>, kind: MeterKind, name: impl Into<String>) -> Handle<'_, Meter>`; `with_range(cx, source, kind, name, floor_db: f32, ceiling_db: f32) -> Result<Handle<'_, Meter>, MeterError>` | `crates/ui-kit/src/gui/meter.rs:46`, `:63` |
| `Toggle` | `pub fn new(cx, controller) -> Handle<'_, Toggle>`; `Toggle::bypass(cx, controller)` | `crates/ui-kit/src/gui/toggle.rs:20`, `:25` |
| `Selector` | `pub fn new(cx, controller) -> Result<Handle<'_, Selector>, SelectorError>`; `SelectorEvent {Pick(usize), Next, Previous}` | `crates/ui-kit/src/gui/selector.rs:36`, `:15` |
| `param_panel` | `pub fn param_panel(cx: &'a mut Context, title: &str, bindings: Vec<Rc<dyn ParamBinding>>, on_error: ErrorHandler) -> (Handle<'a, VStack>, Vec<PanelIssue>)`; `PanelIssue {param_id, reason}` | `crates/ui-kit/src/gui/panel.rs:30`, `:15` |
| Layout | `panel(cx, title, content) -> Handle<'_, VStack>`; `row(cx, content) -> Handle<'_, HStack>`; `column(cx, content) -> Handle<'_, VStack>`; `spacer(cx) -> Handle<'_, Element>` | `crates/ui-kit/src/gui/layout.rs:8`, `:24`, `:29`, `:46` |

**DEVIATION** — there is no `Slider` or `LabeledSlider` *type*. The real names are the `SliderTrack`
view and the `labeled_slider` free function (a `VStack`).

Theme and timing:
`gui::install(cx: &mut Context, theme: ThemeId, user_css: Option<PathBuf>) -> Result<(), ThemeError>`
(`crates/ui-kit/src/gui/theme.rs:48`) — it also puts the `ui-surface` class on the window root;
`ThemeId {Dark, Light}`, `ThemeId::ALL` (`crates/ui-kit/src/theme/mod.rs:5`, `:14`);
`ThemeManager::active() -> ThemeId` (`gui/theme.rs:161`); switching is `ThemeEvent::Select(ThemeId)`
and reloading is `ThemeEvent::Reload` (`gui/theme.rs:147`).
`gui::start_sync(cx: &mut Context)` (`gui/sync.rs:197`) is idempotent and starts the window's **only**
Vizia timer; `SYNC_INTERVAL = 33 ms` (`:21`), `SCROLL_IDLE = 400 ms` (`:23`);
`Ticker::every(cx: &mut EventContext, interval: Duration, task: impl FnMut(&mut EventContext) + 'static) -> TaskId`
(`:55`), `Ticker::after(cx, delay, task)` (`:67`), `Ticker::cancel(cx, id)` (`:81`).
From a `&mut Context` the ticker is reached through `cx.with_current(Entity::root(), |cx| { let mut cx =
EventContext::new(cx); Ticker::every(&mut cx, …) })` (`apps/gallery/src/lib.rs:118-135`).

Bindings and values: `ParamBinding {meta() -> &ParamMeta, normalized() -> Normalized, begin_gesture(),
set_normalized(Normalized), end_gesture()}` (`crates/ui-kit/src/binding/traits.rs:29`);
`ParamMeta` has private fields, read through `id()`, `name()`, `kind()`, `range()`, `default_plain()`,
`format()`; the constructors `ParamMeta::{continuous, stepped, toggle, choice}` return
`Result<ParamMeta, MetaError>` (`crates/ui-kit/src/binding/meta.rs:46`, `:87`);
`ParamKind {Continuous, Stepped(Steps), Toggle, Choice(Vec<String>)}` (`meta.rs:7`);
`Normalized::new(f32)` clamps to 0..1 (`crates/ui-kit/src/value/normalized.rs:14`);
`ValueRange::linear(min, max) -> Result<ValueRange, RangeError>` (`value/range.rs:75`);
`MeterSource::read() -> MeterReading`, `MeterReading {peak_db: f32}`, `MeterKind {Level, GainReduction}`
(`crates/ui-kit/src/model/meter.rs:5`, `:11`, `:18`).

Testing: `gui::testing::Harness` (`crates/ui-kit/src/gui/testing.rs:46`, feature `test-support`):
`new()`, `cx()`, `send(target, message)`, `sync()`, `set_shift(bool)`, `set_cursor(x, y)`,
`set_bounds(entity, bounds)`, `set_scale_factor(f64)`, `route(WindowEvent)`, `press_at(x, y)`,
`release()`, `move_to(x, y)`, `click_at(x, y)`.

**Note** — ui-kit depends on `vizia_core` (not the full `vizia`); only `apps/gallery` depends on `vizia`.

## Vizia facts

The source is the **fork**, not the registry. The workspace consumes
`git+https://github.com/Hai-Fai-Solutions/vizia.git?branch=fix/arc-track-rendering` (root `Cargo.toml`,
`Cargo.lock:4842`, commit `a644494`); the checkout is
`~/.cargo/git/checkouts/vizia-4de81f89b8828daf/a644494/`. There is no
`~/.cargo/registry/src/*/vizia-0.4.0` any more. The fork is upstream 0.4.0 (`51b9fc55`) plus two
arc-rendering fixes, so **the API is upstream 0.4.0's** (crate version `0.4.0`).

- **Application and window** — `vizia::Application::new(content: impl FnOnce(&mut Context)) -> Self`
  (`crates/vizia_winit/src/application.rs:128`); the root window is created for you; `.title(...)`
  (`crates/vizia_winit/src/window_modifiers.rs:21`), `.inner_size((w, h))` (`:36`), `.resizable(bool)`
  (`:101`); `.run() -> Result<(), ApplicationError>` (`application.rs:341`);
  `ApplicationError {EventLoopError, LogError}` (`application.rs:71`).
- **Close request** — `WindowEvent::WindowClose` (`crates/vizia_core/src/window/window_event.rs:34`).
  A root model maps it and calls `meta.consume()` to keep the window open; emitting it closes the
  window (`examples/save_dialog.rs:15-23`, `:37`).
- **Repeating timer** — `cx.add_timer(interval: Duration, duration: Option<Duration>, callback) -> Timer`
  (`crates/vizia_core/src/context/mod.rs:699`), `cx.start_timer(timer)` (`:724`),
  `cx.stop_timer(timer)` (`:777`). **A window may run at most one started timer** — a second one makes
  `modify_timer` busy-loop the window at 100 % CPU (`crates/ui-kit/src/gui/sync.rs:3-8`). Use
  `gui::start_sync` + `gui::Ticker`.
- **Keyboard shortcuts** — `WindowEvent::KeyDown(Code, Option<Key>)` (`window_event.rs:88`).
  `Keymap` maps chords to actions: `Keymap::from(vec![(KeyChord::new(Modifiers::CTRL, Code::KeyS),
  KeymapEntry::new(action, |cx| …))])` (`crates/vizia_core/src/input/keymap.rs:39-47`, `:181-190`);
  the held modifiers are in `cx.modifiers`.
- **File drop** — `WindowEvent::Drop(DropData::File(PathBuf))` (`window_event.rs:38`), `DropData`
  (`:10`); winit forwards `DroppedFile` (`crates/vizia_winit/src/application.rs:585`).
- **Modal-like overlay inside the window** — **absent as a built-in**: `Popover`
  (`crates/vizia_core/src/views/popup.rs:53`) and `PopupData`/`PopupEvent` (`:9`, `:43`) are for
  dropdown menus. The upstream way is a `Binding::new(cx, signal, |cx| { if signal.get() { … } })`
  that builds the overlay when the signal is true, over an absolutely positioned backdrop `Element`
  (`examples/save_dialog.rs:66-101`); `Window::popup(cx, true, …)` opens a *separate* OS window
  (`examples/save_dialog.rs:69`).
- **Text label bound to a signal** — `Label::new(cx, text: impl Res<T> + Clone + 'static)`
  (`crates/vizia_core/src/views/label.rs:91`); a `Signal<String>` is a `Res<String>`
  (`crates/ui-kit/src/gui/slider.rs:327`).
- **Scrollable list** — `ScrollView::new(cx, content: impl FnOnce(&mut Context))`
  (`crates/vizia_core/src/views/scrollview.rs:57`); a virtualised
  `List::new(cx, list: impl Res<V>, item_content: impl Fn(&mut Context, usize, Signal<T>))`
  (`crates/vizia_core/src/views/list.rs:288`); `VirtualList` also exists.

## Plan corrections made

1. `task-00` Step 5 — the Vizia source is the git fork checkout
   (`~/.cargo/git/checkouts/vizia-4de81f89b8828daf/a644494`), not `~/.cargo/registry/src/*/vizia*-0.4.0`;
   the API is upstream 0.4.0's.
2. `task-00` Step 2 — `EffectParam`'s numbers are `f64`; `FakePluginCatalog` and `FakeSourceCache`
   use `Arc<Mutex<_>>`, not `Rc<RefCell<_>>`.
3. `task-00` Step 4 — there is no `Slider`/`LabeledSlider` type: `SliderTrack` and `labeled_slider`.
4. `task-28` Step 4 — the 33 ms heartbeat must go through `gui::Ticker::every`, **not**
   `cx.add_timer`: `gui::start_sync` already runs the window's only Vizia timer, and a second one
   busy-loops the window.
5. `shared-constraints.md` — the fakes are not all `Rc<RefCell<_>>`, and the `fakes` Cargo feature
   exists (`infamous-application = { features = ["fakes"] }`).
6. `task-13` — `EngineNotice` gains `PluginRestartFailed { slot: SlotId, reason: String }`
   (`EngineEvent` has it since sub-project 2's follow-ups).
7. `task-15` — `EngineHealth` gained `plugin_failures: u64`, so every `EngineHealth { … }` literal
   must set it; `Shared` gains a `plugin_failures: AtomicU64` that `poll()` keeps in step.
8. `task-26`, `task-15` — the `EngineHealth { … }` literals now set `plugin_failures`.
9. `task-23`, `task-26`, `task-31`, `task-32` — the `PluginInfo { … }` literals now set
   `update_available: None` (`PluginInfo` gained that field in sub-project 2's follow-ups).

