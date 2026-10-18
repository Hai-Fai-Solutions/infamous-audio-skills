# Task 16 — M6: bundles with symlink cycles cannot hang the catalog; the trust limits are written down

> Task 16 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 14 (catalog.rs ordering; no code dependency) · **Can run in parallel with:** everything outside `catalog.rs`/`manifest.rs` · **Shared files (append conflicts possible):** `crates/adapters/plugins/src/catalog.rs` (Tasks 3, 13, 14, 21), `manifest.rs`
> **Gates sub-project 4:** no

**The gaps (review M6).**
1. `hash_directory` (`manifest.rs`) and `copy_tree` (`catalog.rs`) follow symlinks (`path.is_dir()` is
   true for a link to a directory). A macOS-style bundle directory containing a link `loop -> .`
   makes the walk fail after 40 levels with "Too many levels of symbolic links" (`ELOOP`) and, in
   `install`, leave a half-built `.partial` tree. (Verified: several cyclic links do *not* explode the
   walk exponentially: the first `ELOOP` propagates through `?` and aborts at once, 0.00 s with
   `a`, `b`, `c` all `-> .`. The failure is an error, not a hang.) A link to somewhere else (`x -> /home/me`) is hashed and *copied into the plugin folder*,
   contents and all.
2. Two limits of the trust model were never written down where the code lives.

**The fix.**
- Neither walk follows symlinks. A symlink is **hashed as a link** (its relative path and the link text) and
  **copied as a link** (Unix: `symlink(read_link(from), to)`), so the copy hashes like the source and what
  the bundle contains stays inside the bundle. Regular trees hash exactly as before, so existing
  manifests stay valid (a test pins that).
- A depth cap of 32 levels turns any other pathological tree into an error instead of a long walk.
- The bundle path itself is resolved first (`fs::canonicalize`) when copying, so installing a bundle that is
  *itself* reached through a link still copies real content.
- Documentation, in the code: the module docs of `manifest.rs` and the doc of `verify_at_load`.

**Files:**
- Modify: `crates/adapters/plugins/src/manifest.rs` (`MAX_BUNDLE_DEPTH`, `hash_directory`, module docs, tests)
- Modify: `crates/adapters/plugins/src/catalog.rs` (`copy_tree`, `copy_symlink`, the call in `install`, `verify_at_load` docs, tests)

**Interfaces:**
- Consumes: `hash_bundle` (public, unchanged signature), `copy_tree`/`remove_tree` (private).
- Produces: private `const MAX_BUNDLE_DEPTH: usize = 32` (in `manifest.rs`, `pub(crate)` so `copy_tree` shares it); `copy_tree(from: &Path, to: &Path, depth: usize) -> io::Result<()>`.

- [ ] **Step 1: Write the failing tests**

`manifest.rs` `mod tests` (add `#[cfg(unix)]` where marked; they need `std::os::unix::fs::symlink`):

