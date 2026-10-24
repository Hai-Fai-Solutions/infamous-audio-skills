# Task 14 — Desktop: cache dir, helper resolution, wiring

> Task 14 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 6, 7, 9 · **Can run in parallel with:** 13 · **Shared files:** **D** (`paths.rs`,
> `bootstrap.rs`, `options.rs`), `apps/desktop/Cargo.toml`

Spec sections 5, 8 and 9. The composition root: where the cache lives on each platform, where the
bundled helper is looked for (the same rule as the scan helper), and the one place the two adapters
are constructed. Nothing here decides anything about separation — it only hands the ports to the
session and exposes the store to the window.

- [ ] **Step 0: Ten minutes with the desktop seams** (read only, no edits)

`paths.rs`: `Paths` fields, `for_os`/`under`/`sandboxed`, `XdgDirs`. `options.rs`: `Cli::to_bootstrap`
and the `--data-dir` branch. `bootstrap.rs`: `Runtime`, `Parts`, `build`, `assemble`, `scan_helper`,
`helper_file_name`, `bundled_dir`, and where `exe_dir` comes from. `pump.rs`: `Pump::{new, tick,
drain_jobs}`, and how `Runtime` is reached from the pump. `model/mod.rs`: `AppModel::new`, every
`AppModel { … }` literal, `JobView`, the `apply` arms for `JobStarted`/`JobProgress`/`JobFinished`.
`ui/mod.rs`: the heartbeat that writes `Signals` and the jobs line. If a name below differs from the
code, fix **this task file** in the same commit and say so.

**Files:**
- Modify: `apps/desktop/src/paths.rs` (`XdgDirs::cache`, `Paths::cache_dir`, `models_dir()`)
- Modify: `apps/desktop/src/paths.rs` tests (every `Paths { … }` literal gains the field)
- Modify: `apps/desktop/src/bootstrap.rs` (`separation_helper`, `Parts`, `Runtime`, `assemble`)
- Modify: `apps/desktop/src/options.rs` tests (the `--data-dir` expectations)
- Modify: `apps/desktop/Cargo.toml` (`infamous-adapter-separation`)

**Interfaces:**
- `Paths::cache_dir: PathBuf`; `Paths::models_dir(&self) -> PathBuf` (`<cache>/models`)
- `fn separation_helper(exe_dir: &Path) -> PathBuf` — `INFAMOUS_SEPARATE_HELPER` if it names a
  file, else beside the executable, then one folder above
- `Runtime::models` — `Option<Arc<dyn SeparationModels>>` (the window seeds its view from it)

- [ ] **Step 1: Write the failing tests** (`paths.rs`):

```rust
#[test]
fn the_cache_follows_the_platform() {
    let xdg = XdgDirs { cache: Some("/x/cache".into()), ..Default::default() };
    let p = Paths::for_os("linux", Path::new("/home/me"), &xdg, Path::new("/opt"));
    assert_eq!(p.cache_dir, Path::new("/x/cache/infamous-audio"));
    assert_eq!(p.models_dir(), Path::new("/x/cache/infamous-audio/models"));
    let p = Paths::for_os("linux", Path::new("/home/me"), &Default::default(), Path::new("/opt"));
    assert_eq!(p.cache_dir, Path::new("/home/me/.cache/infamous-audio"));
    let p = Paths::for_os("macos", Path::new("/Users/me"), &Default::default(), Path::new("/Applications"));
    assert_eq!(p.cache_dir, Path::new("/Users/me/Library/Caches/infamous-audio"));
}

#[test]
fn a_relative_xdg_cache_home_is_ignored() {
    let xdg = XdgDirs { cache: Some("relative".into()), ..Default::default() };
    let p = Paths::for_os("linux", Path::new("/home/me"), &xdg, Path::new("/opt"));
    assert_eq!(p.cache_dir, Path::new("/home/me/.cache/infamous-audio"));
}

#[test]
fn the_sandbox_keeps_the_cache_below_its_root() {
    let platform = Paths::for_os("linux", Path::new("/home/me"), &Default::default(), Path::new("/opt"));
    assert_eq!(Paths::under(Path::new("/tmp/t")).cache_dir, Path::new("/tmp/t/cache"));
    assert_eq!(Paths::sandboxed(Path::new("/tmp/t"), platform).cache_dir, Path::new("/tmp/t/cache"));
}
```

