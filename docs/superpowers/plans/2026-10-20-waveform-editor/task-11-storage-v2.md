# Task 11 — `storage`: `project.json` format 2

> Task 11 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 2 · **Can run in parallel with:** 5, 16 · **Shared files:** `crates/adapters/storage/src/{format,convert}.rs`

Regions are saved (spec section 8). The format version becomes **2**: a build of sub-project 4
reads `format_version` first and refuses 2 with its "newer format" error, so it can never open a
project, drop the regions it does not know and save over them. This build reads 1 and 2 and always
writes 2.

**Files:**
- Modify: `crates/adapters/storage/src/format.rs` (`FORMAT_VERSION = 2`, `RegionDto`, two fields)
- Modify: `crates/adapters/storage/src/convert.rs` (`to_file`, `parts_of`, tests)
- Modify: `crates/adapters/storage/src/repository.rs` (tests only: two `NewerFormat` assertions
  that hard-code `supported: 1` become `supported: 2`)
- Modify: `crates/adapters/storage/src/lib.rs` (module doc: the format is version 2 now)

**Interfaces:**
- Consumes: Task 2 (`ProjectParts.regions`, `next_region_id`, `Region`, `RegionId`, `RegionName`,
  `RegionColour`, `RegionSpan`, `Project::restore` refusing damaged regions).
