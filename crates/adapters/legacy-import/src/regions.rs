//! The regions of an old project, converted from beat positions to seconds (spec section 8).
//!
//! The old app stored a region by **beat positions** (`start_beat`/`end_beat`, fractional)
//! and placed it on the waveform with the raw `beats` of `beats.json` — the client
//! interpolated linearly (`beatToSeconds`, `v0.11.0:src/infamous_audio/ui/static/waveform.js`
//! `:281-288`) over the beats the "original" source returned unchanged
//! (`v0.11.0:src/infamous_audio/ui/waveform_routes.py:388-393`). The new project works in
//! seconds, so this module reads `regions.json` and `beats.json` and converts, in order:
//!
//! 1. valid tempo data (`beats.json` with ≥ 2 finite, strictly increasing beats) **and** a
//!    region with `0 ≤ start_beat < end_beat ≤ n − 1` → interpolate, like the old
//!    `beat_position_seconds` of `v0.11.0:src/infamous_audio/domain/regions.py:27-49`;
//! 2. else finite `anchor_start_seconds < anchor_end_seconds` → use the anchors (also when
//!    the beats are there but cannot place this region: the grid was re-analysed since the
//!    region was written, which is what the anchors are for);
//! 3. else the region becomes a report line — `OUTSIDE_BEATS` when tempo data exists but
//!    cannot place it, `NO_TEMPO` when there is none.
//!
//! Both files are untrusted input: a size cap is refused before reading, a damaged file is
//! one report line, a damaged region is one report line and the rest still import. Names
//! read here are **data**, never paths.

use std::fs;
use std::io::Read;
use std::path::Path;

use infamous_application::{LegacyRegion, SkippedItem};
use serde::Deserialize;

/// The largest `regions.json` that is read.
pub(crate) const MAX_REGIONS_FILE: u64 = 1024 * 1024;
/// The largest `beats.json` that is read.
pub(crate) const MAX_BEATS_FILE: u64 = 4 * 1024 * 1024;

/// Why a region is left behind when there is neither tempo data nor usable anchors.
pub(crate) const NO_TEMPO: &str = "no tempo data";

/// Why a region is left behind when tempo data exists but the region reaches outside it
/// and it has no anchors to be placed with instead (this includes a region that ends
/// where it starts or before it).
pub(crate) const OUTSIDE_BEATS: &str = "its beats are outside the analysed beats";

/// Why an oversized `regions.json` is not read.
pub(crate) const TOO_LARGE_REGIONS: &str = "the file is larger than 1 MiB";

/// The prefix of every "this file could not be parsed" report line.
pub(crate) const UNREADABLE: &str = "the regions file cannot be read";

/// `PALETTE` of `v0.11.0:src/infamous_audio/ui/regions.py:14-23`, in order.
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

/// One region as the old app stored it (`v0.11.0:…/ui/regions.py:35-45`); every field is
/// checked after parsing. Unknown fields (`id`, `beats_fingerprint`) are ignored.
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

/// The `beats` list of `beats.json` (`v0.11.0:…/adapters/audio/beats_json.py:16-22`).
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

/// The time of a fractional beat position, by linear interpolation between the two
/// neighbouring beats; `None` outside `[0, n − 1]` or when the position is not finite.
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

/// Index of the nearest `OLD_PALETTE` entry by squared RGB distance, or `255` — the
/// session's "use the region's default colour" — for anything that is not `#rrggbb`.
pub(crate) fn nearest_colour(hex: &str) -> u8 {
    let Some(digits) = hex.strip_prefix('#').filter(|d| d.len() == 6) else {
        return 255;
    };
    let Ok(value) = u32::from_str_radix(digits, 16) else {
        return 255;
    };
    let (r, g, b) = (
        i32::from((value >> 16) as u8),
        i32::from((value >> 8) as u8),
        i32::from(value as u8),
    );
    OLD_PALETTE
        .iter()
        .enumerate()
        .min_by_key(|(_, (pr, pg, pb))| {
            let (dr, dg, db) = (r - i32::from(*pr), g - i32::from(*pg), b - i32::from(*pb));
            dr * dr + dg * dg + db * db
        })
        .map_or(255, |(i, _)| i as u8)
}

