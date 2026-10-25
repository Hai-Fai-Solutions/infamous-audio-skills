# Sub-project 6a — API inventory

**Base:** `feat/tempo-analysis` at `24377d3` (`merge: sub-project 5 (waveform editor) into
feat/tempo-analysis`; first parent holds 6a Tasks 1–6, second parent is `design/rust-rewrite` at
`9388790`, which contains sub-project 5: `git merge-base --is-ancestor feat/waveform-editor
design/rust-rewrite` → `MERGED`). Worktree `ta-00`, branch `feat/tempo-analysis-task-00`, identical
to the integration tip. Vizia: unchanged from sub-project 5's inventory
(`a644494`, `2026-10-20-waveform-editor/api-inventory.md` sections 1–3 still hold).

**Gate on the untouched base (this worktree, before any edit):**
`mise run rs-check` → exit 0 (fmt, clippy `-D warnings`, `cargo test --workspace --all-features`
1924 passed / 0 failed, arch-check, `cargo deny check`, ui-kit-headless); `mise run desktop-headless`
→ exit 0.

Every `path:line` below was read in this worktree at `24377d3`. Names in the 6a task files that the
code contradicts are listed in section 3 and fixed in the task files.

## 1. Golden environment and the rehearsal excerpt

- **Command that works** (`crates/mir/tests/fixtures/README.md`, `capture.py` docstring; used by
  Tasks 1–5; no v0.11.0 checkout is needed — the script uses no repo code):

  ```sh
  uv run --python 3.11 --with librosa==0.11.0 --with numpy --with soundfile \
      python crates/mir/tests/fixtures/capture.py crates/mir/tests/fixtures [rehearsal.wav]
  ```

  Re-verified for Task 0 with the import check (`python -I -c "import …"`): Python 3.11.17,
  librosa 0.11.0, numpy 2.4.6, soundfile 0.14.0 (+ scipy 1.17.1 when `--with scipy` is added).
  A full capture run is slow (> 2 min, numba warm-up); never regenerate with another librosa.
  The optional excerpt must already be 48 kHz (`capture.py` refuses otherwise).
- **v0.11.0 checkout route** (the live-warp / 6b smoothing capture, `2026-10-21-live-warp/task-02`):
  tag `v0.11.0` exists (`a6e739e bump: version 0.10.0 → 0.11.0`).
  `git worktree add <dir> v0.11.0` gives `src/infamous_audio/domain/beats.py`;
  `smooth_beats(times, jitter=0.012)` (`beats.py:50`) imports only `numpy` and
  `scipy.interpolate.UnivariateSpline`. Verified route:
  `cd <dir> && uv run --python 3.11 --with librosa==0.11.0 --with numpy --with scipy python -I -c "import sys; sys.path.insert(0,'src'); from infamous_audio.domain.beats import smooth_beats; …"`
  → works with scipy 1.17.1 (uv resolved 102 packages). Remove the worktree afterwards
  (`git worktree remove --force <dir>`).
- **Rehearsal excerpt — the fourth golden is intentionally missing from the repository.** The human
  has **not** consented to committing real audio. A local, git-ignored excerpt exists at
  `/home/chris/develop/hai-fa-solutions/infamous-audio-skills/samples/tes-excerpt/rehearsal_mono_30s.wav`
  (2.9 MB, 30 s mono) and `…/rehearsal_stereo_30s.wav` (5.8 MB, 30 s stereo); `/samples/` is in
  `.gitignore:32`. **Never commit it, never copy it into the tree.** Consequences: `rehearsal.wav` /
  `rehearsal.golden.json` stay absent (the README of the fixtures already says so); Task 1's fourth
  golden stays skipped; Task 16's review (algorithm reviewer) and Task 15's walkthrough use the local
  excerpt by path, and the review lists the missing committed golden.
- Arch rules relevant to 6a (`xtask/src/arch.rs:49-56`): `Mir` may use `Units, Dsp`; `Application`
  may use `Units, Domain, Dsp, Mir`; `Adapter` may use `Units, Application, Domain, Dsp, Mir` (so
  `infamous-adapter-audio-files → infamous-mir` is allowed); `UiKit` may use nothing of ours.

## 2. Names that Tasks 7–16 consume (path:line)

Task 6's own output (`crates/domain/src/tempo.rs`, exported at `crates/domain/src/lib.rs:36-39`) is
the real API of everything the later tasks call on the domain side:
`AnalysisKey::{new(algorithm: u32, factor: TempoFactor, &[CacheKey]), parse(&str), as_str()}`
(`tempo.rs:94-115`; key text `mir-beats-<alg>|f<factor>|<sorted cache keys>`),
`TempoFactor::{new(i8) -> Result, value()}` (`Default`, `:35-48`), `BeatsPerBar::{new(u8), value()}`
(default 4, `:55-75`), `TempoSettings { excluded: BTreeSet<StemId>, factor, downbeat: Option<FrameCount>, beats_per_bar }`
(`Default`, `:79`), `BeatGrid::{new(key, Vec<FrameCount>, f64) -> Result<_, TempoError>, key(), beats() -> &[FrameCount],
estimate_bpm(), is_empty(), median_bpm(SampleRate) -> Option<f64>, curve(SampleRate) -> Vec<(FrameCount, f64)>,
bpm_at(FrameCount, SampleRate) -> Option<f64>, suspects() -> Vec<usize> (interval indices),
downbeat_index(&TempoSettings), bar_beat(usize, &TempoSettings) -> (i64, u8), nearest_beat(FrameCount),
nearest_bar(FrameCount, &TempoSettings)}` (`:126-268`), `TempoError::{FactorOutOfRange(i8), MeterOutOfRange(u8),
BeatsNotIncreasing, EstimateNotFinite}` (`:15-28`). `infamous_mir::beats::{ALGORITHM_VERSION = 1, Analysis { estimate_bpm, beats: Vec<u64> }, analyse, Progress, Stage, Cancelled, SampleSource, SliceSource}`
(`crates/mir/src/beats/mod.rs:16-23`).

