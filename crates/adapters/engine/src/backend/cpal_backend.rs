//! The real device through cpal: CoreAudio on macOS, ALSA (and PipeWire's ALSA layer) on Linux.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::{
    AudioBackend, AudioCallback, BackendError, DeviceRequest, ErrorCallback, OpenedDevice,
};

const CANDIDATE_RATES: [u32; 11] = [
    8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000,
];

/// The default audio host of the platform.
pub struct CpalBackend {
    stream: Option<cpal::Stream>,
}

impl CpalBackend {
    /// A backend with no open stream.
    pub fn new() -> Self {
        Self { stream: None }
    }
}

impl Default for CpalBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn failed(error: impl std::fmt::Display) -> BackendError {
    BackendError::Failed(error.to_string())
}

fn pick_device(name: Option<&str>) -> Result<cpal::Device, BackendError> {
    let host = cpal::default_host();
    match name {
        None => host.default_output_device().ok_or(BackendError::NoDevice),
        Some(wanted) => host
            .output_devices()
            .map_err(failed)?
            .find(|d| d.name().is_ok_and(|n| n == wanted))
            .ok_or(BackendError::NoDevice),
    }
}

impl AudioBackend for CpalBackend {
    fn supported_rates(&self, device: Option<&str>) -> Result<Vec<u32>, BackendError> {
        let device = pick_device(device)?;
        let mut rates = Vec::new();
        for config in device.supported_output_configs().map_err(failed)? {
            if config.channels() != 2 || config.sample_format() != cpal::SampleFormat::F32 {
                continue;
            }
            for rate in CANDIDATE_RATES {
                let in_range =
                    config.min_sample_rate().0 <= rate && rate <= config.max_sample_rate().0;
                if in_range && !rates.contains(&rate) {
                    rates.push(rate);
                }
            }
        }
        Ok(rates)
    }

    fn default_rate(&self, device: Option<&str>) -> Result<u32, BackendError> {
        let device = pick_device(device)?;
        Ok(device
            .default_output_config()
            .map_err(failed)?
            .sample_rate()
            .0)
    }

    fn open(
        &mut self,
        request: &DeviceRequest,
        mut callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError> {
        let device = pick_device(request.device.as_deref())?;
        let name = device.name().unwrap_or_else(|_| "unknown".to_owned());
        let range = device
            .supported_output_configs()
            .map_err(failed)?
            .find(|c| {
                c.channels() == 2
                    && c.sample_format() == cpal::SampleFormat::F32
                    && (c.min_sample_rate().0..=c.max_sample_rate().0)
                        .contains(&request.sample_rate)
            })
            .ok_or_else(|| {
                BackendError::Failed(format!(
                    "the device does not support stereo f32 output at {} Hz",
                    request.sample_rate
                ))
            })?;
        // Use a fixed buffer size only where the device states a range for it.
        let (buffer_size, buffer_frames) = match range.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => {
                let frames = request.buffer_frames.clamp(*min, *max);
                (cpal::BufferSize::Fixed(frames), frames)
            }
            cpal::SupportedBufferSize::Unknown => {
                (cpal::BufferSize::Default, request.buffer_frames)
            }
        };
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(request.sample_rate),
            buffer_size,
        };
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| callback(data),
                move |error| on_error(error.to_string()),
                None,
            )
            .map_err(failed)?;
        stream.play().map_err(failed)?;
        self.stream = Some(stream);
        Ok(OpenedDevice {
            name,
            sample_rate: request.sample_rate,
            buffer_frames,
        })
    }

    fn close(&mut self) {
        self.stream = None;
    }
}
