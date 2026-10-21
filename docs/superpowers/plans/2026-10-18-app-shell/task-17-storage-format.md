# Task 17 — `adapters/storage`: the `project.json` format v1

> Task 17 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 9 · **Can run in parallel with:** 10 · **Shared files (append conflicts possible):** root Cargo.toml

The serde DTOs for `project.json` and the pure mapping `Project` ⇄ DTO (spec section 3). No file
access here: Task 18 adds the folder repository on top. Plugin state is not in the JSON; the mapping
extracts it as named blobs (`plugin-state/<slot>.bin`) on the way out and asks a loader closure for it
on the way in.

**Files:**
- Create: `crates/adapters/storage/Cargo.toml`, `src/lib.rs`, `src/format.rs`, `src/convert.rs`
- Modify: root `Cargo.toml` (member `crates/adapters/storage`, workspace dep `infamous-adapter-storage`)

**Interfaces:**
- Consumes: `Project`, `ProjectParts`, `ProjectStem`, `StemSource`, `EffectSlot`, `EffectKind`, `EffectState`,
  `StemMix`, `MasterSpec`, `LoopRegion`, `ProjectName` (domain); `StorageError` (application).
- Produces (used by Task 18):
  - `format::{FORMAT_VERSION: u32 = 1, ProjectFile, StemDto, MixDto, SlotDto, MasterDto, LoopDto}` (serde, `Debug, Clone, PartialEq`).
  - `convert::StateBlob { pub path: String, pub bytes: Vec<u8> }`.
  - `convert::to_file(project: &Project, app_version: &str) -> (ProjectFile, Vec<StateBlob>)`.
  - `convert::from_file(file: ProjectFile, load_state: &mut dyn FnMut(&str) -> Result<Vec<u8>, StorageError>) -> Result<Project, FormatError>`.
  - `convert::peek_version(json: &str) -> Result<u32, FormatError>`.
  - `convert::peek_header(json: &str) -> Result<Header, FormatError>` (the version **and** the app that wrote the
    file, in one parse — see deviation 6).
  - `convert::check_supported(found: u32, written_by: Option<String>) -> Result<(), FormatError>`.
  - `FormatError::{NewerFormat { found: u32, supported: u32, written_by: Option<String> }, Invalid(String), State(StorageError)}`.

- [ ] **Step 1: Create the crate skeleton**

`crates/adapters/storage/Cargo.toml`:

```toml
[package]
name = "infamous-adapter-storage"
description = "Project folders on disk: project.json, plugin state, locking, autosave."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-application.workspace = true
infamous-domain.workspace = true
infamous-units.workspace = true
serde.workspace = true
serde_json.workspace = true
thiserror.workspace = true
tracing.workspace = true

[dev-dependencies]
tempfile.workspace = true

[lints]
workspace = true
```

Add the member and `infamous-adapter-storage = { path = "crates/adapters/storage" }` to the root
`Cargo.toml` (the member goes into `members` and into `default-members`, next to the other adapters).
`src/lib.rs`: crate docs and `pub mod convert; pub mod format;` — see deviation 1 for why the items are
public and not `pub(crate)`. Run `cargo build -p infamous-adapter-storage` — Expected: compiles; `cargo xtask
arch-check` — Expected: green (an adapter depending on `application`, `domain`, `units`).

`src/lib.rs`:

```rust
//! Project folders on disk: the `project.json` format and the folder repository.
//!
//! This crate owns two things:
//!
//! 1. the **format** of `project.json` (version 1, the shape of the project's file format) and
//!    the pure mapping between that file and the domain's [`infamous_domain::Project`];
//! 2. the **repository**: the folder that holds a project, its audio and its plugin state.
//!
//! The format and the mapping are pure: they read and write no file. The repository (which
//! locks a folder, writes it atomically and resolves the paths a file names) sits on top of
//! them.

pub mod convert;
pub mod format;
```

- [ ] **Step 2: Write the failing tests**