### 2.1 domain (Tasks 7, 8, 9, 10)

- `Project` (`crates/domain/src/project.rs:177`): private fields, `Debug, Clone, PartialEq`.
  `Project::new(ProjectName, SampleRate)` `:218`, `from_graph(&GraphSpec)` `:238`,
  `restore(ProjectParts) -> Result<Self, ProjectError>` `:281`, `parts()` `:353`, `sample_rate()` `:379`,
  `stems() -> &[ProjectStem]` `:389`, `stem(StemId) -> Option<&ProjectStem>` `:394`,
  `add_stem(String, StemSource) -> Result<StemId, ProjectError>` `:431`,
  `remove_stem(StemId) -> Result<ProjectStem, ProjectError>` `:452`,
  `set_prepared(StemId, PreparedStem) -> Result<(), ProjectError>` `:474`, `regions()` `:573`,
  `loop_region()`/`set_loop` (loop field `:66`/`:183`). Task 7 adds `tempo`/`beat_grid` next to
  `regions`/`next_region_id`.
- `ProjectParts` (`project.rs:60-81`, `Debug, Clone, PartialEq`): `name, sample_rate,
  mono_pan_compensation, stems, master, loop_region, next_stem_id, next_slot_id, regions, next_region_id`.
  The only struct literal outside the domain is `crates/adapters/storage/src/convert.rs:369`
  (`Ok(ProjectParts { … })` at the end of `parts_of`) and `Project::parts` `project.rs:354`.
- `PreparedStem { key: CacheKey, channels: Channels, frames: FrameCount }` (`project.rs:17`);
  `ProjectStem.prepared: Option<PreparedStem>` (set to `None` by `parts_of`, `convert.rs`).
  `StemSource` derives `Default` (`project.rs:26-27`). `CacheKey(pub String)`, `StemId(pub u32)`
  (`stem.rs`), `Channels::{Mono, Stereo}` + `count()` (`stem.rs:41-48`).
- `ProjectError::UnknownStem(StemId)` `project.rs:112` (also `TooManyStems`, `UnknownSlot`, …);
  `AppError::from(ProjectError)` maps it to `AppError::UnknownStem` (`error.rs:57-61`).
- Test fixtures Task 7 uses: `project()` (`project.rs:709`, "Song" at 48 kHz) and `prepared(key: &str)`
  (`:713`, `Channels::Stereo`, 1 000 frames) exist.

### 2.2 application (Tasks 8, 9)

- `Command` (`crates/application/src/command.rs`): region commands `:272-323`, `SetLoop(Option<LoopRegion>)`
  `:100`, `BeginGesture/EndGesture/CancelGesture` `:164-169`, `JobUpdate(JobEvent)` `:263`,
  `NewProject { name: ProjectName, parent: PathBuf, sample_rate: SampleRate }` `:211`,
  `OpenProject { path, read_only }` `:220`, `CloseProject { discard_changes }` `:234`, `kind()` `:355-396`
  (a `match` with one arm per variant — a new variant needs its arm), `target()` `:402`
  (`_ => CommandTarget::Session`, so new commands route to the session without a change in `router.rs`).
  `Command` is `Clone`.
- `Event` (`event.rs:22`, `Debug, Clone, PartialEq`): `ProjectChanged(Box<Project>)` `:79`,
  `ProjectOpened { project: Box<Project>, path, read_only }` `:120`, `DirtyChanged(bool)` `:143`,
  `HistoryChanged { can_undo, can_redo }` `:72`, `JobStarted { id, kind, label }` `:154`,
  `JobProgress` `:163`, `JobFinished(JobId)` `:170`, `JobFailed` `:172`, `JobCancelled(JobId)` `:181`,
  `StemAdded { stem }` `:183`, `StemReady { stem }` `:188`, `StemRemoved(StemId)` `:193`,
  `StemUnavailable { stem, reason }` `:202`, `PeaksFailed` `:217`, `RegionAdded(RegionId)` `:245`,
  `RegionsChanged(Vec<Region>)` `:247`.
- `AppError` (`error.rs:9`, `Debug, Clone, PartialEq, Eq, thiserror::Error`) has `UnknownStem(StemId)`
  `:22`, `InvalidRegion(#[from] RegionError)` `:36`, `NoProject` `:39`, `Storage(#[from] StorageError)` `:54`,
  and `Port { port: &'static str, message: String }`.
