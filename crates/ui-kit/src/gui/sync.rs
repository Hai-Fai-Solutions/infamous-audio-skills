//! One timer per window keeps every widget in step with its binding and meter source.

use std::time::Duration;

use vizia_core::prelude::*;

/// How often widgets re-read their bindings (about 30 Hz).
pub const SYNC_INTERVAL: Duration = Duration::from_millis(33);
/// How long the wheel must be idle before a scroll gesture ends.
pub const SCROLL_IDLE: Duration = Duration::from_millis(400);

/// Broadcast to every widget of a window on each sync interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncTick;

/// Starts the sync timer for the window being built. Call once, from the build closure.
pub fn start_sync(cx: &mut Context) {
    let timer = cx.add_timer(SYNC_INTERVAL, None, |cx, action| {
        if let TimerAction::Tick(_) = action {
            cx.emit_custom(
                Event::new(SyncTick)
                    .target(Entity::root())
                    .propagate(Propagation::Subtree),
            );
        }
    });
    cx.start_timer(timer);
}
