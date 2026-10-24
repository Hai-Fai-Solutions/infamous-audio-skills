# Task 14 — Desktop: cache dir, helper override, wiring

> Task 14 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 6, 7, 9, **13** (the `with_separation` builder and the handler fields land there) ·
> **Can run in parallel with:** – · **Shared files:** **D** (`paths.rs`, `lib.rs`, `options.rs`,
> `bootstrap.rs`), `apps/desktop/Cargo.toml`

Spec sections 5, 8 and 9. The composition root: where the cache lives on each platform, how the
helper override is carried (never read inside `Paths`), and the one place the two adapters are
constructed. Nothing here decides anything about separation — it hands the ports to the session and
exposes them to the window.

- [ ] **Step 0: Ten minutes with the desktop seams** (read only, no edits)

`paths.rs`: `Paths` fields, `for_os`/`under`/`sandboxed`/`none`, `XdgDirs`. `options.rs`:
`Cli::to_bootstrap`. `lib.rs`: the `XdgDirs { … }` literal in `start` (~`:62`) and the CLI branch.
`bootstrap.rs`: `Runtime`, `Parts`, `build`, `assemble`, `scan_helper`, `helper_file_name`,
`bundled_dir`, where `exe_dir` comes from. `pump.rs`: `Pump::new`, `tick`, where `Runtime` is
reached. `model/mod.rs`: `AppModel::new`, every `AppModel { … }` literal, `JobView`, the
`JobStarted`/`JobProgress`/`JobFinished` arms. If a name below differs from the code, fix **this task
file** in the same commit and say so in the report.

**Files:**
- Modify: `apps/desktop/src/paths.rs` (`XdgDirs::cache`, `Paths::cache_dir`, `models_dir`,
  `separate_helper`)
- Modify: `apps/desktop/src/lib.rs` (the `XdgDirs` literal; the helper override)
- Modify: `apps/desktop/src/options.rs` (`to_bootstrap` carries the override)
- Modify: `apps/desktop/src/bootstrap.rs` (`separation_helper`, `Parts`, `Runtime`, `assemble`)
- Modify: `apps/desktop/Cargo.toml` (`infamous-adapter-separation`)
- Modify: the tests that build `Paths { … }` and `Options { … }` literally

**Interfaces:**
- `Paths::cache_dir: PathBuf`; `Paths::models_dir(&self) -> PathBuf` (`<cache>/models`);
  `Paths::separate_helper: Option<PathBuf>` (an **absolute** override; `None` = resolve it)
- `fn separation_helper(exe_dir: &Path, override_: Option<&Path>) -> PathBuf` — absolute override,
  else beside the executable, else one folder above
- `Runtime::models: Arc<dyn SeparationModels>`, `Runtime::separator: Arc<dyn StemSeparator>`

- [ ] **Step 1: Write the failing tests**

`paths.rs`:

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

`bootstrap.rs` (`#[cfg(unix)]`-free; `EXE_SUFFIX` makes it portable):

```rust
#[test]
fn the_separation_helper_is_resolved_beside_the_executable_then_one_folder_above() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("profile/deps");
    std::fs::create_dir_all(&exe).unwrap();
    let above = dir.path().join("profile").join(helper_name("infamous-separate"));
    // 1. nothing there: the answer is still the place beside the executable
    assert_eq!(separation_helper(&exe, None), exe.join(helper_name("infamous-separate")));
    // 2. a real file one folder above wins
    std::fs::write(&above, b"").unwrap();
    assert_eq!(separation_helper(&exe, None), above);
    // 3. a file beside the executable wins over that
    let beside = exe.join(helper_name("infamous-separate"));
    std::fs::write(&beside, b"").unwrap();
    assert_eq!(separation_helper(&exe, None), beside);
}

#[test]
fn a_relative_or_missing_override_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().to_path_buf();
    assert_eq!(separation_helper(&exe, Some(Path::new("relative/helper"))),
               exe.join(helper_name("infamous-separate")));
    let named = dir.path().join("named-helper");
    std::fs::write(&named, b"").unwrap();
    assert_eq!(separation_helper(&exe, Some(&named)), named);
}
```

`helper_name(stem)` is a small wrapper over `EXE_SUFFIX`; `scan_helper` and `helper_file_name` stay as
they are (do not refactor them — the plugin path is out of scope).

In the existing `build` smoke test (fake backend, `Paths::under`):

```rust
assert_eq!(runtime.models.status(), ModelStatus::Missing, "the window needs the store");
assert!(runtime.paths.models_dir().ends_with("models"));
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop paths`; FAIL to compile.

- [ ] **Step 3: Implement**

`paths.rs`:

```rust
pub struct XdgDirs {
    pub config: Option<PathBuf>,
    /// `XDG_CACHE_HOME`.
    pub cache: Option<PathBuf>,
    pub state: Option<PathBuf>,
}

// Paths gains:
/// Where downloads and temporary caches live (`<cache>/models`, `<cache>/separation`).
pub cache_dir: PathBuf,
/// An absolute path that names the separation helper outright; `None` resolves it.
pub separate_helper: Option<PathBuf>,

/// `<cache>/models`.
pub fn models_dir(&self) -> PathBuf { self.cache_dir.join("models") }
```

`for_os`: macOS `home/Library/Caches/infamous-audio`; otherwise `absolute(&xdg.cache)` or
`home/.cache`, then `/infamous-audio`. `under(root)` and `sandboxed(root, platform)` both use
`root.join("cache")` (the weights are a download: a sandbox never shares the user's). Every
constructor sets `separate_helper: None` by default; `none()` too.

`lib.rs`'s `start` — the one place the environment is read:

```rust
let xdg = XdgDirs {
    config: std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from),
    cache: std::env::var_os("XDG_CACHE_HOME").map(std::path::PathBuf::from),
    state: std::env::var_os("XDG_STATE_HOME").map(std::path::PathBuf::from),
};
// A development tree and the opt-in headless walk point at a helper they built. Only an
// absolute path counts; a release ships the helper beside the executable and sets nothing.
let helper = std::env::var_os("INFAMOUS_SEPARATE_HELPER")
    .map(std::path::PathBuf::from)
    .filter(|path| path.is_absolute());
let mut options = cli.to_bootstrap(std::env::consts::OS, &home, &xdg, &exe_dir);
options.paths.separate_helper = helper;
```

`options.rs` needs no signature change: `to_bootstrap` keeps building the paths, and `lib.rs` sets
the override on the returned `Options` (the sandbox included, so `--data-dir` tests can point at a
fake helper). Add a test that `to_bootstrap` keeps `separate_helper: None` (the default).

`bootstrap.rs`:

```rust
/// `<stem>` with the platform's executable suffix.
fn helper_name(stem: &str) -> String { format!("{stem}{}", std::env::consts::EXE_SUFFIX) }

/// Where the separation helper is.
///
/// An absolute override wins (the headless walk and a development tree); otherwise the scan
/// helper's rule: beside the executable, then the folder above (a cargo test binary lives in
/// `<profile>/deps/`, the helper in `<profile>/`).
fn separation_helper(exe_dir: &Path, override_: Option<&Path>) -> PathBuf {
    if let Some(named) = override_.filter(|path| path.is_absolute() && path.is_file()) {
        return named.to_path_buf();
    }
    let name = helper_name("infamous-separate");
    let beside = exe_dir.join(&name);
    if beside.is_file() {
        return beside;
    }
    // `cargo test` runs from `target/debug/deps`, `cargo run` from `target/debug`: the
    // one-folder-up rule is what makes a dev build find the helper. With neither there,
    // beside the executable is the answer (the release layout).
    exe_dir
        .parent()
        .map(|parent| parent.join(&name))
        .filter(|above| above.is_file())
        .unwrap_or(beside)
}
```

`Options` gains one test-only field, the same escape hatch `fake_audio` is:

```rust
/// The separation ports to use instead of the real ones; `None` builds the adapters.
///
/// A test hands in the application's fakes: the whole desktop chain then runs without the
/// 84 MB weights, which no test can fabricate (the store hashes them against a pin). The
/// process boundary itself is the adapter's own shell-script tests (Tasks 8 and 9).
pub separation: Option<(Arc<dyn StemSeparator>, Arc<dyn SeparationModels>)>,
```

Every `Options { … }` literal gains `separation: None` (`lib.rs` included), and
`tests/headless.rs` gains the one walk of Task 17 that passes `Some(...)`.

`Parts` gains `separator: Arc<dyn StemSeparator>` and `models: Arc<dyn SeparationModels>`; `build`
fills them from the option when it is there, and otherwise constructs them beside the scan helper
(`exe_dir` is already computed):

```rust
let (separator, models) = match options.separation.clone() {
    Some(ports) => ports,
    None => (
        Arc::new(SubprocessSeparator::new(separation_helper(
            &exe_dir,
            options.paths.separate_helper.as_deref(),
        ))) as Arc<dyn StemSeparator>,
        Arc::new(HttpModelStore::new(options.paths.models_dir())) as Arc<dyn SeparationModels>,
    ),
};
```

`Runtime` gains both as **non-optional** fields (`pub models`, `pub separator`), filled from `parts`;
`assemble` adds, after `.with_peaks(...)`:

```rust
.with_separation(Arc::clone(&parts.separator), Arc::clone(&parts.models))
```

`apps/desktop/Cargo.toml`: `infamous-adapter-separation = { workspace = true }` in `[dependencies]`.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-desktop && mise run rs-check`; expect PASS,
  including every existing `--data-dir` test (the struct literals gained `cache_dir` and
  `separate_helper`).

- [ ] **Step 5: Commit**

```bash
git add apps/desktop
git commit -m "feat(desktop): the cache folder, the helper override and the separation adapters"
```