- `SessionHandler<E>` (`session/mod.rs:39`): fields `engine, project: Option<Project>, history, repository:
  Box<dyn ProjectRepository>, cache, path, saved, read_only, last_dirty, jobs: Option<Rc<dyn JobRunner>>,
  importer, exporter, peaks, peaks_requested: HashSet<CacheKey>, legacy, epoch: u64, in_flight: HashMap<JobId,
  InFlight>, legacy_region_stems, import_files, removed_audio`; `new(engine)` `:170` lists every field.
  Builders `with_repository` `:196`, `with_jobs(Rc<dyn JobRunner>, Arc<dyn StemImporter>)` `:205`,
  `with_cache_location` `:212`, `with_exporter` `:221`, `with_peaks(Arc<dyn PeakStore>)` `:230`,
  `with_legacy` `:239`; `project() -> Option<&Project>`; `is_dirty()`.
  Crate-internal (`pub(super)`): `snapshot() -> Option<Project>` `:255`, `commit_edit(before, events)` `:264`,
  `history_event()` `:277`, `dispatch(&Command)` `:301` (the `match` Task 8/9 add arms to; region arm
  `:381-388`), `port(PortError) -> AppError` `:161`, `InFlight { epoch, label, kind, stem: Option<StemId>,
  peaks: Option<CacheKey> }` `:84`.
- The template for Task 8: `handle_region` (`session/regions.rs:16`): `let before = self.snapshot(); let mut next =
  self.project.clone().ok_or(AppError::NoProject)?; … ; events.push(…); self.install_without_engine(next);
  Ok(self.commit_edit(before, events))` — `install_without_engine` is `self.project = Some(next)` (`:55`).
- Job plumbing (Task 9): `runner() -> Result<&Rc<dyn JobRunner>, AppError>` `session/import.rs:78`;
  `start(JobSpec) -> Result<Event, AppError>` `:86`; `start_for(spec, stem: Option<StemId>, peaks: Option<CacheKey>)
  -> Result<Event, AppError>` `:94` (bumps `in_flight`, returns `Event::JobStarted`); `job_update(&JobEvent)` `:242`
  (drops events whose `epoch != self.epoch`; arms `Progress` `:275`, `Cancelled` `:279`, `Failed` `:287`
  — pushes `JobFailed`, then `StemUnavailable` when `stem` is `Some`, then `PeaksFailed` — and `Finished` `:317`);
  `finish(&mut self, id: JobId, label: &str, output: &JobOutput, file: Option<&str>) -> Result<Vec<Event>, AppError>`
  `:328`. `request_peaks(&mut self, stem: StemId) -> Option<Event>` `session/peaks.rs:21` is the model of a
  one-per-key job: it builds `JobSpec { kind: JobKind::PEAKS, label, run: Box::new(move |ctx| …) }`, calls
  `start_for`, and the store call is `store.peaks(&cache_dir, &key, ctx.cancel(), &mut |f| ctx.report(f))`
  (`PeakStore::peaks(&self, &Path, &CacheKey, &CancelToken, &mut dyn FnMut(f32)) -> Result<PeakPyramid, PortError>`,
  `peak_ports.rs:15-25`).
- The epoch is bumped at `session/lifecycle.rs:175` (new/open project) and `:213` (close), each followed by
  `self.peaks_requested.clear()`.
- `job_ports.rs`: `JobId(pub u64)`, `JobKind(pub &'static str)` with consts `IMPORT_STEM, PREPARE_STEM,
  EXPORT_MIX, EXPORT_REGION, PEAKS` (`:28-36`; `TEMPO` is Task 9's), `JobContext::{cancel() -> &CancelToken,
  report(f32)}`, `JobFailure(pub String)`, `JobOutput` (`Debug, Clone, PartialEq`: `StemImported, StemPrepared
  { stem, prepared }, Exported, RegionExported, Peaks { key, peaks: Arc<PeakPyramid> }`),
  `JobRun = Box<dyn FnOnce(&JobContext) -> Result<JobOutput, JobFailure> + Send>`, `JobSpec { kind, label, run }`,
  `JobEvent::{Progress { id, fraction }, Finished { id, output }, Failed { id, message }, Cancelled { id }}`,
  `JobRunner::{submit(JobSpec) -> JobId, cancel(JobId), poll() -> Vec<JobEvent>}` (all exported at `lib.rs:48-51`).
- `PortError(pub String)` (`ports.rs:13`), `CancelToken::{new, cancel, is_cancelled}` (`source_ports.rs`,
  exported `lib.rs`), `ProjectRepository::{create, open, save, autosave, audio_dir, cache_dir() -> Result<PathBuf,
  StorageError>}` (`storage_ports.rs:94-132`). `application` already depends on `infamous-mir`
  (`crates/application/Cargo.toml:17`).
- Fakes (`fakes.rs`, feature `fakes`): `FakeEngine::new()` + `calls() -> Vec<EngineCall>`; `EngineCall::Load(_)`;
  `FakeJobRunner` (`:1366`, `Rc<RefCell<…>>`, not `Send`): `new` `:1375`, `pending_labels` `:1380`,
  `pending_kinds() -> Vec<JobKind>` `:1389`, `cancelled() -> Vec<JobId>` `:1394`, `run_next() -> Option<JobEvent>`
  `:1400`, `emit(JobEvent)` `:1416`; `FakeStemImporter` (`:1441`, `new`, `fail_with(&str)` `:1455`, `clear_failure`);
  `FakeProjectRepository::new()` `:850`; `FakeMixExporter` `:1547`; `FakePeakStore` `:1619` (all
  `Arc<Mutex<…>>` where they cross to a job). `FakeTempoAnalyzer` is Task 9's to add here.
- The test fixture Task 8's tests copy (`session/regions.rs` tests): `stem(id)` builds a `StemSpec { id, name, source:
  CacheKey, channels, frames, output: BusId::Master, mix, input_slots, insert_slots, time_map: TimeMap::identity() }`,
  `session()` = `SessionHandler::new(engine.clone())` + `Command::LoadGraph(spec)`, `run(h, c) = h.handle(CommandId(1), &c)`
  with `use crate::pipeline::CommandHandler`.

### 2.3 storage (Task 10)

- `infamous_adapter_storage::format::FORMAT_VERSION` = **2** (`crates/adapters/storage/src/format.rs:23`; sub-project 5
  made it 2 for the regions). Format 3 comes from Task 10. `ProjectFile` (`format.rs:37`) with
  `#[serde(default)]` optional fields; `RegionDto { id, name, colour: u8, start, end, looping, stems: Vec<u32> }` `:89`;
  `MasterDto.slots` has `#[serde(default)]`.