`src/convert.rs` containing only the test module below (and `src/format.rs` with the DTOs of Step 4, so
that the file names them):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{LoopDto, ProjectFile};
    use infamous_application::StorageError;
    use infamous_domain::{
        CacheKey, ChainSection, ChainTarget, Channels, EffectKind, EffectState, LoopRegion,
        PluginId, PreparedStem, Project, ProjectName, StemMix, StemSource,
    };
    use infamous_units::{Db, FrameCount, SampleRate};

    /// One way to damage a file, so that the reader is asked about it.
    type Damage = Box<dyn Fn(&mut ProjectFile)>;

    fn project() -> Project {
        let mut p = Project::new(ProjectName::new("My Song").unwrap(), SampleRate(44_100));
        let kick = p
            .add_stem(
                "kick".into(),
                StemSource {
                    audio_file: Some("audio/kick.wav".into()),
                    content_hash: Some("abc".into()),
                },
            )
            .unwrap();
        p.add_stem("bass".into(), StemSource::default()).unwrap();
        p.set_mix(
            kick,
            StemMix {
                trim: Db(1.5),
                fader: Db(-6.0),
                pan: -0.25,
                mute: true,
                solo: false,
                polarity_inverted: true,
            },
        )
        .unwrap();
        let comp = p
            .add_slot(
                ChainTarget::Stem(kick, ChainSection::Insert),
                EffectKind::clap(&PluginId("com.hai-fai.infamous.compressor".into())),
                None,
            )
            .unwrap();
        p.set_slot_param(comp, "Threshold".into(), -18.0).unwrap();
        p.set_slot_param(comp, "Env/Attack".into(), 5.0).unwrap();
        p.set_slot_state(comp, Some(EffectState::new(vec![1, 2, 3, 4])))
            .unwrap();
        p.set_slot_bypass(comp, true).unwrap();
        p.add_slot(ChainTarget::Master, EffectKind("gain".into()), None)
            .unwrap();
        p.set_loop(Some(
            LoopRegion::new(FrameCount(100), FrameCount(900)).unwrap(),
        ));
        p.set_safety_limiter(false);
        p
    }

    fn round_trip(p: &Project) -> Project {
        let (file, blobs) = to_file(p, "0.11.0");
        let json = serde_json::to_string(&file).unwrap();
        let file: ProjectFile = serde_json::from_str(&json).unwrap();
        from_file(file, &mut |path| {
            blobs
                .iter()
                .find(|b| b.path == path)
                .map(|b| b.bytes.clone())
                .ok_or_else(|| StorageError::Io {
                    path: path.into(),
                    reason: "missing".into(),
                })
        })
        .unwrap()
    }

    #[test]
    fn a_project_round_trips_exactly() {
        let p = project();
        assert_eq!(round_trip(&p), p);
    }

    #[test]
    fn plugin_state_goes_to_a_blob_named_after_the_slot_not_into_the_json() {
        let p = project();
        let (file, blobs) = to_file(&p, "0.11.0");
        assert_eq!(blobs.len(), 1);
        assert_eq!(blobs[0].path, "plugin-state/1.bin");
        assert_eq!(blobs[0].bytes, vec![1, 2, 3, 4]);
        let json = serde_json::to_string(&file).unwrap();
        assert!(json.contains("plugin-state/1.bin"));
        assert!(!json.contains("\"state\""));
    }

    #[test]
    fn the_json_carries_the_documented_fields() {
        let (file, _) = to_file(&project(), "0.11.0");
        let v: serde_json::Value = serde_json::to_value(&file).unwrap();
        assert_eq!(v["format_version"], 1);
        assert_eq!(v["app_version"], "0.11.0");
        assert_eq!(v["name"], "My Song");
        assert_eq!(v["sample_rate"], 44_100);
        assert_eq!(v["loop"]["start"], 100);
        assert_eq!(v["master"]["safety_limiter"], false);
        assert_eq!(v["stems"][0]["audio"], "audio/kick.wav");
        assert_eq!(v["stems"][0]["mix"]["fader_db"], -6.0);
        assert_eq!(
            v["stems"][0]["insert_slots"][0]["params"]["Threshold"],
            -18.0
        );
        assert_eq!(
            v["stems"][0]["insert_slots"][0]["kind"],
            "clap:com.hai-fai.infamous.compressor"
        );
        assert!(v["stems"][1]["audio"].is_null());
    }

    #[test]
    fn a_newer_format_is_reported_with_its_version_before_anything_else_is_read() {
        let json =
            r#"{"format_version": 7, "app_version": "9.9.9", "something": "entirely different"}"#;
        match peek_version(json) {
            Ok(7) => {}
            other => panic!("unexpected {other:?}"),
        }
        let err = check_supported(7, Some("9.9.9".into())).unwrap_err();
        assert!(
            matches!(err, FormatError::NewerFormat { found: 7, supported: 1, written_by: Some(ref v) } if v == "9.9.9")
        );
        assert!(check_supported(1, None).is_ok());
    }

    #[test]
    fn a_newer_format_is_refused_before_any_state_is_read() {
        let mut file = to_file(&project(), "9.9.9").0;
        file.format_version = 7;
        let mut read = false;
        let result = from_file(file, &mut |_| {
            read = true;
            Ok(Vec::new())
        });
        assert!(
            matches!(result, Err(FormatError::NewerFormat { found: 7, supported: 1, written_by: Some(ref v) }) if v == "9.9.9")
        );
        assert!(
            !read,
            "the state of a file of a newer format must not be read"
        );
    }

    #[test]
    fn missing_optional_fields_take_defaults_and_unknown_fields_are_ignored() {
        let json = r#"{
            "format_version": 1, "name": "Tiny", "sample_rate": 48000,
            "next_stem_id": 1, "next_slot_id": 1,
            "master": {"safety_limiter": true, "ceiling_db": -1.0, "slots": []},
            "stems": [], "added_by_a_future_minor_version": [1, 2, 3]
        }"#;
        let file: ProjectFile = serde_json::from_str(json).unwrap();
        let p = from_file(file, &mut |_| unreachable!("no state is referenced")).unwrap();
        assert_eq!(p.name().as_str(), "Tiny");
        assert!(p.mono_pan_compensation());
        assert_eq!(p.loop_region(), None);
    }

    #[test]
    fn damaged_content_is_invalid_not_a_panic() {
        let base = || to_file(&project(), "x").0;
        let cases: Vec<(&str, Damage)> = vec![
            ("name", Box::new(|f| f.name = "a/b".into())),
            ("pan", Box::new(|f| f.stems[0].mix.pan = 7.0)),
            ("counter", Box::new(|f| f.next_stem_id = 1)),
            (
                "duplicate stem",
                Box::new(|f| f.stems[1].id = f.stems[0].id),
            ),
            (
                "loop",
                Box::new(|f| f.r#loop = Some(LoopDto { start: 10, end: 10 })),
            ),
            (
                "non-finite",
                Box::new(|f| f.stems[0].mix.fader_db = f32::INFINITY),
            ),
        ];
        for (label, damage) in cases {
            let mut file = base();
            damage(&mut file);
            let (_, blobs) = to_file(&project(), "x");
            let result = from_file(file, &mut |p| {
                Ok(blobs.iter().find(|b| b.path == p).unwrap().bytes.clone())
            });
            assert!(
                matches!(result, Err(FormatError::Invalid(_))),
                "{label}: {result:?}"
            );
        }
    }

    #[test]
    fn the_prepared_cache_is_runtime_only_and_is_not_part_of_the_file() {
        let mut p = project();
        let id = p.stems()[0].id;
        p.set_prepared(
            id,
            PreparedStem {
                key: CacheKey("cache/kick".into()),
                channels: Channels::Stereo,
                frames: FrameCount(1_000),
            },
        )
        .unwrap();
        let (file, _) = to_file(&p, "0.11.0");
        let json = serde_json::to_string(&file).unwrap();
        assert!(
            !json.contains("cache/kick"),
            "the decoded audio is runtime state and must not be in the file"
        );
        // The file cannot hold it, so a round trip loses it: the stems are decoded again.
        let q = round_trip(&p);
        assert_eq!(q.stems()[0].prepared, None);
        assert_eq!(q.stems()[1].prepared, None);
    }

    #[test]
    fn a_missing_state_blob_is_a_state_error() {
        let (file, _) = to_file(&project(), "x");
        let result = from_file(file, &mut |p| {
            Err(StorageError::NotFound { path: p.into() })
        });
        assert!(matches!(result, Err(FormatError::State(_))));
    }

    /// A parameter that is not a finite number never reaches the engine.
    #[test]
    fn a_non_finite_parameter_is_refused_and_names_its_slot_and_parameter() {
        let mut file = to_file(&project(), "x").0;
        file.stems[0].insert_slots[0]
            .params
            .insert("Threshold".into(), f32::INFINITY);
        let result = from_file(file, &mut |_| Ok(Vec::new()));
        match result {
            Err(FormatError::Invalid(reason)) => {
                assert!(reason.contains("Threshold"), "{reason}");
                assert!(reason.contains("slot 1"), "{reason}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A file may say `1e39`, which is a finite number in JSON and an infinity in `f32`.
    #[test]
    fn a_parameter_that_overflows_into_an_infinity_is_refused() {
        let json = r#"{
            "format_version": 1, "name": "Tiny", "sample_rate": 48000,
            "next_stem_id": 1, "next_slot_id": 2,
            "master": {"safety_limiter": true, "ceiling_db": -1.0, "slots": []},
            "stems": [{
                "id": 1, "name": "kick", "mix": {"trim_db": 0.0, "fader_db": 0.0, "pan": 0.0, "mute": false, "solo": false},
                "insert_slots": [{"id": 1, "kind": "gain", "params": {"db": 1e39}}]
            }]
        }"#;
        let file: ProjectFile = serde_json::from_str(json).unwrap();
        let result = from_file(file, &mut |_| Ok(Vec::new()));
        match result {
            Err(FormatError::Invalid(reason)) => {
                assert!(reason.contains("db"), "{reason}");
                assert!(reason.contains("slot 1"), "{reason}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A parameter that is not a number at all is not a project file.
    #[test]
    fn a_parameter_that_is_null_is_refused() {
        let json = r#"{
            "format_version": 1, "name": "Tiny", "sample_rate": 48000,
            "next_stem_id": 1, "next_slot_id": 2,
            "master": {"safety_limiter": true, "ceiling_db": -1.0, "slots": []},
            "stems": [{
                "id": 1, "name": "kick", "mix": {"trim_db": 0.0, "fader_db": 0.0, "pan": 0.0, "mute": false, "solo": false},
                "insert_slots": [{"id": 1, "kind": "gain", "params": {"db": null}}]
            }]
        }"#;
        assert!(
            serde_json::from_str::<ProjectFile>(json).is_err(),
            "a parameter that is not a number is not a project file"
        );
    }

    /// A rate of zero would divide by zero when a frame count becomes a time.
    #[test]
    fn a_sample_rate_of_zero_is_refused() {
        let mut file = to_file(&project(), "x").0;
        file.sample_rate = 0;
        let result = from_file(file, &mut |_| Ok(Vec::new()));
        match result {
            Err(FormatError::Invalid(reason)) => {
                assert!(reason.contains("sample rate"), "{reason}")
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A rate nobody records at is refused as well.
    #[test]
    fn an_implausible_sample_rate_is_refused() {
        for rate in [1, 7_999, 768_001, 4_000_000_000] {
            let mut file = to_file(&project(), "x").0;
            file.sample_rate = rate;
            let result = from_file(file, &mut |_| Ok(Vec::new()));
            assert!(
                matches!(result, Err(FormatError::Invalid(_))),
                "rate {rate} was accepted"
            );
        }
    }

    /// A file of format zero predates this format and is not read.
    #[test]
    fn a_format_version_of_zero_is_refused() {
        let err = check_supported(0, Some("0.10.0".into())).unwrap_err();
        assert!(
            matches!(err, FormatError::NewerFormat { found: 0, supported: 1, written_by: Some(ref v) } if v == "0.10.0"),
            "{err:?}"
        );
        assert!(err.to_string().contains("1"), "{err}");
        let mut file = to_file(&project(), "x").0;
        file.format_version = 0;
        assert!(matches!(
            from_file(file, &mut |_| Ok(Vec::new())),
            Err(FormatError::NewerFormat { found: 0, .. })
        ));
    }

    /// A ceiling the limiter cannot work with is refused.
    #[test]
    fn a_master_ceiling_the_limiter_cannot_use_is_refused() {
        let mut file = to_file(&project(), "x").0;
        file.master.ceiling_db = 1e30;
        let result = from_file(file, &mut |_| Ok(Vec::new()));
        match result {
            Err(FormatError::Invalid(reason)) => assert!(reason.contains("ceiling"), "{reason}"),
            other => panic!("unexpected {other:?}"),
        }
    }
}
```

- [ ] **Step 3: Run to verify they fail** — `cargo test -p infamous-adapter-storage` (FAIL: compile errors, `to_file` unknown).

- [ ] **Step 4: Implement `format.rs`**

```rust
//! The serde shapes of `project.json`, format version 1.
//!
//! The shapes mirror the project's file format field for field. Two rules hold for every shape:
//!
//! * a **missing optional field takes its default** (a missing `mono_pan_compensation` means
//!   `true`, a missing `loop` means no loop, a missing `params` means no parameter);
//! * an **unknown field is ignored**, so a file written by a later minor version of the app still
//!   opens.
//!
//! The state of a plugin is not in the JSON: a slot names the file its state lives in
//! (`state_file`) and the bytes themselves are stored beside `project.json`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The only format version this build reads and writes.
pub const FORMAT_VERSION: u32 = 1;

/// The value of a flag that is on unless the file says otherwise.
fn yes() -> bool {
    true
}

/// `project.json`: the whole project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    /// The version of the format; see [`FORMAT_VERSION`].
    pub format_version: u32,
    /// The version of the app that wrote the file, when it says.
    #[serde(default)]
    pub app_version: Option<String>,
    /// The name of the project.
    pub name: String,
    /// The sample rate of the project, in hertz.
    pub sample_rate: u32,
    /// Whether a mono stem gets the pan compensation.
    #[serde(default = "yes")]
    pub mono_pan_compensation: bool,
    /// The next stem id to hand out; above every stem id in use.
    pub next_stem_id: u32,
    /// The next effect slot id to hand out; above every slot id in use.
    pub next_slot_id: u32,
    /// The loop region, in project frames.
    #[serde(default, rename = "loop")]
    pub r#loop: Option<LoopDto>,
    /// The master section.
    pub master: MasterDto,
    /// The stems, in ascending id order.
    pub stems: Vec<StemDto>,
}

/// The loop region of a project, in project frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoopDto {
    /// The first frame of the loop.
    pub start: u64,
    /// The frame after the last frame of the loop.
    pub end: u64,
}

/// The master section of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterDto {
    /// Whether the true-peak safety limiter is on.
    #[serde(default = "yes")]
    pub safety_limiter: bool,
    /// The ceiling of the safety limiter, in decibels.
    pub ceiling_db: f32,
    /// The effects on the master chain.
    #[serde(default)]
    pub slots: Vec<SlotDto>,
}

/// One stem of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StemDto {
    /// The id of the stem; never reused.
    pub id: u32,
    /// The display name of the stem.
    pub name: String,
    /// The path of the audio file, relative to the project folder.
    #[serde(default)]
    pub audio: Option<String>,
    /// The content hash of that file.
    #[serde(default)]
    pub content_hash: Option<String>,
    /// The mixer state of the stem.
    pub mix: MixDto,
    /// The effects before the inserts.
    #[serde(default)]
    pub input_slots: Vec<SlotDto>,
    /// The effects of the insert chain.
    #[serde(default)]
    pub insert_slots: Vec<SlotDto>,
}

/// The mixer state of one stem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixDto {
    /// The gain before the chain, in decibels.
    pub trim_db: f32,
    /// The gain after the chain, in decibels.
    pub fader_db: f32,
    /// The pan, −1 (left) to +1 (right).
    pub pan: f32,
    /// Whether the stem is silenced.
    pub mute: bool,
    /// Whether the stem is soloed.
    pub solo: bool,
    /// Whether the polarity is inverted at the trim stage.
    #[serde(default)]
    pub polarity_inverted: bool,
}

/// One effect slot of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotDto {
    /// The id of the slot; unique across the whole project and never reused.
    pub id: u32,
    /// The effect to instantiate: a built-in name (`gain`) or `clap:<plugin id>`.
    pub kind: String,
    /// Whether the slot is skipped.
    #[serde(default)]
    pub bypassed: bool,
    /// The parameters of the effect, keyed by its plain parameter name.
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    /// The file the state of the effect lives in, relative to the project folder.
    #[serde(default)]
    pub state_file: Option<String>,
}
```

(`serde_json` refuses to serialise non-finite floats, which is why the domain refuses them first.)

- [ ] **Step 5: Implement `convert.rs`**

```rust
//! `Project` ⇄ `ProjectFile`. Pure: no file access.
//!
//! The mapping is total in both directions: every project the domain can hold is written, and
//! every file that passes the checks below becomes a project. A file that is damaged does not
//! become a panic but a [`FormatError`] that says what is wrong with it.
//!
//! The state of a plugin is not in the JSON. On the way out it is extracted as named blobs
//! (`plugin-state/<slot>.bin`); on the way in it is fetched through a loader closure, which is
//! the only thing that touches the disk. The repository (Task 18) owns that closure and checks
//! that the path it is given stays inside the project folder.

use std::collections::BTreeMap;

use infamous_application::StorageError;
use infamous_domain::{
    EffectKind, EffectSlot, EffectState, LoopRegion, MasterSpec, Project, ProjectName,
    ProjectParts, ProjectStem, SlotId, StemId, StemMix, StemSource,
};
use infamous_units::{Db, FrameCount, SampleRate};

use crate::format::{FORMAT_VERSION, LoopDto, MasterDto, MixDto, ProjectFile, SlotDto, StemDto};

/// A named piece of binary state to store next to `project.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct StateBlob {
    /// Path relative to the project folder, `plugin-state/<slot>.bin`.
    pub path: String,
    /// The bytes of the state.
    pub bytes: Vec<u8>,
}

/// Why a project file could not become a [`Project`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FormatError {
    /// The file carries a format version this build does not read: a newer one, or none at all.
    #[error(
        "this build reads format {supported}, but the file claims format {found} (written by {written_by:?})"
    )]
    NewerFormat {
        /// The format version the file carries.
        found: u32,
        /// The newest format version this build understands.
        supported: u32,
        /// What wrote the file, when the file says.
        written_by: Option<String>,
    },
    /// The file is damaged: it says something the domain refuses.
    #[error("{0}")]
    Invalid(String),
    /// The state of an effect could not be read.
    #[error("{0}")]
    State(StorageError),
}