```rust
    /// Compatibility pin: a tree without symlinks hashes exactly as it did before this task
    /// (sorted by file name; each file contributes its relative path, then its bytes), so the
    /// manifests already written stay valid.
    #[test]
    fn regular_trees_hash_exactly_as_before() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), b"1").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub/b"), b"2").unwrap();
        let mut expected = Sha256::new();
        expected.update(b"a");
        expected.update(b"1");
        expected.update(b"sub/b");
        expected.update(b"2");
        let expected: String = expected.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hash_bundle(dir.path()).unwrap(), expected);
    }

    /// Review finding M6: one link back to the bundle used to fail after 40 levels with ELOOP.
    #[cfg(unix)]
    #[test]
    fn a_symlink_to_the_bundle_itself_is_hashed_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("p.clap");
        fs::create_dir(&bundle).unwrap();
        fs::write(bundle.join("lib"), b"code").unwrap();
        std::os::unix::fs::symlink(".", bundle.join("loop")).unwrap();
        let first = hash_bundle(&bundle).expect("a link must not make the bundle unreadable");
        // Retargeting the link changes the hash; the link is part of the bundle.
        fs::remove_file(bundle.join("loop")).unwrap();
        std::os::unix::fs::symlink("lib", bundle.join("loop")).unwrap();
        assert_ne!(hash_bundle(&bundle).unwrap(), first);
    }

    /// Several links back to the bundle: the walk must stay linear in the bundle's real size.
    #[cfg(unix)]
    #[test]
    fn several_cyclic_links_do_not_explode_the_walk() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("p.clap");
        fs::create_dir(&bundle).unwrap();
        for name in ["a", "b", "c"] {
            std::os::unix::fs::symlink(".", bundle.join(name)).unwrap();
        }
        assert!(hash_bundle(&bundle).is_ok());
    }

    /// What a link points at outside the bundle is not part of the hash.
    #[cfg(unix)]
    #[test]
    fn what_a_link_points_at_outside_the_bundle_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"secret one").unwrap();
        let bundle = dir.path().join("p.clap");
        fs::create_dir(&bundle).unwrap();
        std::os::unix::fs::symlink(&outside, bundle.join("x")).unwrap();
        let before = hash_bundle(&bundle).unwrap();
        fs::write(&outside, b"secret two").unwrap();
        assert_eq!(hash_bundle(&bundle).unwrap(), before);
    }

    #[test]
    fn an_absurdly_deep_tree_is_an_error_not_a_long_walk() {
        let dir = tempfile::tempdir().unwrap();
        let mut deep = dir.path().to_path_buf();
        for _ in 0..(MAX_BUNDLE_DEPTH + 8) {
            deep.push("d");
        }
        fs::create_dir_all(&deep).unwrap();
        let error = hash_bundle(dir.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
    }
```

`catalog.rs` `mod tests`:

```rust
    #[cfg(unix)]
    #[test]
    fn copying_keeps_a_symlink_a_symlink_and_the_copy_hashes_like_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"not part of the bundle").unwrap();
        let source = dir.path().join("p.clap");
        fs::create_dir_all(source.join("Contents")).unwrap();
        fs::write(source.join("Contents/lib"), b"code").unwrap();
        std::os::unix::fs::symlink(".", source.join("loop")).unwrap();
        std::os::unix::fs::symlink(&outside, source.join("out")).unwrap();

        let copy = dir.path().join("copy.clap");
        copy_tree(&source, &copy, 0).expect("a cycle must not break the copy");

        assert!(fs::symlink_metadata(copy.join("loop")).unwrap().file_type().is_symlink());
        assert!(
            fs::symlink_metadata(copy.join("out")).unwrap().file_type().is_symlink(),
            "what the link points at outside the bundle was copied into the plugin folder"
        );
        assert_eq!(fs::read_link(copy.join("loop")).unwrap(), Path::new("."));
        assert_eq!(hash_bundle(&copy).unwrap(), hash_bundle(&source).unwrap());
    }

    #[test]
    fn copying_a_plain_bundle_still_copies_content() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("p.clap");
        fs::write(&source, b"flat file").unwrap();
        let copy = dir.path().join("copy.clap");
        copy_tree(&source, &copy, 0).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"flat file");
    }
```

- [ ] **Step 2: Run to verify they fail**

Run (`several_cyclic_links_do_not_explode_the_walk` is excluded: on the old code it fails at once with
`ELOOP`, it is not a hang, so it is not a red for "explosion" but a regression guard):
`cargo test -p infamous-adapter-plugins --lib -- regular_trees a_symlink_to_the_bundle what_a_link absurdly copying_keeps copying_a_plain`

Expected: `regular_trees_hash_exactly_as_before` PASSES (the pin: it must be green before *and* after);
`a_symlink_to_the_bundle_itself_is_hashed_not_followed` FAILS with "Too many levels of symbolic links";
`what_a_link_points_at_outside_the_bundle_is_not_read` FAILS (the hash changed with the outside file);
`an_absurdly_deep_tree_is_an_error_not_a_long_walk` FAILS (`unwrap_err` on an `Ok`);
`copying_keeps_a_symlink_a_symlink…` FAILS to compile (`copy_tree` takes two arguments). Add the `depth`
parameter first (unused, `_depth`) to see its runtime failure (the copy follows the link and errors with
ELOOP). Mutation checks observed: following links again in `hash_directory` fails three manifest tests;
removing the depth guard fails the deep-tree test; copying links as content fails the copy test.