- `convert.rs`: `StateBlob { path: String, bytes: Vec<u8> }` `:28`; `FormatError::{NewerFormat, Invalid(String), State}`
  `:37`; `check_supported` `:99`; `to_file(&Project, &str) -> (ProjectFile, Vec<StateBlob>)` `:145` (writes
  `format_version: FORMAT_VERSION`, `:187`); `from_file(ProjectFile, &mut dyn FnMut(&str) -> Result<Vec<u8>, StorageError>)
  -> Result<Project, FormatError>` `:264` — runs `parts_of` **twice** (shape pass with a loader that returns
  `Ok(Vec::new())`, then the real pass); `parts_of` `:290`, building `ProjectParts` at `:369`. Existing assertions
  `assert_eq!(v["format_version"], 2)` at `:484` and `:828`. Test fixture `project()` in `convert.rs` runs at
  **44 100 Hz**; the one in `repository.rs:782` at 48 000 Hz.
- `repository.rs`: constants `AUDIO_DIR, CACHE_DIR, STATE_DIR = "plugin-state", EXPORTS_DIR` `:41-47`,
  `MAX_PROJECT_JSON = 64 MiB` `:49`, `MAX_STATE = 256 MiB` `:51`; `write_project_into(root, dir, project, app_version,
  still_wanted)` `:261` — `to_file`, `contained(root, &state_dir, …)`, `create_dir_all(&state_dir)`, then for each blob
  `resolve_inside(dir, &blob.path)` + `write_atomic`, then `project.json`, then deletes `plugin-state/` files without
  a blob; used by `create` `:540`, `save` `:629` (root) and `autosave` `:641` (`dir` = `autosave/`, so blobs of the
  autosave copy land in `autosave/…`); `read_project(dir)` `:440` reads blobs through
  `resolve_inside(dir, relative)` + `read_limited(&path, MAX_STATE)`; `ensure_dir(root, name)` `:227` (creates a folder,
  refuses any symlink with `StorageError::Escapes { name }`). `create` makes `audio, cache, plugin-state, exports`
  (`:545`) and the layout test (`:810`) only checks that listed paths exist.
- `paths.rs`: `resolve_inside(root, relative) -> Result<PathBuf, StorageError>` `:46` (plain relative path; follows symlinks
  of the existing prefix and refuses ones leaving the root), `contained` `:71`, `dir_inside` `:95`,
  `own_dir_inside(root, name)` `:106` (refuses every symlink).
- `StorageError::{Locked, NotFound { path }, Exists, Unreadable { path, reason }, NewerFormat, Escapes { name },
  NoProject, Io { path, reason }}` (`application/src/storage_ports.rs:31-87`); `OpenedProject { project, path,
  read_only, autosave_newer }` `:18`; `FolderRepository::new(app_version)`, `open(&Path, OpenMode, recover: bool)`,
  `close()`.

### 2.4 audio-files / mir (Task 11)

- `FileSourceCache::new(dir: impl Into<PathBuf>)` (`crates/adapters/audio-files/src/cache.rs:120`, exported
  `lib.rs:12`); entries are `<dir>/<key>.f32` (`path_for` `:126`). It implements `SourceCache` (`begin(&CacheKey,
  Channels, SampleRate) -> Result<Box<dyn CacheWriter>, PortError>`, `lookup`, `fingerprint`) and `SourceOpener`
  (`open(&CacheKey) -> Result<Box<dyn SourceReader>, PortError>` `:260`) — `open` needs `use
  infamous_application::SourceOpener`.