/// The header of a project file: what a reader needs before it interprets anything else.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    /// The version of the format the file carries.
    pub format_version: u32,
    /// The version of the app that wrote the file, when the file says.
    pub app_version: Option<String>,
}

/// Reads the header of a project file without interpreting anything else.
///
/// This is what a reader does first: a file of a newer format is refused before a single field
/// of it is believed, and before any file it names is read.
pub fn peek_header(json: &str) -> Result<Header, FormatError> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| FormatError::Invalid(e.to_string()))?;
    let format_version = value
        .get("format_version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| FormatError::Invalid("there is no format_version".into()))?;
    let app_version = value
        .get("app_version")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    Ok(Header {
        format_version,
        app_version,
    })
}

/// Reads the format version of a project file without interpreting anything else.
pub fn peek_version(json: &str) -> Result<u32, FormatError> {
    peek_header(json).map(|header| header.format_version)
}

/// Refuses a format version this build does not read.
///
/// A version above [`FORMAT_VERSION`] was written by a newer build; a version of zero predates
/// this format altogether. Both are refused with the same typed error, whose message names the
/// version this build reads.
pub fn check_supported(found: u32, written_by: Option<String>) -> Result<(), FormatError> {
    if found == 0 || found > FORMAT_VERSION {
        Err(FormatError::NewerFormat {
            found,
            supported: FORMAT_VERSION,
            written_by,
        })
    } else {
        Ok(())
    }
}

