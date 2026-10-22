# Task 13 — `legacy-import`: old `regions.json` and `beats.json`

> Task 13 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) and section 5 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 10 · **Can run in parallel with:** none · **Shared files:** `crates/adapters/legacy-import/src/scan.rs`, `crates/adapters/legacy-import/Cargo.toml`
>
> **Corrections (Task 13 as built).** The places below disagreed with the real `serde_json` /
> code behaviour, with the spec, or were not pinned by a test; they were fixed here in the same
> commit as the code (item 6 added in round 9):
> 1. Step 3's `Vec<serde_json::Value>` top-level parse fails **wholesale** on one out-of-range
>    number (`1e999` is a "number out of range" parse error, not infinity), losing every
>    region — contradicting both the note under the block and the test
>    `one_bad_region_does_not_lose_the_others`. The top level is parsed as
>    `Vec<&serde_json::value::RawValue>` (needs `serde_json`'s `raw_value` feature) and each
>    element individually, so one bad region costs one report line.
> 2. The scan.rs bullet said to drop the walk's `regions.json` line only `when old.carried
>    .is_some()`; a **damaged** file then kept the walk's "waveform editor" line *and* the
>    read-error line (two `regions.json` lines with conflicting reasons), contradicting the
>    note under the scan tests. The walk's line is now always removed — matched by item
>    **and** reason `REGIONS_REASON`, so a symlinked `regions.json` keeps its "symbolic
>    link" line — and `read_regions`' line (if any) stands alone.
> 3. The interface list's `"the file is larger than 4 MiB"` constant has no use in the
>    specified implementation and would be dead code: an oversized `beats.json` is simply
>    *not* tempo data (regions fall back to the anchors or report `"no tempo data"`). Only
>    `TOO_LARGE_REGIONS` is defined.
> 4. The symlink test is `#[cfg(unix)]`-gated, like the scanner's own symlink tests.
> 5. Step 1 gained the spec §10 **golden test** `a_real_v0_11_0_project_converts` with
>    fixtures under `crates/adapters/legacy-import/tests/fixtures/demo-session/`: `beats.json`
>    is byte-verbatim the committed v0.11.0 fixture
>    `tests/fixtures/legacy_home/.infamous-audio/projects/Demo Session/beats.json`, and
>    `regions.json` (no v0.11.0 fixture existed) is **hand-written** in the `_save` shape
>    (`json.dumps([r.model_dump() …], indent=2)`, field order and palette colours of the
>    `Region` model). The golden run confirmed a moved region with valid beats is placed by
>    the beats, not its stored anchors: conversion path 1 beats path 2. **Round 9:** the
>    earlier wording of this note ("`null` anchors of the `Region` model") claimed a shape
>    the old writer never produced — `_validated(project, body)` always returns an `Anchor`
>    (`waveform_routes.py:672-688,779,788`), so a real file has anchors on every region and
>    a 16-hex-digit `beats_fingerprint` (`sha1(…)[:16]`, `domain/regions.py:111-117`), never
>    `null`/`""`. The fixture's `null`/`""` are the hand-written shortcut, its fingerprint
>    length is corrected to 16, and Bridge's anchors `3.25`/`9.75` (nothing like what `_save`
>    would write against this `beats.json`: `2.5`/`3.0`) are stated as a **re-analysis after
>    creation** — the story the golden test's "beats beat anchors" discrimination rests on.
> 6. The Order list above and Step 3's code block disagreed (round 9): the list follows spec
>    §8 — beats first, **else the anchors**, else a report line — but the block's
>    `(Some(None), _) => OUTSIDE_BEATS` arm short-circuited, so a region the beats could not
>    place was left behind *even when it had usable anchors*. v0.11.0 enforced the beat range
>    at write time (`waveform_routes.py:673-679` `_validated`), so an out-of-range region in a
>    real file means the grid was re-analysed since — exactly what the stored anchors exist
>    for (`resolve_region`, `waveform_routes.py:806-810`). The block now falls back to the
>    anchors and reports `OUTSIDE_BEATS` only when there are none, with the new test
>    `a_region_the_beats_cannot_place_falls_back_to_its_anchors` (the five specified tests are
>    unchanged and still pass).

The scanner reads the old project's regions and converts them to seconds (spec section 8). The old
app defined a region by **beat positions** (`start_beat`, `end_beat`, fractional) and, on the
"original" source, placed them with the **raw** `beats` of `beats.json` (`_source_beats` returns the
beats unchanged for the original source, `ui/waveform_routes.py:388-392` at v0.11.0; confirm in the
inventory). The conversion is `beat_position_seconds` of `domain/regions.py`: linear interpolation
between the two neighbouring beats.