- `SourceReader: Send { fn info(&self) -> SourceInfo; fn read(&mut self, start: FrameCount, out: &mut [f32]) ->
  Result<usize, PortError> /* frames read */ }`; `SourceInfo { frames: FrameCount, channels: Channels, sample_rate:
  SampleRate }`; `CacheWriter { write(&mut self, &[f32]); commit(self: Box<Self>) -> Result<SourceInfo, PortError> }`
  (`application/src/source_ports.rs`; all exported from `lib.rs:67-70`).
- `crates/adapters/audio-files/Cargo.toml` has no `infamous-mir` yet (Task 11 adds it); `lib.rs` exports `FileSourceCache,
  SymphoniaDecoder, FileStemImporter, FilePeakStore, RubatoFactory, SwitchableSourceStore, WavFileFactory`.
- `infamous_mir::beats::analyse(y: &mut dyn SampleSource, sample_rate: u32, factor: i8, progress: Progress<'_>) ->
  Result<Analysis, Cancelled>` (`mir/src/beats/analyse.rs:25`; `Progress = &mut dyn FnMut(Stage, f32) -> bool`,
  `Stage::{Spectrum, Envelope, Tempo, Beats}`); `SampleSource { len(); read(&mut self, start: usize, out: &mut [f32]) }`
  (`source.rs:5`); `SliceSource::new(&[f32])`.

### 2.5 ui-kit (Tasks 12, 13)

- `infamous_ui_kit::timeline` (`timeline/mod.rs:9-13`): `Viewport` (`viewport.rs:5`, `Debug, Clone, Copy, PartialEq`):
  `new(total: u64, width_px: f32, min_frames_per_px: f64)` `:15`, `fit()` `:44`, `start() -> f64`, `frames_per_px() -> f64`
  `:54`, `width_px() -> f32` `:58`, `total_frames() -> u64` `:62`, `frame_at(px: f32) -> u64` `:67`, `px_of(frame: u64) -> f32` `:74`,
  `visible() -> (u64, u64)` `:79`, `zoom_at(px, factor)` `:84`, `scroll_px(dx)` `:96`, `set_width` `:105`, `set_total` `:111`,
  `follow(frame) -> bool` `:117`. `Drag::{begin(Hit, frame, original: Option<(u64, u64)>), update(frame, total) ->
  DragOutcome}` (`regions.rs:141-152`), `DragOutcome::{Create { start, end }, Move { key: u32, start }, Resize { key, start, end },
  Nothing}` (`Debug, Clone, Copy, PartialEq, Eq`, `:56`), `Hit::{Empty, Body(u32), LeftEdge(u32), RightEdge(u32)}` `:43`,
  `RegionBox { key, start, end }`, `layout`, `hit`, `EDGE_PX`, `Tick { px, frame, label }` + `ticks(&Viewport, rate: u32,
  min_label_px: f32)` (`ruler.rs:50`), `format_time(frame, rate, with_millis)` `:34`, `tick_step_frames`, `Column`, `PeakLevels`,
  `WaveShape`/`wave_shape`, `columns`, `choose_level`. `GridBeat`, `snap`, … are Task 12's.
- `infamous_ui_kit::gui` (`gui/mod.rs:30-45`): `Ruler`, `RegionBar`, `Playhead`, `Waveform`, `WaveState`, `TimelineEvent`,
  `RegionLabel`, `TextField`, `Selector`, `Toggle`, `Meter`, `Dial`, `row/column/spacer`, `SyncTick`, `start_sync`.
  `Ruler::new(cx, viewport: Signal<Viewport>, rate: u32, loop_range: Signal<Option<(u64, u64)>>) -> Handle<'_, Self>`
  (`ruler.rs:42`); it nests two `Binding`s (viewport, loop) and rebuilds `ruler-tick` labels with `build_ticks` `:171`;
  `Ruler::labels()` is `#[cfg(test)]` at the end of the non-test code (`:206`); mouse handling only for the left button
  (`:112-155`). `RegionBar::new(cx, viewport, regions: Signal<Vec<RegionLabel>>)` (`region_bar.rs`), `Playhead::new(cx,
  viewport, position: Signal<u64>)` (`playhead.rs`).
- `TimelineEvent` (`timeline_event.rs`, `Debug, Clone, PartialEq`): `Seek(u64), LoopPreview { start, end }, LoopSet { start, end },
  RegionGestureBegin, RegionDrag(DragOutcome), RegionGestureEnd, RegionGestureCancel, RegionClicked(u32), RegionLoop(u32)`.
- Custom-drawing view pattern to copy (`gui/waveform.rs:73-140`): the view stores its signals, handles `SyncTick` (compare,
  then `cx.needs_redraw()`), and `fn draw(&self, cx: &mut DrawContext, canvas: &Canvas)` with `vg::PathBuilder` /
  `canvas.draw_path`, `cx.font_color()`, `cx.border_color()`, `cx.bounds()` and `cx.scale_factor()` (physical px).
