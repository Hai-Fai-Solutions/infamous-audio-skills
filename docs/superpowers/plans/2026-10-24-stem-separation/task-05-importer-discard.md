# Task 5 — `application`: `StemImporter::discard`

> Task 5 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3 (they share `fakes.rs`; Task 3 lands first) · **Can run in parallel with:** 6 ·
> **Shared files:** **A** (`job_ports.rs`, `fakes.rs`), `adapters/audio-files/src/importer.rs`

Spec section 3, "Atomicity". A separation imports four files; if the third fails, the first two must
go. `StemImporter` has no removal today and `MixExporter::discard` is the pattern to mirror. The
boundary is strict: **bare file name, never a path**, and the folder is always the project's
`audio/`.

**Files:**
- Modify: `crates/application/src/job_ports.rs` (`StemImporter`)
- Modify: `crates/application/src/fakes.rs` (`FakeStemImporter`)
- Modify: `crates/adapters/audio-files/src/importer.rs` (the real implementation + tests)

**Interfaces:**
- `fn discard(&self, file_name: &str, audio_dir: &Path);` — no error: failures are logged

- [ ] **Step 1: Write the failing tests** (`importer.rs`'s test module):

```rust
#[test]
fn discard_removes_a_file_it_wrote() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("mix - drums.wav");
    std::fs::write(&file, b"x").unwrap();
    FileStemImporter::new().discard("mix - drums.wav", dir.path());
    assert!(!file.exists());
}

#[test]
fn discard_refuses_anything_that_is_not_a_bare_name() {
    let dir = tempdir().unwrap();
    let outside = dir.path().parent().unwrap().join("outside.wav");
    std::fs::write(&outside, b"x").unwrap();
    for name in ["../outside.wav", "a/b.wav", "a\\b.wav", ".", "..", "", "/etc/passwd"] {
        FileStemImporter::new().discard(name, dir.path());
    }
    assert!(outside.exists(), "a traversal name must not delete outside audio/");
}

#[test]
fn discarding_a_missing_file_only_logs() {
    let dir = tempdir().unwrap();
    FileStemImporter::new().discard("gone.wav", dir.path());   // must not panic
}
```

`FakeStemImporter` gains `discarded: Arc<Mutex<Vec<(String, PathBuf)>>>` and a `discarded()` accessor
(`Arc<Mutex<_>>`, not `RefCell`: `StemImporter` is held as `Arc<dyn StemImporter>` and must be `Sync`;
the file's other fakes use the same `locked(...)` helper). A test asserts that a recorded discard is
visible to the job tests: `importer.discarded()` returns the `(name, audio_dir)` pairs.

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-audio-files discard`; FAIL to compile (no method).

- [ ] **Step 3: Implement**

`job_ports.rs`:

```rust
/// Removes an audio file this importer wrote, after a job failed part-way.
///
/// `file_name` is a **bare file name** (no folder, no `..`); `audio_dir` is the project's
/// `audio/` folder. Implementations refuse anything else, log a failure, and never return one:
/// a failed discard must not turn a failed job into a different failure.
fn discard(&self, file_name: &str, audio_dir: &Path);
```

`importer.rs`:

```rust
fn discard(&self, file_name: &str, audio_dir: &Path) {
    let bare = !file_name.is_empty()
        && file_name != "." && file_name != ".."
        && !file_name.contains('/') && !file_name.contains('\\')
        && Path::new(file_name).components().count() == 1;
    if !bare {
        tracing::warn!(file = file_name, "refusing to discard a name that is not a bare file name");
        return;
    }
    match std::fs::remove_file(audio_dir.join(file_name)) {
        Ok(()) => tracing::info!(file = file_name, "discarded an import after a failed job"),
        Err(error) => tracing::warn!(file = file_name, %error, "could not discard an import"),
    }
}
```

Use the module's existing logging calls if they differ (`tracing` is what the adapter uses; the
inventory names the macro).

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-audio-files && cargo test -p infamous-application`; expect PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/application/src/job_ports.rs crates/application/src/fakes.rs crates/adapters/audio-files/src/importer.rs
git commit -m "feat(application): discard an import after a failed job"
```