- Produces:
  - `pub const FORMAT_VERSION: u32 = 2` (the module doc: "format version 2; version 1 files are
    read as projects without regions")
  - `ProjectFile { …, #[serde(default)] pub regions: Vec<RegionDto>, #[serde(default = "one")] pub next_region_id: u32 }`
  - `RegionDto { pub id: u32, pub name: String, pub colour: u8, pub start: u64, pub end: u64, #[serde(default)] pub looping: bool, #[serde(default)] pub stems: Vec<u32> }`

JSON shape of one region (documented in `format.rs`):

```json
{ "id": 3, "name": "Chorus", "colour": 1, "start": 480000, "end": 960000, "looping": true, "stems": [1, 4] }
```

- [ ] **Step 1: Write the failing tests**

In `convert.rs` tests (the module has `project()`, `round_trip(&Project)` and a `Damage` list):

```rust
    fn with_regions() -> Project {
        let mut p = project();
        let id = p.add_region(RegionSpan::new(FrameCount(10), FrameCount(20)).unwrap()).unwrap();
        p.rename_region(id, "Chorus").unwrap();
        p.set_region_colour(id, RegionColour::new(6).unwrap()).unwrap();
        p.set_region_looping(id, true).unwrap();
        let stem = p.stems()[0].id;
        p.set_region_stems(id, std::collections::BTreeSet::from([stem])).unwrap();
        p.add_region(RegionSpan::new(FrameCount(0), FrameCount(5)).unwrap()).unwrap();
        p
    }

    #[test]
    fn regions_round_trip_exactly() {
        let p = with_regions();
        assert_eq!(round_trip(&p).regions(), p.regions());
        assert_eq!(round_trip(&p).parts().next_region_id, p.parts().next_region_id);
    }

    #[test]
    fn the_file_is_format_two_with_the_documented_region_fields() {
        let (file, _) = to_file(&with_regions(), "test");
        let v = serde_json::to_value(&file).unwrap();
        assert_eq!(v["format_version"], 2);
        let first = &v["regions"][0];
        assert_eq!(first["start"], 0);
        assert_eq!(v["regions"][1]["name"], "Chorus");
        assert_eq!(v["regions"][1]["colour"], 6);
        assert_eq!(v["regions"][1]["looping"], true);
        assert!(v["regions"][1]["stems"].is_array());
        assert_eq!(v["next_region_id"], 3);
    }

    #[test]
    fn a_version_one_file_opens_without_regions() {
        let json = r#"{
            "format_version": 1, "name": "Tiny", "sample_rate": 48000,
            "next_stem_id": 1, "next_slot_id": 1,
            "master": { "ceiling_db": -1.0 }, "stems": []
        }"#;
        let file: ProjectFile = serde_json::from_str(json).unwrap();
        let p = from_file(file, &mut |_| unreachable!()).unwrap();
        assert!(p.regions().is_empty());
        assert_eq!(p.parts().next_region_id, 1);
    }

    #[test]
    fn a_version_three_file_is_refused() {
        assert!(matches!(check_supported(3, None), Err(FormatError::NewerFormat { found: 3, supported: 2, .. })));
    }

    #[test]
    fn damaged_regions_are_invalid_not_a_panic() {
        let damages: Vec<Damage> = vec![
            Box::new(|f| f.regions[0].end = f.regions[0].start),
            Box::new(|f| f.regions[0].colour = 8),
            Box::new(|f| f.regions[0].name = "   ".into()),
            Box::new(|f| f.regions[0].stems = vec![999]),
            Box::new(|f| f.next_region_id = 1),
            Box::new(|f| f.regions.swap(0, 1)),
        ];
        for damage in damages {
            let (mut file, _) = to_file(&with_regions(), "test");
            damage(&mut file);
            assert!(matches!(from_file(file, &mut |_| unreachable!()), Err(FormatError::Invalid(_))));
        }
    }
```

(`project()` of the module already has two stems, so `with_regions` needs no extra one. Import
`RegionColour, RegionSpan` from `infamous_domain`. Besides the test that asserts
`v["format_version"] == 1` (it changes to `2`), four more existing assertions hard-code version
1 and change to `2`: the `supported: 1` in `a_newer_format_is_reported_with_its_version_before_anything_else_is_read`
and `a_newer_format_is_refused_before_any_state_is_read`, the `supported: 1` and the
`contains("1")` in `a_format_version_of_zero_is_refused`, and the two `supported: 1` in
`repository.rs`'s `a_newer_format_is_rejected_with_its_version` and `a_format_version_of_zero_is_rejected`.)

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-adapter-storage convert::`
Expected: FAIL to compile — `ProjectFile.regions` and `RegionDto` do not exist.

- [ ] **Step 3: Implement**

`format.rs`: the constant, `fn one() -> u32 { 1 }`, `RegionDto` (documented), and the two fields on
`ProjectFile` placed after `next_slot_id`.

`convert.rs` `to_file`:

```rust
        next_region_id: parts.next_region_id,
        regions: parts
            .regions
            .iter()
            .map(|r| RegionDto {
                id: r.id.0,
                name: r.name.as_str().to_owned(),
                colour: r.colour.index(),
                start: r.span.start().0,
                end: r.span.end().0,
                looping: r.looping,
                stems: r.stems.iter().map(|s| s.0).collect(),
            })
            .collect(),
```

`convert.rs` `parts_of` (the plan said `from_file`, but the real code builds the project's
parts in the private `parts_of`, which `from_file` calls twice — first with a dummy loader to
check the shape before any state is read — so the regions are rebuilt there, before they reach
`ProjectParts`):

```rust
    // where the stems have just been built, `known_stems` is collected in that same loop
    let invalid = |e: &dyn std::fmt::Display| FormatError::Invalid(e.to_string());
    let mut regions = Vec::with_capacity(file.regions.len().min(MAX_REGIONS));
    for dto in &file.regions {
        let stems: BTreeSet<StemId> = dto.stems.iter().copied().map(StemId).collect();
        if let Some(unknown) = stems.iter().find(|s| !known_stems.contains(s)) {
            return Err(FormatError::Invalid(format!("region {} names unknown stem {}", dto.id, unknown.0)));
        }
        regions.push(Region {
            id: RegionId(dto.id),
            name: RegionName::new(&dto.name).map_err(|e| invalid(&e))?,
            colour: RegionColour::new(dto.colour).map_err(|e| invalid(&e))?,
            span: RegionSpan::new(FrameCount(dto.start), FrameCount(dto.end)).map_err(|e| invalid(&e))?,
            looping: dto.looping,
            stems,
        });
    }
```

where `known_stems: BTreeSet<StemId>` is collected from the stems as they are built (the file
is borrowed there, so nothing moves yet); then `regions` and `next_region_id: file.next_region_id`
go into `ProjectParts` (replacing Task 2's placeholders). Order, duplicates and the counter are
checked by `Project::restore`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-adapter-storage`
Expected: PASS (the repository tests write and read format 2 now).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/adapters/storage
git commit -m "feat(storage): project.json format 2 saves the regions; format 1 files still open"
```
