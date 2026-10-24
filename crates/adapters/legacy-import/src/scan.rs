//! Reads the layout of a project made by the Python version (tag v0.11.0) without touching it.
//!
//! The Python version kept a project in `~/.infamous-audio/projects/<name>/`: the uploaded audio
//! in `stems/`, the tempo data in `beats.json`, the tempo-warped renders in `warped/`, the MIDI
//! transcriptions in `midi/`, the region exports in `regions/` and the exported mixes in
//! `mixdowns/`. The audio is carried over (spec S16), and the regions of `regions.json` are
//! converted to seconds (spec section 8, [`crate::regions`]); everything else is left behind
//! with the reason why, in the [`ImportReport`].
//!
//! The scanner never copies, never opens an audio file and never writes: it reads names and
//! sizes, and it does not follow a symbolic link (a link could point out of the folder, and the
//! folder is untrusted input).

use std::fs;
use std::path::{Path, PathBuf};

use infamous_application::{ImportReport, LegacyPlan, LegacyScanner, PortError, SkippedItem};
use infamous_domain::{MAX_STEMS, ProjectName};

use crate::regions;

/// The suffixes an old project may hold, without the dot.
///
/// The first twenty are `INPUT_SUFFIXES` in `src/infamous_audio/domain/audio_formats.py` at tag
/// `v0.11.0`, verbatim and in the order of that source: the old app rejected every other suffix
/// when a file was uploaded ("unsupported suffix"), and it listed the stems of a project with the
/// very same set, so these are the suffixes a stem of an old project has.
///
/// `.caf` and `.oga` are **additions**: the old app rejected them on upload as well, so a stem
/// never had those two suffixes — but a user may have copied such a file into the folder by hand,
/// and symphonia decodes both. Carrying a decodable audio file is better than reporting it as
/// "not a project file"; the cost of carrying one is a line in the import report at worst.
///
/// The list also holds the formats the old app could open but the new one cannot decode (`.wma`,
/// `.ra`, `.webm`, `.amr`, and MPEG layer 1 and 2): they are carried, and the import job names
/// such a file as undecodable — a visible failure, not a silent loss.
const AUDIO_EXTENSIONS: [&str; 22] = [
    "wav", "mp3", "flac", "aiff", "aif", "ogg", "m4a", "mpeg", "mpg", "mpga", "mp2", "wave",
    "aifc", "mp4", "aac", "wma", "ra", "opus", "webm", "amr",
    // Additions: the old app did not accept them on upload, but symphonia decodes both.
    "caf", "oga",
];

/// The folder the Python version kept the uploaded audio in.
const STEMS_DIR: &str = "stems";

/// Why a symbolic link is left behind.
const SYMLINK_REASON: &str = "symbolic link; links are never followed";

/// Why a file that is not part of a project is left behind.
const NOT_A_PROJECT_FILE: &str = "not a project file";

/// Why the tempo data is left behind: `beats.json` holds the analysed tempo.
const TEMPO_REASON: &str = "tempo data is recreated by the tempo sub-project";

/// Why the region definitions are left behind: `regions.json` holds the beat-positioned
/// regions (the markers) of the waveform editor. This is the walk's line; once the file is
/// read it is replaced by the converted regions (or by the read error).
const REGIONS_REASON: &str = "regions and markers arrive with the waveform editor";

/// Why `beats.json` is left behind once its beats placed the old regions: the tempo itself
/// arrives with sub-project 6, but the regions were converted to seconds with it.
const CONVERTED_TEMPO_REASON: &str =
    "tempo arrives with sub-project 6; the regions were converted to seconds";

/// Why the play locator is left behind: `locator.json` holds the position of the playhead.
const LOCATOR_REASON: &str = "the play locator arrives with the waveform editor";

/// Why the tempo-warped renders are left behind.
const WARPED_REASON: &str = "tempo-warped renders are derived from the originals and are recreated by the tempo sub-project";