- `Harness` (`gui/testing.rs`): `new()`, `cx()`, `send(target, msg)`, `sync()` (SyncTick), `set_shift`, `set_cursor(x, y)`,
  `set_bounds(entity, BoundingBox)`, `set_scale_factor`, `route(WindowEvent)` `:140` (injects a hover `MouseMove` first for
  `MouseDown/Up/Scroll`), `press_at`/`release`/`move_to`/`click_at` (left button only). No right-button helpers, no
  `is_hoverable` on any context; hover is read with `EventContext::new_with_current(h.cx(), Entity::root()).hovered()`
  (`layout.rs:267`). `Modifiers::alt()` exists (`vizia_input/src/modifiers.rs:19`).
- `crate::input::logical(physical: f32, scale: f64) -> f32` (`input/continuous.rs:47`); `Ruler::pointer` (`ruler.rs:74`) shows
  the window-absolute → view-relative conversion.
- Assets: `crates/ui-kit/assets/themes/{tokens-dark,tokens-light,widgets}.css`; existing tokens `--ui-surface, --ui-panel,
  --ui-text, --ui-text-dim, --ui-accent, --ui-accent-dim, --ui-accent-text, --ui-warn, --ui-tick, --ui-wave, --ui-wave-dim,
  --ui-region-0…7, --ui-playhead, …`; the CSS-contract scanners read a view file only up to its first `#[cfg(test)]`.
- `Selector::new(cx, controller: Controller)` (`selector.rs:36`) is built from a plugin `Choice` parameter binding —
  not usable for an app value.

### 2.6 desktop (Tasks 14, 15, 16)

- `Pump` (`apps/desktop/src/pump.rs:71`): `Pump::new(Runtime, AppModel, Box<dyn Clock>)` `:95`, `tick()` `:115`
  (steps 1–7; autosave at step 4 `:237`), `run(Command) -> bool` `:162`, `run_with_events(Command) -> Option<Vec<Event>>`,
  `model()`, `model_mut()`, `runtime()`, private `apply_all(&mut self, &[Event])` `:353` (the only place events reach the
  model). **`pump::Clock`** (`:45`): `fn now(&self) -> Instant; fn unix_ms(&self) -> i64` (distinct from
  `infamous_application::Clock`); `SystemClock`. Constants `AUTOSAVE_EVERY` (5 s), `STATUS_EVERY` (1 s) `:37-39`. Test module
  (`:360`): `ManualClock { start, offset: Rc<Cell<Duration>> }` with `advance(Duration)`, `fn pump(root: &Path) -> (Pump,
  ManualClock)` `:442`, `pump_with_writer` `:447`, `new_project(&mut Pump, root: &Path)` `:470`.
- `Runtime` (`bootstrap.rs:71`): `execute(Command) -> Result<Vec<Event>, AppError>` `:419`, `drain_jobs() -> Vec<Event>` `:427`,
  `shutdown(self)` `:467`; the session chain is `SessionHandler::new(engine).with_repository(…)…with_cache_location(…)
  .with_jobs(…).with_exporter(…).with_peaks(Arc::new(FilePeakStore::new())).with_legacy(…)` (`bootstrap.rs:392-402`).
- `AppModel` (`model/mod.rs:60`, `Debug, Clone`, not `PartialEq`): fields `project: Option<ProjectView>, stems: Vec<StemView>, master,
  transport: TransportView, jobs, plugins, history, status: Option<StatusLine>, health, settings, selected_stem, selected_slot,
  selected_region, text_focus, recovery_offer, legacy_report, effect_params, logs, log_settings, strips, strips_rebuilds,
  regions: Vec<RegionView>, waveforms: HashMap<CacheKey, Arc<PeakPyramid>>, waveform_failed`; `new(AppSettings)` `:136` lists every
  field; `apply(&mut self, &Event)` `:170` (`ProjectOpened` → `reset_project_state()` + `rebuild`; `ProjectChanged(project) =>
  self.rebuild(project)`); `rebuild(&mut self, &Project)` `:497` (sets `transport.length/sample_rate/loop_region`, `set_regions`);
  `set_regions` `:586`; `reset_project_state` `:597` (keeps `sample_rate`); `set_status(Severity, String)` `:487`. Test fixtures in
  `model/mod.rs`: `project()` `:811` (two stems, one prepared, 48 kHz), `opened(&mut AppModel)` `:835`.
- `TransportView { playing, position: FrameCount, length: FrameCount, loop_region: Option<LoopRegion>, sample_rate: SampleRate }`
  (`model/project.rs:106`); `RegionView { id, name, colour: u8, start: FrameCount, end: FrameCount, looping, stems }`
  (`model/editor.rs`).
- `apps/desktop/src/editor.rs`: `Gesture::{Seek(u64), LoopSet { start, end }, Begin, Drag(DragOutcome), End, Cancel, Clicked(u32),
  Loop(u32)}` `:150` (`Debug, Clone, PartialEq`); `EditorState { pub viewport, pub lane, pub follow, pub tab, creating, in_gesture,
  width_px }` `:180` (`Debug, Clone, PartialEq`; no `alt` yet); `EditorState::new()` `:211`, `sync(&mut self, &AppModel, width_px: f32)`
  `:241` (total = max(transport length, last region end, 1)), `commands_for(&mut self, Gesture, &AppModel) -> Vec<Command>` `:324`,
  `note_event(&Event)` `:361`, `drag_commands(DragOutcome)` `:382` (private; first `Create` is `AddRegion`, then `ResizeRegion` once
  `RegionAdded` is noted), `loop_span(start, end) -> Option<LoopRegion>` `:420`, `LaneView`/`lane_views(&AppModel)` `:431`/`:481`,
  `impl TryFrom<TimelineEvent> for Gesture` (`#[cfg(feature = "gui")]`, exhaustive `match`) `:519-537`, `region_labels(&AppModel)`
  `:544`. Test fixture `model_with_region()` `:573` (transport length 480 000 = 10 s at 48 kHz, region 3 = 1 000…2 000).
