//! The Vizia views (feature `gui`).

mod dial;
mod meter;
mod slider;
mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;

pub use dial::{Dial, DialEvent};
pub use meter::Meter;
pub use slider::{SliderEvent, SliderLabels, SliderSignals, SliderTrack, labeled_slider};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
