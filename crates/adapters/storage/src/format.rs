//! The serde shapes of `project.json`, format version 2.
//!
//! Format version 2 adds the regions of the project (`regions`) and the counter that hands
//! out their ids (`next_region_id`); a format version 1 file is read as a project without
//! regions, and this build always writes version 2. The shapes mirror the project's file
//! format field for field. Two rules hold for every shape:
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
///
/// Version 2 adds the regions; version 1 files (without regions) are still read.
pub const FORMAT_VERSION: u32 = 2;

/// The value of a flag that is on unless the file says otherwise.
fn yes() -> bool {
    true
}

/// The value of a counter a file that does not name it starts from.
fn one() -> u32 {
    1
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
    /// The next region id to hand out; above every region id in use.
    ///
    /// A version 1 file has no such field and is read with the counter at one; a version 2
    /// file always carries it.
    #[serde(default = "one")]
    pub next_region_id: u32,
    /// The regions, sorted by start then id; empty for a version 1 file.
    #[serde(default)]
    pub regions: Vec<RegionDto>,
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

/// One region of a project (format 2; a version 1 file has none).
///
/// JSON shape of one region:
///
/// ```json
/// { "id": 3, "name": "Chorus", "colour": 1, "start": 480000, "end": 960000, "looping": true, "stems": [1, 4] }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionDto {
    /// The id of the region; never reused.
    pub id: u32,
    /// The display name of the region.
    pub name: String,
    /// The palette colour of the region, 0…7.
    pub colour: u8,
    /// The first frame of the region.
    pub start: u64,
    /// The frame after the last frame of the region; above `start`.
    pub end: u64,
    /// Whether its export offers repetitions by default.
    #[serde(default)]
    pub looping: bool,
    /// The stems its export renders; empty means all stems.
    #[serde(default)]
    pub stems: Vec<u32>,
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
