# Task 22 — `adapters/legacy-import`: scanning an old Python project

> Task 22 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 14 · **Can run in parallel with:** none · **Shared files (append conflicts possible):** root Cargo.toml

`FolderLegacyScanner` implements `LegacyScanner` (Task 14). It reads the *names and sizes* of what is in
an old `~/.infamous-audio/projects/<name>/` folder (layout recorded from tag `v0.11.0`,
`src/infamous_audio/ui/projects.py`) and returns a `LegacyPlan`. It copies nothing, opens no audio file
and **never writes**: a test hashes the folder's listing and modification times before and after.

What an old project contains and what happens to it (spec S16):

| Old item | Result |
|---|---|
| audio files in the project root (`wav flac mp3 ogg oga m4a mp4 aac aif aiff caf opus`) | **carried** as stems, sorted by name, at most `MAX_STEMS` (64) |
| `beats.json` | skipped — "tempo data is recreated by the tempo sub-project" |
| `warped/` (n files) | skipped — "tempo-warped renders are derived from the originals and are recreated later" |
| `midi/` (n files) | skipped — "MIDI transcription arrives in a later sub-project" |
| `regions.json`, `regions/` , `locator.json` | skipped — "regions and markers arrive with the waveform editor" |
| `mixdowns/` (n files) | skipped — "exported mixes are not part of a project; they stay in the old folder" |
| `*.separation.json` sidecars | skipped — "separation records arrive with the separation sub-project" |
| symbolic links, hidden files, anything else | skipped with the reason "not a project file" / "symbolic link" |

**Files:**
- Create: `crates/adapters/legacy-import/Cargo.toml`, `src/lib.rs`, `src/scan.rs`
- Modify: root `Cargo.toml` (member + `infamous-adapter-legacy-import`)

**Interfaces:**
- Consumes: `LegacyScanner`, `LegacyPlan`, `ImportReport`, `SkippedItem`, `PortError` (Task 14), `ProjectName`, `MAX_STEMS`.
- Produces (`infamous_adapter_legacy_import`): `FolderLegacyScanner::new() -> Self` (`Default`),
  `impl LegacyScanner`; `legacy_projects_dir(home: &Path) -> PathBuf` (`<home>/.infamous-audio/projects`).

- [ ] **Step 1: Crate skeleton**