- [ ] **Step 3: Implement**

`manifest.rs`:

```rust
/// How deep a bundle's directory tree may nest. Real bundles are three or four levels deep; the cap
/// turns a pathological tree into an error instead of an endless walk.
pub(crate) const MAX_BUNDLE_DEPTH: usize = 32;
```

`hash_bundle` calls `hash_directory(path, path, 0, &mut hasher)?`, and:

```rust
fn hash_directory(root: &Path, dir: &Path, depth: usize, hasher: &mut Sha256) -> io::Result<()> {
    if depth > MAX_BUNDLE_DEPTH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is nested more than {MAX_BUNDLE_DEPTH} levels deep", dir.display()),
        ));
    }
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        // `file_type` does not follow links: a symlink is a link, never the thing it points at.
        let kind = entry.file_type()?;
        let relative = path.strip_prefix(root).unwrap_or(&path);
        if kind.is_symlink() {
            hasher.update(b"symlink:");
            hasher.update(relative.to_string_lossy().as_bytes());
            hasher.update(b"->");
            hasher.update(fs::read_link(&path)?.to_string_lossy().as_bytes());
        } else if kind.is_dir() {
            hash_directory(root, &path, depth + 1, hasher)?;
        } else {
            hasher.update(relative.to_string_lossy().as_bytes());
            hasher.update(fs::read(&path)?);
        }
    }
    Ok(())
}
```

Extend the module docs of `manifest.rs` (after the existing paragraph):

```rust
//!
//! # What the hash does and does not defend against
//!
//! * **Corruption and accidents**, yes: a first-party bundle that changed since packaging is refused
//!   (`verify` at scan time, `verify_at_load` right before the loader gets the path).
//! * **An attacker who can write the plugin folder**, no: the manifest lives in the same
//!   user-writable folder as the bundle, so whoever can replace the bundle can replace the hash.
//!   Signing the manifest is part of distribution (sub-project 10); until then the manifest is
//!   *unsigned* and the architecture overview's "signed manifest" is a target, not a fact.
//! * **Time of check to time of use**: `verify_at_load` re-hashes immediately before returning
//!   the path, but the host `dlopen`s it afterwards. A writer who wins that race is the same
//!   attacker as above. Closing the window would mean loading from a private copy or a file
//!   descriptor; it is not planned.
//! * **Symlinks** inside a bundle are hashed as links and copied as links; they are never followed,
//!   and a tree deeper than [`MAX_BUNDLE_DEPTH`] is an error.
```

`catalog.rs`: replace `copy_tree` and use it in `install`:

```rust
fn copy_tree(from: &Path, to: &Path, depth: usize) -> io::Result<()> {
    if depth > MAX_BUNDLE_DEPTH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is nested more than {MAX_BUNDLE_DEPTH} levels deep", from.display()),
        ));
    }
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_symlink() {
        copy_symlink(from, to)
    } else if kind.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()), depth + 1)?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

/// Recreates a symlink with the same link text; never follows it.
#[cfg(unix)]
fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

#[cfg(not(unix))]
fn copy_symlink(from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{} is a symbolic link, which this platform cannot copy", from.display()),
    ))
}
```
(import `crate::manifest::MAX_BUNDLE_DEPTH`.) In `install`, the bundle itself may be reached through a
link, so resolve it first and clean up after a failed copy:

```rust
        let _ = remove_tree(&partial);
        let resolved = fs::canonicalize(&source).map_err(|e| io_error("cannot resolve the bundle", e))?;
        if let Err(error) = copy_tree(&resolved, &partial, 0) {
            let _ = remove_tree(&partial);
            return Err(io_error("cannot copy the plugin", error));
        }
```

Add to the doc comment of `verify_at_load` one sentence: "The bytes can still change between this
re-hash and the loader's `dlopen` (time of check to time of use); see the trust notes in `manifest.rs`."

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-plugins`
Expected: PASS, now including `several_cyclic_links_do_not_explode_the_walk` (instant) and every earlier
catalog and `real_helper` test (flat-file bundles are unaffected).

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/plugins
git commit -m "fix(plugins): never follow symlinks when hashing or copying a bundle"
```