`bootstrap.rs`:

```rust
#[test]
fn the_separation_helper_is_looked_for_like_the_scan_helper() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("profile/deps");
    std::fs::create_dir_all(&exe).unwrap();
    assert_eq!(separation_helper(&exe), dir.path().join("profile/infamous-separate"));
    std::fs::write(dir.path().join("profile/infamous-separate"), b"").unwrap();
    assert_eq!(separation_helper(&exe), dir.path().join("profile/infamous-separate"));
    std::fs::write(exe.join("infamous-separate"), b"").unwrap();
    assert_eq!(separation_helper(&exe), exe.join("infamous-separate"));
}
```

And in the existing `build` smoke test (the one that builds with a fake backend and `Paths::under`):

```rust
assert!(runtime.models.is_some(), "the window needs the store even while the file is missing");
assert_eq!(runtime.models.as_ref().unwrap().status(), ModelStatus::Missing);
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop paths`; FAIL to compile.

- [ ] **Step 3: Implement**

`paths.rs`: `XdgDirs { config, cache, state }`; `Paths::for_os`:

```rust
// macOS
cache_dir: home.join("Library/Caches/infamous-audio"),
// Linux
let cache = absolute(&xdg.cache).map_or_else(|| home.join(".cache"), Path::to_path_buf);
cache_dir: cache.join("infamous-audio"),
```

`Paths::under` → `cache_dir: root.join("cache")`; `Paths::sandboxed` → `cache_dir: root.join("cache")`
(the sandbox owns its cache: the weights are a download, not shared with the CLI).
`pub fn models_dir(&self) -> PathBuf { self.cache_dir.join("models") }`.

`bootstrap.rs`:

```rust
/// Where the separation helper is.
///
/// The rule is the scan helper's — beside the executable, then the folder above (a cargo
/// test binary lives in `<profile>/deps/`) — with one override: `INFAMOUS_SEPARATE_HELPER`
/// names the binary outright. A development tree and the opt-in headless walk use it;
/// a release ships the helper next to the executable and never sets it.
fn separation_helper(exe_dir: &Path) -> PathBuf {
    let name = format!("infamous-separate{}", std::env::consts::EXE_SUFFIX);
    if let Some(named) = std::env::var_os("INFAMOUS_SEPARATE_HELPER").map(PathBuf::from)
        && named.is_file()
    {
        return named;
    }
    let beside = exe_dir.join(&name);
    if beside.is_file() { return beside; }
    exe_dir.parent().map_or_else(|| beside.clone(), |parent| parent.join(&name))
}
```

`Parts` gains `separator: Arc<dyn StemSeparator>`, `models: Arc<dyn SeparationModels>`; `build()`
constructs them beside the scan helper (`exe_dir` is already there):

```rust
let models: Arc<dyn SeparationModels> = Arc::new(HttpModelStore::new(paths.models_dir()));
let separator: Arc<dyn StemSeparator> = Arc::new(SubprocessSeparator::new(separation_helper(&exe_dir)));
```

`Runtime` gains `pub models: Option<Arc<dyn SeparationModels>>` (filled from `parts`); `assemble`
adds `.with_separation(Arc::clone(&parts.separator), Arc::clone(&parts.models))` after
`.with_peaks(...)`.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-desktop && mise run rs-check`; expect PASS,
  including the existing `--data-dir` tests (they gain one `cache_dir` assertion each).

- [ ] **Step 5: Commit**

```bash
git add apps/desktop
git commit -m "feat(desktop): the cache folder and the separation adapters at the composition root"
```
