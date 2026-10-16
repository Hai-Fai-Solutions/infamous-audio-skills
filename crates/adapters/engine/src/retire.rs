//! Hands objects that were replaced on the audio thread back to the main thread to be dropped.

use rtrb::{Producer, PushError};

use crate::chain::{ChainRuntime, Compensation};
use crate::input::StemInput;
use crate::voice::Voice;

/// Something the audio thread no longer needs.
// The payloads are never read: they only travel to the main thread to be dropped there.
#[allow(dead_code)]
pub(crate) enum Retired {
    Chain(Box<ChainRuntime>),
    Compensation(Compensation),
    Input(Box<dyn StemInput>),
    Voice(Box<Voice>),
}

/// The audio thread's side of the retire queue.
pub(crate) struct Retirer {
    queue: Option<Producer<Retired>>,
    /// Items that did not fit the queue and were leaked instead of freed on the audio thread.
    pub leaked: u64,
}

impl Retirer {
    pub fn new(queue: Producer<Retired>) -> Self {
        Self {
            queue: Some(queue),
            leaked: 0,
        }
    }

    /// A retirer for offline use: items are simply dropped (allocation is fine there).
    pub fn none() -> Self {
        Self {
            queue: None,
            leaked: 0,
        }
    }

    pub fn retire(&mut self, item: Retired) {
        match self.queue.as_mut() {
            Some(queue) => {
                if let Err(PushError::Full(item)) = queue.push(item) {
                    // Freeing here would allocate/deallocate on the audio thread: leak instead.
                    self.leaked += 1;
                    std::mem::forget(item);
                }
            }
            None => drop(item),
        }
    }
}