Order (spec section 8):
1. `beats.json` is valid tempo data (≥ 2 beats, all finite, strictly increasing) **and** the region
   satisfies `0 ≤ start_beat < end_beat ≤ n − 1` → interpolate;
2. else the region has finite `anchor_start_seconds` < `anchor_end_seconds` → use them (this
   includes a region step 1 cannot place: the grid may have been re-analysed since the region was
   written, which is what the anchors are for — see correction 6);
3. else the region becomes a report line: `"its beats are outside the analysed beats"` when tempo
   data exists but cannot place it and there are no anchors, `"no tempo data"` when there is none.

**Files:**
- Create: `crates/adapters/legacy-import/src/regions.rs`
- Modify: `crates/adapters/legacy-import/src/scan.rs` (call it; `regions.json` is no longer "left
  behind" when it was read; the `beats.json` reason changes)
- Modify: `crates/adapters/legacy-import/src/lib.rs` (`mod regions;`)
- Modify: `crates/adapters/legacy-import/Cargo.toml` (`serde.workspace = true`,
  `serde_json = { workspace = true, features = ["raw_value"] }` — the feature keeps one
  out-of-range number from failing the whole `regions.json` parse; see correction 1)

**Interfaces:**
- Consumes: Task 10's `LegacyRegion`, `LegacyPlan.regions`, `SkippedItem`.
- Produces:
  - `pub(crate) fn read_regions(project: &Path, carried_files: &[String]) -> OldRegions` where
    `carried_files` are the **file names** (`drums.wav`) of the carried audio
  - `pub(crate) struct OldRegions { pub regions: Vec<LegacyRegion>, pub skipped: Vec<SkippedItem>, pub carried: Option<String>, pub used_beats: bool }`
    — `carried` is `Some("regions.json (3 regions)")` when the file was read
  - `pub(crate) const OLD_PALETTE: [(u8, u8, u8); 8]` — the v0.11.0 `PALETTE`, in order
  - `pub(crate) fn nearest_colour(hex: &str) -> u8` — index of the nearest `OLD_PALETTE` entry by
    squared RGB distance; `255` (the session's "use the default") for anything that is not `#rrggbb`
  - `pub(crate) fn beat_seconds(beats: &[f64], position: f64) -> Option<f64>`
- New report reasons (constants in `regions.rs`):
  - `"its beats are outside the analysed beats"`, `"no tempo data"`,
    `"the regions file cannot be read: <error>"`, `"region <name>: the stem file <file> was not carried over"`,
    `"the file is larger than 1 MiB"` (the 4 MiB `beats.json` cap is silently "no tempo
    data", not a line of its own; see correction 3)
- `TEMPO_REASON` becomes `"tempo arrives with sub-project 6; the regions were converted to seconds"`
  when `used_beats`, and stays as it is otherwise.

- [ ] **Step 1: Write the failing tests**

In `crates/adapters/legacy-import/src/regions.rs`:

```rust
//! The regions of an old project, converted from beat positions to seconds (spec section 8).

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn write(dir: &Path, name: &str, text: &str) {
        fs::write(dir.join(name), text).unwrap();
    }

    const BEATS: &str = r#"{"files":["a.wav"],"sample_rate":44100,"duration":10.0,"median_bpm":120.0,
        "beats":[0.5,1.0,1.5,2.0,2.5,3.0]}"#;

    fn carried() -> Vec<String> {
        vec!["drums.wav".into(), "bass.wav".into()]
    }

    #[test]
    fn beat_positions_interpolate_between_the_beats() {
        let beats = [0.5, 1.0, 2.0];
        assert_eq!(beat_seconds(&beats, 0.0), Some(0.5));
        assert_eq!(beat_seconds(&beats, 1.5), Some(1.5));
        assert_eq!(beat_seconds(&beats, 2.0), Some(2.0));
        assert_eq!(beat_seconds(&beats, 2.5), None);
        assert_eq!(beat_seconds(&beats, -0.1), None);
    }

    #[test]
    fn a_region_is_converted_with_its_name_colour_loop_and_stems() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", BEATS);
        write(dir.path(), "regions.json", r##"[{"id":"a1","name":"Verse","color":"#64b5f6",
            "start_beat":1.0,"end_beat":3.5,"loop":true,"stems":["drums.wav"]}]"##);
        let old = read_regions(dir.path(), &carried());
        assert_eq!(old.regions, vec![LegacyRegion {
            name: "Verse".into(),
            colour: 1,
            start_seconds: 1.0,
            end_seconds: 2.25,
            looping: true,
            stem_files: vec!["drums.wav".into()],
        }]);
        assert!(old.skipped.is_empty());
        assert!(old.used_beats);
        assert_eq!(old.carried.as_deref(), Some("regions.json (1 region)"));
    }

    #[test]
    fn without_beats_the_anchor_seconds_are_used() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "regions.json", r#"[{"id":"a","name":"Bridge","color":"","start_beat":4,
            "end_beat":8,"anchor_start_seconds":12.0,"anchor_end_seconds":20.5}]"#);
        let old = read_regions(dir.path(), &carried());
        assert_eq!((old.regions[0].start_seconds, old.regions[0].end_seconds), (12.0, 20.5));
        assert_eq!(old.regions[0].colour, 255, "no colour: the session picks the default");
        assert!(!old.used_beats);
    }

    #[test]
    fn a_region_without_tempo_data_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "regions.json", r#"[{"id":"a","name":"Lost","start_beat":1,"end_beat":2}]"#);
        let old = read_regions(dir.path(), &carried());
        assert!(old.regions.is_empty());
        assert_eq!(old.skipped[0].item, "region Lost");
        assert_eq!(old.skipped[0].reason, NO_TEMPO);
    }

    #[test]
    fn beats_out_of_order_are_not_tempo_data() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", r#"{"beats":[1.0,0.5,2.0]}"#);
        write(dir.path(), "regions.json", r#"[{"id":"a","name":"X","start_beat":0,"end_beat":1}]"#);
        assert_eq!(read_regions(dir.path(), &carried()).skipped[0].reason, NO_TEMPO);
    }

    #[test]
    fn a_region_ending_before_it_starts_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", BEATS);
        write(dir.path(), "regions.json", r#"[{"id":"a","name":"Back","start_beat":3,"end_beat":1}]"#);
        let old = read_regions(dir.path(), &carried());
        assert!(old.regions.is_empty());
        assert_eq!(old.skipped[0].reason, OUTSIDE_BEATS);
    }

    #[test]
    fn a_damaged_regions_file_is_one_report_line() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "regions.json", "{ not json");
        let old = read_regions(dir.path(), &carried());
        assert_eq!(old.skipped.len(), 1);
        assert_eq!(old.skipped[0].item, "regions.json");
        assert!(old.skipped[0].reason.starts_with("the regions file cannot be read"));
        assert_eq!(old.carried, None);
    }

    #[test]
    fn one_bad_region_does_not_lose_the_others() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", BEATS);
        write(dir.path(), "regions.json", r#"[{"id":"a","name":"Good","start_beat":0,"end_beat":1},
            {"id":"b","name":7,"start_beat":"x"},
            {"id":"c","name":"Nan","start_beat":0,"end_beat":1e999}]"#);
        let old = read_regions(dir.path(), &carried());
        assert_eq!(old.regions.len(), 1);
        assert_eq!(old.skipped.len(), 2);
    }

    #[test]
    fn an_oversized_file_is_reported_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = fs::File::create(dir.path().join("regions.json")).unwrap();
        file.set_len(MAX_REGIONS_FILE + 1).unwrap();
        let old = read_regions(dir.path(), &carried());
        assert_eq!(old.skipped[0].reason, TOO_LARGE_REGIONS);
    }

    #[test]
    fn a_stem_that_was_not_carried_is_reported_and_dropped() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", BEATS);
        write(dir.path(), "regions.json", r#"[{"id":"a","name":"Solo","start_beat":0,"end_beat":1,
            "stems":["kazoo.wav","bass.wav"]}]"#);
        let old = read_regions(dir.path(), &carried());
        assert_eq!(old.regions[0].stem_files, vec!["bass.wav".to_owned()]);
        assert_eq!(old.skipped[0].item, "region Solo");
    }

    #[test]
    fn the_nearest_palette_colour_is_chosen() {
        assert_eq!(nearest_colour("#e57373"), 0);
        assert_eq!(nearest_colour("#a1887f"), 7);
        assert_eq!(nearest_colour("#e57374"), 0);
        assert_eq!(nearest_colour("red"), 255);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_regions_file_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "regions.json", "[]");
        std::os::unix::fs::symlink(outside.path().join("regions.json"), dir.path().join("regions.json")).unwrap();
        let old = read_regions(dir.path(), &carried());
        assert!(old.regions.is_empty() && old.carried.is_none());
    }
}
```

In `scan.rs` tests, add:

```rust
    #[test]
    fn regions_are_carried_and_beats_say_why_they_stay() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir(p.join("stems")).unwrap();
        touch(&p.join("stems/drums.wav"));
        fs::write(p.join("beats.json"), r#"{"beats":[0.5,1.0,1.5]}"#).unwrap();
        fs::write(p.join("regions.json"), r#"[{"id":"a","name":"A","start_beat":0,"end_beat":1,"stems":["drums.wav"]}]"#).unwrap();
        let plan = FolderLegacyScanner::new().scan(p).unwrap();
        assert_eq!(plan.regions.len(), 1);
        assert!(plan.report.carried.iter().any(|c| c == "regions.json (1 region)"));
        assert!(!plan.report.skipped.iter().any(|s| s.item == "regions.json"));
        let beats = plan.report.skipped.iter().find(|s| s.item == "beats.json").unwrap();
        assert_eq!(beats.reason, CONVERTED_TEMPO_REASON);
    }
```

(`touch` is the module's existing helper. The existing scan tests that expect `regions.json` in the
skipped list with `REGIONS_REASON` change: a `regions.json` that `touch` makes is empty and so is
damaged — it is now a report line "the regions file cannot be read", which is still in `skipped`.
Update those assertions; do not delete the tests.)

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-adapter-legacy-import`
Expected: FAIL to compile — `read_regions`, `beat_seconds`, `nearest_colour` not found.

- [ ] **Step 3: Implement**

```rust
use std::fs;
use std::io::Read;
use std::path::Path;

use infamous_application::{LegacyRegion, SkippedItem};
use serde::Deserialize;

/// The largest `regions.json` that is read.
pub(crate) const MAX_REGIONS_FILE: u64 = 1024 * 1024;
/// The largest `beats.json` that is read.
pub(crate) const MAX_BEATS_FILE: u64 = 4 * 1024 * 1024;
pub(crate) const NO_TEMPO: &str = "no tempo data";
pub(crate) const OUTSIDE_BEATS: &str = "its beats are outside the analysed beats";
pub(crate) const TOO_LARGE_REGIONS: &str = "the file is larger than 1 MiB";

/// The prefix of every "this file could not be parsed" report line.
pub(crate) const UNREADABLE: &str = "the regions file cannot be read";

/// `PALETTE` of `src/infamous_audio/ui/regions.py` at v0.11.0, in order.
pub(crate) const OLD_PALETTE: [(u8, u8, u8); 8] = [
    (0xe5, 0x73, 0x73),
    (0x64, 0xb5, 0xf6),
    (0x81, 0xc7, 0x84),
    (0xff, 0xb7, 0x4d),
    (0xba, 0x68, 0xc8),
    (0x4d, 0xb6, 0xac),
    (0xf0, 0x62, 0x92),
    (0xa1, 0x88, 0x7f),
];

/// One region as the old app stored it; every field is checked after parsing.
#[derive(Debug, Deserialize)]
struct OldRegion {
    #[serde(default)]
    name: String,
    #[serde(default)]
    color: String,
    start_beat: f64,
    end_beat: f64,
    #[serde(default, rename = "loop")]
    looping: bool,
    #[serde(default)]
    stems: Vec<String>,
    #[serde(default)]
    anchor_start_seconds: Option<f64>,
    #[serde(default)]
    anchor_end_seconds: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct OldBeats {
    beats: Vec<f64>,
}

/// What the old project's regions became.
#[derive(Debug, Default)]
pub(crate) struct OldRegions {
    /// The regions that could be placed.
    pub regions: Vec<LegacyRegion>,
    /// What could not be placed, and why.
    pub skipped: Vec<SkippedItem>,
    /// The line for the "carried" list, when the file was read.
    pub carried: Option<String>,
    /// Whether `beats.json` placed at least one region.
    pub used_beats: bool,
}

/// The time of a fractional beat position; `None` outside `[0, n − 1]`.
pub(crate) fn beat_seconds(beats: &[f64], position: f64) -> Option<f64> {
    let last = beats.len().checked_sub(1)?;
    if !position.is_finite() || position < 0.0 || position > last as f64 {
        return None;
    }
    let index = position.floor() as usize;
    if index >= last {
        return beats.get(last).copied();
    }
    let frac = position - index as f64;
    Some(beats[index] + frac * (beats[index + 1] - beats[index]))
}

/// Index of the nearest old palette colour, or 255 for anything that is not `#rrggbb`.
pub(crate) fn nearest_colour(hex: &str) -> u8 {
    let Some(digits) = hex.strip_prefix('#').filter(|d| d.len() == 6) else { return 255 };
    let Ok(value) = u32::from_str_radix(digits, 16) else { return 255 };
    let (r, g, b) = ((value >> 16) as i32 & 0xff, (value >> 8) as i32 & 0xff, value as i32 & 0xff);
    OLD_PALETTE
        .iter()
        .enumerate()
        .min_by_key(|(_, (pr, pg, pb))| {
            let (dr, dg, db) = (r - i32::from(*pr), g - i32::from(*pg), b - i32::from(*pb));
            dr * dr + dg * dg + db * db
        })
        .map_or(255, |(i, _)| i as u8)
}

/// Reads a small JSON file without following a link; `Err` carries the report reason.
fn read_small(path: &Path, cap: u64, too_large: &str) -> Result<Option<Vec<u8>>, String> {
    let Ok(meta) = fs::symlink_metadata(path) else { return Ok(None) };
    if !meta.file_type().is_file() {
        return Ok(None);
    }
    if meta.len() > cap {
        return Err(too_large.to_owned());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(cap).read_to_end(&mut bytes))
        .map_err(|e| format!("{UNREADABLE}: {e}"))?;
    Ok(Some(bytes))
}

/// Valid tempo data: at least two beats, all finite, strictly increasing.
fn tempo(project: &Path) -> Option<Vec<f64>> {
    let bytes = read_small(&project.join("beats.json"), MAX_BEATS_FILE, "").ok()??;
    let beats = serde_json::from_slice::<OldBeats>(&bytes).ok()?.beats;
    let ok = beats.len() >= 2
        && beats.iter().all(|b| b.is_finite())
        && beats.windows(2).all(|w| w[0] < w[1]);
    ok.then_some(beats)
}

/// The regions of the old project in `project`, converted to seconds.
pub(crate) fn read_regions(project: &Path, carried_files: &[String]) -> OldRegions {
    let mut out = OldRegions::default();
    let bytes = match read_small(&project.join("regions.json"), MAX_REGIONS_FILE, TOO_LARGE_REGIONS) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return out,
        Err(reason) => {
            out.skipped.push(SkippedItem { item: "regions.json".into(), reason });
            return out;
        }
    };
    // As built (correction 1): the elements are kept raw, so one out-of-range number
    // (`1e999`) costs one report line instead of failing the whole file.
    let items: Vec<&serde_json::value::RawValue> = match serde_json::from_slice(&bytes) {
        Ok(items) => items,
        Err(e) => {
            out.skipped.push(SkippedItem {
                item: "regions.json".into(),
                reason: format!("{UNREADABLE}: {e}"),
            });
            return out;
        }
    };
    let beats = tempo(project);
    for (n, item) in items.iter().enumerate() {
        let old: OldRegion = match serde_json::from_str(item.get()) {
            Ok(old) => old,
            Err(e) => {
                out.skipped.push(SkippedItem { item: format!("region #{}", n + 1), reason: e.to_string() });
                continue;
            }
        };
        let label = format!("region {}", old.name.trim());
        let from_beats = beats.as_deref().map(|b| {
            (old.start_beat < old.end_beat)
                .then(|| Some((beat_seconds(b, old.start_beat)?, beat_seconds(b, old.end_beat)?)))
                .flatten()
        });
        let anchors = match (old.anchor_start_seconds, old.anchor_end_seconds) {
            (Some(s), Some(e)) if s.is_finite() && e.is_finite() && s >= 0.0 && s < e => Some((s, e)),
            _ => None,
        };
        let (start, end) = match (from_beats, anchors) {
            (Some(Some(span)), _) => {
                out.used_beats = true;
                span
            }
            // Spec section 8, order 2 — as built (correction 6): the anchors place the
            // region also when tempo data exists but cannot reach it (the grid was
            // re-analysed after the region was written).
            (_, Some(span)) => span,
            (Some(None), None) => {
                out.skipped.push(SkippedItem { item: label, reason: OUTSIDE_BEATS.into() });
                continue;
            }
            (None, None) => {
                out.skipped.push(SkippedItem { item: label, reason: NO_TEMPO.into() });
                continue;
            }
        };
        let mut stem_files = Vec::new();
        for file in old.stems {
            if carried_files.contains(&file) {
                stem_files.push(file);
            } else {
                out.skipped.push(SkippedItem {
                    item: label.clone(),
                    reason: format!("{label}: the stem file {file} was not carried over"),
                });
            }
        }
        out.regions.push(LegacyRegion {
            name: old.name,
            colour: nearest_colour(&old.color),
            start_seconds: start,
            end_seconds: end,
            looping: old.looping,
            stem_files,
        });
    }
    let count = out.regions.len();
    out.carried = Some(format!("regions.json ({count} region{})", if count == 1 { "" } else { "s" }));
    out
}
```

`1e999` is **not** parsed as infinity by `serde_json`: it is a "number out of range" error —
and because the original sketch parsed the top level as `Vec<serde_json::Value>`, that error
failed the *whole* array and lost every region. The top level is now parsed as raw values
(`raw_value` feature) and each element individually, so the entry becomes its own report
line and the test's "two lines, one surviving region" holds (correction 1).
(`as` casts above are on values already range-checked; add `#[allow(clippy::cast_…)]` only if the
workspace enables those lints.)

`scan.rs`:
- in `scan`, after the carried files are known: `let files: Vec<String> = carried file names (last
  path component)`; `let old = regions::read_regions(source, &files);`
- remove the `regions.json` entry the root walk pushed — **always**, matched by item *and*
  reason `REGIONS_REASON` (so a symlinked `regions.json` keeps its "symbolic link" line), not
  only when `old.carried.is_some()` (correction 2): a damaged file then has exactly one line,
  the read error `read_regions` produced; extend `skipped` with `old.skipped`; push
  `old.carried` onto the carried list; when `old.used_beats`, replace the `beats.json` line's
  reason with `"tempo arrives with sub-project 6; the regions were converted to seconds"`
- `LegacyPlan.regions = old.regions`
- keep `regions.json` as project data for the "recognised" rule.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-adapter-legacy-import`
Expected: PASS. Then run one real old project if one is on this machine
(`ls ~/.infamous-audio/projects`): `cargo run -p infamous-cli -- legacy scan <dir>` if such a
subcommand exists, or a quick `#[ignore]` test pointing at it — record what it found in your report.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/adapters/legacy-import
git commit -m "feat(legacy-import): old regions are read and converted from beats to seconds"
```

> **Review note (round 8)** — This task and [`task-10-legacy-regions-session.md`](task-10-legacy-regions-session.md)
> must not land apart. Task 10 (merged) already has the session place `plan.regions` and announce them
> in the event stream, but the scanner still reports `regions.json` as left behind with "regions and
> markers arrive with the waveform editor" (`scan.rs:55` `REGIONS_REASON`, matched at `scan.rs:322`)
> and still plans `regions: Vec::new()` (`scan.rs:211`) — so no real old project brings its regions
> across until this task flips both. Verified still true as of round 8 (`7f973c4` merge Task 10; no
> Task 13 commit yet).

> **Review note (round 9)** — Recorded here (and corrected in code where said):
>
> 1. **(review note 6 — done)** `regions_are_carried_and_beats_say_why_they_stay` asserted only
>    `beats.reason.contains("converted to seconds")`, so a mutation losing the "tempo arrives with
>    sub-project 6" half of `CONVERTED_TEMPO_REASON` passed: the assertion is now equality with the
>    constant. The gating's other side was never exercised — `beats_keep_their_tempo_reason_when_
>    the_regions_came_from_anchors` (round 9) pins that a `beats.json` which is present but is not
>    tempo data keeps `TEMPO_REASON` when the regions were placed from their anchors
>    (`used_beats == false`).
> 2. **(review note 7 — recorded only)** `beat_seconds` (`regions.rs:98-101`) returns
>    `Some(beats[0])` for a one-element slice, where Python's `beat_position_seconds` raises.
>    Unreachable in production (`tempo()` demands ≥ 2 beats), but the module doc promises "exactly
>    as `beat_position_seconds` did"; a `beats.len() < 2 → None` guard would make that literally
>    true (recorded; no guard added in round 9). Also recorded: rejecting a whole
>    `beats.json` over one duplicate or out-of-order pair is stricter than the old app.
> 3. **(review note 8 — recorded only)** `read_small` (`regions.rs:138-155`) is check-then-open
>    (TOCTOU): a file swapped for a symlink between `symlink_metadata` and `File::open` is
>    followed — read-only, still capped at the size limit — while the doc says "without following
>    a symbolic link" absolutely. `std` has no `O_NOFOLLOW`, so this is likely accepted as it
>    stands; noted rather than changed.