/// Why the MIDI transcriptions are left behind: `midi/` holds the drums and the bass
/// transcriptions.
const MIDI_REASON: &str =
    "MIDI transcriptions of the drums and the bass arrive in a later sub-project";

/// Why the exported mixes are left behind: `mixdowns/` holds the bounced mixes.
const MIXDOWNS_REASON: &str =
    "exported mixes are not part of a project; they stay in the old folder";

/// Why the rendered region exports are left behind: `regions/` holds the audio rendered for
/// each region, not the region definitions.
const REGION_EXPORTS_REASON: &str =
    "the region exports are rendered from the audio and are recreated with the waveform editor";

/// Why the separation records are left behind: the old app wrote a `.separation.json`
/// sidecar next to every separated file.
const SEPARATION_REASON: &str = "separation records arrive with the separation sub-project";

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

/// What the scan found in the old project.
#[derive(Debug, Default)]
struct Found {
    /// The audio files that are carried over, with the name they are known by.
    carried: Vec<(String, PathBuf)>,
    /// What is left behind, with the reason.
    skipped: Vec<SkippedItem>,
    /// Whether the folder holds anything that says "this is a project".
    recognised: bool,
}

impl Found {
    /// Records that something is left behind.
    fn skip(&mut self, item: impl Into<String>, reason: impl Into<String>) {
        self.skipped.push(SkippedItem {
            item: item.into(),
            reason: reason.into(),
        });
    }
}

/// What a file of the old project is.
enum FileVerdict {
    /// An audio file that is carried over.
    Audio(PathBuf),
    /// A file that is left behind, with the reason.
    LeftBehind(&'static str),
}

impl LegacyScanner for FolderLegacyScanner {
    fn scan(&self, source: &Path) -> Result<LegacyPlan, PortError> {
        let entries = fs::read_dir(source).map_err(|e| {
            PortError(format!(
                "cannot read the old project {}: {e}",
                source.display()
            ))
        })?;
        let mut entries: Vec<fs::DirEntry> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());

        let mut found = Found::default();
        for entry in &entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                // Hidden files (`.DS_Store` and friends) are not part of a project and are
                // not worth a line in the report.
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                found.skip(name, "the entry could not be read");
                continue;
            };
            let path = entry.path();
            if kind.is_symlink() {
                found.skip(name, SYMLINK_REASON);
            } else if kind.is_dir() {
                scan_folder(&path, &name, &mut found);
            } else if kind.is_file() {
                match classify(&name, path) {
                    FileVerdict::Audio(path) => {
                        found.recognised = true;
                        found.carried.push((name, path));
                    }
                    FileVerdict::LeftBehind(reason) => {
                        let project_data = is_project_data(&name);
                        found.skip(name, reason);
                        if project_data {
                            found.recognised = true;
                        }
                    }
                }
            } else {
                found.skip(name, NOT_A_PROJECT_FILE);
            }
        }

        if !found.recognised {
            return Err(PortError(format!(
                "{} is not an infamous-audio project (no audio files or project data)",
                source.display()
            )));
        }

        found
            .carried
            .sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        if found.carried.len() > MAX_STEMS {
            let extra = found.carried.len() - MAX_STEMS;
            found.skip(
                format!("{extra} more audio files"),
                format!("a project holds at most {MAX_STEMS} stems"),
            );
            found.carried.truncate(MAX_STEMS);
        }
        let carried_names: Vec<String> = found.carried.iter().map(|(n, _)| n.clone()).collect();
        // The regions of `regions.json`, converted to seconds (spec section 8). A file that
        // was read leaves no "left behind" line; a damaged one leaves the read error in
        // place of the walk's line below.
        let old = regions::read_regions(source, &carried_names);
        found
            .skipped
            .retain(|s| !(s.item == "regions.json" && s.reason == REGIONS_REASON));
        if old.used_beats {
            for item in &mut found.skipped {
                if item.item == "beats.json" {
                    item.reason = CONVERTED_TEMPO_REASON.into();
                }
            }
        }
        found.skipped.extend(old.skipped);
        found.skipped.sort_by(|a, b| a.item.cmp(&b.item));

        let mut carried_names = carried_names;
        if let Some(line) = old.carried {
            carried_names.push(line);
        }
        let audio_files: Vec<PathBuf> = found.carried.into_iter().map(|(_, p)| p).collect();
        let skipped = found.skipped;
        tracing::debug!(
            folder = %source.display(),
            carried = carried_names.len(),
            skipped = skipped.len(),
            "scanned an old project"
        );
        Ok(LegacyPlan {
            name: project_name_for(source),
            report: ImportReport {
                carried: carried_names,
                skipped,
            },
            audio_files,
            regions: old.regions,
        })
    }
}