/// The lowest sample rate a project file may claim, in hertz.
const MIN_SAMPLE_RATE: u32 = 8_000;

/// The highest sample rate a project file may claim, in hertz.
const MAX_SAMPLE_RATE: u32 = 768_000;

/// The path of the state file of the effect in `slot`.
fn state_path(slot: &EffectSlot) -> String {
    format!("plugin-state/{}.bin", slot.id.0)
}

fn slot_to_dto(slot: &EffectSlot, blobs: &mut Vec<StateBlob>) -> SlotDto {
    let state_file = slot.state.as_ref().map(|state| {
        let path = state_path(slot);
        blobs.push(StateBlob {
            path: path.clone(),
            bytes: state.as_bytes().to_vec(),
        });
        path
    });
    SlotDto {
        id: slot.id.0,
        kind: slot.kind.0.clone(),
        bypassed: slot.bypassed,
        params: slot.params.clone(),
        state_file,
    }
}

/// The file and the state blobs of `project`.
///
/// The plugin state is not in the file: it is returned as blobs, one per effect that has a
/// state. The caller writes them beside `project.json`.
pub fn to_file(project: &Project, app_version: &str) -> (ProjectFile, Vec<StateBlob>) {
    let mut blobs = Vec::new();
    let master = project.master();
    let master = MasterDto {
        safety_limiter: master.safety_limiter,
        ceiling_db: master.ceiling.0,
        slots: master
            .slots
            .iter()
            .map(|slot| slot_to_dto(slot, &mut blobs))
            .collect(),
    };
    let stems = project
        .stems()
        .iter()
        .map(|stem| StemDto {
            id: stem.id.0,
            name: stem.name.clone(),
            audio: stem.source.audio_file.clone(),
            content_hash: stem.source.content_hash.clone(),
            mix: MixDto {
                trim_db: stem.mix.trim.0,
                fader_db: stem.mix.fader.0,
                pan: stem.mix.pan,
                mute: stem.mix.mute,
                solo: stem.mix.solo,
                polarity_inverted: stem.mix.polarity_inverted,
            },
            input_slots: stem
                .input_slots
                .iter()
                .map(|slot| slot_to_dto(slot, &mut blobs))
                .collect(),
            insert_slots: stem
                .insert_slots
                .iter()
                .map(|slot| slot_to_dto(slot, &mut blobs))
                .collect(),
        })
        .collect();
    let parts = project.parts();
    let file = ProjectFile {
        format_version: FORMAT_VERSION,
        app_version: Some(app_version.to_owned()),
        name: project.name().as_str().to_owned(),
        sample_rate: project.sample_rate().0,
        mono_pan_compensation: project.mono_pan_compensation(),
        next_stem_id: parts.next_stem_id,
        next_slot_id: parts.next_slot_id,
        r#loop: project.loop_region().map(|region| LoopDto {
            start: region.start().0,
            end: region.end().0,
        }),
        master,
        stems,
    };
    (file, blobs)
}

