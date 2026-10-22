//! The regions of the open project, as the window shows them.
//!
//! These are plain data: the views wrap them in Vizia signals. The model rebuilds the
//! list from every project the events carry ([`super::AppModel::apply`]), so a rebuild,
//! an undo and a legacy import all show the regions the project holds.

use std::collections::BTreeSet;

use infamous_domain::{Region, RegionId, StemId};
use infamous_units::FrameCount;

/// One region, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionView {
    /// The region.
    pub id: RegionId,
    /// Its name.
    pub name: String,
    /// Its palette slot `0`…`7` (the stylesheet colours the box with the class `cN`).
    pub colour: u8,
    /// Where it starts, in project frames.
    pub start: FrameCount,
    /// Where it ends, after `start`.
    pub end: FrameCount,
    /// Whether its export offers repetitions by default.
    pub looping: bool,
    /// The stems its export renders; empty means every prepared stem.
    pub stems: BTreeSet<StemId>,
}

/// Turns a domain region into the view the window shows.
pub(super) fn region_view(region: &Region) -> RegionView {
    RegionView {
        id: region.id,
        name: region.name.as_str().to_owned(),
        colour: region.colour.index(),
        start: region.span.start(),
        end: region.span.end(),
        looping: region.looping,
        stems: region.stems.clone(),
    }
}
