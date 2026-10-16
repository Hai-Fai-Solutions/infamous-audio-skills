//! A device that is driven by the test.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{
    AudioBackend, AudioCallback, BackendError, DeviceRequest, ErrorCallback, OpenedDevice,
};

struct State {
    rates: Vec<u32>,
    default_rate: u32,
    callback: Option<AudioCallback>,
    on_error: Option<ErrorCallback>,
    opened: Vec<DeviceRequest>,
    refuse_next: bool,
}

/// A fake output device; clones share state.
#[derive(Clone)]
pub struct FakeBackend {
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeBackend {
    /// A device supporting `rates`, preferring `default_rate`.
    pub fn new(rates: Vec<u32>, default_rate: u32) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                rates,
                default_rate,
                callback: None,
                on_error: None,
                opened: Vec::new(),
                refuse_next: false,
            })),
        }
    }

    /// Runs the audio callback once for `frames` frames and returns the interleaved output.
    pub fn drive(&self, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0_f32; frames * 2];
        // The callback is taken out so that the state lock is not held while it runs.
        let callback = lock(&self.state).callback.take();
        if let Some(mut callback) = callback {
            callback(&mut out);
            lock(&self.state).callback = Some(callback);
        }
        out
    }

    /// Simulates the device disappearing: the error callback fires and the stream stops.
    pub fn lose_device(&self) {
        let (callback, on_error) = {
            let mut state = lock(&self.state);
            (state.callback.take(), state.on_error.clone())
        };
        drop(callback);
        if let Some(on_error) = on_error {
            on_error("device disconnected".to_owned());
        }
    }

    /// The next `open` fails.
    pub fn refuse_next_open(&self) {
        lock(&self.state).refuse_next = true;
    }

    /// Every request the engine has opened the device with.
    pub fn opened_requests(&self) -> Vec<DeviceRequest> {
        lock(&self.state).opened.clone()
    }
}

impl AudioBackend for FakeBackend {
    fn supported_rates(&self, _device: Option<&str>) -> Result<Vec<u32>, BackendError> {
        Ok(lock(&self.state).rates.clone())
    }

    fn default_rate(&self, _device: Option<&str>) -> Result<u32, BackendError> {
        Ok(lock(&self.state).default_rate)
    }

    fn open(
        &mut self,
        request: &DeviceRequest,
        callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError> {
        let mut state = lock(&self.state);
        if state.refuse_next {
            state.refuse_next = false;
            return Err(BackendError::Failed("the device refused to open".into()));
        }
        state.opened.push(request.clone());
        state.callback = Some(callback);
        state.on_error = Some(on_error);
        Ok(OpenedDevice {
            name: "fake".into(),
            sample_rate: request.sample_rate,
            buffer_frames: request.buffer_frames,
        })
    }

    fn close(&mut self) {
        lock(&self.state).callback = None;
    }
}