fn slot_from_dto(
    dto: SlotDto,
    load_state: &mut dyn FnMut(&str) -> Result<Vec<u8>, StorageError>,
) -> Result<EffectSlot, FormatError> {
    let state = match &dto.state_file {
        Some(path) => Some(EffectState::new(
            load_state(path).map_err(FormatError::State)?,
        )),
        None => None,
    };
    // A parameter is a number the engine puts into a plugin: the domain refuses a value that is
    // not finite (`Project::set_slot_param`), and a file must not get around that rule.
    let mut params = BTreeMap::new();
    for (name, value) in dto.params {
        if !value.is_finite() {
            return Err(FormatError::Invalid(format!(
                "the parameter {name:?} of the effect slot {} is not a finite number",
                dto.id
            )));
        }
        params.insert(name, value);
    }
    Ok(EffectSlot {
        id: SlotId(dto.id),
        kind: EffectKind(dto.kind),
        bypassed: dto.bypassed,
        params,
        state,
    })
}

fn finite(label: &str, value: f32) -> Result<f32, FormatError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(FormatError::Invalid(format!(
            "{label} is not a finite number"
        )))
    }
}

/// Builds the project, loading each referenced state blob through `load_state`.
///
/// `load_state` is given the path the file names and returns the bytes of that state; it is the
/// only thing that touches the disk, so the repository can check every path it is given. A
/// file of a newer format is refused before a single state is read.
pub fn from_file(
    file: ProjectFile,
    load_state: &mut dyn FnMut(&str) -> Result<Vec<u8>, StorageError>,
) -> Result<Project, FormatError> {
    check_supported(file.format_version, file.app_version.clone())?;
    if file.sample_rate < MIN_SAMPLE_RATE || file.sample_rate > MAX_SAMPLE_RATE {
        return Err(FormatError::Invalid(format!(
            "the sample rate {} is not a rate a project can use ({MIN_SAMPLE_RATE}…{MAX_SAMPLE_RATE} Hz)",
            file.sample_rate
        )));
    }
    let name = ProjectName::new(&file.name).map_err(|e| FormatError::Invalid(e.to_string()))?;
    let mut stems = Vec::with_capacity(file.stems.len());
    for stem in file.stems {
        let mix = StemMix {
            trim: Db(finite("trim_db", stem.mix.trim_db)?),
            fader: Db(finite("fader_db", stem.mix.fader_db)?),
            pan: finite("pan", stem.mix.pan)?,
            mute: stem.mix.mute,
            solo: stem.mix.solo,
            polarity_inverted: stem.mix.polarity_inverted,
        };
        let mut input_slots = Vec::with_capacity(stem.input_slots.len());
        for slot in stem.input_slots {
            input_slots.push(slot_from_dto(slot, &mut *load_state)?);
        }
        let mut insert_slots = Vec::with_capacity(stem.insert_slots.len());
        for slot in stem.insert_slots {
            insert_slots.push(slot_from_dto(slot, &mut *load_state)?);
        }
        stems.push(ProjectStem {
            id: StemId(stem.id),
            name: stem.name,
            source: StemSource {
                audio_file: stem.audio,
                content_hash: stem.content_hash,
            },
            // The decoded audio is runtime state: the file cannot hold it, so the stems are
            // decoded again after a load.
            prepared: None,
            mix,
            input_slots,
            insert_slots,
        });
    }
    let mut master_slots = Vec::with_capacity(file.master.slots.len());
    for slot in file.master.slots {
        master_slots.push(slot_from_dto(slot, &mut *load_state)?);
    }
    let master = MasterSpec {
        slots: master_slots,
        safety_limiter: file.master.safety_limiter,
        ceiling: Db(finite("ceiling_db", file.master.ceiling_db)?),
    };
    let loop_region = match file.r#loop {
        Some(region) => Some(
            LoopRegion::new(FrameCount(region.start), FrameCount(region.end))
                .map_err(|e| FormatError::Invalid(e.to_string()))?,
        ),
        None => None,
    };
    Project::restore(ProjectParts {
        name,
        sample_rate: SampleRate(file.sample_rate),
        mono_pan_compensation: file.mono_pan_compensation,
        stems,
        master,
        loop_region,
        next_stem_id: file.next_stem_id,
        next_slot_id: file.next_slot_id,
    })
    .map_err(|e| FormatError::Invalid(e.to_string()))
}
```

- [ ] **Step 6: Run to verify they pass** — `cargo test -p infamous-adapter-storage` — Expected: 16 passed (the mapping tests; the
repository of Task 18 adds its own).

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A Cargo.toml Cargo.lock crates/adapters/storage
git commit -m "feat(storage): project.json format v1 with a pure mapping to the domain"
```

