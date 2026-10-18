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

    /// Whether [`set_param`](Self::set_param) with the same arguments would be accepted right
    /// now. It changes nothing. If it answers `Ok`, the same `set_param` succeeds as long as
    /// nothing else was queued on this control in between — the control is the only producer
    /// of its queue, so a free slot stays free. This is what lets [`SlotControls`] apply an
    /// edit to every copy or to none.
    fn check_param(&mut self, id: u32, value: f64) -> Result<(), ControlError>;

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

    /// Applies the change to every copy and returns the first copy's view — to all of them or
    /// to none.
    ///
    /// Every copy is asked first ([`EffectControl::check_param`]): an unknown id, a non-finite
    /// value, a placeholder or a full change queue on *any* copy rejects the change before
    /// any copy moves. The error names the copy when it is not the first. Only when all copies
    /// agreed is the change applied; that cannot fail for a reason the check could see, so the
    /// copies never diverge. (The last branch is defensive: it reports a violated invariant
    /// rather than hiding it.)
    pub fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
        if self.copies.is_empty() {
            return Err(ControlError("the slot has no running effect".to_owned()));
        }
        let total = self.copies.len();
        for (index, copy) in self.copies.iter_mut().enumerate() {
            copy.check_param(id, value).map_err(|error| {
                if index == 0 {
                    error
                } else {
                    ControlError(format!(
                        "copy {index} of {total} cannot take the change: {error}; nothing was changed"
                    ))
                }
            })?;
        }
        let result = self.copies[0].set_param(id, value)?;
        for (index, copy) in self.copies.iter_mut().enumerate().skip(1) {
            if let Err(error) = copy.set_param(id, value) {
                return Err(ControlError(format!(
                    "copy {index} of {total} rejected a change its check had accepted: {error}"
                )));
            }
        }
        Ok(result)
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
        fn check_param(&mut self, _id: u32, _value: f64) -> Result<(), ControlError> {
            Ok(())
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

    /// Rejects a value for an id only the second copy knows, so the copies can diverge.
    struct SecondOnly {
        diverges: Rc<Cell<bool>>,
    }

    impl EffectControl for SecondOnly {
        fn available(&self) -> bool {
            true
        }
        fn name(&self) -> String {
            "second-only".into()
        }
        fn latency(&self) -> u32 {
            0
        }
        fn params(&mut self) -> Vec<EffectParam> {
            Vec::new()
        }
        fn check_param(&mut self, id: u32, value: f64) -> Result<(), ControlError> {
            Err(ControlError(format!("copy rejected {id} at {value}")))
        }
        fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
            self.diverges.set(true);
            Err(ControlError(format!("copy rejected {id} at {value}")))
        }
        fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
            Ok(Vec::new())
        }
        fn poll(&mut self) -> Vec<ControlEvent> {
            Vec::new()
        }
    }

    /// The primary copy rejects the change, so the second one must never see it: validating on
    /// the primary has to happen before any copy is applied to (review finding P10).
    #[test]
    fn a_rejected_change_does_not_leave_the_copies_diverged() {
        let sets = Rc::new(Cell::new(0));
        let mut controls = SlotControls::new(Box::new(SecondOnly {
            diverges: Rc::new(Cell::new(false)),
        }));
        controls.push(Box::new(Counting { sets: sets.clone() }));
        let error = controls.set_param(99, 0.5).unwrap_err();
        assert!(error.0.contains("99"), "{error}");
        assert_eq!(
            sets.get(),
            0,
            "a copy was changed although the change was rejected"
        );
    }

    /// Review finding M10: a copy that cannot take the change must stop it before *any* copy
    /// moves; the old behaviour applied it to the first copy and then reported a divergence.
    #[test]
    fn a_later_copy_that_cannot_take_the_change_stops_it_before_any_copy_moves() {
        let sets = Rc::new(Cell::new(0));
        let diverged = Rc::new(Cell::new(false));
        let mut controls = SlotControls::new(Box::new(Counting { sets: sets.clone() }));
        controls.push(Box::new(SecondOnly {
            diverges: diverged.clone(),
        }));
        let error = controls.set_param(99, 0.5).unwrap_err();
        assert!(
            error.0.contains("copy 1 of 2"),
            "the error must name the copy: {error}"
        );
        assert!(error.0.contains("99"), "{error}");
        assert_eq!(
            sets.get(),
            0,
            "the first copy moved although the second could not follow"
        );
        assert!(
            !diverged.get(),
            "no copy may be applied to after a failed check"
        );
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
