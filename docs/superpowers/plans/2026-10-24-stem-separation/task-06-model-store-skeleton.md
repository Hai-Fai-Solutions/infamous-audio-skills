# Task 6 — `adapters/separation`: crate, constants, `info`/`status`/`consent`

> Task 6 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0, 1 · **Can run in parallel with:** 5 · **Shared files:** root `Cargo.toml`

Spec sections 5 and 2. A new adapter crate holding **both** ports, with no GPU code and no HTTP in
this task: the constants come verbatim from Task 1's manifest, and `status`/`consent` are file
existence checks so the UI can ask on its own thread.

**Files:**
- Create: `crates/adapters/separation/Cargo.toml`, `src/lib.rs`, `src/models.rs`, `src/store.rs`
- Modify: root `Cargo.toml` (`members`, `default-members`). **`deny.toml` is Task 2's** (it adds
  `demucs-core` before this crate exists)

**Interfaces:**
- `pub struct HttpModelStore { … }`; `HttpModelStore::new(models_dir: PathBuf) -> Self`
- `impl SeparationModels for HttpModelStore` — `info`, `status`, `consent_given` here; `ensure` in Task 7
- `models::{MODEL_ID, URL, SHA256, SIZE, LICENCE}`

- [ ] **Step 1: The crate and the workspace**

```toml
[package]
name = "infamous-adapter-separation"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false

[dependencies]
infamous-application = { workspace = true }
sha2.workspace = true
serde = { workspace = true, features = ["derive"] }
serde_json.workspace = true
thiserror.workspace = true
tracing.workspace = true
ureq = { version = "2", default-features = false, features = ["tls"] }

[dev-dependencies]
tempfile.workspace = true

[lints]
workspace = true
```

`[lints] workspace = true` is not optional: without it the crate escapes `unsafe_code = "forbid"`,
`unwrap_used = "deny"`, `print_stdout = "deny"` and the rest of the workspace's rules.

Add `"crates/adapters/separation"` to `members` **and** `default-members`. No `deny.toml` edit here
(Task 2 already appended `demucs-rs` to `allow-git` beside the Vizia fork — appending, not
replacing). `cargo xtask arch-check` needs no edit: the layer comes from the folder
(`xtask/src/arch.rs:64`). `cargo deny check` must pass.

- [ ] **Step 2: Write the failing tests** (`store.rs`):

```rust
#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]


    use super::*;
    use crate::models;

    #[test]
    fn info_states_the_pinned_facts() {
        let dir = tempfile::tempdir().unwrap();
        let store = HttpModelStore::new(dir.path().to_path_buf());
        let info = store.info();
        assert_eq!(info.model.id, models::MODEL_ID);
        assert_eq!(info.url, models::URL);
        assert_eq!(info.size, models::SIZE);
        assert!(!info.licence.is_empty());
        assert!(models::URL.contains("htdemucs.safetensors"));
    }

    #[test]
    fn status_is_existence_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = HttpModelStore::new(dir.path().to_path_buf());
        assert_eq!(store.status(), ModelStatus::Missing);
        std::fs::write(store.model_path(), b"not really 84 MB").unwrap();
        assert_eq!(store.status(), ModelStatus::Ready, "status must not hash");
    }

    #[test]
    fn consent_is_a_marker_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = HttpModelStore::new(dir.path().to_path_buf());
        assert!(!store.consent_given());
        std::fs::create_dir_all(dir.path()).unwrap();
        std::fs::write(store.consent_path(), b"").unwrap();
        assert!(store.consent_given());
    }

    #[test]
    fn the_pinned_hash_is_hex_of_32_bytes() {
        let bytes = hex_to_bytes(models::SHA256).expect("the pinned hash parses");
        assert_eq!(bytes.len(), 32);
        assert_eq!(hex(&bytes), models::SHA256);
    }
}
```

- [ ] **Step 3: Run them to see them fail** — `cargo test -p infamous-adapter-separation`; FAIL to compile.

- [ ] **Step 4: Implement**

`models.rs` — **copy Task 1's manifest verbatim**, no rounding:

```rust
//! The pinned weights: Task 1's `docs/superpowers/spikes/2026-10-24-htdemucs-weights.md`.
//!
//! Every value is copied verbatim; `SIZE` and `SHA256` are plain decimals and hex, never prose.

/// The model's id, as the helper and the UI call it.
pub const MODEL_ID: &str = "htdemucs";
/// Our own release asset — never Meta's URL, and never `demucs-core`'s download path.
pub const URL: &str =
    "https://github.com/Hai-Fai-Solutions/infamous-audio-skills/releases/download/models-htdemucs-v1/htdemucs.safetensors";
/// The file's length in bytes, from Task 1's manifest.
pub const SIZE: u64 = <manifest size, digits only>;
/// The file's sha256, lowercase hex, from Task 1's manifest.
pub const SHA256: &str = "<manifest sha256>";
/// The licence Task 1 recorded for the weights.
pub const LICENCE: &str = "<Task 1's licence, verbatim>";
```

`store.rs`:

```rust
//! The verified weights cache (spec section 5). `status` is a file check; `ensure` is Task 7.

use std::path::PathBuf;

use infamous_application::{ModelInfo, ModelRef, ModelStatus, SeparationModels};

use crate::models;

/// The models folder of the app's cache (`<cache>/infamous-audio/models/`).
pub struct HttpModelStore { dir: PathBuf }

impl HttpModelStore {
    pub fn new(models_dir: PathBuf) -> Self { Self { dir: models_dir } }

    /// `<dir>/<id>.safetensors`.
    pub fn model_path(&self) -> PathBuf { self.dir.join(format!("{}.safetensors", models::MODEL_ID)) }

    /// `<dir>/<id>.consent`: written when the user first agreed to the download.
    pub fn consent_path(&self) -> PathBuf { self.dir.join(format!("{}.consent", models::MODEL_ID)) }
}

impl SeparationModels for HttpModelStore {
    fn info(&self) -> ModelInfo {
        ModelInfo {
            model: ModelRef { id: models::MODEL_ID.to_owned() },
            url: models::URL.to_owned(),
            size: models::SIZE,
            licence: models::LICENCE.to_owned(),
        }
    }

    fn status(&self) -> ModelStatus {
        if self.model_path().is_file() { ModelStatus::Ready } else { ModelStatus::Missing }
    }

    fn consent_given(&self) -> bool { self.consent_path().is_file() }

    fn ensure(
        &self,
        _allow_download: bool,
        _cancel: &infamous_application::CancelToken,
        _progress: &mut dyn FnMut(f32),
        _status: &mut dyn FnMut(&str),
    ) -> Result<PathBuf, infamous_application::SeparationError> {
        unimplemented!("task 7")   // Task 7 replaces this; the crate does not ship with it
    }
}

/// Lowercase hex.
#[cfg(test)]
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A 64-character hex sha256, or `None`.
#[cfg(test)]
pub(crate) fn hex_to_bytes(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 { return None; }
    let mut out = [0u8; 32];
    for (i, chunk) in text.as_bytes().chunks(2).enumerate() {
        out[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(out)
}
```

`lib.rs` re-exports `HttpModelStore`.

The `unimplemented!` is deliberate and **must not survive Task 7** (the ledger's Task 7 row says so);
Task 6 does not wire the store into the app, so nothing can call it.

- [ ] **Step 5: Run the tests** — `cargo test -p infamous-adapter-separation`; expect PASS, then `cargo xtask arch-check && cargo deny check`.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml crates/adapters/separation
git commit -m "feat(separation): the model store crate, pinned weights and consent marker"
```