## Deviations from the plan (Task 17, 2026-10-20)

The plan's snippets were written against an older domain and an older compiler. Everything below
was changed to keep the *intent*; the snippets above are the code that is in the tree.

1. **The format items are public, not `pub(crate)`.** The plan made every item crate-internal
   ("Task 18 adds the public repository"). In this commit nothing uses them yet, so `pub(crate)`
   items are dead code and `cargo clippy --all-targets -- -D warnings` fails on `dead_code`.
   `format` and `convert` are therefore public modules with documented public items; Task 18 uses
   them as they are.
2. **`matches!` with a guard inside parentheses is a *guard pattern* (RFC 3637), which is unstable
   in Rust 1.99.** The plan's `matches!(result, Err(FormatError::NewerFormat { … }) if v == "9.9.9")`
   puts the `if` **inside** the `Err(…)` parentheses, which the 1.99 parser reads as the new
   guard-pattern syntax and refuses with `error[E0658]: guard patterns are experimental`. The
   parenthesis is closed before the `if`, which makes it an ordinary match guard:
   `matches!(result, Err(FormatError::NewerFormat { … }) if v == "9.9.9")`.
3. **`clippy::type_complexity`.** The plan's `Vec<(&str, Box<dyn Fn(&mut ProjectFile)>)>` trips the
   lint; the test module now has `type Damage = Box<dyn Fn(&mut ProjectFile)>;`.
