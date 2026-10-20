//! The real stem importer: copy into the project, hash, decode, resample, cache.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use infamous_application::{
    CancelToken, ImportRequest, ImportedStem, PortError, PrepareError, PrepareSource,
    PreparedSource, SourceCache, StemImporter,
};
use infamous_units::SampleRate;

use crate::{FileSourceCache, RubatoFactory, SymphoniaDecoder};

/// The longest stem a file under `audio/` may have.
const MAX_STEM_CHARS: usize = 60;

/// A file name for `source` that is safe inside `audio/` and not `taken`.
///
/// The name is made from the *file name* of `source` only: no directory part of the path
/// can reach it. Everything that is not an ASCII letter, a digit, a space, `-` or `_`
/// becomes `_`, so the result can never contain a path separator, a `..` or a NUL byte.
/// The extension is lower-cased and must be 1–5 ASCII alphanumerics; anything else falls
/// back to `wav`. When `taken` says the name is in use, `-2`, `-3`, … are added before
/// the extension until it is free.
pub fn safe_audio_name(source: &Path, taken: &dyn Fn(&str) -> bool) -> String {
    let file = source.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let (stem, ext) = match file.rfind('.') {
        Some(0) | None => (file, ""),
        Some(at) => (&file[..at], &file[at + 1..]),
    };
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Trim, cut to the limit, and trim again: cutting can leave a trailing space.
    let mut stem: String = cleaned
        .trim()
        .chars()
        .take(MAX_STEM_CHARS)
        .collect::<String>()
        .trim()
        .to_owned();
    if stem.is_empty() {
        stem = "stem".into();
    }
    let ext = ext.to_ascii_lowercase();
    let ext = if (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        ext
    } else {
        "wav".into()
    };
    let mut name = format!("{stem}.{ext}");
    let mut n = 2;
    while taken(&name) {
        name = format!("{stem}-{n}.{ext}");
        n += 1;
    }
    name
}

/// Imports stems into a project folder and prepares them in that project's `cache/`.
///
/// The importer is stateless: the project's folders arrive with every request, so one
/// importer serves every project and can be used from any worker thread.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileStemImporter;

impl FileStemImporter {
    /// An importer.
    pub fn new() -> Self {
        Self
    }

    /// The content hash of `path` (blake3, hex).
    fn content_hash(cache_dir: &Path, path: &Path) -> Result<String, PrepareError> {
        let cache = FileSourceCache::new(cache_dir);
        Ok(cache.fingerprint(path)?.0)
    }

    /// Decodes, resamples and caches `path`; `progress` runs from `from` to 1.0.
    fn run_prepare(
        &self,
        path: &Path,
        cache_dir: &Path,
        rate: SampleRate,
        cancel: &CancelToken,
        from: f32,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PreparedSource, PrepareError> {
        let cache = FileSourceCache::new(cache_dir);
        let factory = RubatoFactory;
        let span = 1.0 - from;
        let rate_value = rate.0.max(1) as f32;
        let prepared = {
            let mut decoded = |frames: u64| {
                // The decoder does not know the length of the file: approach 1.0 smoothly
                // (half way at two minutes).
                let seconds = frames as f32 / rate_value;
                progress(from + span * (1.0 - 1.0 / (1.0 + seconds / 120.0)));
            };
            PrepareSource::new(&SymphoniaDecoder, &factory, &cache).run(
                path,
                rate,
                cancel,
                &mut decoded,
            )?
        };
        progress(1.0);
        Ok(prepared)
    }

    /// Hashes the copied file and prepares it; the caller removes the copy when this fails.
    fn finish_import(
        &self,
        request: &ImportRequest,
        name: &str,
        target: &Path,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<ImportedStem, PrepareError> {
        let hash = Self::content_hash(&request.cache_dir, target).map_err(|e| named(e, target))?;
        let prepared = self
            .run_prepare(
                target,
                &request.cache_dir,
                request.rate,
                cancel,
                0.3,
                progress,
            )
            .map_err(|e| named(e, target))?;
        Ok(ImportedStem {
            audio_file: format!("audio/{name}"),
            content_hash: hash,
            display_name: request
                .source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("stem")
                .to_owned(),
            prepared,
        })
    }
}

/// Names the file in an error, so that a failed job says which file failed.
fn named(error: PrepareError, file: &Path) -> PrepareError {
    match error {
        PrepareError::Port(port) => {
            let name = file
                .file_name()
                .unwrap_or(file.as_os_str())
                .to_string_lossy()
                .into_owned();
            PrepareError::Port(PortError(format!("{name}: {port}")))
        }
        other => other,
    }
}

/// The error of a folder the importer may not write into.
fn refused(dir: &Path) -> PrepareError {
    PrepareError::Port(PortError(format!(
        "{} is not a folder of the project",
        dir.display()
    )))
}

/// Checks that `dir` is a real folder and not a symlink.
///
/// A symlink may point anywhere, so it is never written through: the folders of a project
/// are real folders of that project. The storage checks this as well, but the importer
/// writes the files itself and must not be tricked into writing them elsewhere.
fn check_folder(dir: &Path) -> Result<(), PrepareError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => Err(refused(dir)),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(refused(dir)),
        Err(e) => Err(PrepareError::Port(PortError(format!(
            "{}: {e}",
            dir.display()
        )))),
    }
}

