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

use std::collections::{BTreeMap, BTreeSet};

use infamous_application::StorageError;
use infamous_domain::{
    EffectKind, EffectSlot, EffectState, LoopRegion, MAX_REGIONS, MasterSpec, Project, ProjectName,
    ProjectParts, ProjectStem, Region, RegionColour, RegionId, RegionName, RegionSpan, SlotId,
    StemId, StemMix, StemSource,
};
use infamous_units::{Db, FrameCount, SampleRate};

use crate::format::{
    FORMAT_VERSION, LoopDto, MasterDto, MixDto, ProjectFile, RegionDto, SlotDto, StemDto,
};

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
/// The file is always format version 2 and always carries the project's regions (a version
/// 1 file could not hold them). The plugin state is not in the file: it is returned as
/// blobs, one per effect that has a state. The caller writes them beside `project.json`.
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
        next_region_id: parts.next_region_id,
        regions: parts
            .regions
            .iter()
            .map(|region| RegionDto {
                id: region.id.0,
                name: region.name.as_str().to_owned(),
                colour: region.colour.index(),
                start: region.span.start().0,
                end: region.span.end().0,
                looping: region.looping,
                stems: region.stems.iter().map(|stem| stem.0).collect(),
            })
            .collect(),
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
    // The shape of the project — how many stems and slots it holds, and whether their ids
    // are unique — is checked before a single state blob is read: a file that claims more
    // than a project may hold must not make the app read gigabytes of state first. The
    // loader of that check reads nothing at all.
    let shape = parts_of(&file, &mut |_| Ok(Vec::new()))?;
    Project::restore(shape).map_err(|e| FormatError::Invalid(e.to_string()))?;
    // The file is within its limits: now the state it names is read.
    let parts = parts_of(&file, &mut *load_state)?;
    Project::restore(parts).map_err(|e| FormatError::Invalid(e.to_string()))
}

