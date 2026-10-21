# Task 2 — `domain`: the project holds regions

> Task 2 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 1 · **Can run in parallel with:** 4, 15, 17 · **Shared files:** `crates/domain/src/{lib,project}.rs`, `crates/adapters/storage/src/convert.rs` (one struct literal)

`Project` owns its regions and enforces every rule of spec section 2: at most 256, sorted by start
then id, inside the project length on create/move/resize, a counter that only grows, a stem that
leaves the project leaves every region's set. Stem names get the same rule as region names.

**Files:**
- Modify: `crates/domain/src/project.rs` (struct, `new`, `from_graph`, `restore`, `parts`,
  `keep_ids_above`, `remove_stem`, `rename_stem`, new region methods, tests)
- Modify: `crates/domain/src/lib.rs` (no new exports beyond Task 1 unless the compiler asks)
- Modify: `crates/adapters/storage/src/convert.rs:326` — the `ProjectParts { … }` literal gets
  `regions: Vec::new(), next_region_id: 1` (Task 11 fills them from the file)

**Interfaces:**
- Consumes: Task 1's `Region`, `RegionId`, `RegionName`, `RegionColour`, `RegionSpan`, `display_name`,
  `MAX_REGIONS`, `NameError`.
- Produces:
  - `ProjectParts` gains `pub regions: Vec<Region>` and `pub next_region_id: u32`
  - `IdCounter::Region`
  - `ProjectError` gains `UnknownRegion(RegionId)`, `TooManyRegions`, `RegionPastEnd { end: FrameCount, length: FrameCount }`, `RegionsOutOfOrder`, `Name(NameError)`
  - `Project::length(&self) -> FrameCount` — the longest **prepared** stem; `FrameCount(0)` when none
  - `Project::regions(&self) -> &[Region]`, `Project::region(&self, RegionId) -> Option<&Region>`
  - `Project::add_region(&mut self, span: RegionSpan) -> Result<RegionId, ProjectError>`
  - `Project::rename_region(&mut self, RegionId, &str) -> Result<(), ProjectError>`
  - `Project::set_region_colour(&mut self, RegionId, RegionColour) -> Result<(), ProjectError>`
  - `Project::set_region_looping(&mut self, RegionId, bool) -> Result<(), ProjectError>`
  - `Project::set_region_stems(&mut self, RegionId, BTreeSet<StemId>) -> Result<(), ProjectError>`
  - `Project::move_region(&mut self, RegionId, FrameCount) -> Result<(), ProjectError>`
  - `Project::resize_region(&mut self, RegionId, RegionSpan) -> Result<(), ProjectError>`
  - `Project::remove_region(&mut self, RegionId) -> Result<Region, ProjectError>`
  - `Project::rename_stem(&mut self, StemId, String)` now checks `display_name` and stores the cleaned name

