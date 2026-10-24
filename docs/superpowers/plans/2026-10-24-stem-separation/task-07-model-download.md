# Task 7 — `adapters/separation`: verify, quarantine, download, atomic cache

> Task 7 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 6 · **Can run in parallel with:** 8, 10 · **Shared files:** none

Spec section 5, the whole `ensure` contract: hashing on every run, quarantine of a corrupt file,
`allow_download` gating the network, a per-process `.part`, a size guard, a transfer deadline, an
atomic rename, and the consent marker. The tests run a **local** HTTP server — the real URL is never
touched by a test.

**Files:**
- Modify: `crates/adapters/separation/src/store.rs` (replace `ensure`'s `unimplemented!`)

**Interfaces:**
- `fn ensure(&self, allow_download, cancel, progress, status) -> Result<PathBuf, SeparationError>`
- `pub(crate) fn hash_file(path: &Path) -> io::Result<[u8; 32]>`
- `pub(crate) const PART_SUFFIX: &str = ".part"` (part file: `<hash of the model path>.<pid>.part`)

- [ ] **Step 1: Write the failing tests**

Add to `store.rs`'s tests a tiny server (no new dependency):

```rust
struct Server { url: String, requests: std::sync::Arc<std::sync::atomic::AtomicUsize> }

/// Serves `body` once per request on a loopback port; `truncate` sends half then closes.
fn serve(body: Vec<u8>, truncate: bool) -> Server {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = std::sync::Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let len = if truncate { body.len() / 2 } else { body.len() };
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body[..len]);
        }
    });
    Server { url: format!("http://{addr}/htdemucs.safetensors"), requests }
}

fn store_for(dir: &std::path::Path, url: &str) -> HttpModelStore { /* `with_url` below */ }
```

The store needs the URL injectable: add `HttpModelStore::with_url(dir, url, sha256, size)` —
`new` calls it with the constants. Tests use a body whose sha256 they compute with `hash_file` on a
temp file (or `sha2` directly), and `size = body.len()`.

Tests:

```rust
#[test]
fn without_consent_nothing_is_downloaded() {
    let srv = serve(b"model".to_vec(), false);
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(dir.path(), &srv.url);           // sha/size = "model"
    let err = store.ensure(false, &CancelToken::new(), &mut |_| {}, &mut |_| {}).unwrap_err();
    assert_eq!(err, SeparationError::ModelMissing);
    assert_eq!(srv.requests.load(Ordering::SeqCst), 0, "no network without consent");
}

#[test]
fn a_corrupt_file_is_quarantined_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(dir.path(), "http://127.0.0.1:1/x");
    std::fs::write(store.model_path(), b"garbage").unwrap();
    let err = store.ensure(false, &CancelToken::new(), &mut |_| {}, &mut |_| {}).unwrap_err();
    assert_eq!(err, SeparationError::ChecksumMismatch);
    assert!(!store.model_path().exists(), "the bad file must not stay trusted");
    assert_eq!(store.status(), ModelStatus::Missing, "the next click offers consent");
}

#[test]
fn a_good_cached_file_is_returned_without_the_network() {
    let body = b"model".to_vec();
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(dir.path(), "http://127.0.0.1:1/x");
    std::fs::write(store.model_path(), &body).unwrap();
    assert_eq!(store.ensure(false, &CancelToken::new(), &mut |_| {}, &mut |_| {}).unwrap(), store.model_path());
}

#[test]
fn a_download_is_verified_renamed_and_consented() {
    let body = b"the whole model".to_vec();
    let srv = serve(body.clone(), false);
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(dir.path(), &srv.url);
    let path = store.ensure(true, &CancelToken::new(), &mut |_| {}, &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), body);
    assert!(store.consent_given());
    assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".part")));
}

#[test]
fn a_truncated_download_is_deleted_and_not_cached() {
    let srv = serve(b"0123456789".to_vec(), true);
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(dir.path(), &srv.url);
    let err = store.ensure(true, &CancelToken::new(), &mut |_| {}, &mut |_| {}).unwrap_err();
    assert!(matches!(err, SeparationError::Download { .. } | SeparationError::ChecksumMismatch));
    assert!(!store.model_path().exists());
    assert!(!store.consent_given());
}

#[test]
fn cancelling_stops_the_download_and_deletes_the_part() {
    let srv = serve(vec![0u8; 1 << 20], false);   // the server sends slowly enough to observe? see Step 3
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(dir.path(), &srv.url);
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = store.ensure(true, &cancel, &mut |_| {}, &mut |_| {}).unwrap_err();
    assert_eq!(err, SeparationError::Cancelled);
    assert!(!dir.path().read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".part")));
}

#[test]
fn an_oversized_response_is_refused_before_downloading_it() {
    let srv = serve(vec![0u8; 2048], false);
    let dir = tempfile::tempdir().unwrap();
    let store = store_for_with_size(dir.path(), &srv.url, 1024);   // SIZE = 1024
    let err = store.ensure(true, &CancelToken::new(), &mut |_| {}, &mut |_| {}).unwrap_err();
    assert!(matches!(err, SeparationError::Download { .. }));
    assert!(!store.model_path().exists());
}
```

Adjust the helper constructors as the code requires; the **assertions** are the contract.

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-separation`; the `unimplemented!` panics.

- [ ] **Step 3: Implement**

```rust
impl SeparationModels for HttpModelStore {
    // info/status/consent_given as in Task 6 …

    fn ensure(
        &self,
        allow_download: bool,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
        status: &mut dyn FnMut(&str),
    ) -> Result<PathBuf, SeparationError> {
        let path = self.model_path();
        if path.is_file() {
            status("Verifying model");
            match hash_file(&path) {
                Ok(hash) if hash == self.expected() => { progress(1.0); return Ok(path); }
                Ok(_) => {
                    tracing::warn!("the cached model does not match its sha256; quarantining it");
                    let bad = path.with_extension("safetensors.bad");
                    let _ = std::fs::remove_file(&bad);
                    let _ = std::fs::rename(&path, &bad);
                    if !allow_download { return Err(SeparationError::ChecksumMismatch); }
                }
                Err(error) => return Err(SeparationError::Download { message: format!("could not read the cached model: {error}") }),
            }
        } else if !allow_download {
            return Err(SeparationError::ModelMissing);
        }

        std::fs::create_dir_all(self.dir())
            .map_err(|error| SeparationError::Download { message: error.to_string() })?;
        // A part file is per process: two app instances cannot delete each other's work.
        let part = self.dir().join(format!("{}.{}.part", models::MODEL_ID, std::process::id()));
        let _ = std::fs::remove_file(&part);   // a stale one from a crashed run of this pid
        status("Downloading model 0 %");
        let started = std::time::Instant::now();
        let mut written: u64 = 0;
        let mut hasher = Sha256::new();
        let result = (|| -> Result<(), SeparationError> {
            let response = ureq::get(&self.url)
                .timeout(std::time::Duration::from_secs(60))
                .call()
                .map_err(|error| SeparationError::Download { message: error.to_string() })?;
            if let Some(len) = response.header("content-length").and_then(|v| v.parse::<u64>().ok()) {
                if len > self.size + (1 << 20) {
                    return Err(SeparationError::Download { message: "the model is larger than expected".into() });
                }
            }
            let mut out = std::fs::File::create(&part)
                .map_err(|error| SeparationError::Download { message: error.to_string() })?;
            let mut reader = response.into_reader();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                if cancel.is_cancelled() { return Err(SeparationError::Cancelled); }
                if started.elapsed() > std::time::Duration::from_secs(30 * 60) {
                    return Err(SeparationError::Download { message: "the download took too long".into() });
                }
                let n = std::io::Read::read(&mut reader, &mut buf)
                    .map_err(|error| SeparationError::Download { message: error.to_string() })?;
                if n == 0 { break; }
                written += n as u64;
                if written > self.size + (1 << 20) {
                    return Err(SeparationError::Download { message: "the model is larger than expected".into() });
                }
                hasher.update(&buf[..n]);
                std::io::Write::write_all(&mut out, &buf[..n])
                    .map_err(|error| SeparationError::Download { message: error.to_string() })?;
                let fraction = (written as f32 / self.size as f32).min(0.99);
                progress(fraction);
                status(&format!("Downloading model {} %", (fraction * 100.0) as u32));
            }
            std::io::Write::flush(&mut out).ok();
            if written != self.size || hasher.finalize()[..] != self.expected() {
                return Err(SeparationError::ChecksumMismatch);
            }
            Ok(())
        })();
        if let Err(error) = result {
            let _ = std::fs::remove_file(&part);
            return Err(error);
        }
        if cancel.is_cancelled() { let _ = std::fs::remove_file(&part); return Err(SeparationError::Cancelled); }
        if path.exists() { let _ = std::fs::remove_file(&path); }   // Windows cannot rename over a file
        std::fs::rename(&part, &path)
            .map_err(|error| SeparationError::Download { message: error.to_string() })?;
        std::fs::write(self.consent_path(), b"")
            .map_err(|error| SeparationError::Download { message: error.to_string() })?;
        progress(1.0);
        Ok(path)
    }
}

/// The sha256 of a file, streamed.
pub(crate) fn hash_file(path: &Path) -> std::io::Result<[u8; 32]> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop { let n = file.read(&mut buf)?; if n == 0 { break; } hasher.update(&buf[..n]); }
    Ok(hasher.finalize().into())
}
```

`self.expected()` decodes `self.sha256` once (Task 6's `hex_to_bytes`) or stores `[u8; 32]` at
construction. `self.url`, `self.size`, `self.sha256` are fields `new` fills from `models`, and the
test constructor fills from its arguments.

The cancel test needs an observable window; the 1 MiB body over loopback finishes fast. Make it
deterministic: cancel **before** the call (as above) — the loop's first iteration catches it — and
give `serve` an optional delay per chunk for a second variant if the implementation buffers. The
pre-cancelled test above is the one that must pass.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-separation`; expect PASS. Then a manual check that the local server serves and the real constants parse:
  `cargo test -p infamous-adapter-separation the_pinned_hash_is_hex`.

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/separation/src/store.rs
git commit -m "feat(separation): the weights store — verify, quarantine, download, atomic cache"
```