/// The parts of the project the file describes.
///
/// The state of the effects is read through `load_state`, the only thing that touches the
/// disk.
fn parts_of(
    file: &ProjectFile,
    load_state: &mut dyn FnMut(&str) -> Result<Vec<u8>, StorageError>,
) -> Result<ProjectParts, FormatError> {
    let name = ProjectName::new(&file.name).map_err(|e| FormatError::Invalid(e.to_string()))?;
    let mut stems = Vec::with_capacity(file.stems.len());
    let mut known_stems = BTreeSet::new();
    for stem in &file.stems {
        let mix = StemMix {
            trim: Db(finite("trim_db", stem.mix.trim_db)?),
            fader: Db(finite("fader_db", stem.mix.fader_db)?),
            pan: finite("pan", stem.mix.pan)?,
            mute: stem.mix.mute,
            solo: stem.mix.solo,
            polarity_inverted: stem.mix.polarity_inverted,
        };
        let mut input_slots = Vec::with_capacity(stem.input_slots.len());
        for slot in &stem.input_slots {
            input_slots.push(slot_from_dto(slot.clone(), &mut *load_state)?);
        }
        let mut insert_slots = Vec::with_capacity(stem.insert_slots.len());
        for slot in &stem.insert_slots {
            insert_slots.push(slot_from_dto(slot.clone(), &mut *load_state)?);
        }
        stems.push(ProjectStem {
            id: StemId(stem.id),
            name: stem.name.clone(),
            source: StemSource {
                audio_file: stem.audio.clone(),
                content_hash: stem.content_hash.clone(),
            },
            // The decoded audio is runtime state: the file cannot hold it, so the stems are
            // decoded again after a load.
            prepared: None,
            mix,
            input_slots,
            insert_slots,
        });
        known_stems.insert(StemId(stem.id));
    }
    let mut master_slots = Vec::with_capacity(file.master.slots.len());
    for slot in &file.master.slots {
        master_slots.push(slot_from_dto(slot.clone(), &mut *load_state)?);
    }
    let master = MasterSpec {
        slots: master_slots,
        safety_limiter: file.master.safety_limiter,
        ceiling: Db(finite("ceiling_db", file.master.ceiling_db)?),
    };
    let loop_region = match &file.r#loop {
        Some(region) => Some(
            LoopRegion::new(FrameCount(region.start), FrameCount(region.end))
                .map_err(|e| FormatError::Invalid(e.to_string()))?,
        ),
        None => None,
    };
    // The regions are rebuilt with the domain's own checks: a span that does not end after
    // it starts, a name or colour out of rule and a stem that no longer exists make the
    // file damaged. Order, duplicate ids and the counter are checked by `Project::restore`.
    let invalid = |e: &dyn std::fmt::Display| FormatError::Invalid(e.to_string());
    let mut regions = Vec::with_capacity(file.regions.len().min(MAX_REGIONS));
    for dto in &file.regions {
        let stems: BTreeSet<StemId> = dto.stems.iter().copied().map(StemId).collect();
        if let Some(unknown) = stems.iter().find(|stem| !known_stems.contains(stem)) {
            return Err(FormatError::Invalid(format!(
                "region {} names unknown stem {}",
                dto.id, unknown.0
            )));
        }
        regions.push(Region {
            id: RegionId(dto.id),
            name: RegionName::new(&dto.name).map_err(|e| invalid(&e))?,
            colour: RegionColour::new(dto.colour).map_err(|e| invalid(&e))?,
            span: RegionSpan::new(FrameCount(dto.start), FrameCount(dto.end))
                .map_err(|e| invalid(&e))?,
            looping: dto.looping,
            stems,
        });
    }
    Ok(ProjectParts {
        name,
        sample_rate: SampleRate(file.sample_rate),
        mono_pan_compensation: file.mono_pan_compensation,
        stems,
        master,
        loop_region,
        next_stem_id: file.next_stem_id,
        next_slot_id: file.next_slot_id,
        // A version 1 file holds neither field: it is read as a project without regions,
        // its counter starting at one.
        next_region_id: file.next_region_id,
        regions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{LoopDto, ProjectFile, SlotDto};
    use infamous_application::StorageError;
    use infamous_domain::{
        CacheKey, ChainSection, ChainTarget, Channels, EffectKind, EffectState, LoopRegion,
        PluginId, PreparedStem, Project, ProjectName, RegionColour, RegionSpan, StemMix,
        StemSource,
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
        assert_eq!(v["format_version"], 2);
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
            matches!(err, FormatError::NewerFormat { found: 7, supported: 2, written_by: Some(ref v) } if v == "9.9.9")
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
            matches!(result, Err(FormatError::NewerFormat { found: 7, supported: 2, written_by: Some(ref v) }) if v == "9.9.9")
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

    /// A file that claims more slots than a project may hold is refused before a single
    /// state blob is read: a crafted file must not make the app read gigabytes first.
    #[test]
    fn a_file_with_too_many_slots_is_refused_before_any_state_is_read() {
        let mut file = to_file(&project(), "x").0;
        // Nine insert slots: the limit is eight.
        file.stems[0].insert_slots = (1..=9)
            .map(|id| SlotDto {
                id,
                kind: "gain".into(),
                bypassed: false,
                params: BTreeMap::new(),
                state_file: Some(format!("plugin-state/{id}.bin")),
            })
            .collect();
        let mut read = false;
        let result = from_file(file, &mut |_| {
            read = true;
            Ok(Vec::new())
        });
        match result {
            Err(FormatError::Invalid(reason)) => {
                assert!(reason.contains("too many insert slots"), "{reason}");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(
            !read,
            "the state of a file that is too big must not be read"
        );
    }

    /// The stems of a project are limited as well, and the limit is checked before the
    /// state is read.
    #[test]
    fn a_file_with_too_many_stems_is_refused_before_any_state_is_read() {
        let mut file = to_file(&project(), "x").0;
        let stem = file.stems[0].clone();
        file.stems = (1..=65)
            .map(|id| {
                let mut stem = stem.clone();
                stem.id = id;
                stem
            })
            .collect();
        let mut read = false;
        let result = from_file(file, &mut |_| {
            read = true;
            Ok(Vec::new())
        });
        match result {
            Err(FormatError::Invalid(reason)) => {
                assert!(reason.contains("too many stems"), "{reason}");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(
            !read,
            "the state of a file that is too big must not be read"
        );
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
            matches!(err, FormatError::NewerFormat { found: 0, supported: 2, written_by: Some(ref v) } if v == "0.10.0"),
            "{err:?}"
        );
        assert!(err.to_string().contains("2"), "{err}");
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

    /// A project with two regions, one of them renamed, coloured, looping and bound to a stem.
    fn with_regions() -> Project {
        let mut p = project();
        let id = p
            .add_region(RegionSpan::new(FrameCount(10), FrameCount(20)).unwrap())
            .unwrap();
        p.rename_region(id, "Chorus").unwrap();
        p.set_region_colour(id, RegionColour::new(6).unwrap())
            .unwrap();
        p.set_region_looping(id, true).unwrap();
        let stem = p.stems()[0].id;
        p.set_region_stems(id, std::collections::BTreeSet::from([stem]))
            .unwrap();
        p.add_region(RegionSpan::new(FrameCount(0), FrameCount(5)).unwrap())
            .unwrap();
        p
    }

    #[test]
    fn regions_round_trip_exactly() {
        let p = with_regions();
        assert_eq!(round_trip(&p).regions(), p.regions());
        assert_eq!(
            round_trip(&p).parts().next_region_id,
            p.parts().next_region_id
        );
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
        let p = from_file(file, &mut |_| unreachable!("a v1 file references no state")).unwrap();
        assert!(p.regions().is_empty());
        assert_eq!(p.parts().next_region_id, 1);
    }

    #[test]
    fn a_version_three_file_is_refused() {
        assert!(matches!(
            check_supported(3, None),
            Err(FormatError::NewerFormat {
                found: 3,
                supported: 2,
                ..
            })
        ));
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
            assert!(matches!(
                from_file(file, &mut |_| unreachable!("no state is referenced")),
                Err(FormatError::Invalid(_))
            ));
        }
    }
}
