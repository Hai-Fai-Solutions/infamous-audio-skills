# Task 7 — `domain`: the project holds tempo settings and grid

> Task 7 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 6 · **Can run in parallel with:** 2, 13 · **Shared files:** `crates/domain/src/project.rs`, `crates/adapters/storage/src/convert.rs` (one struct literal)

`Project` gets `tempo: TempoSettings` (saved, undoable through snapshots) and
`beat_grid: Option<BeatGrid>` (stored in `analysis/tempo.json` by Task 10; a snapshot carries it, so
an undo of a factor change also brings back the grid that belonged to it, whose key then matches
again and needs no re-analysis). It also says which stems an analysis would hear.

**Files:**
- Modify: `crates/domain/src/project.rs`
- Modify: `crates/adapters/storage/src/convert.rs` (the `ProjectParts { … }` literal gets
  `tempo: TempoSettings::default(), beat_grid: None`; Task 10 fills them from the files)

**Interfaces:**
- Consumes: Task 6.
- Produces:
  - `ProjectParts { …, pub tempo: TempoSettings, pub beat_grid: Option<BeatGrid> }`
  - `Project::tempo(&self) -> &TempoSettings`
  - `Project::set_tempo(&mut self, settings: TempoSettings) -> Result<(), ProjectError>` — refuses an excluded stem the project does not hold (`UnknownStem`)
  - `Project::beat_grid(&self) -> Option<&BeatGrid>`, `Project::set_beat_grid(&mut self, grid: Option<BeatGrid>)`
  - `pub struct TempoInputs { pub ready: Vec<CacheKey>, pub waiting: Vec<StemId> }` and
    `Project::tempo_inputs(&self) -> TempoInputs` — the included stems with audio (their cache keys)
    and the included stems still without audio
  - `Project::analysis_key(&self, algorithm: u32) -> Option<AnalysisKey>` — `None` when `ready` is empty
  - `remove_stem` also removes the stem from `tempo.excluded`

- [ ] **Step 1: Write the failing tests**

In the `tests` module of `project.rs` (it has `project()`, `prepared(key)`):

```rust
    use crate::{AnalysisKey, BeatGrid, TempoFactor, TempoSettings};

    fn two_stems() -> (Project, StemId, StemId) {
        let mut p = project();
        let a = p.add_stem("drums".into(), StemSource::default()).unwrap();
        let b = p.add_stem("bass".into(), StemSource::default()).unwrap();
        p.set_prepared(a, prepared("ka")).unwrap();
        (p, a, b)
    }

    #[test]
    fn the_inputs_are_the_included_stems_split_by_readiness() {
        let (p, a, b) = two_stems();
        let inputs = p.tempo_inputs();
        assert_eq!(inputs.ready, vec![CacheKey("ka".into())]);
        assert_eq!(inputs.waiting, vec![b]);
        let _ = a;
    }

    #[test]
    fn an_excluded_stem_is_not_an_input() {
        let (mut p, _, b) = two_stems();
        let mut s = p.tempo().clone();
        s.excluded.insert(b);
        p.set_tempo(s).unwrap();
        assert!(p.tempo_inputs().waiting.is_empty());
    }

    #[test]
    fn the_key_follows_the_ready_inputs_and_the_factor() {
        let (mut p, _, _) = two_stems();
        assert_eq!(p.analysis_key(1).unwrap().as_str(), "mir-beats-1|f0|ka");
        let mut s = p.tempo().clone();
        s.factor = TempoFactor::new(1).unwrap();
        p.set_tempo(s).unwrap();
        assert_eq!(p.analysis_key(1).unwrap().as_str(), "mir-beats-1|f1|ka");
        assert_eq!(project().analysis_key(1), None, "no stem with audio, no key");
    }

    #[test]
    fn an_unknown_excluded_stem_is_refused() {
        let (mut p, _, _) = two_stems();
        let mut s = TempoSettings::default();
        s.excluded.insert(StemId(99));
        assert_eq!(p.set_tempo(s), Err(ProjectError::UnknownStem(StemId(99))));
    }

    #[test]
    fn removing_a_stem_takes_it_out_of_the_exclusions() {
        let (mut p, _, b) = two_stems();
        let mut s = p.tempo().clone();
        s.excluded.insert(b);
        p.set_tempo(s).unwrap();
        p.remove_stem(b).unwrap();
        assert!(p.tempo().excluded.is_empty());
    }

    #[test]
    fn tempo_and_grid_survive_parts_and_restore() {
        let (mut p, _, _) = two_stems();
        let grid = BeatGrid::new(AnalysisKey::parse("k"), vec![FrameCount(0), FrameCount(10)], 120.0).unwrap();
        p.set_beat_grid(Some(grid.clone()));
        let restored = Project::restore(p.parts()).unwrap();
        assert_eq!(restored.beat_grid(), Some(&grid));
        assert_eq!(restored.tempo(), p.tempo());
    }

    #[test]
    fn restore_refuses_an_excluded_stem_that_does_not_exist() {
        let (p, _, _) = two_stems();
        let mut parts = p.parts();
        parts.tempo.excluded.insert(StemId(77));
        assert_eq!(Project::restore(parts), Err(ProjectError::UnknownStem(StemId(77))));
    }
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-domain project::`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

- Fields on `Project` and `ProjectParts`; `new` / `from_graph` use `TempoSettings::default()` and
  `None`; `parts` copies them; `restore` checks the exclusions like `set_tempo` does.
- Methods:

```rust
    /// What the user decided about the tempo.
    pub fn tempo(&self) -> &TempoSettings {
        &self.tempo
    }

    /// Replaces the tempo settings; every excluded stem must be in the project.
    pub fn set_tempo(&mut self, settings: TempoSettings) -> Result<(), ProjectError> {
        if let Some(unknown) = settings.excluded.iter().find(|s| self.stem(**s).is_none()) {
            return Err(ProjectError::UnknownStem(*unknown));
        }
        self.tempo = settings;
        Ok(())
    }

    /// The beat grid of the last analysis.
    pub fn beat_grid(&self) -> Option<&BeatGrid> {
        self.beat_grid.as_ref()
    }

    /// Installs (or clears) the beat grid.
    pub fn set_beat_grid(&mut self, grid: Option<BeatGrid>) {
        self.beat_grid = grid;
    }

    /// The stems the tracker would hear: with audio (by cache key) and still without.
    pub fn tempo_inputs(&self) -> TempoInputs {
        let mut inputs = TempoInputs { ready: Vec::new(), waiting: Vec::new() };
        for stem in self.stems.iter().filter(|s| !self.tempo.excluded.contains(&s.id)) {
            match &stem.prepared {
                Some(p) => inputs.ready.push(p.key.clone()),
                None => inputs.waiting.push(stem.id),
            }
        }
        inputs
    }

    /// The key an analysis of the ready inputs would have; `None` without inputs.
    pub fn analysis_key(&self, algorithm: u32) -> Option<AnalysisKey> {
        let inputs = self.tempo_inputs();
        (!inputs.ready.is_empty()).then(|| AnalysisKey::new(algorithm, self.tempo.factor, &inputs.ready))
    }
```

- `TempoInputs` documented and exported from `lib.rs`.
- In `remove_stem`: `self.tempo.excluded.remove(&id);`.
- `convert.rs:` the literal, as listed.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-domain && cargo test -p infamous-adapter-storage`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/domain crates/adapters/storage/src/convert.rs
git commit -m "feat(domain): the project holds its tempo settings and beat grid and knows the analysis inputs"
```
