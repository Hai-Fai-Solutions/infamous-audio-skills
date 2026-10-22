//! Project folders on disk: the `project.json` format and the folder repository.
//!
//! This crate owns three things:
//!
//! 1. the **format** of `project.json` (version 2, the shape of the project's file format;
//!    version 1 files still open, as projects without regions);
//! 2. the pure **mapping** between that file and the domain's [`infamous_domain::Project`];
//! 3. the **repository**: the folder that holds a project, its audio and its plugin state.
//!
//! The format and the mapping are pure: they read and write no file. The repository (which
//! locks a folder, writes it atomically and resolves the paths a file names) sits on top of
//! them.

mod atomic;
pub mod convert;
pub mod format;
mod paths;
mod repository;

pub use repository::FolderRepository;
