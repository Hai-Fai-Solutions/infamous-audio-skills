//! The main-thread side of an effect: parameters, saved state and notifications.
//!
//! An effect has two halves. The [`AudioEffect`](infamous_dsp::AudioEffect) runs on the audio
//! thread. Its [`EffectControl`] stays on the thread that created the effect (for CLAP plugins
//! that is the plugin's *main thread*) and is where parameters are listed and changed, the state
//! is saved and the plugin's requests are collected. Built-in effects have no control.

use std::cell::RefCell;
use std::collections::HashMap;

use infamous_application::EffectParam;
use infamous_domain::SlotId;

/// Why a control operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ControlError(pub String);

/// Something an effect wants the engine to know about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlEvent {
    /// The plugin asked to be restarted (for example because its latency changed): the engine
    /// should rebuild the effect, carrying its state over.
    RestartRequested,
    /// The plugin's state changed on its own, for example from its own editor.
    StateChanged,
    /// `process` failed `count` more times since the last poll; audio passes through meanwhile.
    ProcessFailed {
        /// Failures since the last poll.
        count: u64,
    },
    /// `count` parameter changes were dropped because the plugin's parameter id was not a
    /// valid CLAP id (`CLAP_INVALID_ID`); they never reached the plugin.
    DroppedChanges {
        /// Dropped changes since the last poll.
        count: u64,
    },
}

/// Main-thread handle of one effect instance. Not `Send`: it belongs to the thread that built it.
pub trait EffectControl {
    /// False for a placeholder that stands in for a missing plugin.
    fn available(&self) -> bool;

    /// Display name of the effect.
    fn name(&self) -> String;

    /// Latency in frames that was compensated when the effect was built.
    fn latency(&self) -> u32;

    /// The parameters with their current values.
    fn params(&mut self) -> Vec<EffectParam>;

    /// Changes a parameter (in the plugin's own units) and returns it as it now stands. The
    /// change reaches the audio thread through a lock-free queue and takes effect at the next
    /// block.
    fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError>;

    /// The plugin's saved state; a placeholder returns the state it was given.
    fn save_state(&mut self) -> Result<Vec<u8>, ControlError>;

    /// Notifications since the last call.
    fn poll(&mut self) -> Vec<ControlEvent>;

    /// True while the audio-side effect that belongs to this control still exists. A plugin
    /// instance must be destroyed on the main thread, so the control may only be dropped once the
    /// effect is gone (otherwise the instance is leaked).
    fn in_use(&self) -> bool {
        false
    }
}

/// The controls of one slot: one per running copy of the effect. An effect that can only run on
/// one channel is run twice on a stereo signal; edits go to every copy.
pub struct SlotControls {
    copies: Vec<Box<dyn EffectControl>>,
}

impl SlotControls {
    /// Controls for the copies of one slot (at least one).
    pub fn new(first: Box<dyn EffectControl>) -> Self {
        Self {
            copies: vec![first],
        }
    }

    /// Adds the control of another copy.
    pub fn push(&mut self, copy: Box<dyn EffectControl>) {
        self.copies.push(copy);
    }

    /// The copy that answers questions.
    pub fn primary(&mut self) -> &mut dyn EffectControl {
        self.copies[0].as_mut()
    }

    /// Applies the change to every copy and returns the first copy's view.
    pub fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
        let mut result = None;
        for copy in &mut self.copies {
            let param = copy.set_param(id, value)?;
            result.get_or_insert(param);
        }
        result.ok_or_else(|| ControlError("the slot has no running effect".to_owned()))
    }

    /// Notifications of every copy.
    pub fn poll(&mut self) -> Vec<ControlEvent> {
        self.copies.iter_mut().flat_map(|c| c.poll()).collect()
    }

    /// True while the audio-side effect of any copy still exists.
    pub fn in_use(&self) -> bool {
        self.copies.iter().any(|c| c.in_use())
    }
}

/// Collects the controls of the effects created while a graph is compiled.
#[derive(Default)]
pub(crate) struct ControlSink(RefCell<Vec<(SlotId, Box<dyn EffectControl>)>>);

impl ControlSink {
    /// Remembers the control of a copy of the effect in `slot`.
    pub fn push(&self, slot: SlotId, control: Box<dyn EffectControl>) {
        self.0.borrow_mut().push((slot, control));
    }

    /// Everything collected so far, grouped by slot; the sink is empty afterwards.
    pub fn take(&self) -> HashMap<SlotId, SlotControls> {
        let mut grouped: HashMap<SlotId, SlotControls> = HashMap::new();
        for (slot, control) in self.0.take() {
            match grouped.get_mut(&slot) {
                Some(existing) => existing.push(control),
                None => {
                    grouped.insert(slot, SlotControls::new(control));
                }
            }
        }
        grouped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    struct Counting {
        sets: Rc<Cell<u32>>,
    }

    impl EffectControl for Counting {
        fn available(&self) -> bool {
            true
        }
        fn name(&self) -> String {
            "counting".into()
        }
        fn latency(&self) -> u32 {
            0
        }
        fn params(&mut self) -> Vec<EffectParam> {
            Vec::new()
        }
        fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
            self.sets.set(self.sets.get() + 1);
            Ok(EffectParam {
                id,
                name: "p".into(),
                module: String::new(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
                value,
                text: value.to_string(),
                stepped: false,
            })
        }
        fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
            Ok(vec![1])
        }
        fn poll(&mut self) -> Vec<ControlEvent> {
            vec![ControlEvent::StateChanged]
        }
    }

    #[test]
    fn the_sink_groups_copies_of_one_slot_and_edits_reach_every_copy() {
        let sets = Rc::new(Cell::new(0));
        let sink = ControlSink::default();
        for slot in [SlotId(1), SlotId(1), SlotId(2)] {
            sink.push(slot, Box::new(Counting { sets: sets.clone() }));
        }
        let mut grouped = sink.take();
        assert_eq!(grouped.len(), 2);
        let param = grouped
            .get_mut(&SlotId(1))
            .unwrap()
            .set_param(7, 0.5)
            .unwrap();
        assert_eq!(param.value, 0.5);
        assert_eq!(sets.get(), 2);
        assert_eq!(grouped.get_mut(&SlotId(1)).unwrap().poll().len(), 2);
        assert!(sink.take().is_empty());
    }
}
