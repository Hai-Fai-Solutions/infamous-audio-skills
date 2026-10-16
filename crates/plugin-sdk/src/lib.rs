//! Conventions and helpers shared by the infamous-audio CLAP plugins.
//!
//! The SDK wraps the plugin framework (`nice-plug`) so that every plugin names, scales and
//! formats its parameters the same way, and so that the framework is bumped in one place.
//! Plugins call their algorithm in `infamous-dsp`; nothing here touches audio.

mod ids;
mod params;

pub use ids::{CLAP_ID_PREFIX, EMAIL, URL, VENDOR};
pub use params::{db_param, milliseconds_param, percent_param, ratio_param};
