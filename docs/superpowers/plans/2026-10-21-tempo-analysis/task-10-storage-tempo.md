# Task 10 — `storage`: format 3 and `analysis/tempo.json`

> Task 10 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 7 · **Can run in parallel with:** 3, 8 · **Shared files:** `crates/adapters/storage/src/{format,convert,repository}.rs`

Spec section 6 (T10). The user's tempo settings go into `project.json` (format 3); the beat grid
goes into `analysis/tempo.json`, written atomically **through the same blob path as the plugin
states** (`write_project` writes blobs before `project.json`, for saves and autosaves alike), so the
two files can never disagree after a crash. Reading is forgiving: a tempo file that is missing,
damaged, too large, of another key or another rate is simply not used — the analysis runs again.

**Files:**
- Modify: `crates/adapters/storage/src/format.rs` (`FORMAT_VERSION = 3`, `TempoDto`, `TempoFileDto`)
- Modify: `crates/adapters/storage/src/convert.rs` (`to_file` adds the blob; `from_file` reads it)
- Modify: `crates/adapters/storage/src/repository.rs` (create `analysis/`; remove a stale `analysis/tempo.json`)

**Interfaces:**
- Consumes: Task 7 (`ProjectParts.{tempo, beat_grid}`), Task 6 types.
- Produces:
  - `FORMAT_VERSION = 3`; formats 1 and 2 read with `TempoSettings::default()` and no grid
  - `ProjectFile { …, #[serde(default)] pub tempo: TempoDto }` with
    `TempoDto { #[serde(default)] excluded: Vec<u32>, #[serde(default)] factor: i8, #[serde(default)] downbeat: Option<u64>, #[serde(default = "four")] beats_per_bar: u8, #[serde(default)] analysis: Option<String> }`
  - `TempoFileDto { format: u32 (= 1), key: String, sample_rate: u32, estimate_bpm: f64, beats: Vec<u64> }`
  - `pub const TEMPO_FILE: &str = "analysis/tempo.json"`, `pub const MAX_TEMPO_FILE: usize = 8 * 1024 * 1024`

- [ ] **Step 1: Write the failing tests**

`convert.rs` tests:

