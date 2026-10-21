# Task 8 — `ProjectRepository::export_path` (port, fake, folder repository)

> Task 8 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 3, 14 · **Shared files:** **A** (`fakes.rs`, `session/mod.rs` — `NoRepository`), `storage_ports.rs`, `storage/src/repository.rs`

A region export writes into the project's `exports/` folder and never overwrites a file: a taken
name gets `-2`, `-3`, … (spec section 7). The repository is the one place that knows the folder, so
it hands out the free path. It also owns the slug rule, so a region called `../../etc` can never
name a path.

**Files:**
- Modify: `crates/application/src/storage_ports.rs` (trait method, `export_slug`)
- Modify: `crates/application/src/lib.rs` (`export_slug` joins the existing grouped `pub use storage_ports::{…}`)
- Modify: `crates/application/src/session/mod.rs` (`NoRepository::export_path`)
- Modify: `crates/application/src/fakes.rs` (`FakeProjectRepository::export_path`, `take_export`)
- Modify: `crates/adapters/storage/src/repository.rs` (`FolderRepository::export_path`, tests)

**Interfaces:**
- Consumes: `StorageError`, `FolderRepository::open_root`, the `EXPORTS_DIR` constant.
- Produces:
  - `ProjectRepository::export_path(&self, stem: &str, extension: &str) -> Result<PathBuf, StorageError>`
    — `stem` is already a slug; returns `<root>/exports/<stem>.<extension>`, or the first free
    `<stem>-N.<extension>` for N in 2…999; creates `exports/` when missing; `Io` when all are taken
  - `pub fn export_slug(text: &str) -> String` — lowercase ASCII letters and digits, every other run
    of characters becomes one `-`, no leading/trailing `-`, at most 48 chars, `"export"` when empty
  - `FakeProjectRepository::export_path` returns `/project/exports/<stem>.<ext>` unless the name was
    marked taken with `take_export(&self, file_name: &str)`; then `-2`, `-3`, …

- [x] **Step 1: Write the failing tests**

In `crates/application/src/storage_ports.rs` (add a tests module):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_safe_ascii() {
        assert_eq!(export_slug("Song – Chorus 2"), "song-chorus-2");
        assert_eq!(export_slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(export_slug("  "), "export");
        assert_eq!(export_slug("Ärger"), "rger");
        assert_eq!(export_slug(&"a".repeat(100)).len(), 48);
    }

    #[test]
    fn a_slug_cut_at_the_limit_does_not_end_in_a_dash() {
        let text = format!("{}-b", "a".repeat(47));
        assert!(!export_slug(&text).ends_with('-'));
    }
}
```

In `crates/adapters/storage/src/repository.rs` tests:

```rust
    #[test]
    fn an_export_path_lies_in_the_exports_folder() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        let path = r.export_path("song-chorus", "wav").unwrap();
        assert_eq!(path, root.join("exports/song-chorus.wav"));
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        std::fs::write(root.join("exports/song.wav"), b"x").unwrap();
        std::fs::write(root.join("exports/song-2.wav"), b"x").unwrap();
        assert_eq!(r.export_path("song", "wav").unwrap(), root.join("exports/song-3.wav"));
    }

    #[test]
    fn a_missing_exports_folder_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        std::fs::remove_dir(root.join("exports")).unwrap();
        r.export_path("song", "wav").unwrap();
        assert!(root.join("exports").is_dir());
    }

    #[test]
    fn an_exports_symlink_out_of_the_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        std::fs::remove_dir(root.join("exports")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("exports")).unwrap();
        assert!(matches!(r.export_path("song", "wav"), Err(StorageError::Escapes { .. })));
    }

    #[test]
    fn an_export_path_needs_an_open_project() {
        assert!(matches!(repo().export_path("song", "wav"), Err(StorageError::NoProject)));
    }
```

(The symlink test is Unix-only: put `#[cfg(unix)]` on it. If `open_root` reports a closed project
with another error than `NoProject`, use that error and say so in your report.)

- [x] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-application --features fakes storage_ports && cargo test -p infamous-adapter-storage export`
Expected: FAIL to compile — `export_slug` and `export_path` not found.

- [x] **Step 3: Implement**

`storage_ports.rs` — the trait method, documented:

```rust
    /// A path in the open project's `exports/` folder for `stem.extension` that is not taken
    /// yet: the name itself, or the first free `stem-N.extension` (N from 2). `stem` must be
    /// a slug ([`export_slug`]).
    fn export_path(&self, stem: &str, extension: &str) -> Result<PathBuf, StorageError>;
```

and the free function:

```rust
/// The longest slug [`export_slug`] makes.
const MAX_SLUG: usize = 48;

/// A file-name-safe form of `text`: lowercase ASCII letters and digits, every other run of
/// characters one `-`, no dash at either end, at most 48 characters; `export` when nothing is left.
pub fn export_slug(text: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            if dash && !slug.is_empty() {
                slug.push('-');
            }
            dash = false;
            slug.push(c.to_ascii_lowercase());
        } else {
            dash = true;
        }
        if slug.len() >= MAX_SLUG {
            break;
        }
    }
    slug.truncate(MAX_SLUG);
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() { "export".to_owned() } else { slug }
}
```

`repository.rs` — in the `impl ProjectRepository for FolderRepository`:

```rust
    fn export_path(&self, stem: &str, extension: &str) -> Result<PathBuf, StorageError> {
        let root = self.open_root()?;
        // The exports folder is a real folder of the project: a symlink is refused, and a
        // folder that is not there yet is created inside the project.
        let dir = ensure_dir(&root, EXPORTS_DIR)?;
        // The first free name: the name itself, then `-2`, `-3`, … An export never
        // overwrites a file that is already in the folder.
        for n in 1..1_000_u32 {
            let name = if n == 1 {
                format!("{stem}.{extension}")
            } else {
                format!("{stem}-{n}.{extension}")
            };
            let candidate = dir.join(&name);
            if !candidate.exists() {
                return Ok(candidate);
            }
        }
        Err(StorageError::Io {
            path: dir,
            reason: format!("every name for {stem} is taken"),
        })
    }
```

> **Fixed against the code:** the earlier draft of this snippet built on `resolve_inside` plus a
> manual `create_dir_all` and a second `resolve_inside` check. The module already has `ensure_dir`
> — the helper `audio_dir`, `cache_dir` and the autosave use for exactly this (refuse any symlink,
> create a missing folder inside the project, re-check afterwards) — so `export_path` uses it too.
> The symlink test passes either way; `ensure_dir` additionally refuses a link that points *inside*
> the project, like every other folder of a project.

`NoRepository::export_path` returns `Err(Self::error())`.

`FakeProjectRepository`: a `taken: Rc<RefCell<BTreeSet<String>>>` field; `take_export` inserts a
file name; `export_path` loops like the real one over `/project/exports/…` names in `taken`
(no file system) and records nothing in `calls`.

- [x] **Step 4: Run the tests**

Run the commands of Step 2, then `cargo test --workspace --no-default-features`.
Expected: PASS.

- [x] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application crates/adapters/storage
git commit -m "feat(storage): export paths in the project's exports folder that never overwrite a file"
```
