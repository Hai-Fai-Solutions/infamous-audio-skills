//! The timeline model: viewport, ruler, waveform columns and region layout, without Vizia.

mod peaks;
mod regions;
pub mod ruler;
mod shape;
mod viewport;

pub use peaks::{Column, PeakLevels, choose_level, columns};
pub use regions::{Drag, DragOutcome, EDGE_PX, Hit, Placed, RegionBox, RegionLayout, hit, layout};
pub use ruler::{Tick, format_time, tick_step_frames, ticks};
pub use shape::{WaveShape, wave_shape};
pub use viewport::Viewport;