```rust
    use infamous_domain::{AnalysisKey, BeatGrid, BeatsPerBar, TempoFactor, TempoSettings};

    fn with_tempo() -> Project {
        let mut p = project();
        let stem = p.stems()[0].id;
        let mut s = TempoSettings::default();
        s.excluded.insert(stem);
        s.factor = TempoFactor::new(-1).unwrap();
        s.downbeat = Some(FrameCount(96_000));
        s.beats_per_bar = BeatsPerBar::new(3).unwrap();
        p.set_tempo(s).unwrap();
        let grid = BeatGrid::new(AnalysisKey::parse("mir-beats-1|f-1|k"), vec![FrameCount(10), FrameCount(24_010)], 120.5).unwrap();
        p.set_beat_grid(Some(grid));
        p
    }

    /// `to_file` then `from_file` with the blobs served from memory.
    fn through_files(p: &Project) -> Project {
        let (file, blobs) = to_file(p, "test");
        from_file(file, &mut |path| {
            blobs.iter().find(|b| b.path == path).map(|b| b.bytes.clone()).ok_or(StorageError::NotFound { path: path.into() })
        })
        .unwrap()
    }

    #[test]
    fn tempo_settings_and_grid_round_trip() {
        let p = with_tempo();
        let back = through_files(&p);
        assert_eq!(back.tempo(), p.tempo());
        assert_eq!(back.beat_grid(), p.beat_grid());
    }

    #[test]
    fn the_grid_is_a_blob_and_project_json_only_names_its_key() {
        let (file, blobs) = to_file(&with_tempo(), "test");
        let v = serde_json::to_value(&file).unwrap();
        assert_eq!(v["format_version"], 3);
        assert_eq!(v["tempo"]["analysis"], "mir-beats-1|f-1|k");
        assert!(v["tempo"].get("beats").is_none());
        let blob = blobs.iter().find(|b| b.path == TEMPO_FILE).unwrap();
        let t: serde_json::Value = serde_json::from_slice(&blob.bytes).unwrap();
        assert_eq!(t["beats"][1], 24_010);
        assert_eq!(t["sample_rate"], 48_000);
    }

    #[test]
    fn older_formats_read_with_default_tempo() {
        let json = r#"{ "format_version": 2, "name": "Tiny", "sample_rate": 48000,
            "next_stem_id": 1, "next_slot_id": 1, "master": { "ceiling_db": -1.0 }, "stems": [] }"#;
        let file: ProjectFile = serde_json::from_str(json).unwrap();
        let p = from_file(file, &mut |_| unreachable!("no blob is read")).unwrap();
        assert_eq!(p.tempo(), &TempoSettings::default());
        assert!(p.beat_grid().is_none());
    }

    #[test]
    fn a_tempo_file_of_another_key_or_rate_is_ignored() {
        let p = with_tempo();
        for damage in [r#""key": "other""#, r#""sample_rate": 44100"#] {
            let (file, blobs) = to_file(&p, "test");
            let mut tempo: serde_json::Value = serde_json::from_slice(&blobs.iter().find(|b| b.path == TEMPO_FILE).unwrap().bytes).unwrap();
            let patch: serde_json::Value = serde_json::from_str(&format!("{{{damage}}}")).unwrap();
            for (k, v) in patch.as_object().unwrap() { tempo[k] = v.clone(); }
            let bytes = serde_json::to_vec(&tempo).unwrap();
            let back = from_file(file, &mut |path| if path == TEMPO_FILE { Ok(bytes.clone()) } else { Err(StorageError::NotFound { path: path.into() }) }).unwrap();
            assert!(back.beat_grid().is_none(), "{damage}");
            assert_eq!(back.tempo(), p.tempo(), "the settings still load");
        }
    }

    #[test]
    fn a_damaged_or_oversized_tempo_file_is_ignored() {
        let p = with_tempo();
        let bad: Vec<Vec<u8>> = vec![
            b"{ not json".to_vec(),
            br#"{"format":1,"key":"mir-beats-1|f-1|k","sample_rate":48000,"estimate_bpm":120,"beats":[5,5]}"#.to_vec(),
            br#"{"format":1,"key":"mir-beats-1|f-1|k","sample_rate":48000,"estimate_bpm":1e999,"beats":[]}"#.to_vec(),
            br#"{"format":2,"key":"mir-beats-1|f-1|k","sample_rate":48000,"estimate_bpm":120,"beats":[]}"#.to_vec(),
            vec![b' '; MAX_TEMPO_FILE + 1],
        ];
        for bytes in bad {
            let (file, _) = to_file(&p, "test");
            let back = from_file(file, &mut |path| if path == TEMPO_FILE { Ok(bytes.clone()) } else { Err(StorageError::NotFound { path: path.into() }) }).unwrap();
            assert!(back.beat_grid().is_none());
        }
    }

    #[test]
    fn a_missing_tempo_file_is_not_an_error() {
        let p = with_tempo();
        let (file, _) = to_file(&p, "test");
        let back = from_file(file, &mut |path| Err(StorageError::NotFound { path: path.into() })).unwrap();
        assert!(back.beat_grid().is_none());
    }

    #[test]
    fn bad_tempo_settings_make_the_file_damaged() {
        let p = with_tempo();
        for damage in [Box::new(|f: &mut ProjectFile| f.tempo.factor = 5) as Box<dyn Fn(&mut ProjectFile)>,
                       Box::new(|f: &mut ProjectFile| f.tempo.beats_per_bar = 1),
                       Box::new(|f: &mut ProjectFile| f.tempo.excluded = vec![999])] {
            let (mut file, blobs) = to_file(&p, "test");
            damage(&mut file);
            let result = from_file(file, &mut |path| blobs.iter().find(|b| b.path == path).map(|b| b.bytes.clone()).ok_or(StorageError::NotFound { path: path.into() }));
            assert!(matches!(result, Err(FormatError::Invalid(_))));
        }
    }
```

`repository.rs` tests:

```rust
    use infamous_domain::{AnalysisKey, BeatGrid, TempoSettings};
    use infamous_units::FrameCount;

    /// A project with one stem, default settings and a two-beat grid.
    fn with_tempo_project() -> Project {
        let mut p = project("Song");
        p.add_stem("kick".into(), StemSource::default()).unwrap();
        p.set_tempo(TempoSettings::default()).unwrap();
        let grid = BeatGrid::new(AnalysisKey::parse("mir-beats-1|f0|k"), vec![FrameCount(0), FrameCount(24_000)], 120.0).unwrap();
        p.set_beat_grid(Some(grid));
        p
    }

    #[test]
    fn the_tempo_file_is_written_on_save_and_read_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let p = with_tempo_project();
        let root = r.create(dir.path(), &p).unwrap();
        assert!(root.join("analysis/tempo.json").is_file());
        r.close();
        let opened = repo().open(&root, OpenMode::ReadWrite, false).unwrap();
        assert_eq!(opened.project.beat_grid(), p.beat_grid());
    }

    #[test]
    fn a_save_without_a_grid_removes_the_stale_tempo_file() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let mut p = with_tempo_project();
        let root = r.create(dir.path(), &p).unwrap();
        p.set_beat_grid(None);
        r.save(&p).unwrap();
        assert!(!root.join("analysis/tempo.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_analysis_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let r = repo();
        let p = with_tempo_project();
        let root = r.create(dir.path(), &p).unwrap();
        std::fs::remove_dir_all(root.join("analysis")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("analysis")).unwrap();
        assert!(matches!(r.save(&p), Err(StorageError::Escapes { .. })));
        assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none(), "nothing written outside");
    }
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-adapter-storage`
Expected: FAIL to compile — `TempoDto`, `TEMPO_FILE`, `ProjectFile.tempo` do not exist.

