# Task 6 — `application`: `CancelGesture`

> Task 6 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 5 (its tests use Task 5's helpers in `session/regions.rs`) · **Can run in parallel with:** none (application chain) · **Shared files:** **A** (`command.rs`), `history.rs`, `session/history.rs`

Esc during a region drag puts the region back where it was and leaves no undo step (spec section 3).
The command is generic: it restores the project from the start of the open gesture, whatever the
gesture changed (a region, a fader), through `apply_project` so the engine follows when the
gesture touched the mix.

> **Review note (round 5)** — **A job result that lands mid-gesture is destroyed by Esc without a
> trace — decision needed; behaviour left as the spec makes it.** The interleaving: the user opens
> a gesture (`BeginGesture`) → an import/prepare job finishes while the drag is open and is applied
> (`add_imported` / `StemPrepared`) → the user presses Esc. Inside a gesture `snapshot()` is `None`
> (`session/mod.rs`), so `add_imported` (`crates/application/src/session/import.rs:347-359`)
> records **no step**, and `StemPrepared` never records by design
> (`crates/application/src/session/import.rs:292-313`); `CancelGesture` then restores the
> gesture-start snapshot, so the imported stem — or the stem's prepared flag — is **silently
> destroyed with no undo and no redo entry** (unrecoverable in session). For the import the audio
> file has already been copied into the project folder and is left **orphaned**: `stale_audio` only
> sweeps `removed_audio` (`crates/application/src/session/import.rs:405`), which a cancelled import
> never entered. Options to decide between: **(a)** defer applying job results while
> `history.in_gesture()` (hold the finished result until the gesture closes), vs **(b)** accept the
> spec-literal behaviour and document it — prepare then simply re-runs on reopen (the reverted stem
> has `prepared == None` and its file is still in the folder), while the import case remains the
> lossy one. No behaviour change until a human decides. (Same note in
> [`task-18-editor-model.md`](task-18-editor-model.md).)
>
> **Review note (round 8):** The same destruction covers one more victim type: an import job
> landing mid-gesture that **fills in a legacy region's stem set** (`legacy_region_stems`,
> [`task-10-legacy-regions-session.md`](task-10-legacy-regions-session.md)) — Esc folds the fill-in
> back out of the restored snapshot with no trace, and the copied file is orphaned the same way as
> the imported stem. `EndGesture` is safe-ish: the fill-in folds into the drag's single step, so
> undo/redo replay it.
>
> **Review note (round 5):** Cancelling a **region-only** drag still goes through the generic
> `apply_project` → `engine.load`, so with a dead device Esc mid-region-drag returns `Port{…}` and
> the region stays dragged. Deliberate: the generic `apply_project` is sanctioned above; the
> alternative would be skipping the engine round-trip when `start.graph() == current.graph()`.

**Files:**
- Modify: `crates/application/src/history.rs` (`cancel_gesture`)
- Modify: `crates/application/src/session/history.rs` (`cancel_gesture`)
- Modify: `crates/application/src/command.rs` (`CancelGesture`, `kind()` arm)
- Modify: `crates/application/src/session/mod.rs` (dispatch arm)

**Interfaces:**
- Consumes: `History`, `SessionHandler::apply_project`, `project_changed`, `history_event`.
- Produces:
  - `Command::CancelGesture` — `kind() == "CancelGesture"`, target `Session`
  - `History::cancel_gesture(&mut self) -> Option<Project>` — takes the gesture's start snapshot
  - Events of a cancel that changed something: the `project_changed()` events (`ProjectChanged`)
    followed by `HistoryChanged`; of a cancel with no open gesture: only `HistoryChanged`.

- [ ] **Step 1: Write the failing tests**

In `crates/application/src/history.rs` tests:

