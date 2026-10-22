//! The Vizia views (feature `gui`).

mod dial;
mod fonts;
mod layout;
mod meter;
mod panel;
mod playhead;
mod region_bar;
mod ruler;
mod selector;
mod slider;
mod sync;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod text_field;
mod theme;
mod timeline_event;
mod toggle;
mod waveform;

/// The Vizia backend types the exported harness hands out (`Harness::backend`,
/// `IntoNode::accesskit_id`), re-exported for the same reason.
pub use vizia_core::backend;
/// The Vizia prelude, re-exported so a downstream crate can drive the exported test
/// harness (`gui::testing::Harness`) without taking a direct dependency on `vizia_core`:
/// the harness speaks in Vizia types (`Context`, `Entity`, `BoundingBox`, `WindowEvent`).
pub use vizia_core::prelude;

pub use dial::{Dial, DialEvent, DialModifiers};
pub use fonts::REGULAR;
pub use layout::{column, panel, row, spacer};
pub use meter::Meter;
pub use panel::{PanelIssue, param_panel};
pub use playhead::Playhead;
pub use region_bar::RegionBar;
pub use ruler::Ruler;
pub use selector::{Selector, SelectorEvent};
pub use slider::{SliderEvent, SliderLabels, SliderSignals, SliderTrack, labeled_slider};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, TaskId, Ticker, start_sync};
pub use text_field::{TextField, TextFieldFocus, TextFieldModifiers};
pub use theme::{ThemeError, ThemeEvent, ThemeManager, install};
pub use timeline_event::{RegionLabel, TimelineEvent};
pub use toggle::Toggle;
pub use waveform::{WaveState, Waveform};