- [ ] **Step 3: Implement**

`format.rs`: the constant, the two DTOs (documented, with their JSON shape in the doc comment),
`fn four() -> u8 { 4 }`, the `tempo` field of `ProjectFile`.

`convert.rs` — `to_file`:

```rust
    let parts = project.parts();
    let tempo = TempoDto {
        excluded: parts.tempo.excluded.iter().map(|s| s.0).collect(),
        factor: parts.tempo.factor.value(),
        downbeat: parts.tempo.downbeat.map(|f| f.0),
        beats_per_bar: parts.tempo.beats_per_bar.value(),
        analysis: parts.beat_grid.as_ref().map(|g| g.key().as_str().to_owned()),
    };
    if let Some(grid) = &parts.beat_grid {
        let dto = TempoFileDto {
            format: 1,
            key: grid.key().as_str().to_owned(),
            sample_rate: project.sample_rate().0,
            estimate_bpm: grid.estimate_bpm(),
            beats: grid.beats().iter().map(|b| b.0).collect(),
        };
        // serde_json of plain numbers and strings cannot fail.
        if let Ok(bytes) = serde_json::to_vec(&dto) {
            blobs.push(StateBlob { path: TEMPO_FILE.to_owned(), bytes });
        }
    }
```

`from_file` — the settings are checked strictly (a bad value is a damaged project); the grid
leniently:

```rust
    let settings = TempoSettings {
        excluded: file.tempo.excluded.iter().map(|s| StemId(*s)).collect(),
        factor: TempoFactor::new(file.tempo.factor).map_err(|e| FormatError::Invalid(e.to_string()))?,
        downbeat: file.tempo.downbeat.map(FrameCount),
        beats_per_bar: BeatsPerBar::new(file.tempo.beats_per_bar).map_err(|e| FormatError::Invalid(e.to_string()))?,
    };
    let beat_grid = file.tempo.analysis.as_deref().and_then(|key| read_grid(key, file.sample_rate, &mut *load_state));
```

```rust
/// The stored grid, when it is readable and belongs to `key` at `rate`; otherwise `None`.
fn read_grid(
    key: &str,
    rate: u32,
    load: &mut dyn FnMut(&str) -> Result<Vec<u8>, StorageError>,
) -> Option<BeatGrid> {
    let bytes = load(TEMPO_FILE).ok()?;
    if bytes.len() > MAX_TEMPO_FILE {
        tracing::warn!("analysis/tempo.json is too large; the tempo is analysed again");
        return None;
    }
    let dto: TempoFileDto = serde_json::from_slice(&bytes).ok()?;
    if dto.format != 1 || dto.key != key || dto.sample_rate != rate {
        return None;
    }
    BeatGrid::new(AnalysisKey::parse(&dto.key), dto.beats.into_iter().map(FrameCount).collect(), dto.estimate_bpm).ok()
}
```

`serde_json` turns `1e999` into an error for `f64`, so the "not finite" case is a parse failure;
`BeatGrid::new` catches order and finiteness. `settings` and `beat_grid` go into `ProjectParts`
(replacing Task 7's placeholders); `restore` checks the excluded stems.

`repository.rs` `write_project`: before the blob loop
`let analysis = resolve_inside(dir, "analysis")?; fs::create_dir_all(&analysis)…; resolve_inside(dir, "analysis")?;`
(the second check refuses a symlink that leaves the folder, as for `exports/` in sub-project 5);
after `project.json` is written: when no blob has the path `TEMPO_FILE`, remove
`dir.join(TEMPO_FILE)` if it exists (ignore `NotFound`).

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-adapter-storage`
Expected: PASS (the existing tests that assert `format_version == 2` change to 3).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/adapters/storage
git commit -m "feat(storage): project.json format 3 with the tempo settings; the beat grid in analysis/tempo.json"
```