```rust
    #[test]
    fn cancelling_a_gesture_hands_back_its_start_and_records_nothing() {
        let mut h = History::new();
        let start = project_named("start");
        h.begin_gesture(&start);
        assert_eq!(h.cancel_gesture(), Some(start));
        assert!(!h.in_gesture());
        assert!(!h.can_undo());
        assert_eq!(h.cancel_gesture(), None, "nothing is open any more");
    }
```

(Use the module's existing helper for a project; if it has none, build one with
`Project::new(ProjectName::new("start").unwrap(), SampleRate(48_000))` and name it `project_named`.)

In `crates/application/src/session/regions.rs` tests (Task 5's helpers):

```rust
    #[test]
    fn a_cancelled_gesture_restores_the_project_and_records_nothing() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        run(&mut h, Command::BeginGesture).unwrap();
        run(&mut h, Command::MoveRegion { region: id, start: FrameCount(300) }).unwrap();
        let events = run(&mut h, Command::CancelGesture).unwrap();
        assert_eq!(h.project().unwrap().region(id).unwrap().span.start(), FrameCount(0));
        assert!(events.iter().any(|e| matches!(e, Event::ProjectChanged(_))));
        run(&mut h, Command::Undo).unwrap();
        assert!(h.project().unwrap().regions().is_empty(), "the next undo removes the add, not the drag");
    }

    #[test]
    fn cancel_without_a_gesture_changes_nothing() {
        let (mut h, _) = session();
        add(&mut h, 0, 100);
        let before = h.project().unwrap().clone();
        let events = run(&mut h, Command::CancelGesture).unwrap();
        assert_eq!(h.project().unwrap(), &before);
        assert!(matches!(events.as_slice(), [Event::HistoryChanged { .. }]));
    }

    #[test]
    fn a_cancelled_fader_drag_puts_the_engine_back() {
        let (mut h, engine) = session();
        run(&mut h, Command::BeginGesture).unwrap();
        run(&mut h, Command::SetGain { stem: StemId(1), fader: infamous_units::Db(-12.0) }).unwrap();
        run(&mut h, Command::CancelGesture).unwrap();
        let last_load = engine
            .calls()
            .into_iter()
            .rev()
            .find_map(|c| match c {
                EngineCall::Load(spec) => Some(spec),
                _ => None,
            })
            .unwrap();
        assert_eq!(last_load.stems[0].mix.fader, infamous_units::Db(0.0));
    }
```

(If `EngineCall::Load` carries the spec under another shape, match it the way
`undo_resyncs_the_engine_with_the_project` in `session/mod.rs` does.)

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-application --features fakes cancel`
Expected: FAIL to compile — `cancel_gesture` and `Command::CancelGesture` not found.

- [ ] **Step 3: Implement**

`history.rs`:

```rust
    /// Drops the open gesture and hands back the project from its start; nothing is recorded.
    pub(crate) fn cancel_gesture(&mut self) -> Option<Project> {
        self.gesture.take()
    }
```

`session/history.rs`:

```rust
    /// Puts the project back as it was when the gesture began; no step is recorded.
    pub(super) fn cancel_gesture(&mut self) -> Result<Vec<Event>, AppError> {
        let Some(start) = self.history.cancel_gesture() else {
            return Ok(vec![self.history_event()]);
        };
        if self.project.as_ref() == Some(&start) {
            return Ok(vec![self.history_event()]);
        }
        if let Err(error) = self.apply_project(start.clone()) {
            // The engine refused: keep the gesture open, so EndGesture still records it.
            self.history.begin_gesture(&start);
            return Err(error);
        }
        // `project_changed` (session/effects.rs) is an `Option<Event>`: `ProjectChanged`.
        let mut events: Vec<Event> = self.project_changed().into_iter().collect();
        events.push(self.history_event());
        Ok(events)
    }
```

Dispatch: `Command::CancelGesture => self.cancel_gesture(),` next to `EndGesture`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-application --features fakes`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application
git commit -m "feat(application): a gesture can be cancelled — the project goes back and no undo step is left"
```
