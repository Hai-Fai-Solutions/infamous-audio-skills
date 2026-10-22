//! What the timeline views ask the app for: the gesture events they emit upward.
//!
//! The views ([`super::Ruler`], [`super::RegionBar`]) never touch a project themselves —
//! they translate pointer gestures into these events and the app's model turns them into
//! commands. Everything here is frames and keys, nothing of the domain.

use crate::timeline::DragOutcome;

/// A gesture or click on the timeline, emitted upward by the ruler or the region bar.
#[derive(Debug, Clone, PartialEq)]
pub enum TimelineEvent {
    /// A plain click on the ruler: put the playhead here.
    Seek(u64),
    /// A loop drag is moving; the range is ordered (`start <= end`) however the drag went.
    LoopPreview {
        /// The earlier frame of the drag.
        start: u64,
        /// The later frame of the drag.
        end: u64,
    },
    /// The loop drag was released; the range is ordered like [`LoopPreview`](Self::LoopPreview)'s.
    LoopSet {
        /// The earlier frame of the drag.
        start: u64,
        /// The later frame of the drag.
        end: u64,
    },
    /// A region drag started — sent once, when the pointer moved past the click threshold.
    RegionGestureBegin,
    /// The region drag's current request; sent only when it changed.
    RegionDrag(DragOutcome),
    /// The region drag was released.
    RegionGestureEnd,
    /// Esc cancelled the region drag; the release that follows emits nothing.
    RegionGestureCancel,
    /// A region was clicked without being dragged (select it).
    RegionClicked(u32),
    /// A region was double-clicked (loop it).
    RegionLoop(u32),
}

/// One region as the [`RegionBar`](super::RegionBar) draws it: a key the host chooses, a
/// span in frames, a name, a palette slot and two states.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionLabel {
    /// The host's key (the app uses the region id).
    pub key: u32,
    /// First frame.
    pub start: u64,
    /// Frame after the last.
    pub end: u64,
    /// The name shown inside the box.
    pub name: String,
    /// The palette slot `0`…`7`; the stylesheet colours the box with the class `cN`
    /// (values outside the palette wrap around).
    pub colour: u8,
    /// Whether the region is selected (drawn with the focus border).
    pub selected: bool,
    /// Whether the region reaches past the project end (drawn dimmed).
    pub past_end: bool,
}

#[cfg(test)]
pub(crate) mod recorder {
    use std::cell::RefCell;
    use std::rc::Rc;

    use vizia_core::prelude::*;

    use super::TimelineEvent;

    /// A model at the root that keeps every `TimelineEvent` it sees.
    pub(crate) struct Recorder(pub Rc<RefCell<Vec<TimelineEvent>>>);

    impl Model for Recorder {
        fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
            event.map(|e: &TimelineEvent, _| self.0.borrow_mut().push(e.clone()));
        }
    }
}