- `Ui` (`ui/state.rs:31`): `send(&self, Command) -> bool` `:168`, `editor() -> RefMut<EditorState>` `:89`, `with_model(|&AppModel| …)` `:199`,
  `tick()`, `select_stem`, `set_status`. `Signals` (`ui/state.rs:426`, `Copy` signals; `Signals::new()` `:563` lists every field) has
  `viewport, lanes, region_labels, playhead, loop_range, lane_px, follow, rate, selected_region, status, jobs, transport_time, …`.
- `ui/mod.rs`: `ShellEvent::Editor(editor::EditorMsg)` `:179`; heartbeat writes with `set_if_changed(&Signal<T>, T) -> bool`
  (`T: PartialEq + Clone`) `:1293` — the editor block at `:544-585`; `Root::editor_msg(&self, EditorMsg, &Modifiers)` `:869`; the
  `TimelineEvent` handler `:1205` (`Gesture::try_from(timeline.clone())`, then `commands_for`, then `Ui::send` per command, noting
  `RegionAdded` back); `let modifiers = *cx.modifiers()` is taken at `:964`.
- `ui/editor.rs`: `EditorMsg` (`Debug, Clone, Copy, PartialEq`) `:35` with `ZoomIn, ZoomOut, Fit, ToggleFollow, Lane(LaneHeight), Wheel { dx,
  dy, at_px }, Width(f32), SeekAt(f32)`; `LANE_NAME_PX = 120.0`; `build(cx, signals, ui)`: header → `Ruler::new(cx, ruler_viewport,
  signals.rate.get(), ruler_loop)` inside a `Binding` on `signals.rate` (`:137`) → `RegionBar::new` (`:140`) → `ZStack` with the
  `ScrollView` of lanes and `Playhead::new(…).class("editor-playhead")` (`:155`). `shell.css`: `.editor-ruler`/`.editor-regions`
  (`margin-left: 120px; width: 1s`, `:519-526`), `.editor-playhead` (`position-type: absolute; pointer-events: none; left: 120px; right/top/bottom: 0`,
  `:587`). `tests/css_contract.rs`: every class in `shell.css` must be set by a `.class("…")`/`.toggle_class("…")` in `src/ui/**` (non-test code).
- `ui/statusbar.rs:build`: one row — message, dismiss, report link, `spacer`, `Label::new(cx, signals.jobs).class("shell-status-jobs")`,
  `spacer`, `signals.dsp`, `signals.project`. `ui/transport.rs:105 position()`: `Label::new(cx, signals.transport_time).class("transport-time")`.
- `apps/desktop/tests/headless.rs`: `runtime(root)` `:48`, `until(&mut Runtime, impl Fn(&[Event]) -> bool) -> Vec<Event>` `:59`
  (10 s deadline, polls `rt.drain_jobs()`), `tone(path, rate, frames)` `:30`; imports `hound`, `FolderRepository`; the project folder
  is `parent.join("Song.infamous")` (`:138`); the existing walk is `a_project_is_created_imported_played_saved_exported_and_reopened` `:73`.
  `hound` and `tempfile` are dev/normal deps of the desktop crate (`Cargo.toml:53-55`).

### 2.7 Which task consumes what

| Task | Existing names it consumes (all verified above) |
|---|---|
| 7 | `Project`, `ProjectParts`, `ProjectError::UnknownStem`, `remove_stem`, `stem()`, `add_stem`, `set_prepared`, `PreparedStem.key`, `CacheKey`, tests `project()`/`prepared()` (2.1); `convert.rs:369` literal (2.3) |
| 8 | `Command`/`kind()`, `Event`, `AppError`, `SessionHandler::{snapshot, commit_edit}`, `handle_region` template, `dispatch` arm, fakes `FakeEngine`/`EngineCall::Load` (2.2) |
| 9 | `JobSpec/JobKind/JobOutput/JobContext/JobFailure`, `SessionHandler::{runner, start, job_update, finish}`, `InFlight`, epoch bump sites, `repository.cache_dir()`, `FakeJobRunner::{run_next, pending_kinds, cancelled}`, `FakeStemImporter`, `FakeProjectRepository`, `infamous_mir::beats::ALGORITHM_VERSION` (2.2, 2.4) |
| 10 | `FORMAT_VERSION` (= 2), `to_file/from_file/parts_of`, `StateBlob`, `FormatError::Invalid`, `write_project_into`, `ensure_dir`, `resolve_inside`, `read_limited`/`MAX_STATE`, `StorageError::{NotFound, Escapes}`, `FolderRepository::{create, open, save, close}` (2.3) |
| 11 | `FileSourceCache`, `SourceOpener::open`, `SourceReader::{info, read}`, `SourceCache::begin`, `CancelToken`, `PortError`, `Channels::count`, `infamous_mir::beats::{analyse, SampleSource, SliceSource, Stage}` (2.4) |
| 12 | `Viewport::{new, frames_per_px, width_px, px_of, visible, zoom_at, scroll_px}`, `DragOutcome` (2.5) |
| 13 | `Ruler`, `TimelineEvent`, `Harness`, `Waveform` draw pattern, `SyncTick`, tokens and `widgets.css`, `logical` (2.5); desktop `TryFrom` + `Ruler::new` call (2.6) |
| 14 | `Pump` + `Clock` + `apply_all` + test fixtures, `AppModel` (`new/apply/rebuild/reset_project_state`), `TransportView`, `EditorState`/`Gesture`/`commands_for`/`TryFrom`, `bootstrap` chain (2.6) |
| 15 | `EditorMsg` + `Root::editor_msg`, heartbeat block, `Signals`, `Ui::send`, `shell.css` + `css_contract`, status bar and transport views, `Modifiers::alt` (2.5, 2.6) |
| 16 | `headless.rs` fixtures (`runtime`, `until`, `Song.infamous`), `Command::{OpenProject, CloseProject}`, `Runtime::{execute, shutdown}` (2.6) |