`Cargo.toml` like Task 17 (name `infamous-adapter-legacy-import`, description "Reads projects made by
the Python version of infamous-audio."), dependencies `infamous-application`, `infamous-domain`;
dev-dependency `tempfile`. Register member and workspace dependency; `lib.rs` declares `mod scan;` and
re-exports.

- [ ] **Step 2: Write the failing tests**

`src/scan.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    /// An old project with a bit of everything.
    fn old_project(root: &Path) -> PathBuf {
        let p = root.join("Old Song");
        for f in ["drums.wav", "bass.flac", "Vocals.MP3", "notes.txt", ".DS_Store"] {
            touch(&p.join(f));
        }
        touch(&p.join("drums.wav.separation.json"));
        touch(&p.join("beats.json"));
        touch(&p.join("regions.json"));
        touch(&p.join("locator.json"));
        touch(&p.join("warped/drums_120bpm.wav"));
        touch(&p.join("warped/bass_120bpm.wav"));
        touch(&p.join("midi/bass.mid"));
        touch(&p.join("mixdowns/final.wav"));
        touch(&p.join("regions/verse__a__original.wav"));
        p
    }

    fn snapshot(dir: &Path) -> Vec<(String, u64, std::time::SystemTime)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).unwrap() {
                let e = e.unwrap();
                let m = e.metadata().unwrap();
                out.push((e.path().to_string_lossy().into_owned(), m.len(), m.modified().unwrap()));
                if m.is_dir() {
                    stack.push(e.path());
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn the_root_audio_files_are_carried_sorted_by_name() {
        let root = tempfile::tempdir().unwrap();
        let plan = FolderLegacyScanner::new().scan(&old_project(root.path())).unwrap();
        let names: Vec<_> = plan.audio_files.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Vocals.MP3", "bass.flac", "drums.wav"]);
        assert_eq!(plan.name.as_str(), "Old Song");
        assert_eq!(plan.report.carried, ["Vocals.MP3", "bass.flac", "drums.wav"]);
    }

    #[test]
    fn everything_else_is_reported_with_a_reason() {
        let root = tempfile::tempdir().unwrap();
        let plan = FolderLegacyScanner::new().scan(&old_project(root.path())).unwrap();
        let skipped: std::collections::BTreeMap<_, _> = plan.report.skipped.iter().map(|s| (s.item.as_str(), s.reason.as_str())).collect();
        for item in ["beats.json", "warped/ (2 files)", "midi/ (1 file)", "regions.json", "regions/ (1 file)", "locator.json", "mixdowns/ (1 file)", "drums.wav.separation.json", "notes.txt"] {
            assert!(skipped.contains_key(item), "{item} missing from {skipped:?}");
        }
        assert!(skipped["beats.json"].contains("tempo"));
        assert!(skipped["midi/ (1 file)"].contains("MIDI"));
        assert!(!skipped.contains_key(".DS_Store"), "hidden files are ignored silently");
    }

    #[test]
    fn scanning_never_modifies_the_old_project() {
        let root = tempfile::tempdir().unwrap();
        let p = old_project(root.path());
        let before = snapshot(&p);
        FolderLegacyScanner::new().scan(&p).unwrap();
        assert_eq!(snapshot(&p), before);
    }

    #[test]
    fn a_folder_with_nothing_recognisable_is_not_a_project() {
        let root = tempfile::tempdir().unwrap();
        touch(&root.path().join("Random/readme.txt"));
        let err = FolderLegacyScanner::new().scan(&root.path().join("Random")).unwrap_err();
        assert!(err.0.contains("not an infamous-audio project"), "{}", err.0);
    }

    #[test]
    fn a_missing_folder_or_a_plain_file_is_an_error() {
        let root = tempfile::tempdir().unwrap();
        let scanner = FolderLegacyScanner::new();
        assert!(scanner.scan(&root.path().join("nope")).is_err());
        touch(&root.path().join("file.wav"));
        assert!(scanner.scan(&root.path().join("file.wav")).is_err());
    }

    #[test]
    fn a_project_with_only_markers_is_still_a_project_with_no_audio() {
        let root = tempfile::tempdir().unwrap();
        touch(&root.path().join("Empty/beats.json"));
        let plan = FolderLegacyScanner::new().scan(&root.path().join("Empty")).unwrap();
        assert!(plan.audio_files.is_empty());
    }

    #[test]
    fn more_than_max_stems_are_cut_and_reported() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("Big");
        for i in 0..70 {
            touch(&p.join(format!("s{i:02}.wav")));
        }
        let plan = FolderLegacyScanner::new().scan(&p).unwrap();
        assert_eq!(plan.audio_files.len(), 64);
        assert!(plan.report.skipped.iter().any(|s| s.item.contains("6 more audio files")), "{:?}", plan.report.skipped);
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_not_followed() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        touch(&outside.path().join("secret.wav"));
        let p = root.path().join("Linked");
        touch(&p.join("real.wav"));
        std::os::unix::fs::symlink(outside.path().join("secret.wav"), p.join("link.wav")).unwrap();
        let plan = FolderLegacyScanner::new().scan(&p).unwrap();
        assert_eq!(plan.report.carried, ["real.wav"]);
        assert!(plan.report.skipped.iter().any(|s| s.item == "link.wav" && s.reason.contains("symbolic link")));
    }

    #[test]
    fn a_folder_name_that_is_not_a_valid_project_name_falls_back() {
        let root = tempfile::tempdir().unwrap();
        touch(&root.path().join("my.song.v2/a.wav"));
        let plan = FolderLegacyScanner::new().scan(&root.path().join("my.song.v2")).unwrap();
        assert_eq!(plan.name.as_str(), "my_song_v2");
    }

    #[test]
    fn the_legacy_projects_folder_is_under_the_home_directory() {
        assert_eq!(legacy_projects_dir(Path::new("/home/me")), Path::new("/home/me/.infamous-audio/projects"));
    }
}
```

- [ ] **Step 3: Run to verify they fail** — `cargo test -p infamous-adapter-legacy-import` (FAIL: compile).

- [ ] **Step 4: Implement**

```rust
//! Reads the layout of a project made by the Python version (tag v0.11.0) without touching it.

use std::fs;
use std::path::{Path, PathBuf};

use infamous_application::{ImportReport, LegacyPlan, LegacyScanner, PortError, SkippedItem};
use infamous_domain::{MAX_STEMS, ProjectName};

const AUDIO_EXTENSIONS: [&str; 12] = ["wav", "flac", "mp3", "ogg", "oga", "m4a", "mp4", "aac", "aif", "aiff", "caf", "opus"];

/// `<home>/.infamous-audio/projects`, where the Python version kept its projects.
pub fn legacy_projects_dir(home: &Path) -> PathBuf {
    home.join(".infamous-audio/projects")
}

/// Scans old project folders.
#[derive(Debug, Clone, Copy, Default)]
pub struct FolderLegacyScanner;

impl FolderLegacyScanner {
    /// A scanner.
    pub fn new() -> Self {
        Self
    }
}

fn is_audio(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

fn file_count(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, |entries| entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).count())
}

fn plural(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

fn valid_name(folder: &str) -> ProjectName {
    if let Ok(name) = ProjectName::new(folder) {
        return name;
    }
    let cleaned: String = folder
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')') { c } else { '_' })
        .take(ProjectName::MAX_LEN)
        .collect();
    ProjectName::new(cleaned.trim()).unwrap_or_else(|_| ProjectName::untitled())
}

impl LegacyScanner for FolderLegacyScanner {
    fn scan(&self, source: &Path) -> Result<LegacyPlan, PortError> {
        let entries = fs::read_dir(source).map_err(|e| PortError(format!("{}: {e}", source.display())))?;
        let mut audio: Vec<(String, PathBuf)> = Vec::new();
        let mut skipped: Vec<SkippedItem> = Vec::new();
        let mut recognised = false;
        let mut skip = |item: String, reason: &str, skipped: &mut Vec<SkippedItem>| {
            skipped.push(SkippedItem { item, reason: reason.into() });
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_symlink() {
                skip(name, "symbolic link; links are never followed", &mut skipped);
            } else if kind.is_dir() {
                let (reason, known) = match name.as_str() {
                    "warped" => ("tempo-warped renders are derived from the originals and are recreated later", true),
                    "midi" => ("MIDI transcription arrives in a later sub-project", true),
                    "mixdowns" => ("exported mixes are not part of a project; they stay in the old folder", true),
                    "regions" => ("regions and markers arrive with the waveform editor", true),
                    _ => ("not a project folder of this version", false),
                };
                recognised |= known;
                skip(format!("{name}/ ({})", plural(file_count(&path))), reason, &mut skipped);
            } else if is_audio(&name) {
                recognised = true;
                audio.push((name, path));
            } else {
                match name.as_str() {
                    "beats.json" => { recognised = true; skip(name, "tempo data is recreated by the tempo sub-project", &mut skipped) }
                    "regions.json" | "locator.json" => { recognised = true; skip(name, "regions and markers arrive with the waveform editor", &mut skipped) }
                    n if n.ends_with(".separation.json") => { skip(name, "separation records arrive with the separation sub-project", &mut skipped) }
                    _ => skip(name, "not a project file", &mut skipped),
                }
            }
        }
        if !recognised {
            return Err(PortError(format!("{} is not an infamous-audio project (no audio files or project data)", source.display())));
        }
        audio.sort_by(|a, b| a.0.cmp(&b.0));
        if audio.len() > MAX_STEMS {
            let extra = audio.len() - MAX_STEMS;
            skip(format!("{extra} more audio files"), "a project holds at most 64 stems", &mut skipped);
            audio.truncate(MAX_STEMS);
        }
        skipped.sort_by(|a, b| a.item.cmp(&b.item));
        let folder = source.file_name().and_then(|n| n.to_str()).unwrap_or("Imported project");
        Ok(LegacyPlan {
            name: valid_name(folder),
            report: ImportReport { carried: audio.iter().map(|(n, _)| n.clone()).collect(), skipped },
            audio_files: audio.into_iter().map(|(_, p)| p).collect(),
        })
    }
}
```

Check the test expectations against the code: `"Vocals.MP3"` sorts before `"bass.flac"` (uppercase
first) ✓; the folder `my.song.v2` has `.` which `ProjectName` rejects, so it becomes `my_song_v2` ✓;
`warped/ (2 files)` formatting matches `plural` ✓. A closure capturing nothing mutable is used for
`skip`; if the borrow checker objects to passing `&mut skipped` alongside the closure, make `skip` a
plain function.

- [ ] **Step 5: Run to verify they pass** — `cargo test -p infamous-adapter-legacy-import` — Expected: 10 passed.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A Cargo.toml Cargo.lock crates/adapters/legacy-import docs/superpowers/specs
git commit -m "feat(legacy-import): scan a Python-era project into an import plan without touching it"
```