/// Copies `source` to `target` through a temporary name, checking `cancel` every megabyte.
///
/// The copy is published with a rename, so `target` never holds half a file; a failure
/// removes the temporary file again.
fn copy_atomically(
    source: &Path,
    target: &Path,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(f32),
) -> Result<(), PrepareError> {
    let port = |e: std::io::Error, path: &Path| {
        PrepareError::Port(PortError(format!("{}: {e}", path.display())))
    };
    let mut input = File::open(source).map_err(|e| port(e, source))?;
    let total = input.metadata().map_or(0, |m| m.len()).max(1);
    let mut temp_name = target
        .file_name()
        .map(std::ffi::OsString::from)
        .unwrap_or_default();
    temp_name.push(std::ffi::OsStr::new(".importing"));
    let temp = target.with_file_name(temp_name);
    let result = (|| {
        let mut output = File::create(&temp).map_err(|e| port(e, &temp))?;
        let mut buffer = vec![0_u8; 1 << 20];
        let mut done = 0_u64;
        loop {
            if cancel.is_cancelled() {
                return Err(PrepareError::Cancelled);
            }
            let n = input.read(&mut buffer).map_err(|e| port(e, source))?;
            if n == 0 {
                break;
            }
            output.write_all(&buffer[..n]).map_err(|e| port(e, &temp))?;
            done += n as u64;
            progress(0.3 * (done as f32 / total as f32).min(1.0));
        }
        output.sync_all().map_err(|e| port(e, &temp))?;
        fs::rename(&temp, target).map_err(|e| port(e, target))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

impl StemImporter for FileStemImporter {
    fn import(
        &self,
        request: &ImportRequest,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<ImportedStem, PrepareError> {
        if cancel.is_cancelled() {
            return Err(PrepareError::Cancelled);
        }
        let name = safe_audio_name(&request.source, &|n| request.audio_dir.join(n).exists());
        let target = request.audio_dir.join(&name);
        // The folders of the project are checked before anything is written: a symlink is
        // never written through.
        check_folder(&request.audio_dir).map_err(|e| named(e, &target))?;
        check_folder(&request.cache_dir).map_err(|e| named(e, &target))?;
        copy_atomically(&request.source, &target, cancel, progress)?;
        let outcome = self.finish_import(request, &name, &target, cancel, progress);
        if outcome.is_err() {
            // Whatever went wrong after the copy, the project folder is left as it was.
            let _ = fs::remove_file(&target);
        }
        outcome
    }

    fn prepare(
        &self,
        audio_file: &Path,
        cache_dir: &Path,
        rate: SampleRate,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PreparedSource, PrepareError> {
        // The cache folder is checked before anything is written: a symlink is never written
        // through.
        check_folder(cache_dir).map_err(|e| named(e, audio_file))?;
        self.run_prepare(audio_file, cache_dir, rate, cancel, 0.0, progress)
    }
}

#[cfg(test)]
mod hash_tests {
    use super::*;

    #[test]
    fn a_file_that_cannot_be_hashed_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.wav");
        let err = FileStemImporter::content_hash(dir.path(), &missing).unwrap_err();
        assert!(matches!(err, PrepareError::Port(_)), "{err:?}");
    }

    #[test]
    fn a_file_that_can_be_hashed_has_a_hex_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        std::fs::write(&path, b"not audio, but bytes").unwrap();
        let hash = FileStemImporter::content_hash(dir.path(), &path).unwrap();
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{hash}");
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;
    use std::path::Path;

    fn free(_: &str) -> bool {
        false
    }

    #[test]
    fn ordinary_names_are_kept() {
        assert_eq!(
            safe_audio_name(Path::new("/in/Kick Drum-1.WAV"), &free),
            "Kick Drum-1.wav"
        );
    }

    #[test]
    fn path_syntax_and_odd_characters_are_neutralised() {
        assert_eq!(
            safe_audio_name(Path::new("/in/Bäss:live?.flac"), &free),
            "B_ss_live_.flac"
        );
        assert_eq!(
            safe_audio_name(Path::new("../../evil.wav"), &free),
            "evil.wav"
        );
        assert_eq!(
            safe_audio_name(Path::new("/in/.hidden"), &free),
            "_hidden.wav"
        );
        assert_eq!(safe_audio_name(Path::new("/in/noext"), &free), "noext.wav");
        assert_eq!(
            safe_audio_name(Path::new("/in/a.thisisnotanext"), &free),
            "a.wav"
        );
        assert_eq!(safe_audio_name(Path::new("/in/   .wav"), &free), "stem.wav");
    }

    #[test]
    fn long_names_are_cut() {
        let long = format!("/in/{}.wav", "x".repeat(200));
        assert_eq!(
            safe_audio_name(Path::new(&long), &free).len(),
            60 + ".wav".len()
        );
    }

    #[test]
    fn collisions_get_a_counter_before_the_extension() {
        let taken = |n: &str| matches!(n, "kick.wav" | "kick-2.wav");
        assert_eq!(
            safe_audio_name(Path::new("/in/kick.wav"), &taken),
            "kick-3.wav"
        );
    }

    // --- the hostile names: a name must never carry a path out of `audio/`.

    #[test]
    fn a_directory_path_is_never_part_of_the_name() {
        assert_eq!(
            safe_audio_name(Path::new("/in/../../etc/passwd"), &free),
            "passwd.wav"
        );
        assert_eq!(
            safe_audio_name(Path::new("/in/sub/dir/deep.wav"), &free),
            "deep.wav"
        );
    }

    #[test]
    fn a_name_with_a_path_separator_cannot_escape_the_audio_folder() {
        let nasty = [
            "/in/../../etc/passwd",
            "/in/..\\..\\windows\\system32\\config.wav",
            "/in/a/b.wav",
        ];
        for path in nasty {
            let name = safe_audio_name(Path::new(path), &free);
            assert!(!name.contains('/'), "{path} -> {name}");
            assert!(!name.contains('\\'), "{path} -> {name}");
            let joined = Path::new("/project/audio").join(&name);
            assert_eq!(joined.parent(), Some(Path::new("/project/audio")));
        }
    }

    #[test]
    fn a_name_with_a_nul_byte_is_neutralised() {
        let name = safe_audio_name(Path::new("bad\0name.wav"), &free);
        assert!(!name.contains('\0'), "{name:?}");
        assert_eq!(name, "bad_name.wav");
    }

    #[test]
    fn a_name_of_only_dots_is_neutralised() {
        for path in [".", "..", "...", "...."] {
            let name = safe_audio_name(Path::new(path), &free);
            assert!(!name.starts_with('.'), "{path} -> {name}");
            assert!(!name.contains(".."), "{path} -> {name}");
            assert!(name.ends_with(".wav"), "{path} -> {name}");
        }
        assert_eq!(safe_audio_name(Path::new("..."), &free), "__.wav");
    }

    #[test]
    fn a_unicode_name_is_neutralised() {
        let name = safe_audio_name(Path::new("/in/日本語の曲.wav"), &free);
        assert!(name.is_ascii(), "{name}");
        assert_eq!(name, "_____.wav");
    }

    #[test]
    fn every_made_name_is_a_plain_file_name() {
        let nasty = [
            "/in/../../etc/passwd",
            "/in/Bäss: live?.wav",
            "/in/..\\evil.wav",
            "/in/日本語.wav",
            "/in/...",
            "/in/trailing space .wav",
        ];
        for path in nasty {
            let name = safe_audio_name(Path::new(path), &free);
            assert!(!name.is_empty(), "{path}");
            assert!(name.is_ascii(), "{path} -> {name}");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')),
                "{path} -> {name}"
            );
            assert!(!name.starts_with('.'), "{path} -> {name}");
            assert!(!name.ends_with(' '), "{path} -> {name}");
            assert!(!name.ends_with('.'), "{path} -> {name}");
        }
    }
}
