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
- Produces (crate-internal, used by Task 18):
  - `format::{FORMAT_VERSION: u32 = 1, ProjectFile, StemDto, MixDto, SlotDto, MasterDto, LoopDto}` (serde, `Debug, Clone, PartialEq`).
  - `convert::StateBlob { pub path: String, pub bytes: Vec<u8> }`.
  - `convert::to_file(project: &Project, app_version: &str) -> (ProjectFile, Vec<StateBlob>)`.
  - `convert::from_file(file: ProjectFile, load_state: &mut dyn FnMut(&str) -> Result<Vec<u8>, StorageError>) -> Result<Project, FormatError>`.
  - `convert::peek_version(json: &str) -> Result<u32, FormatError>`.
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
`Cargo.toml`. `src/lib.rs`: crate docs, `mod convert; mod format;` (`pub(crate)` items; Task 18 adds the
public repository). Run `cargo build -p infamous-adapter-storage` — Expected: compiles; `cargo xtask
arch-check` — Expected: green (an adapter depending on `application`, `domain`, `units`).

- [ ] **Step 2: Write the failing tests**

`src/convert.rs` containing only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::{
        ChainSection, ChainTarget, EffectKind, EffectState, LoopRegion, Project, ProjectName, StemMix, StemSource,
    };
    use infamous_units::{Db, FrameCount, SampleRate};

    fn project() -> Project {
        let mut p = Project::new(ProjectName::new("My Song").unwrap(), SampleRate(44_100));
        let kick = p
            .add_stem("kick".into(), StemSource { audio_file: Some("audio/kick.wav".into()), content_hash: Some("abc".into()) })
            .unwrap();
        p.add_stem("bass".into(), StemSource::default()).unwrap();
        p.set_mix(kick, StemMix { trim: Db(1.5), fader: Db(-6.0), pan: -0.25, mute: true, solo: false, polarity_inverted: true }).unwrap();
        let comp = p.add_slot(ChainTarget::Stem(kick, ChainSection::Insert), EffectKind("clap:com.hai-fai.infamous.compressor".into()), None).unwrap();
        p.set_slot_param(comp, "Threshold".into(), -18.0).unwrap();
        p.set_slot_param(comp, "Env/Attack".into(), 5.0).unwrap();
        p.set_slot_state(comp, Some(EffectState::new(vec![1, 2, 3, 4]))).unwrap();
        p.set_slot_bypass(comp, true).unwrap();
        p.add_slot(ChainTarget::Master, EffectKind("gain".into()), None).unwrap();
        p.set_loop(Some(LoopRegion::new(FrameCount(100), FrameCount(900)).unwrap()));
        p.set_safety_limiter(false);
        p
    }

    fn round_trip(p: &Project) -> Project {
        let (file, blobs) = to_file(p, "0.11.0");
        let json = serde_json::to_string(&file).unwrap();
        let file: ProjectFile = serde_json::from_str(&json).unwrap();
        from_file(file, &mut |path| {
            blobs.iter().find(|b| b.path == path).map(|b| b.bytes.clone()).ok_or_else(|| StorageError::Io { path: path.into(), reason: "missing".into() })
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
        assert_eq!(v["stems"][0]["insert_slots"][0]["params"]["Threshold"], -18.0);
        assert!(v["stems"][1]["audio"].is_null());
    }

    #[test]
    fn a_newer_format_is_reported_with_its_version_before_anything_else_is_read() {
        let json = r#"{"format_version": 7, "app_version": "9.9.9", "something": "entirely different"}"#;
        match peek_version(json) {
            Ok(7) => {}
            other => panic!("unexpected {other:?}"),
        }
        let err = check_supported(7, Some("9.9.9".into())).unwrap_err();
        assert!(matches!(err, FormatError::NewerFormat { found: 7, supported: 1, written_by: Some(ref v) } if v == "9.9.9"));
        assert!(check_supported(1, None).is_ok());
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
        let cases: Vec<(&str, Box<dyn Fn(&mut ProjectFile)>)> = vec![
            ("name", Box::new(|f| f.name = "a/b".into())),
            ("pan", Box::new(|f| f.stems[0].mix.pan = 7.0)),
            ("counter", Box::new(|f| f.next_stem_id = 1)),
            ("duplicate stem", Box::new(|f| f.stems[1].id = f.stems[0].id)),
            ("loop", Box::new(|f| f.r#loop = Some(LoopDto { start: 10, end: 10 }))),
            ("non-finite", Box::new(|f| f.stems[0].mix.fader_db = f32::INFINITY)),
        ];
        for (label, damage) in cases {
            let mut file = base();
            damage(&mut file);
            let (_, blobs) = to_file(&project(), "x");
            let result = from_file(file, &mut |p| Ok(blobs.iter().find(|b| b.path == p).unwrap().bytes.clone()));
            assert!(matches!(result, Err(FormatError::Invalid(_))), "{label}: {result:?}");
        }
    }

    #[test]
    fn a_missing_state_blob_is_a_state_error() {
        let (file, _) = to_file(&project(), "x");
        let result = from_file(file, &mut |p| Err(StorageError::NotFound { path: p.into() }));
        assert!(matches!(result, Err(FormatError::State(_))));
    }
}
```

(add `mod convert; mod format;` to `lib.rs`; `format.rs` is created empty for now so the crate builds
once the test module compiles.)

- [ ] **Step 3: Run to verify they fail** — `cargo test -p infamous-adapter-storage` (FAIL: compile errors, `to_file` unknown).

- [ ] **Step 4: Implement `format.rs`**

```rust
//! The serde shapes of `project.json`, format version 1.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The only format version this build reads and writes.
pub(crate) const FORMAT_VERSION: u32 = 1;

fn yes() -> bool { true }

/// `project.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ProjectFile {
    pub format_version: u32,
    #[serde(default)]
    pub app_version: Option<String>,
    pub name: String,
    pub sample_rate: u32,
    #[serde(default = "yes")]
    pub mono_pan_compensation: bool,
    pub next_stem_id: u32,
    pub next_slot_id: u32,
    #[serde(default, rename = "loop")]
    pub r#loop: Option<LoopDto>,
    pub master: MasterDto,
    pub stems: Vec<StemDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LoopDto { pub start: u64, pub end: u64 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct MasterDto {
    #[serde(default = "yes")]
    pub safety_limiter: bool,
    pub ceiling_db: f32,
    #[serde(default)]
    pub slots: Vec<SlotDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct StemDto {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub audio: Option<String>,
    #[serde(default)]
    pub content_hash: Option<String>,
    pub mix: MixDto,
    #[serde(default)]
    pub input_slots: Vec<SlotDto>,
    #[serde(default)]
    pub insert_slots: Vec<SlotDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct MixDto {
    pub trim_db: f32,
    pub fader_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    #[serde(default)]
    pub polarity_inverted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SlotDto {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub bypassed: bool,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub state_file: Option<String>,
}
```

(`serde_json` refuses to serialise non-finite floats, which is why the domain refuses them first.)

- [ ] **Step 5: Implement `convert.rs`**

```rust
//! `Project` ⇄ `ProjectFile`. Pure: no file access.

use infamous_application::StorageError;
use infamous_domain::{
    EffectKind, EffectSlot, EffectState, LoopRegion, MasterSpec, Project, ProjectName, ProjectParts, ProjectStem,
    SlotId, StemId, StemMix, StemSource,
};
use infamous_units::{Db, FrameCount, SampleRate};

use crate::format::{FORMAT_VERSION, LoopDto, MasterDto, MixDto, ProjectFile, SlotDto, StemDto};

/// A named piece of binary state to store next to `project.json`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StateBlob {
    /// Path relative to the project folder, `plugin-state/<slot>.bin`.
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Why a project file could not become a [`Project`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub(crate) enum FormatError {
    #[error("written by a newer version (format {found}, this build reads {supported})")]
    NewerFormat { found: u32, supported: u32, written_by: Option<String> },
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    State(StorageError),
}

/// Reads `format_version` without interpreting anything else.
pub(crate) fn peek_version(json: &str) -> Result<u32, FormatError> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| FormatError::Invalid(e.to_string()))?;
    value
        .get("format_version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| FormatError::Invalid("there is no format_version".into()))
}

/// Refuses a version this build does not read.
pub(crate) fn check_supported(found: u32, written_by: Option<String>) -> Result<(), FormatError> {
    if found > FORMAT_VERSION {
        Err(FormatError::NewerFormat { found, supported: FORMAT_VERSION, written_by })
    } else {
        Ok(())
    }
}

fn slot_to_dto(slot: &EffectSlot, blobs: &mut Vec<StateBlob>) -> SlotDto {
    let state_file = slot.state.as_ref().map(|state| {
        let path = format!("plugin-state/{}.bin", slot.id.0);
        blobs.push(StateBlob { path: path.clone(), bytes: state.as_bytes().to_vec() });
        path
    });
    SlotDto { id: slot.id.0, kind: slot.kind.0.clone(), bypassed: slot.bypassed, params: slot.params.clone(), state_file }
}

/// The file and the state blobs of `project`.
pub(crate) fn to_file(project: &Project, app_version: &str) -> (ProjectFile, Vec<StateBlob>) {
    let mut blobs = Vec::new();
    let master = project.master();
    let master = MasterDto {
        safety_limiter: master.safety_limiter,
        ceiling_db: master.ceiling.0,
        slots: master.slots.iter().map(|s| slot_to_dto(s, &mut blobs)).collect(),
    };
    let stems = project
        .stems()
        .iter()
        .map(|s| StemDto {
            id: s.id.0,
            name: s.name.clone(),
            audio: s.source.audio_file.clone(),
            content_hash: s.source.content_hash.clone(),
            mix: MixDto {
                trim_db: s.mix.trim.0,
                fader_db: s.mix.fader.0,
                pan: s.mix.pan,
                mute: s.mix.mute,
                solo: s.mix.solo,
                polarity_inverted: s.mix.polarity_inverted,
            },
            input_slots: s.input_slots.iter().map(|x| slot_to_dto(x, &mut blobs)).collect(),
            insert_slots: s.insert_slots.iter().map(|x| slot_to_dto(x, &mut blobs)).collect(),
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
        r#loop: project.loop_region().map(|r| LoopDto { start: r.start().0, end: r.end().0 }),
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
        Some(path) => Some(EffectState::new(load_state(path).map_err(FormatError::State)?)),
        None => None,
    };
    Ok(EffectSlot { id: SlotId(dto.id), kind: EffectKind(dto.kind), bypassed: dto.bypassed, params: dto.params, state })
}

fn finite(label: &str, value: f32) -> Result<f32, FormatError> {
    if value.is_finite() { Ok(value) } else { Err(FormatError::Invalid(format!("{label} is not a finite number"))) }
}

/// Builds the project, loading each referenced state blob through `load_state`.
pub(crate) fn from_file(
    file: ProjectFile,
    load_state: &mut dyn FnMut(&str) -> Result<Vec<u8>, StorageError>,
) -> Result<Project, FormatError> {
    check_supported(file.format_version, file.app_version.clone())?;
    let invalid = |e: &dyn std::fmt::Display| FormatError::Invalid(e.to_string());
    let name = ProjectName::new(&file.name).map_err(|e| invalid(&e))?;
    let mut stems = Vec::with_capacity(file.stems.len());
    for s in file.stems {
        let mix = StemMix {
            trim: Db(finite("trim_db", s.mix.trim_db)?),
            fader: Db(finite("fader_db", s.mix.fader_db)?),
            pan: finite("pan", s.mix.pan)?,
            mute: s.mix.mute,
            solo: s.mix.solo,
            polarity_inverted: s.mix.polarity_inverted,
        };
        let input_slots = s.input_slots.into_iter().map(|d| slot_from_dto(d, load_state)).collect::<Result<_, _>>()?;
        let insert_slots = s.insert_slots.into_iter().map(|d| slot_from_dto(d, load_state)).collect::<Result<_, _>>()?;
        stems.push(ProjectStem {
            id: StemId(s.id),
            name: s.name,
            source: StemSource { audio_file: s.audio, content_hash: s.content_hash },
            prepared: None,
            mix,
            input_slots,
            insert_slots,
        });
    }
    let master = MasterSpec {
        slots: file.master.slots.into_iter().map(|d| slot_from_dto(d, load_state)).collect::<Result<_, _>>()?,
        safety_limiter: file.master.safety_limiter,
        ceiling: Db(finite("ceiling_db", file.master.ceiling_db)?),
    };
    let loop_region = match file.r#loop {
        Some(l) => Some(LoopRegion::new(FrameCount(l.start), FrameCount(l.end)).map_err(|e| invalid(&e))?),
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
    .map_err(|e| invalid(&e))
}
```

(Keep the test module at the bottom of `convert.rs`.) The audio path strings in the file are checked
for containment by the repository when it resolves them (Task 18), not here.

- [ ] **Step 6: Run to verify they pass** — `cargo test -p infamous-adapter-storage` — Expected: 7 passed.

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A Cargo.toml Cargo.lock crates/adapters/storage
git commit -m "feat(storage): project.json format v1 with a pure mapping to the domain"
```