**Rules decided here** (spec section 2):
- The length check applies only when `length() > 0`: with no prepared stem any span is accepted
  (an old project's regions import before its audio is ready).
- Existing regions are never clipped: removing a stem may leave a region past the end; that is valid
  (the export renders silence, the editor hatches it).
- Every edit keeps `regions` sorted by `(span.start(), id)`.
- `set_region_stems` refuses a stem the project does not hold (`UnknownStem`).

- [ ] **Step 1: Write the failing tests**

Add to the `tests` module of `project.rs` (it already has `project()` = an empty "Song" at 48 kHz and
`prepared(key)` with 1 000 stereo frames):

```rust
    use crate::{RegionColour, RegionId, RegionSpan};
    use std::collections::BTreeSet;

    fn span(start: u64, end: u64) -> RegionSpan {
        RegionSpan::new(FrameCount(start), FrameCount(end)).unwrap()
    }

    /// A project with one prepared stem of 1 000 frames.
    fn with_audio() -> (Project, StemId) {
        let mut p = project();
        let id = p.add_stem("drums".into(), StemSource::default()).unwrap();
        p.set_prepared(id, prepared("k1")).unwrap();
        (p, id)
    }

    #[test]
    fn the_length_is_the_longest_prepared_stem() {
        let mut p = project();
        assert_eq!(p.length(), FrameCount(0));
        let a = p.add_stem("a".into(), StemSource::default()).unwrap();
        p.add_stem("b".into(), StemSource::default()).unwrap();
        p.set_prepared(a, prepared("ka")).unwrap();
        assert_eq!(p.length(), FrameCount(1_000), "the unprepared stem does not count");
    }

    #[test]
    fn a_new_region_gets_a_fresh_id_a_numbered_name_and_its_colour() {
        let (mut p, _) = with_audio();
        let first = p.add_region(span(0, 100)).unwrap();
        let second = p.add_region(span(50, 150)).unwrap();
        assert_eq!((first, second), (RegionId(1), RegionId(2)));
        let r = p.region(second).unwrap();
        assert_eq!(r.name.as_str(), "Region 2");
        assert_eq!(r.colour, RegionColour::for_id(second));
        assert!(!r.looping && r.stems.is_empty());
    }

    #[test]
    fn regions_may_overlap_and_stay_sorted_by_start() {
        let (mut p, _) = with_audio();
        let late = p.add_region(span(500, 600)).unwrap();
        let early = p.add_region(span(100, 900)).unwrap();
        let ids: Vec<RegionId> = p.regions().iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![early, late]);
    }

    #[test]
    fn a_region_past_the_end_is_refused_and_changes_nothing() {
        let (mut p, _) = with_audio();
        let before = p.clone();
        assert_eq!(
            p.add_region(span(900, 1_001)),
            Err(ProjectError::RegionPastEnd {
                end: FrameCount(1_001),
                length: FrameCount(1_000)
            })
        );
        assert_eq!(p, before);
    }

    #[test]
    fn without_prepared_audio_any_span_is_accepted() {
        let mut p = project();
        assert!(p.add_region(span(0, 10_000_000)).is_ok());
    }

    #[test]
    fn a_move_past_the_end_is_refused_and_changes_nothing() {
        let (mut p, _) = with_audio();
        let id = p.add_region(span(0, 100)).unwrap();
        let before = p.clone();
        assert!(matches!(
            p.move_region(id, FrameCount(950)),
            Err(ProjectError::RegionPastEnd { .. })
        ));
        assert_eq!(p, before);
        p.move_region(id, FrameCount(900)).unwrap();
        assert_eq!(p.region(id).unwrap().span, span(900, 1_000));
    }

    #[test]
    fn resize_rename_colour_looping_and_stems_change_one_region() {
        let (mut p, stem) = with_audio();
        let id = p.add_region(span(0, 100)).unwrap();
        p.resize_region(id, span(10, 200)).unwrap();
        p.rename_region(id, "  Chorus ").unwrap();
        p.set_region_colour(id, RegionColour::new(5).unwrap()).unwrap();
        p.set_region_looping(id, true).unwrap();
        p.set_region_stems(id, BTreeSet::from([stem])).unwrap();
        let r = p.region(id).unwrap();
        assert_eq!(r.span, span(10, 200));
        assert_eq!(r.name.as_str(), "Chorus");
        assert_eq!(r.colour.index(), 5);
        assert!(r.looping);
        assert_eq!(r.stems, BTreeSet::from([stem]));
    }

    #[test]
    fn an_empty_name_and_an_unknown_stem_are_refused() {
        let (mut p, _) = with_audio();
        let id = p.add_region(span(0, 100)).unwrap();
        assert_eq!(
            p.rename_region(id, "  "),
            Err(ProjectError::Name(crate::NameError::Empty))
        );
        assert_eq!(
            p.set_region_stems(id, BTreeSet::from([StemId(99)])),
            Err(ProjectError::UnknownStem(StemId(99)))
        );
    }

    #[test]
    fn an_unknown_region_is_an_error() {
        let (mut p, _) = with_audio();
        assert_eq!(
            p.remove_region(RegionId(3)),
            Err(ProjectError::UnknownRegion(RegionId(3)))
        );
    }

    #[test]
    fn at_most_256_regions() {
        let mut p = project();
        for _ in 0..crate::MAX_REGIONS {
            p.add_region(span(0, 10)).unwrap();
        }
        assert_eq!(p.add_region(span(0, 10)), Err(ProjectError::TooManyRegions));
    }

    #[test]
    fn removing_a_stem_takes_it_out_of_every_region() {
        let (mut p, stem) = with_audio();
        let id = p.add_region(span(0, 100)).unwrap();
        p.set_region_stems(id, BTreeSet::from([stem])).unwrap();
        p.remove_stem(stem).unwrap();
        assert!(p.region(id).unwrap().stems.is_empty());
    }

    #[test]
    fn a_region_id_is_not_handed_out_twice_after_an_undo() {
        let (mut p, _) = with_audio();
        let older = p.clone();
        p.add_region(span(0, 10)).unwrap();
        let mut restored = older;
        restored.keep_ids_above(&p);
        assert_eq!(restored.add_region(span(0, 10)).unwrap(), RegionId(2));
    }

    #[test]
    fn regions_survive_parts_and_restore() {
        let (mut p, _) = with_audio();
        p.add_region(span(0, 10)).unwrap();
        assert_eq!(Project::restore(p.parts()).unwrap(), p);
    }

    #[test]
    fn restore_refuses_damaged_regions() {
        let (mut p, _) = with_audio();
        p.add_region(span(0, 10)).unwrap();
        p.add_region(span(20, 30)).unwrap();

        let mut low = p.parts();
        low.next_region_id = 2;
        assert_eq!(
            Project::restore(low),
            Err(ProjectError::CountersTooLow {
                counter: IdCounter::Region
            })
        );

        let mut swapped = p.parts();
        swapped.regions.swap(0, 1);
        assert_eq!(Project::restore(swapped), Err(ProjectError::RegionsOutOfOrder));

        let mut twice = p.parts();
        let copy = twice.regions[0].clone();
        twice.regions.insert(1, copy);
        assert_eq!(Project::restore(twice), Err(ProjectError::RegionsOutOfOrder));
    }

    #[test]
    fn a_stem_name_follows_the_display_name_rule() {
        let (mut p, stem) = with_audio();
        p.rename_stem(stem, " Bass\t2 ".into()).unwrap();
        assert_eq!(p.stem(stem).unwrap().name, "Bass 2");
        assert_eq!(
            p.rename_stem(stem, "".into()),
            Err(ProjectError::Name(crate::NameError::Empty))
        );
    }
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-domain project::`
Expected: FAIL to compile — `length`, `add_region`, `ProjectError::RegionPastEnd`, … not found.

- [ ] **Step 3: Implement**

1. `ProjectParts`: add the two fields (documented: "The regions, sorted by start then id" and "Next
   region id to hand out; above every region id in use").
2. `IdCounter::Region`, displayed as `"region id"`.
3. `ProjectError` variants:

```rust
    /// No region has this id.
    #[error("unknown region {0:?}")]
    UnknownRegion(RegionId),
    /// The project already holds [`MAX_REGIONS`] regions.
    #[error("a project holds at most {MAX_REGIONS} regions")]
    TooManyRegions,
    /// A region would end after the project's audio.
    #[error("the region ends at frame {}, after the end of the audio at frame {}", end.0, length.0)]
    RegionPastEnd {
        /// Where the region would end.
        end: FrameCount,
        /// The length of the project.
        length: FrameCount,
    },
    /// The regions are not sorted by start then id, or an id appears twice (a damaged file).
    #[error("the regions are not in order or an id appears twice")]
    RegionsOutOfOrder,
    /// A name breaks the display name rule.
    #[error("{0}")]
    Name(#[from] NameError),
```

4. `Project` gets `regions: Vec<Region>` and `next_region_id: u32`; `new` and `from_graph` start them
   at `Vec::new()` and `1`; `parts` copies them; `keep_ids_above` adds
   `self.next_region_id = self.next_region_id.max(other.next_region_id);`.
5. `restore` checks, after the existing checks:

```rust
        let ordered = project.regions.windows(2).all(|pair| {
            (pair[0].span.start(), pair[0].id) < (pair[1].span.start(), pair[1].id)
        });
        let mut ids: Vec<u32> = project.regions.iter().map(|r| r.id.0).collect();
        ids.sort_unstable();
        ids.dedup();
        if !ordered || ids.len() != project.regions.len() {
            return Err(ProjectError::RegionsOutOfOrder);
        }
        if project.regions.len() > MAX_REGIONS {
            return Err(ProjectError::TooManyRegions);
        }
        let max_region = ids.last().copied().unwrap_or(0);
        if project.next_region_id <= max_region {
            return Err(ProjectError::CountersTooLow { counter: IdCounter::Region });
        }
        if project.next_region_id == MAX_COUNTER {
            return Err(ProjectError::IdsExhausted { counter: IdCounter::Region });
        }
```

   (A region past the end is **not** refused on restore: it may be valid, see "Rules".)
6. The region methods, in a new `impl Project` block below the stem methods:

```rust
impl Project {
    /// The length of the project: the longest prepared stem; 0 when no stem has audio yet.
    pub fn length(&self) -> FrameCount {
        self.stems
            .iter()
            .filter_map(|s| s.prepared.as_ref().map(|p| p.frames))
            .max()
            .unwrap_or_default()
    }

    /// The regions, sorted by start then id.
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// The region with `id`.
    pub fn region(&self, id: RegionId) -> Option<&Region> {
        self.regions.iter().find(|r| r.id == id)
    }

    /// Adds a region over `span` and returns its fresh id.
    pub fn add_region(&mut self, span: RegionSpan) -> Result<RegionId, ProjectError> {
        if self.regions.len() >= MAX_REGIONS {
            return Err(ProjectError::TooManyRegions);
        }
        self.check_inside(span)?;
        let id = RegionId(self.next_region_id);
        advance(&mut self.next_region_id, IdCounter::Region)?;
        self.regions.push(Region {
            id,
            name: RegionName::numbered(id),
            colour: RegionColour::for_id(id),
            span,
            looping: false,
            stems: BTreeSet::new(),
        });
        self.sort_regions();
        Ok(id)
    }

    /// Gives a region another name.
    pub fn rename_region(&mut self, id: RegionId, name: &str) -> Result<(), ProjectError> {
        let name = RegionName::new(name)?;
        self.region_mut(id)?.name = name;
        Ok(())
    }

    /// Gives a region another colour.
    pub fn set_region_colour(&mut self, id: RegionId, colour: RegionColour) -> Result<(), ProjectError> {
        self.region_mut(id)?.colour = colour;
        Ok(())
    }

    /// Sets whether a region's export offers repetitions.
    pub fn set_region_looping(&mut self, id: RegionId, looping: bool) -> Result<(), ProjectError> {
        self.region_mut(id)?.looping = looping;
        Ok(())
    }

    /// Sets the stems a region's export renders; every stem must be in the project.
    pub fn set_region_stems(&mut self, id: RegionId, stems: BTreeSet<StemId>) -> Result<(), ProjectError> {
        if let Some(unknown) = stems.iter().find(|s| self.stem(**s).is_none()) {
            return Err(ProjectError::UnknownStem(*unknown));
        }
        self.region_mut(id)?.stems = stems;
        Ok(())
    }

    /// Moves a region to `start`, keeping its length.
    pub fn move_region(&mut self, id: RegionId, start: FrameCount) -> Result<(), ProjectError> {
        let span = self.region(id).ok_or(ProjectError::UnknownRegion(id))?.span.moved_to(start);
        self.check_inside(span)?;
        self.region_mut(id)?.span = span;
        self.sort_regions();
        Ok(())
    }

    /// Gives a region a new span.
    pub fn resize_region(&mut self, id: RegionId, span: RegionSpan) -> Result<(), ProjectError> {
        self.region(id).ok_or(ProjectError::UnknownRegion(id))?;
        self.check_inside(span)?;
        self.region_mut(id)?.span = span;
        self.sort_regions();
        Ok(())
    }

    /// Removes a region and returns it.
    pub fn remove_region(&mut self, id: RegionId) -> Result<Region, ProjectError> {
        let at = self
            .regions
            .iter()
            .position(|r| r.id == id)
            .ok_or(ProjectError::UnknownRegion(id))?;
        Ok(self.regions.remove(at))
    }

    fn region_mut(&mut self, id: RegionId) -> Result<&mut Region, ProjectError> {
        self.regions
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or(ProjectError::UnknownRegion(id))
    }

    /// A span must end inside the audio, once there is audio.
    fn check_inside(&self, span: RegionSpan) -> Result<(), ProjectError> {
        let length = self.length();
        if length > FrameCount(0) && span.end() > length {
            return Err(ProjectError::RegionPastEnd { end: span.end(), length });
        }
        Ok(())
    }

    fn sort_regions(&mut self) {
        self.regions.sort_by_key(|r| (r.span.start(), r.id));
    }
}
```

7. `remove_stem`: after removing the stem, `for region in &mut self.regions { region.stems.remove(&id); }`.
8. `rename_stem`: `let name = display_name(&name)?; self.stem_mut(id)?.name = name;` — the
   `ProjectError::Name` `#[from]` makes `?` work.
9. Fix `crates/adapters/storage/src/convert.rs:326` as listed under **Files**.

`FrameCount` must be `Ord` + `Default` for the code above (it is). If `ProjectError` is matched
exhaustively anywhere (`rg "ProjectError::" crates apps`), add the new arms there.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-domain` then `cargo test -p infamous-adapter-storage`
Expected: PASS; the storage round trip still passes (it writes no regions yet).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/domain crates/adapters/storage/src/convert.rs
git commit -m "feat(domain): the project holds regions, sorted, inside the audio and with ids that never repeat"
```
