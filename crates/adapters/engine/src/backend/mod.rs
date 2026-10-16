//! The audio device behind a trait, so the engine is testable without a sound card.

use std::sync::Arc;

mod cpal_backend;
mod fake;

pub use cpal_backend::CpalBackend;
pub use fake::FakeBackend;

/// What the engine asks of the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRequest {
    /// Device name; `None` is the system default.
    pub device: Option<String>,
    /// Sample rate to open at.
    pub sample_rate: u32,
    /// Buffer size in frames.
    pub buffer_frames: u32,
}

/// The device as opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedDevice {
    /// Device name.
    pub name: String,
    /// Actual sample rate.
    pub sample_rate: u32,
    /// Actual buffer size in frames (the requested one when the device does not say).
    pub buffer_frames: u32,
}

/// Why the device could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackendError {
    /// There is no output device.
    #[error("no output device available")]
    NoDevice,
    /// The device refused or failed.
    #[error("{0}")]
    Failed(String),
}

/// Fills interleaved stereo `f32` output; runs on the device's real-time thread.
pub type AudioCallback = Box<dyn FnMut(&mut [f32]) + Send>;
/// Called (from any thread) when the stream fails, for example when the device disappears.
pub type ErrorCallback = Arc<dyn Fn(String) + Send + Sync>;

/// An audio output device.
pub trait AudioBackend: Send {
    /// Sample rates the device supports for stereo `f32` output.
    fn supported_rates(&self, device: Option<&str>) -> Result<Vec<u32>, BackendError>;
    /// The device's preferred sample rate.
    fn default_rate(&self, device: Option<&str>) -> Result<u32, BackendError>;
    /// Opens the device and starts calling `callback`.
    fn open(
        &mut self,
        request: &DeviceRequest,
        callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError>;
    /// Stops the stream.
    fn close(&mut self);
}

/// The rate to open at: the project rate, else 48 kHz, else 44.1 kHz, else the device default.
pub fn negotiate(project: u32, supported: &[u32], default: u32) -> u32 {
    [project, 48_000, 44_100]
        .into_iter()
        .find(|rate| supported.contains(rate))
        .unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiation_prefers_the_project_rate_then_48k_then_44k_then_the_default() {
        assert_eq!(negotiate(96_000, &[44_100, 48_000, 96_000], 48_000), 96_000);
        assert_eq!(negotiate(88_200, &[44_100, 48_000], 44_100), 48_000);
        assert_eq!(negotiate(88_200, &[44_100], 22_050), 44_100);
        assert_eq!(negotiate(88_200, &[32_000], 32_000), 32_000);
        assert_eq!(negotiate(88_200, &[], 16_000), 16_000);
    }
}