/// Reads a small JSON file **without following a symbolic link**; `Ok(None)` when the file
/// is not there or not a plain file, `Err` with the report reason when it is over the cap
/// or cannot be read.
fn read_small(path: &Path, cap: u64, too_large: &str) -> Result<Option<Vec<u8>>, String> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(None);
    };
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

/// Valid tempo data: `beats.json` readable, holding at least two finite, strictly
/// increasing beats. Anything else — missing, damaged, oversized, out of order — is simply
/// *not* tempo data; the conversion falls back to the anchors of each region.
fn tempo(project: &Path) -> Option<Vec<f64>> {
    let bytes = read_small(&project.join("beats.json"), MAX_BEATS_FILE, "").ok()??;
    let beats = serde_json::from_slice::<OldBeats>(&bytes).ok()?.beats;
    let ok = beats.len() >= 2
        && beats.iter().all(|b| b.is_finite())
        && beats.windows(2).all(|w| w[0] < w[1]);
    ok.then_some(beats)
}

/// The regions of the old project in `project`, converted to seconds (spec section 8).
///
/// `carried_files` are the **file names** (`drums.wav`, with the extension) of the audio
/// the scan carries over; a region stem that no carried file matches is dropped with a
/// report line. A name read from the old project is data, never a path.
pub(crate) fn read_regions(project: &Path, carried_files: &[String]) -> OldRegions {
    let mut out = OldRegions::default();
    let path = project.join("regions.json");
    let bytes = match read_small(&path, MAX_REGIONS_FILE, TOO_LARGE_REGIONS) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return out,
        Err(reason) => {
            out.skipped.push(SkippedItem {
                item: "regions.json".into(),
                reason,
            });
            return out;
        }
    };
    // The elements are kept raw: `serde_json` would reject the *whole* array for one
    // out-of-range number (`1e999` is a "number out of range" error, not infinity), and
    // one damaged region must cost one report line, not the file.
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
                out.skipped.push(SkippedItem {
                    item: format!("region #{}", n + 1),
                    reason: e.to_string(),
                });
                continue;
            }
        };
        let label = format!("region {}", old.name.trim());
        // Conversion path 1: interpolate over the analysed beats when the region reaches
        // inside them (`0 ≤ start_beat < end_beat ≤ n − 1`).
        let from_beats = beats.as_deref().map(|b| {
            (old.start_beat < old.end_beat)
                .then(|| {
                    Some((
                        beat_seconds(b, old.start_beat)?,
                        beat_seconds(b, old.end_beat)?,
                    ))
                })
                .flatten()
        });
        // Conversion path 2: the stored anchors, when both are finite and ordered.
        let anchors = match (old.anchor_start_seconds, old.anchor_end_seconds) {
            (Some(s), Some(e)) if s.is_finite() && e.is_finite() && s >= 0.0 && s < e => {
                Some((s, e))
            }
            _ => None,
        };
        let (start, end) = match (from_beats, anchors) {
            (Some(Some(span)), _) => {
                out.used_beats = true;
                span
            }
            // Spec section 8, order 2: the beats come first, but when they cannot place
            // this region (it reaches outside them — the grid was re-analysed after the
            // region was written, which is what the anchors are for) the stored anchors
            // place it. An out-of-range region is only left behind when it has none.
            (_, Some(span)) => span,
            (Some(None), None) => {
                out.skipped.push(SkippedItem {
                    item: label,
                    reason: OUTSIDE_BEATS.into(),
                });
                continue;
            }
            (None, None) => {
                out.skipped.push(SkippedItem {
                    item: label,
                    reason: NO_TEMPO.into(),
                });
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
    out.carried = Some(format!(
        "regions.json ({count} region{})",
        if count == 1 { "" } else { "s" }
    ));
    out
}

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
        write(
            dir.path(),
            "regions.json",
            r##"[{"id":"a1","name":"Verse","color":"#64b5f6",
            "start_beat":1.0,"end_beat":3.5,"loop":true,"stems":["drums.wav"]}]"##,
        );
        let old = read_regions(dir.path(), &carried());
        assert_eq!(
            old.regions,
            vec![LegacyRegion {
                name: "Verse".into(),
                colour: 1,
                start_seconds: 1.0,
                end_seconds: 2.25,
                looping: true,
                stem_files: vec!["drums.wav".into()],
            }]
        );
        assert!(old.skipped.is_empty());
        assert!(old.used_beats);
        assert_eq!(old.carried.as_deref(), Some("regions.json (1 region)"));
    }

    #[test]
    fn without_beats_the_anchor_seconds_are_used() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "regions.json",
            r#"[{"id":"a","name":"Bridge","color":"","start_beat":4,
            "end_beat":8,"anchor_start_seconds":12.0,"anchor_end_seconds":20.5}]"#,
        );
        let old = read_regions(dir.path(), &carried());
        assert_eq!(
            (old.regions[0].start_seconds, old.regions[0].end_seconds),
            (12.0, 20.5)
        );
        assert_eq!(
            old.regions[0].colour, 255,
            "no colour: the session picks the default"
        );
        assert!(!old.used_beats);
    }

    #[test]
    fn a_region_without_tempo_data_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "regions.json",
            r#"[{"id":"a","name":"Lost","start_beat":1,"end_beat":2}]"#,
        );
        let old = read_regions(dir.path(), &carried());
        assert!(old.regions.is_empty());
        assert_eq!(old.skipped[0].item, "region Lost");
        assert_eq!(old.skipped[0].reason, NO_TEMPO);
    }

    #[test]
    fn beats_out_of_order_are_not_tempo_data() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", r#"{"beats":[1.0,0.5,2.0]}"#);
        write(
            dir.path(),
            "regions.json",
            r#"[{"id":"a","name":"X","start_beat":0,"end_beat":1}]"#,
        );
        assert_eq!(
            read_regions(dir.path(), &carried()).skipped[0].reason,
            NO_TEMPO
        );
    }

    #[test]
    fn a_region_ending_before_it_starts_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", BEATS);
        write(
            dir.path(),
            "regions.json",
            r#"[{"id":"a","name":"Back","start_beat":3,"end_beat":1}]"#,
        );
        let old = read_regions(dir.path(), &carried());
        assert!(old.regions.is_empty());
        assert_eq!(old.skipped[0].reason, OUTSIDE_BEATS);
    }

    /// Spec section 8, order 2: the beats come first, but when they cannot place the
    /// region (`end_beat` reaches past the last one — the grid was re-analysed since the
    /// region was written, which is what the anchors are for) the stored anchors place it.
    /// Only a region with no usable anchors is left behind.
    #[test]
    fn a_region_the_beats_cannot_place_falls_back_to_its_anchors() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", r#"{"beats":[0.5,1.0,1.5]}"#);
        write(
            dir.path(),
            "regions.json",
            r#"[{"id":"a","name":"Wide","start_beat":0,"end_beat":9,
            "anchor_start_seconds":1.0,"anchor_end_seconds":2.0}]"#,
        );
        let old = read_regions(dir.path(), &carried());
        assert!(
            old.skipped.is_empty(),
            "the anchors must place it: {:?}",
            old.skipped
        );
        assert_eq!(old.regions.len(), 1);
        assert_eq!(
            (old.regions[0].start_seconds, old.regions[0].end_seconds),
            (1.0, 2.0)
        );
        assert!(!old.used_beats, "the beats did not place anything");
    }

    /// With tempo data and no anchors there is nothing to fall back to: the same region
    /// is still a report line with the beats' own reason.
    #[test]
    fn a_region_the_beats_cannot_place_without_anchors_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", r#"{"beats":[0.5,1.0,1.5]}"#);
        write(
            dir.path(),
            "regions.json",
            r#"[{"id":"a","name":"Wide","start_beat":0,"end_beat":9}]"#,
        );
        let old = read_regions(dir.path(), &carried());
        assert!(old.regions.is_empty());
        assert_eq!(old.skipped.len(), 1);
        assert_eq!(old.skipped[0].reason, OUTSIDE_BEATS);
    }

    #[test]
    fn a_damaged_regions_file_is_one_report_line() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "regions.json", "{ not json");
        let old = read_regions(dir.path(), &carried());
        assert_eq!(old.skipped.len(), 1);
        assert_eq!(old.skipped[0].item, "regions.json");
        assert!(
            old.skipped[0]
                .reason
                .starts_with("the regions file cannot be read")
        );
        assert_eq!(old.carried, None);
    }

    #[test]
    fn one_bad_region_does_not_lose_the_others() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "beats.json", BEATS);
        write(
            dir.path(),
            "regions.json",
            r#"[{"id":"a","name":"Good","start_beat":0,"end_beat":1},
            {"id":"b","name":7,"start_beat":"x"},
            {"id":"c","name":"Nan","start_beat":0,"end_beat":1e999}]"#,
        );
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
        write(
            dir.path(),
            "regions.json",
            r#"[{"id":"a","name":"Solo","start_beat":0,"end_beat":1,
            "stems":["kazoo.wav","bass.wav"]}]"#,
        );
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
        std::os::unix::fs::symlink(
            outside.path().join("regions.json"),
            dir.path().join("regions.json"),
        )
        .unwrap();
        let old = read_regions(dir.path(), &carried());
        assert!(old.regions.is_empty() && old.carried.is_none());
    }

    /// The golden path: a v0.11.0 project's `regions.json` and `beats.json`, in the shape
    /// the old app wrote them.
    ///
    /// - `beats.json` is **verbatim** the committed v0.11.0 fixture
    ///   `tests/fixtures/legacy_home/.infamous-audio/projects/Demo Session/beats.json`
    ///   (`git show v0.11.0:…`).
    /// - `regions.json` is **hand-written**: no `regions.json` fixture exists at
    ///   `v0.11.0` (the file was only ever written by a running app), so this follows the
    ///   `_save` shape of `v0.11.0:src/infamous_audio/ui/regions.py:158-160` —
    ///   `json.dumps([r.model_dump() for r in regions], indent=2)` over the `Region`
    ///   model (`regions.py:35-45`), field order as in the model, palette colours from
    ///   `PALETTE` (`regions.py:14-23`) — but it is **not** what that writer produced: a
    ///   real file carries an `anchor_*` pair on every region (`create_region` and
    ///   `update_region` both go through `_validated(project, body)`, which always
    ///   returns an `Anchor`, `waveform_routes.py:672-688,779,788`) and a 16-hex-digit
    ///   `beats_fingerprint` (`sha1(…)[:16]`, `domain/regions.py:111-117`), while Verse
    ///   and Chorus here hold `null` anchors and `""`. Reading them is unaffected: the
    ///   anchors only matter when the beats cannot place a region, and both regions are
    ///   inside this grid.
    /// - Bridge's anchors (`3.25`/`9.75`) are not what `_save` would have written against
    ///   *this* `beats.json` (beat 4 → 2.5 s, beat 5 → 3.0 s): only a **re-analysis of
    ///   the grid after the region was created** explains them — the anchors still hold
    ///   the times of the older grid, and the fingerprint (16 hex digits, the length the
    ///   writer stores) is that older grid's, no longer the one in `beats.json`. That
    ///   story is exactly what this test discriminates: the beats (2.5–3.0 s) beat the
    ///   stored anchors (3.25–9.75 s), conversion path 1 beats path 2.
    #[test]
    fn a_real_v0_11_0_project_converts() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo-session");
        let old = read_regions(&fixture, &carried());
        assert_eq!(
            old.regions,
            vec![
                LegacyRegion {
                    name: "Verse".into(),
                    colour: 0, // #e57373, PALETTE[0], verbatim.
                    start_seconds: 0.5,
                    end_seconds: 2.0,
                    looping: false,
                    stem_files: vec!["drums.wav".into()],
                },
                LegacyRegion {
                    name: "Chorus".into(),
                    colour: 1,           // #64b5f6, PALETTE[1], verbatim.
                    start_seconds: 1.75, // beat 2.5 between 1.5 and 2.0.
                    end_seconds: 2.75,   // beat 4.5 between 2.5 and 3.0.
                    looping: true,
                    stem_files: vec!["drums.wav".into(), "bass.wav".into()],
                },
                LegacyRegion {
                    name: "Bridge".into(),
                    colour: 3, // #ffb74d, PALETTE[3], verbatim.
                    // The beats win over the stored anchors — stale after a re-analysis
                    // of the grid, see above: conversion path 1 beats path 2.
                    start_seconds: 2.5,
                    end_seconds: 3.0,
                    looping: false,
                    stem_files: vec![],
                },
            ]
        );
        assert!(old.skipped.is_empty(), "{:?}", old.skipped);
        assert!(old.used_beats);
        assert_eq!(old.carried.as_deref(), Some("regions.json (3 regions)"));
    }
}