4. **`EffectKind::clap(&PluginId(…))` instead of the literal `EffectKind("clap:…")`.** The same
   string, but the domain owns the prefix (`infamous_domain::CLAP_KIND_PREFIX`), so the test does
   not repeat it. The test asserts the stored string, so the format is still pinned.
5. **`FormatError::NewerFormat` names the app that wrote the file.** The plan's message
   ("written by a newer version (format {found}, this build reads {supported})") leaves
   `written_by` out of the text, but review focus 2 wants the error to name the version *and* the
   app. The message is now "this build reads format {supported}, but the file is format {found}
   (written by {written_by:?})", the wording of `StorageError::NewerFormat`.
6. **`peek_header` was added.** `peek_version` cannot give the reader the app version without a
   second parse of the same text, and the reader needs both *before* it interprets anything else.
   `peek_header` reads both in one pass; `peek_version` is kept as the plan has it.
7. **Two tests were added** (9 instead of 7):
   `a_newer_format_is_refused_before_any_state_is_read` (review focus 2: the version is refused
   before any state blob is read) and `the_prepared_cache_is_runtime_only_and_is_not_part_of_the_file`.
8. **The round trip and the prepared cache.** `Project` → DTO → `Project` is lossless for everything
   the format can hold. The one exception is the *decoded audio* of a stem (its cache key, its
   channels and its length): it is runtime state, the format has no field for it (spec section 3),
   so the round trip loses it and the stems are decoded again after a load. The plan's
   `a_project_round_trips_exactly` holds because its project has no prepared stem; the new test
   pins the exception.