/// Reads a folder of the old project.
fn scan_folder(path: &Path, name: &str, found: &mut Found) {
    if name == STEMS_DIR {
        // The Python version kept the uploaded audio in `stems/`, not in the root.
        let mut audio = Vec::new();
        let mut others = Vec::new();
        collect_files(path, &format!("{STEMS_DIR}/"), &mut audio, &mut others);
        if audio.is_empty() {
            found.skip(
                format!("{STEMS_DIR}/ ({})", plural(file_count(path))),
                "the stems folder holds no audio files",
            );
        } else {
            found.recognised = true;
            found.carried.extend(audio);
            found.skipped.extend(others);
        }
        return;
    }
    let reason = match name {
        "warped" => {
            found.recognised = true;
            WARPED_REASON
        }
        "midi" => {
            found.recognised = true;
            MIDI_REASON
        }
        "mixdowns" => {
            found.recognised = true;
            MIXDOWNS_REASON
        }
        "regions" => {
            found.recognised = true;
            REGION_EXPORTS_REASON
        }
        _ => "not a project folder of this version",
    };
    found.skip(format!("{name}/ ({})", plural(file_count(path))), reason);
}

/// Reads the files of a folder: the audio that is carried and the rest that is left behind.
fn collect_files(
    dir: &Path,
    prefix: &str,
    audio: &mut Vec<(String, PathBuf)>,
    others: &mut Vec<SkippedItem>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<fs::DirEntry> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let item = format!("{prefix}{name}");
        let Ok(kind) = entry.file_type() else {
            others.push(SkippedItem {
                item,
                reason: "the entry could not be read".into(),
            });
            continue;
        };
        let path = entry.path();
        if kind.is_symlink() {
            others.push(SkippedItem {
                item,
                reason: SYMLINK_REASON.into(),
            });
        } else if kind.is_file() {
            match classify(&name, path) {
                FileVerdict::Audio(path) => audio.push((name, path)),
                FileVerdict::LeftBehind(reason) => {
                    others.push(SkippedItem {
                        item,
                        reason: reason.into(),
                    });
                }
            }
        } else {
            others.push(SkippedItem {
                item: format!("{item}/"),
                reason: NOT_A_PROJECT_FILE.into(),
            });
        }
    }
}

/// Says what a file of the old project is.
fn classify(name: &str, path: PathBuf) -> FileVerdict {
    if is_audio(name) {
        return FileVerdict::Audio(path);
    }
    if let Some(reason) = known_file_reason(name) {
        return FileVerdict::LeftBehind(reason);
    }
    FileVerdict::LeftBehind(NOT_A_PROJECT_FILE)
}

/// The reason a known file of the old project is left behind, if it is a known one.
fn known_file_reason(name: &str) -> Option<&'static str> {
    match name {
        "beats.json" => Some(TEMPO_REASON),
        "regions.json" => Some(REGIONS_REASON),
        "locator.json" => Some(LOCATOR_REASON),
        _ if name.ends_with(".separation.json") => Some(SEPARATION_REASON),
        _ => None,
    }
}

/// Whether a file says that the folder it is in is a project.
fn is_project_data(name: &str) -> bool {
    matches!(name, "beats.json" | "regions.json" | "locator.json")
}

/// Whether a name is that of an audio file.
fn is_audio(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// How many files a folder holds (links are not followed and do not count).
fn file_count(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .count()
    })
}

