# Task 11 — `storage`: format 4

> Task 11 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 10 · **Can run in parallel with:** 6, 7, 16 · **Shared files:** `crates/adapters/storage/src/{format,convert}.rs`

`project.json` format 4 adds `"practice"` (spec section 7). Formats 1–3 read with the defaults.
Values are checked like every other value (out of range → the file is damaged), **except** unknown
method or stretcher **names**, which read as the default with a `tracing::warn!` (a newer build may
add methods; refusing the whole project for that would be worse than playing with the default).

**Files:**
- Modify: `crates/adapters/storage/src/format.rs` (`FORMAT_VERSION = 4`, `PracticeDto`)
- Modify: `crates/adapters/storage/src/convert.rs`

**Interfaces:**
- `ProjectFile { …, #[serde(default)] pub practice: PracticeDto }`
- `PracticeDto { #[serde(default = "one")] speed: f64, #[serde(default)] steady: Option<SteadyDto>, #[serde(default)] transpose: i8, #[serde(default = "spline")] smoothing: String, #[serde(default = "twelve")] jitter_ms: u8, #[serde(default = "signalsmith")] stretcher: String }`, `SteadyDto { target_bpm: f64 }`

- [ ] **Step 1: Write the failing tests** (in `convert.rs`):

```rust
    use infamous_domain::{JitterTolerance, PracticeSettings, Semitones, SmoothingMethod, Speed, SteadyTempo, StretcherKind};

    fn practising() -> Project {
        let mut p = project();
        p.set_practice(PracticeSettings {
            speed: Speed::new(0.8).unwrap(),
            steady: Some(SteadyTempo::new(124.0).unwrap()),
            transpose: Semitones::new(-3).unwrap(),
            smoothing: SmoothingMethod::Kalman,
            jitter: JitterTolerance::new(20).unwrap(),
            stretcher: StretcherKind::Bungee,
        });
        p
    }

    #[test]
    fn listening_settings_round_trip() {
        let p = practising();
        let (file, blobs) = to_file(&p, "test");
        let back = from_file(file, &mut |path| blobs.iter().find(|b| b.path == path).map(|b| b.bytes.clone()).ok_or(StorageError::NotFound { path: path.into() })).unwrap();
        assert_eq!(back.practice(), p.practice());
    }

    #[test]
    fn the_file_is_format_four_with_the_documented_names() {
        let (file, _) = to_file(&practising(), "test");
        let v = serde_json::to_value(&file).unwrap();
        assert_eq!(v["format_version"], 4);
        assert_eq!(v["practice"]["smoothing"], "kalman");
        assert_eq!(v["practice"]["stretcher"], "bungee");
        assert_eq!(v["practice"]["steady"]["target_bpm"], 124.0);
    }

    #[test]
    fn an_unknown_method_name_reads_as_the_default() {
        let (mut file, _) = to_file(&practising(), "test");
        file.practice.smoothing = "quantum".into();
        file.practice.stretcher = "rubberband".into();
        let back = from_file(file, &mut |path| Err(StorageError::NotFound { path: path.into() })).unwrap();
        assert_eq!((back.practice().smoothing, back.practice().stretcher), (SmoothingMethod::Spline, StretcherKind::Signalsmith));
    }

    #[test]
    fn an_out_of_range_value_is_damage() {
        for damage in [Box::new(|f: &mut ProjectFile| f.practice.speed = 3.0) as Box<dyn Fn(&mut ProjectFile)>,
                       Box::new(|f: &mut ProjectFile| f.practice.transpose = 40),
                       Box::new(|f: &mut ProjectFile| f.practice.jitter_ms = 0)] {
            let (mut file, _) = to_file(&practising(), "test");
            damage(&mut file);
            assert!(matches!(from_file(file, &mut |path| Err(StorageError::NotFound { path: path.into() })), Err(FormatError::Invalid(_))));
        }
    }

    #[test]
    fn a_format_three_file_reads_with_neutral_settings() {
        let json = r#"{ "format_version": 3, "name": "Tiny", "sample_rate": 48000,
            "next_stem_id": 1, "next_slot_id": 1, "master": { "ceiling_db": -1.0 }, "stems": [] }"#;
        let file: ProjectFile = serde_json::from_str(json).unwrap();
        let p = from_file(file, &mut |_| unreachable!()).unwrap();
        assert!(p.practice().is_neutral());
    }
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-storage`; FAIL to compile.

- [ ] **Step 3: Implement** the DTOs and defaults; `to_file` writes the names (`SmoothingMethod::name`,
`StretcherKind::name`); `from_file` maps with `Speed::new` etc. (`map_err` → `FormatError::Invalid`),
names with `parse(..).unwrap_or_else(|| { tracing::warn!(…); default })`. Existing tests asserting
format 3 change to 4.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-storage`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/adapters/storage
git commit -m "feat(storage): project.json format 4 keeps the listening settings"
```