9. **The domain API was as the plan's snippets expect** — `Project::new` returns a `Project`,
   `add_stem`/`set_mix`/`add_slot`/`set_slot_param`/`set_slot_state`/`set_slot_bypass` return
   `Result`, `set_loop`/`set_safety_limiter` are plain setters, `Project::restore` returns
   `Result<Project, ProjectError>`, `ProjectParts` has the eight fields the plan lists, and
   `MasterSpec`/`EffectSlot`/`EffectState`/`LoopRegion` have the shapes the plan uses. The one
   thing that moved is the construction of the plugin kind (deviation 4).
10. **The error does not name the file — the repository does.** This task is pure: it knows no
    path. Task 18 wraps a `FormatError::NewerFormat` into `StorageError::NewerFormat` and an
    `Invalid`/`State` into `StorageError::Unreadable { path, reason }`, which names the file.
    The same task owns the containment check (`resolve_inside`) that keeps a path a file names
    inside the project folder.

## Review findings (wave A) and what they changed

The review of the wave-A round found that a damaged project file could still carry a value the
engine cannot use. The fixes:

1. **A parameter that is not a finite number is refused.** `slot_from_dto` copied the parameters of
   a slot as they were, so a file that says `1e39` (a finite number in JSON, an infinity in `f32`)
   put an infinity into the project — while the domain's own rule (`Project::set_slot_param` →
   `ProjectError::NonFiniteValue`) says that a parameter is always finite. Every parameter is now
   checked, and the error names the slot and the parameter:
   `the parameter "Threshold" of the effect slot 1 is not a finite number`. The tests are
   `a_non_finite_parameter_is_refused_and_names_its_slot_and_parameter`,
   `a_parameter_that_overflows_into_an_infinity_is_refused` (the `1e39` case) and
   `a_parameter_that_is_null_is_refused` (a parameter that is not a number at all is not a project
   file).
2. **A sample rate of zero is refused.** `SampleRate` (`crates/units`) has no rule of its own, so
   the mapping refuses a rate outside 8 000…768 000 Hz — zero included, since a frame count
   becomes a time by dividing by it. The tests are `a_sample_rate_of_zero_is_refused` and
   `an_implausible_sample_rate_is_refused`.
3. **A format version of zero is refused.** `check_supported` only refused a version *above* the
   one this build reads; a file of format zero predates the format and was read as version 1. It is
   refused now with the same typed error (`FormatError::NewerFormat`, which the repository turns
   into `StorageError::NewerFormat`); the message names the version this build reads. The test is
   `a_format_version_of_zero_is_refused`.
4. **The ceiling of the master limiter has a range, and the rule is in the domain.** `Db(1e30)`
   has an infinite linear gain, so the limiter's ceiling was meaningless. The rule belongs to the
   *project*, not to the file: the domain is the last gate before the engine, so the range is
   checked in `GraphSpec::validate` (`crates/domain/src/graph.rs`), with the same −12…0 dBFS the
   export ceiling uses (`crates/domain/src/settings.rs`). A file that carries a ceiling outside the
   range is refused by `Project::restore` and comes back as a `FormatError::Invalid`. The domain
   gained `GraphError::CeilingOutOfRange` and the constants `MIN_MASTER_CEILING` and
   `MAX_MASTER_CEILING`.
5. **The crate doc names what the crate holds.** It promised "two things" while the crate was
   still the format and the mapping alone; the repository (Task 18) has landed since, so the doc
   lists the three things the crate owns.
6. **`tracing` is used.** The dependency was declared but never used, while the shared constraints
   say that adapters log. The repository now logs a refused project file (with its path) and a
   folder that is locked by another instance.
