# Task 8 — `application`: tempo settings commands

> Task 8 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 7 · **Can run in parallel with:** 3, 10 · **Shared files:** **A** (`command.rs`, `event.rs`, `error.rs`, `session/mod.rs`)

The four corrections of spec section 3, each one undoable step (T5). Like the region commands of
sub-project 5 they change only project data, so the engine is not reloaded: edit a clone, install
it, record the step.

**Files:**
- Create: `crates/application/src/session/tempo.rs`
- Modify: `crates/application/src/command.rs`, `event.rs`, `error.rs`, `session/mod.rs`

**Interfaces:**
- Consumes: Task 7 (`Project::{tempo, set_tempo}`), Task 6 (`TempoFactor`, `BeatsPerBar`, `TempoError`).
- Produces:
  - `Command::SetTempoFactor(i8)`, `Command::SetDownbeat(Option<FrameCount>)`, `Command::SetBeatsPerBar(u8)`,
    `Command::SetTempoExcluded { stem: StemId, excluded: bool }` — `kind()` = the variant name
  - `Event::TempoSettingsChanged(TempoSettings)` after each of them
  - `AppError::InvalidTempo(#[from] TempoError)`
  - `SessionHandler::handle_tempo(&mut self, &Command)` (private to the session; Task 9 adds `AnalyseTempo` here)

- [ ] **Step 1: Write the failing tests**

`crates/application/src/session/tempo.rs`:

```rust
//! Tempo: the user's corrections and the analysis job (spec section 3).

#[cfg(test)]
mod tests {
    use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TempoError, TimeMap};
    use infamous_units::{FrameCount, SampleRate};

    use crate::command::{Command, CommandId};
    use crate::error::AppError;
    use crate::event::Event;
    use crate::fakes::{EngineCall, FakeEngine};
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;

    fn stem(id: u32) -> StemSpec {
        StemSpec {
            id: StemId(id),
            name: format!("stem{id}"),
            source: CacheKey(format!("k{id}")),
            channels: Channels::Mono,
            frames: FrameCount(48_000),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        }
    }

    pub(super) fn session() -> (SessionHandler<FakeEngine>, FakeEngine) {
        let engine = FakeEngine::new();
        let mut h = SessionHandler::new(engine.clone());
        let mut spec = GraphSpec::new(SampleRate(48_000));
        spec.stems = vec![stem(1), stem(2)];
        run(&mut h, Command::LoadGraph(spec)).unwrap();
        (h, engine)
    }

    pub(super) fn run(h: &mut SessionHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    #[test]
    fn the_factor_is_undoable() {
        let (mut h, _) = session();
        let events = run(&mut h, Command::SetTempoFactor(1)).unwrap();
        assert!(matches!(&events[0], Event::TempoSettingsChanged(s) if s.factor.value() == 1));
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(h.project().unwrap().tempo().factor.value(), 0);
        run(&mut h, Command::Redo).unwrap();
        assert_eq!(h.project().unwrap().tempo().factor.value(), 1);
    }

    #[test]
    fn every_setting_is_one_undo_step_and_none_reloads_the_engine() {
        let (mut h, engine) = session();
        let loads = || engine.calls().iter().filter(|c| matches!(c, EngineCall::Load(_))).count();
        let before = loads();
        for command in [
            Command::SetDownbeat(Some(FrameCount(12_000))),
            Command::SetBeatsPerBar(3),
            Command::SetTempoExcluded { stem: StemId(2), excluded: true },
        ] {
            let was = h.project().unwrap().tempo().clone();
            run(&mut h, command.clone()).unwrap();
            assert_ne!(h.project().unwrap().tempo(), &was, "{}", command.kind());
            run(&mut h, Command::Undo).unwrap();
            assert_eq!(h.project().unwrap().tempo(), &was, "undo of {}", command.kind());
            run(&mut h, Command::Redo).unwrap();
        }
        assert_eq!(loads(), before);
    }

    #[test]
    fn values_out_of_range_change_nothing() {
        let (mut h, _) = session();
        let before = h.project().unwrap().clone();
        assert_eq!(run(&mut h, Command::SetTempoFactor(3)), Err(AppError::InvalidTempo(TempoError::FactorOutOfRange(3))));
        assert_eq!(run(&mut h, Command::SetBeatsPerBar(9)), Err(AppError::InvalidTempo(TempoError::MeterOutOfRange(9))));
        assert_eq!(
            run(&mut h, Command::SetTempoExcluded { stem: StemId(42), excluded: true }),
            Err(AppError::UnknownStem(StemId(42)))
        );
        assert_eq!(h.project().unwrap(), &before);
    }

    #[test]
    fn including_a_stem_that_was_never_excluded_is_harmless() {
        let (mut h, _) = session();
        run(&mut h, Command::SetTempoExcluded { stem: StemId(1), excluded: false }).unwrap();
        assert!(h.project().unwrap().tempo().excluded.is_empty());
    }

    #[test]
    fn tempo_commands_need_a_project() {
        let mut h = SessionHandler::new(FakeEngine::new());
        assert_eq!(run(&mut h, Command::SetBeatsPerBar(3)), Err(AppError::NoProject));
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-application --features fakes session::tempo`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

Variants, `kind()` arms, the event, the error (`#[error("{0}")] InvalidTempo(#[from] TempoError)`),
`mod tempo;` and the dispatch arm in `session/mod.rs`:

```rust
            Command::SetTempoFactor(_)
            | Command::SetDownbeat(_)
            | Command::SetBeatsPerBar(_)
            | Command::SetTempoExcluded { .. } => self.handle_tempo(command),
```

`session/tempo.rs` above the tests:

```rust
use infamous_domain::{BeatsPerBar, TempoFactor};

use super::SessionHandler;
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    /// Runs one tempo command.
    pub(super) fn handle_tempo(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let mut settings = next.tempo().clone();
        match command {
            Command::SetTempoFactor(f) => settings.factor = TempoFactor::new(*f)?,
            Command::SetDownbeat(at) => settings.downbeat = *at,
            Command::SetBeatsPerBar(n) => settings.beats_per_bar = BeatsPerBar::new(*n)?,
            Command::SetTempoExcluded { stem, excluded } => {
                if *excluded {
                    settings.excluded.insert(*stem);
                } else {
                    settings.excluded.remove(stem);
                }
            }
            other => {
                return Err(AppError::Port {
                    port: "SessionHandler",
                    message: format!("not a tempo command: {}", other.kind()),
                });
            }
        }
        next.set_tempo(settings.clone())?;
        // Tempo is project data only: the engine never sees it.
        self.project = Some(next);
        Ok(self.commit_edit(before, vec![Event::TempoSettingsChanged(settings)]))
    }
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-application --features fakes`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application
git commit -m "feat(application): tempo corrections — factor, downbeat, meter and stem exclusions — with undo"
```
