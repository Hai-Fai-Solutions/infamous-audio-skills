//! File dialogs behind a trait, so the views can be tested with scripted answers.
//!
//! The trait is the only way the views reach the operating system's file chooser. The
//! headless build has the scripted [`FakeDialogs`]; the window build has the real
//! [`NativeDialogs`], which is the only part of this module that needs the `gui`
//! feature (and `rfd`).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The questions the app asks the operating system.
pub trait Dialogs {
    /// Several files to open; empty when cancelled.
    fn pick_files(&self, title: &str, start: Option<&Path>) -> Vec<PathBuf>;
    /// One folder; `None` when cancelled.
    fn pick_folder(&self, title: &str, start: Option<&Path>) -> Option<PathBuf>;
    /// Where to save; `None` when cancelled.
    fn save_file(&self, title: &str, suggested: &str, start: Option<&Path>) -> Option<PathBuf>;
}

/// Scripted dialogs for tests: each question takes the next scripted answer, or "cancelled".
#[derive(Default)]
pub struct FakeDialogs {
    files: RefCell<VecDeque<Vec<PathBuf>>>,
    folders: RefCell<VecDeque<Option<PathBuf>>>,
    saves: RefCell<VecDeque<Option<PathBuf>>>,
    asked: RefCell<Vec<String>>,
}

impl FakeDialogs {
    /// The next `pick_files` returns `files`.
    pub fn script_files(&self, files: Vec<PathBuf>) {
        self.files.borrow_mut().push_back(files);
    }
    /// The next `pick_folder` returns `folder`.
    pub fn script_folder(&self, folder: Option<PathBuf>) {
        self.folders.borrow_mut().push_back(folder);
    }
    /// The next `save_file` returns `path`.
    pub fn script_save(&self, path: Option<PathBuf>) {
        self.saves.borrow_mut().push_back(path);
    }
    /// Every question asked so far.
    pub fn questions(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

impl Dialogs for FakeDialogs {
    fn pick_files(&self, title: &str, _start: Option<&Path>) -> Vec<PathBuf> {
        self.asked.borrow_mut().push(format!("pick_files: {title}"));
        self.files.borrow_mut().pop_front().unwrap_or_default()
    }
    fn pick_folder(&self, title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.asked
            .borrow_mut()
            .push(format!("pick_folder: {title}"));
        self.folders.borrow_mut().pop_front().flatten()
    }
    fn save_file(&self, title: &str, suggested: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.asked
            .borrow_mut()
            .push(format!("save_file: {title} ({suggested})"));
        self.saves.borrow_mut().pop_front().flatten()
    }
}

/// The real file chooser of the platform.
///
/// The Linux backend is the XDG portal (`rfd`'s `xdg-portal` feature): no GTK, no extra
/// toolkit, and the dialog belongs to the desktop the user is sitting in front of.
#[cfg(feature = "gui")]
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeDialogs;

#[cfg(feature = "gui")]
impl NativeDialogs {
    /// The chooser of this platform.
    pub fn new() -> Self {
        Self
    }
}

/// The file types the import dialog offers.
#[cfg(feature = "gui")]
const AUDIO_TYPES: [&str; 9] = [
    "wav", "flac", "mp3", "ogg", "m4a", "aac", "aif", "aiff", "opus",
];

#[cfg(feature = "gui")]
impl Dialogs for NativeDialogs {
    fn pick_files(&self, title: &str, start: Option<&Path>) -> Vec<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("Audio", &AUDIO_TYPES);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_files().unwrap_or_default()
    }

    fn pick_folder(&self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_folder()
    }

    fn save_file(&self, title: &str, suggested: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(suggested);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.save_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_fake_returns_scripted_answers_in_order_and_records_the_questions() {
        let d = FakeDialogs::default();
        d.script_files(vec![PathBuf::from("/a.wav"), PathBuf::from("/b.wav")]);
        d.script_folder(Some(PathBuf::from("/projects")));
        d.script_save(None);
        assert_eq!(d.pick_files("Import", None).len(), 2);
        assert_eq!(
            d.pick_folder("Where?", Some(Path::new("/home"))),
            Some(PathBuf::from("/projects"))
        );
        assert_eq!(d.save_file("Export", "mix.wav", None), None);
        assert_eq!(
            d.questions(),
            [
                "pick_files: Import",
                "pick_folder: Where?",
                "save_file: Export (mix.wav)"
            ]
        );
        assert!(
            d.pick_files("Import", None).is_empty(),
            "no script left means the user cancelled"
        );
    }

    /// Every kind of question has its own script: a folder question never eats a file
    /// answer.
    #[test]
    fn the_scripts_of_the_kinds_do_not_mix() {
        let d = FakeDialogs::default();
        d.script_folder(Some(PathBuf::from("/only-folder")));
        assert!(d.pick_files("Import", None).is_empty());
        assert_eq!(
            d.pick_folder("Open", None),
            Some(PathBuf::from("/only-folder"))
        );
    }
}
