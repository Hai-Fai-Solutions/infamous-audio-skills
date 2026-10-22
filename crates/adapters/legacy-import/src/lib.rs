//! The old Python project's layout, read without touching it (spec S16).
//!
//! The Python version kept its projects in `~/.infamous-audio/projects/<name>/`: the uploaded
//! audio in `stems/`, the tempo data in `beats.json`, the tempo-warped renders in `warped/`,
//! the MIDI transcriptions in `midi/`, the region exports in `regions/` and the exported mixes
//! in `mixdowns/`. The new app carries the audio over and converts the old `regions.json`
//! regions from beat positions to seconds (spec section 8); everything else is left behind,
//! with a reason, in an [`infamous_application::ImportReport`].
//!
//! The scanner only *looks*: it reads the names and the sizes of what is in the old folder,
//! opens no audio file, follows no symbolic link and writes nothing at all.

mod regions;
mod scan;

pub use scan::{FolderLegacyScanner, legacy_projects_dir};
