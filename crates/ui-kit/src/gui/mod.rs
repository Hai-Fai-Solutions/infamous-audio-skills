//! The Vizia views (feature `gui`).

mod dial;
mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;

pub use dial::{Dial, DialEvent};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