/// How a number of files is written.
fn plural(n: usize) -> String {
    if n == 1 {
        "1 file".to_owned()
    } else {
        format!("{n} files")
    }
}

/// The name the new project gets.
///
/// A folder name that is not a valid project name (a dot in it, a space at its edge) is
/// sanitised into one that is; a name that cannot be salvaged at all becomes
/// [`ProjectName::untitled`]. The scan never fails because of the name of the old folder.
fn project_name_for(source: &Path) -> ProjectName {
    let folder = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Imported project");
    if let Ok(name) = ProjectName::new(folder) {
        return name;
    }
    let cleaned: String = folder
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .take(ProjectName::MAX_LEN)
        .collect();
    ProjectName::new(cleaned.trim()).unwrap_or_else(|_| ProjectName::untitled())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::UNIX_EPOCH;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    /// An old project with a bit of everything.
    fn old_project(root: &Path) -> PathBuf {
        let p = root.join("Old Song");
        for f in [
            "drums.wav",
            "bass.flac",
            "Vocals.MP3",
            "notes.txt",
            ".DS_Store",
        ] {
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
        // A link that points out of the project: it must never be followed.
        touch(&root.join("outside.wav"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("outside.wav"), p.join("link.wav")).unwrap();
        p
    }

    /// Everything the folder holds: the names, the kinds, the sizes and the modification
    /// times, hashed. The scan must not change a single byte of it.
    #[derive(Debug, PartialEq, Eq)]
    struct Listing {
        hash: String,
        lines: Vec<String>,
    }

    fn listing(dir: &Path) -> Listing {
        let mut lines = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let mut entries: Vec<fs::DirEntry> = fs::read_dir(&d).unwrap().flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let path = entry.path();
                // `symlink_metadata` never follows a link: the link itself is what is listed.
                let meta = fs::symlink_metadata(&path).unwrap();
                let kind = if meta.is_symlink() {
                    "link"
                } else if meta.is_dir() {
                    "dir"
                } else if meta.is_file() {
                    "file"
                } else {
                    "other"
                };
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                let name = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                lines.push(format!("{name}\t{kind}\t{}\t{mtime}", meta.len()));
                if kind == "dir" {
                    stack.push(path);
                }
            }
        }
        lines.sort();
        let mut hasher = blake3::Hasher::new();
        hasher.update(lines.join("\n").as_bytes());
        Listing {
            hash: hasher.finalize().to_hex().to_string(),
            lines,
        }
    }

    fn skipped_of(plan: &LegacyPlan) -> std::collections::BTreeMap<&str, &str> {
        plan.report
            .skipped
            .iter()
            .map(|s| (s.item.as_str(), s.reason.as_str()))
            .collect()
    }

    /// The names the scan carries for a folder that holds the given files.
    fn carried_for(root: &Path, folder: &str, files: &[&str]) -> Vec<String> {
        let p = root.join(folder);
        for f in files {
            touch(&p.join(f));
        }
        FolderLegacyScanner::new().scan(&p).unwrap().report.carried
    }

    #[test]
    fn the_extension_list_is_the_old_app_s_list_plus_caf_and_oga() {
        // `INPUT_SUFFIXES` in `src/infamous_audio/domain/audio_formats.py` at tag v0.11.0, plus
        // the two additions.
        let expected = [
            "aac", "aif", "aifc", "aiff", "amr", "caf", "flac", "m4a", "mp2", "mp3", "mp4", "mpeg",
            "mpg", "mpga", "oga", "ogg", "opus", "ra", "wav", "wave", "webm", "wma",
        ];
        let mut actual: Vec<&str> = AUDIO_EXTENSIONS.to_vec();
        actual.sort_unstable();
        assert_eq!(actual, expected);
    }

    #[test]
    fn the_wave_family_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            carried_for(root.path(), "W", &["a.wav", "b.wave"]),
            ["a.wav", "b.wave"]
        );
    }

    #[test]
    fn the_mpeg_family_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            carried_for(
                root.path(),
                "M",
                &["a.mp3", "b.mpeg", "c.mpg", "d.mpga", "e.mp2"]
            ),
            ["a.mp3", "b.mpeg", "c.mpg", "d.mpga", "e.mp2"]
        );
    }

    #[test]
    fn the_aiff_family_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            carried_for(root.path(), "A", &["a.aiff", "b.aif", "c.aifc"]),
            ["a.aiff", "b.aif", "c.aifc"]
        );
    }

    #[test]
    fn the_ogg_family_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            carried_for(root.path(), "O", &["a.ogg", "b.opus"]),
            ["a.ogg", "b.opus"]
        );
    }

    #[test]
    fn the_mp4_family_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            carried_for(root.path(), "P", &["a.m4a", "b.mp4", "c.aac"]),
            ["a.m4a", "b.mp4", "c.aac"]
        );
    }

    #[test]
    fn the_flac_file_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(carried_for(root.path(), "F", &["a.flac"]), ["a.flac"]);
    }

    #[test]
    fn the_windows_media_file_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(carried_for(root.path(), "W", &["a.wma"]), ["a.wma"]);
    }

    #[test]
    fn the_real_audio_file_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(carried_for(root.path(), "R", &["a.ra"]), ["a.ra"]);
    }

    #[test]
    fn the_webm_file_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(carried_for(root.path(), "V", &["a.webm"]), ["a.webm"]);
    }

    #[test]
    fn the_amr_file_is_carried() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(carried_for(root.path(), "M", &["a.amr"]), ["a.amr"]);
    }

    #[test]
    fn the_caf_file_is_carried() {
        // An addition: the old app rejected `.caf` on upload, but symphonia decodes it.
        let root = tempfile::tempdir().unwrap();
        assert_eq!(carried_for(root.path(), "C", &["a.caf"]), ["a.caf"]);
    }

    #[test]
    fn the_oga_file_is_carried() {
        // An addition: the old app rejected `.oga` on upload, but symphonia decodes it.
        let root = tempfile::tempdir().unwrap();
        assert_eq!(carried_for(root.path(), "G", &["a.oga"]), ["a.oga"]);
    }

    #[test]
    fn the_root_audio_files_are_carried_sorted_by_name() {
        let root = tempfile::tempdir().unwrap();
        let plan = FolderLegacyScanner::new()
            .scan(&old_project(root.path()))
            .unwrap();
        let names: Vec<_> = plan
            .audio_files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Vocals.MP3", "bass.flac", "drums.wav"]);
        assert_eq!(plan.name.as_str(), "Old Song");
        assert_eq!(
            plan.report.carried,
            ["Vocals.MP3", "bass.flac", "drums.wav"]
        );
    }

    #[test]
    fn the_audio_of_the_stems_folder_is_carried() {
        // The Python version kept the uploaded audio in `stems/` (tag v0.11.0,
        // `src/infamous_audio/ui/projects.py`), not in the root of the project.
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("Old Song");
        touch(&p.join("stems/drums.wav"));
        touch(&p.join("stems/bass.flac"));
        touch(&p.join("beats.json"));
        let plan = FolderLegacyScanner::new().scan(&p).unwrap();
        assert_eq!(plan.report.carried, ["bass.flac", "drums.wav"]);
        assert_eq!(plan.audio_files.len(), 2);
        assert!(
            plan.audio_files
                .iter()
                .all(|f| f.starts_with(p.join("stems")))
        );
        // The folder was used, not left behind.
        assert!(!skipped_of(&plan).contains_key("stems/ (2 files)"));
    }

    #[test]
    fn everything_else_is_reported_with_a_reason() {
        let root = tempfile::tempdir().unwrap();
        let plan = FolderLegacyScanner::new()
            .scan(&old_project(root.path()))
            .unwrap();
        let skipped = skipped_of(&plan);
        for item in [
            "beats.json",
            "warped/ (2 files)",
            "midi/ (1 file)",
            "regions.json",
            "regions/ (1 file)",
            "locator.json",
            "mixdowns/ (1 file)",
            "drums.wav.separation.json",
            "notes.txt",
        ] {
            assert!(
                skipped.contains_key(item),
                "{item} missing from {skipped:?}"
            );
        }
        assert!(skipped["beats.json"].contains("tempo"));
        assert!(skipped["midi/ (1 file)"].contains("MIDI"));
        assert!(skipped["warped/ (2 files)"].contains("tempo-warped"));
        // The `touch`-made `regions.json` holds "x" and is damaged: it is now one report
        // line about the read error, not the walk's "waveform editor" line.
        assert!(skipped["regions.json"].contains("regions file cannot be read"));
        // Exactly one `regions.json` line — counted in the `Vec`, because `skipped_of`'s
        // map would collapse a duplicate (later insert wins) and the "exactly one line"
        // contract (the walk's line is removed, `read_regions`' line stands alone) would
        // be invisible there.
        let regions_lines: Vec<&SkippedItem> = plan
            .report
            .skipped
            .iter()
            .filter(|s| s.item == "regions.json")
            .collect();
        assert_eq!(regions_lines.len(), 1, "{:?}", plan.report.skipped);
        assert!(skipped["locator.json"].contains("locator"));
        assert!(skipped["regions/ (1 file)"].contains("region exports"));
        assert!(skipped["mixdowns/ (1 file)"].contains("mixes"));
        assert!(skipped["drums.wav.separation.json"].contains("separation"));
        assert!(
            !skipped.contains_key(".DS_Store"),
            "hidden files are ignored silently"
        );
    }

    #[test]
    fn scanning_never_modifies_the_old_project() {
        let root = tempfile::tempdir().unwrap();
        let p = old_project(root.path());
        let before = listing(&p);
        assert!(before.lines.len() >= 12, "{:?}", before.lines);
        let plan = FolderLegacyScanner::new().scan(&p).unwrap();
        assert!(!plan.audio_files.is_empty());
        let after = listing(&p);
        assert_eq!(after.lines, before.lines);
        assert_eq!(after.hash, before.hash);
    }

    #[test]
    fn regions_are_carried_and_beats_say_why_they_stay() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir(p.join("stems")).unwrap();
        touch(&p.join("stems/drums.wav"));
        fs::write(p.join("beats.json"), r#"{"beats":[0.5,1.0,1.5]}"#).unwrap();
        fs::write(
            p.join("regions.json"),
            r#"[{"id":"a","name":"A","start_beat":0,"end_beat":1,"stems":["drums.wav"]}]"#,
        )
        .unwrap();
        let plan = FolderLegacyScanner::new().scan(p).unwrap();
        assert_eq!(plan.regions.len(), 1);
        assert!(
            plan.report
                .carried
                .iter()
                .any(|c| c == "regions.json (1 region)")
        );
        assert!(!plan.report.skipped.iter().any(|s| s.item == "regions.json"));
        let beats = plan
            .report
            .skipped
            .iter()
            .find(|s| s.item == "beats.json")
            .unwrap();
        assert_eq!(beats.reason, CONVERTED_TEMPO_REASON);
    }

    /// The gating's other side: when `beats.json` did **not** place the regions (it is
    /// there but is not tempo data, and the regions came from their anchors) the reason
    /// is untouched — the tempo still arrives with sub-project 6, and nothing was
    /// converted *with the beats*.
    #[test]
    fn beats_keep_their_tempo_reason_when_the_regions_came_from_anchors() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir(p.join("stems")).unwrap();
        touch(&p.join("stems/drums.wav"));
        fs::write(p.join("beats.json"), r#"{"beats":[1.0,0.5]}"#).unwrap();
        fs::write(
            p.join("regions.json"),
            r#"[{"id":"a","name":"A","start_beat":0,"end_beat":1,"stems":["drums.wav"],
            "anchor_start_seconds":1.0,"anchor_end_seconds":2.0}]"#,
        )
        .unwrap();
        let plan = FolderLegacyScanner::new().scan(p).unwrap();
        assert_eq!(plan.regions.len(), 1, "{:?}", plan.regions);
        assert!(
            plan.report
                .carried
                .iter()
                .any(|c| c == "regions.json (1 region)")
        );
        assert!(!plan.report.skipped.iter().any(|s| s.item == "regions.json"));
        let beats = plan
            .report
            .skipped
            .iter()
            .find(|s| s.item == "beats.json")
            .unwrap();
        assert_eq!(beats.reason, TEMPO_REASON);
    }

    #[test]
    fn a_folder_with_nothing_recognisable_is_not_a_project() {
        let root = tempfile::tempdir().unwrap();
        touch(&root.path().join("Random/readme.txt"));
        let err = FolderLegacyScanner::new()
            .scan(&root.path().join("Random"))
            .unwrap_err();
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
        let plan = FolderLegacyScanner::new()
            .scan(&root.path().join("Empty"))
            .unwrap();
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
        assert!(
            plan.report
                .skipped
                .iter()
                .any(|s| s.item.contains("6 more audio files")),
            "{:?}",
            plan.report.skipped
        );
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
        assert!(
            plan.report
                .skipped
                .iter()
                .any(|s| s.item == "link.wav" && s.reason.contains("symbolic link"))
        );
        // The file the link points at is not part of the project.
        assert!(plan.audio_files.iter().all(|f| f.starts_with(&p)));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_not_followed_either() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        touch(&outside.path().join("secret.wav"));
        let p = root.path().join("Linked");
        touch(&p.join("real.wav"));
        std::os::unix::fs::symlink(outside.path(), p.join("elsewhere")).unwrap();
        let plan = FolderLegacyScanner::new().scan(&p).unwrap();
        assert_eq!(plan.report.carried, ["real.wav"]);
        assert!(
            plan.report
                .skipped
                .iter()
                .any(|s| s.item == "elsewhere" && s.reason.contains("symbolic link"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_regions_json_is_reported_exactly_once() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("regions.json"), "[]").unwrap();
        let p = root.path().join("Linked");
        touch(&p.join("real.wav"));
        std::os::unix::fs::symlink(outside.path().join("regions.json"), p.join("regions.json"))
            .unwrap();
        let plan = FolderLegacyScanner::new().scan(&p).unwrap();
        // The link keeps its walk line ("symbolic link; links are never followed") and
        // gains no read line (`read_small` refuses to follow it): exactly one line, with
        // the walk's reason. Counted in the `Vec`, so a duplicate would be visible.
        let regions_lines: Vec<&SkippedItem> = plan
            .report
            .skipped
            .iter()
            .filter(|s| s.item == "regions.json")
            .collect();
        assert_eq!(regions_lines.len(), 1, "{:?}", plan.report.skipped);
        assert_eq!(regions_lines[0].reason, SYMLINK_REASON);
        assert!(
            !plan
                .report
                .carried
                .iter()
                .any(|c| c.starts_with("regions.json")),
            "{:?}",
            plan.report.carried
        );
    }

    #[test]
    fn a_folder_name_that_is_not_a_valid_project_name_falls_back() {
        let root = tempfile::tempdir().unwrap();
        touch(&root.path().join("my.song.v2/a.wav"));
        let plan = FolderLegacyScanner::new()
            .scan(&root.path().join("my.song.v2"))
            .unwrap();
        assert_eq!(plan.name.as_str(), "my_song_v2");
    }

    #[test]
    fn a_name_that_cannot_be_saved_becomes_untitled_instead_of_panicking() {
        let root = tempfile::tempdir().unwrap();
        touch(&root.path().join(" /a.wav"));
        let plan = FolderLegacyScanner::new()
            .scan(&root.path().join(" "))
            .unwrap();
        assert_eq!(plan.name.as_str(), "Untitled");
    }

    #[test]
    fn the_legacy_projects_folder_is_under_the_home_directory() {
        assert_eq!(
            legacy_projects_dir(Path::new("/home/me")),
            Path::new("/home/me/.infamous-audio/projects")
        );
    }
}
