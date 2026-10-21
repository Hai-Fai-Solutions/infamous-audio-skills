//! Reusable Vizia components for the app and the plugin editors.
//!
//! The crate has a headless core (no Vizia, testable without a window) and, behind the `gui`
//! feature, the views built on it. It knows nothing about the application, the engine or CLAP:
//! hosts implement `binding::ParamBinding` and the widgets drive it.

pub mod binding;
pub mod input;
pub mod model;
pub mod theme;
pub mod timeline;
pub mod value;

#[cfg(feature = "gui")]
pub mod gui;