## 3. Plan corrections

One line per change; each is in the task file named, in this commit.

- **task-09-analysis-job.md** — `finish` returns `Result<Vec<Event>, AppError>` and the `Failed` arm already emits `JobFailed` +
  `StemUnavailable` (`import.rs:287-328`); the `Cancelled` arm must clear `tempo_job`; the epoch is bumped at two sites
  (`lifecycle.rs:175`, `:213`); the `analyse_tempo` snippet borrows `project` across `&mut self` calls (copy the inputs out first).
  Added a "facts of the real code" paragraph.
- **task-10-storage-tempo.md** — convert tests' project runs at 44 100 Hz, not 48 000 (the "other rate" damage case was the
  project's own rate; fixed the asserts and the `bad` byte strings); the folder helper is `ensure_dir(dir, "analysis")`
  (`repository.rs:227`), not `resolve_inside` + `create_dir_all`; the format assertions to change are `convert.rs:484` and `:828`;
  noted that `from_file` runs `parts_of` twice and that the blob loader reads up to 256 MiB before the 8 MiB check.
- **task-13-grid-views.md** — intro said `bars: Signal<Vec<GridLine>>` (interface says `GridBeat`); `EventContext::is_hoverable` does
  not exist (test rewritten to read the hovered entity); the harness has no right-button helpers (use `set_cursor` + `route`);
  views are driven by `SyncTick` + `needs_redraw` with `vg::PathBuilder` (as `Waveform`), not by a `Binding`; pointer coordinates
  are window-absolute physical px; **files list was incomplete** — Task 13 must also touch `apps/desktop/src/editor.rs` (the exhaustive
  `TryFrom<TimelineEvent>` needs a `RulerContext` arm) and `apps/desktop/src/ui/editor.rs:137` (`Ruler::new` gains a parameter), or
  `rs-check` (`--all-features`) fails to compile the desktop crate at Task 13's commit.
- **task-14-desktop-tempo-model.md** — the pump test fixtures are `pump(root)` / `new_project(&mut Pump, root)` / `ManualClock` (there
  is no `pump_with_project`, `note_for_test`; events go in through the private `apply_all`); `AppModel::new` lists every field;
  the `TryFrom` arm Task 13 left as `Err(())` becomes `Gesture::DownbeatAt`; `EditorState.alt` is set from `modifiers.alt()`
  by the root (Task 15), not by the view.
- **task-15-desktop-tempo-ui.md** — the meter cannot use ui-kit's `Selector` (it needs a plugin `Controller`): two `◀ ▶` buttons and a
  label; Alt is read from `modifiers.alt()` in the `TimelineEvent` handler instead of tracking key events (`EditorMsg::Alt` removed);
  pinned `Root::editor_msg` / heartbeat / `set_if_changed` locations; CSS block gained `.editor-tempo` and `.editor-grid` (positioned
  like `.editor-ruler` / `.editor-playhead`, `css_contract` needs each class set by a view).
- **task-16-walk-docs-review.md** — `rs-check` runs the walk in the debug profile and `until` stops after 10 s: time it, shorten the
  clip or lengthen the deadline; recorded the real project-folder name `Song.infamous`.
- Not changed (read and verified, no contradiction found): task-07, task-08, task-11, task-12 (their names and signatures agree with
  the code; Task 12's numeric examples were recomputed against `Viewport::new`/`visible` and hold).
- **Not a task-file change, for the controller:** `task-00-repo-and-inventory.md` Steps 1–4 were executed under the controller's
  rulings (sub-project 5 merged; no consent to commit the excerpt; integration branch pre-existing; golden command reused), as
  recorded in sections 1 and the header above. Task 11's test cache keys (`"a"`, `"long"`) become file names (`<key>.f32`); fine for
  tests, but production keys are the ones `cache_key` builds.
