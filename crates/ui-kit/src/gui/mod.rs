//! The Vizia views (feature `gui`).

mod dial;
mod fonts;
mod layout;
mod meter;
mod panel;
mod selector;
mod slider;
mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;
mod toggle;

pub use dial::{Dial, DialEvent, DialModifiers};
pub use fonts::{REGULAR, SEMI_BOLD};
pub use layout::{column, panel, row, spacer};
pub use meter::Meter;
pub use panel::{PanelIssue, param_panel};
pub use selector::{Selector, SelectorEvent};
pub use slider::{SliderEvent, SliderLabels, SliderSignals, SliderTrack, labeled_slider};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, TaskId, Ticker, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
pub use toggle::Toggle;
