# CI Review: Rust artifacts are never built, failing `check` and `e2e`

**Date:** 2026-10-15
**Branch under review:** `feat/audiofx-compressor` (PR #16)
**Status:** Root-caused and FIXED in `7e422ce` — see Resolution at the bottom.

## TL;DR

The `audiofx` crate compiles to **two** artifacts that CI never builds:

1. **PyO3 native extension** (`audiofx*.so`) — imported by the Python domain layer.
2. **WASM bundle** (`static/wasm/audiofx.js` + `audiofx_bg.wasm`) — imported by the browser.

Because neither is built in CI, two jobs fail on PR #16:

| Job | Failures | Cause |
|-----|----------|-------|
| `check` | 4 (`tests/test_compressor.py`) | `RuntimeError: audiofx extension not available` — native `.so` missing. |
| `e2e` | 32 | WASM 404 → `console.error("AudioFX WASM failed to load")` pollutes the `errors` fixture, which asserts `== []`. |

Both passed locally only because the developer's `.venv` and `static/wasm/` already contain the built artifacts. Those directories are gitignored, so a clean CI checkout has neither.

## Evidence

CI run: `gh run view 38655178113` (PR #16 head `e57bcc8`).

**`check` job** — `tests/test_compressor.py FFFF`:

```
>           raise RuntimeError("audiofx extension not available")
E           RuntimeError: audiofx extension not available
src/infamous_audio/domain/compressor.py:29: RuntimeError

FAILED tests/test_compressor.py::test_apply_compressor_wet_zero_returns_input
FAILED tests/test_compressor.py::test_apply_compressor_output_same_shape
FAILED tests/test_compressor.py::test_apply_compressor_mono_stays_mono
FAILED tests/test_compressor.py::test_apply_compressor_sample_rate_propagated
```

**`e2e` job** — `32 failed, 150 passed in 228.80s`:

```
'console: Failed to load resource: the server responded with a status of 404 (Not Found)',
'console: AudioFX WASM failed to load TypeError: Failed to fetch dynamically imported module:
 http://127.0.0.1:18765/static/wasm/audiofx.js'

AssertionError: assert ['console: Fa...m/audiofx.js'] == []
```

Final line: `32 failed, 150 passed`.

## Root cause

### How the Python side loads the extension

`src/infamous_audio/domain/compressor.py`:

```python
try:
    from audiofx import analyze_and_suggest as _analyze_and_suggest
    from audiofx import compress as _compress
except ImportError:
    _compress = None
    _analyze_and_suggest = None

def apply_compressor(...):
    if _compress is None:
        raise RuntimeError("audiofx extension not available")   # line 29
```

The `try/except ImportError` is deliberate graceful degradation, but `apply_compressor` hard-fails when the extension is absent. The 4 tests in `tests/test_compressor.py` call `apply_compressor` directly and therefore require the extension.

The extension is installed in the local venv as a package:

```
.venv/lib/python3.11/site-packages/audiofx/
  __init__.py                          # `from .audiofx import *`
  audiofx.cpython-311-darwin.so        # the compiled PyO3 module
.venv/lib/python3.11/site-packages/audiofx-0.1.0.dist-info/
```

There is **no `[tool.maturin]`** section in `pyproject.toml` and no cargo workspace; `rust/audiofx/` is a standalone crate with `crate-type = ["cdylib", "rlib"]` and an optional `py` feature (`dep:pyo3`). `maturin>=1.0` is already a dev dependency.

### How the browser side loads the WASM

`src/infamous_audio/ui/templates/project_waveforms.html` injects a module script that does:

```js
const mod = await import("/static/wasm/audiofx.js");
await mod.default({ module_or_path: "/static/wasm/audiofx_bg.wasm" });
...
catch (e) {
  console.error("AudioFX WASM failed to load", e);   // ← pollutes e2e console collector
  window.__audiofxError = String(e);
}
```

`src/infamous_audio/ui/static/wasm/` is gitignored (added in `e57bcc8`'s `.gitignore`). On a clean checkout the static route 404s, the `catch` logs a `console.error`, and the Playwright `errors` fixture (`tests/e2e/test_playback.py`) records it:

```python
@pytest.fixture()
def errors(page: Page) -> Iterator[list[str]]:
    found: list[str] = []
    page.on("pageerror", lambda exc: found.append(f"pageerror: {exc}"))
    page.on(
        "console", lambda msg: found.append(f"console: {msg.text}") if msg.type == "error" else None
    )
    yield found
```

Any test asserting `errors == []` then fails. That is the 32.

### Why `e2e` has no build step

`.github/workflows/ci.yml` e2e job:

```yaml
e2e:
  steps:
    - uses: actions/checkout@v4
    - uses: jdx/mise-action@v2
    - name: Install dependencies
      run: mise run install            # = `uv sync` + skills install; builds nothing native
    - name: Install Playwright Chromium
      run: uv run playwright install --with-deps chromium
    - name: Browser tests
      run: mise run e2e                # = `uv run pytest tests/e2e/ -v --no-cov`
```

`mise run install` (`mise.toml`) is `["uv sync", "uv run infamous-audio skills install"]` — no maturin, no wasm-pack, no cargo. Neither artifact is produced. The `check` job's `mise run install` is identical, so it also lacks the `.so`.

`mise.toml` `[tools]` lists only `python`, `uv`, and `gitleaks` — no Rust toolchain.

## Recommended fix

Build both artifacts in CI. Two viable shapes; recommend **A** for simplicity, escalate to **B** only if build time becomes a problem.

### Approach A — build in-place in each job (recommended)

Add a Rust toolchain + build step to the `check` and `e2e` jobs. No artifacts passed between jobs; each runner builds what it needs. The crate is small (a few hundred ms of `cargo check`), so per-job builds are cheap.

### Approach B — dedicated `build-wasm` job + artifact

Only if Approach A's duplicated build time is unacceptable: add a `build-wasm` job that runs `wasm-pack build`, `actions/upload-artifact` the `static/wasm/` dir, and have `e2e` `actions/download-artifact` it into place before tests. The native `.so` is platform- and venv-specific, so it is simpler to build in-place in `check` regardless.

### Concrete steps (Approach A)

1. **Add Rust to `mise.toml` `[tools]`** (keeps toolchain management in one place, consistent with the repo):
   ```toml
   [tools]
   rust = "latest"                       # or pin; provides cargo
   "wasm-pack" = "latest"                # if mise provides it, else install in the step
   ```
   If mise does not manage `wasm-pack` cleanly, install it in the step via
   `curl https://rustwasm.github.io/wasm-pack/installer/init.sh -sSf | sh` or
   `cargo install wasm-pack --locked`.

   Ensure the `wasm32-unknown-unknown` target is added:
   `rustup target add wasm32-unknown-unknown`.

2. **`check` job** — build the native extension before `mise run coverage`:
   ```yaml
   - name: Build audiofx native extension
     run: uv run maturin develop --manifest-path rust/audiofx/Cargo.toml
   ```
   Verify the exact maturin invocation against the crate layout before committing —
   there is no `[tool.maturin]`, so confirm whether `maturin develop` from the repo
   root finds `rust/audiofx/Cargo.toml` or whether `--manifest-path` (or `cd rust/audiofx && maturin develop`) is required. The target output is the
   `audiofx/` package (module `audiofx.audiofx`) that `domain/compressor.py` imports.

3. **`e2e` job** — build the WASM before `mise run e2e`:
   ```yaml
   - name: Build audiofx WASM
     run: |
       rustup target add wasm32-unknown-unknown
       wasm-pack build rust/audiofx --target web --out-dir ../../src/infamous_audio/ui/static/wasm -- --features wasm
   ```
   Confirm the `--out-dir` relative path and `--target web` against how the local
   `static/wasm/` was produced (the existing `audiofx.js` is an ESM module with a
   `mod.default({module_or_path})` init, which matches `--target web`). The `-- --features wasm` trailing args enable the crate's `wasm` feature
   (serde derives + wasm-bindgen). After building, assert the expected files exist:
   `src/infamous_audio/ui/static/wasm/audiofx.js` and `audiofx_bg.wasm`.

4. **Cache** — add `Swatinem/rust-cache` (or `actions/cache` on `~/.cargo` + `rust/audiofx/target`) to both jobs so the cargo registry and build cache are reused across runs.

### Verification

After the workflow change, the branch must show:

- `check`: `tests/test_compressor.py` passes (no `RuntimeError`). Full suite green.
- `e2e`: the 32 previously-failing tests pass; no `AudioFX WASM failed to load` in any console log. Full suite green (`150 passed` baseline + the 32).

Re-run with `gh run watch` on the PR, or locally: `mise run install && uv run maturin develop --manifest-path rust/audiofx/Cargo.toml && mise run coverage`, and build the wasm then `mise run e2e`.

## Design decisions for the implementer

1. **Native extension build location.** `apply_compressor` hard-raises without the extension. Options:
   - (a) Build it in CI (recommended — tests should exercise the real thing).
   - (b) Mark the 4 tests to skip when the extension is absent (`pytest.importorskip`-style), accepting that CI never exercises the real compressor math.
   Recommendation: **(a)**. The whole point of the feature is the Rust compressor; skipping would silently drop its only unit coverage in CI.

2. **WASM-optional loading.** The page's `catch { console.error(...) }` turns a missing optional asset into a console error that breaks 32 unrelated tests. Consider whether a missing WASM should be:
   - (a) A hard build requirement in CI (recommended — build it, so it's never missing).
   - (b) Downgraded to `console.warn` and the `errors` fixture taught to ignore it, so the UI degrades gracefully when WASM is absent (e.g. offline dev).
   These are not mutually exclusive: build it in CI **and** consider `console.warn` so a local dev without wasm doesn't trip the collector. If choosing the `warn` route, audit that no test relies on the error surfacing.

3. **Where to build.** Approach A (in-job) vs B (artifact) — see above. Start with A.

4. **Toolchain pinning.** `mise.toml` pins `python` and `gitleaks` exactly, `uv` as `latest`. Decide whether Rust/`wasm-pack` should be pinned for reproducible builds or left `latest`. Note there is no `rust-toolchain.toml` in the repo.

## Files to touch

- `.github/workflows/ci.yml` — add Rust toolchain + build steps to `check` and `e2e` (+ caching).
- `mise.toml` — add `rust` (and `wasm-pack` if mise-managed) to `[tools]`; optionally add dedicated `build-wasm` / `build-ext` tasks so CI and devs share one command.
- `src/infamous_audio/ui/templates/project_waveforms.html` — only if downgrading `console.error` → `console.warn` for the WASM load failure.
- `tests/e2e/test_playback.py` — only if teaching the `errors` fixture to tolerate an expected WASM-absent message.

## Out of scope / not the problem

- The `waveform.js` compressor UI (panel open, sliders, presets, bypass) is correct; the e2e failures are environmental (missing asset), not behavioral.
- Rust crate code is fine — `cargo test` passes 16/16 locally.
- The Python domain layer is fine — it passed locally where the extension exists.
- The merge itself was content-clean vs `main`; the only overlap was the `0.9.0 → 0.10.0` version bump, auto-resolved.

## Related

- Feature spec: `docs/superpowers/specs/2026-10-14-audiofx-compressor-design.md`
- Implementation plan: `docs/superpowers/plans/2026-10-14-audiofx-compressor.md`
- The `no-commit-to-branch` pre-commit hook blocks direct commits on `main`; land via PR (this is why PR #16 exists).

## Resolution (2026-10-15, implemented in 7e422ce)

Both flagged uncertainties were verified empirically; the maturin one was worse than
anticipated:

1. **maturin invocation (critical):** `uv run maturin develop --manifest-path rust/audiofx/Cargo.toml --features py`.
   Without `--features py`, maturin does not see pyo3 (it sits behind the crate's optional
   `py` feature) and **silently falls back to cffi bindings** — it emits a `py3-none` wheel
   that imports (`ffi`, `lib`) but has no `compress`/`analyze_and_suggest`, so all 4
   `test_compressor` tests still fail with `RuntimeError`. The feature flag is mandatory.
2. **wasm-pack out-dir:** confirmed as designed — `--out-dir` resolves relative to the
   crate dir, so `../../src/infamous_audio/ui/static/wasm` is correct.

**The "32 e2e failures" attribution was incomplete.** ~31 were the WASM `console.error`
fixture; `test_upload_lists_file_on_files_page` failed for an unrelated reason: `ImportAudio`
/`AudioFileImporter` landed on `main` on Oct 14 (after the last green e2e run), and it
validates uploads — the test's `b"\x00" * 44` fake WAV is rejected by soundfile probe and
the ffmpeg fallback, so the file is never saved ("No files yet"). Main's push CI never runs
e2e (`pull_request` only), so only PRs surface this. Fixed by making the fixture write a
real WAV (the importer is correct to validate).

**What shipped:**
- `mise.toml` — `rust = "1.99.0"`, `"aqua:rustwasm/wasm-pack" = "0.15.0"` in `[tools]`;
  new `build-ext` and `build-wasm` tasks shared by CI and local dev.
- `.github/workflows/ci.yml` — `Swatinem/rust-cache` on both jobs; `mise run build-ext`
  before coverage in `check`, `mise run build-wasm` before Playwright in `e2e`.
- `tests/e2e/test_pages.py` — upload fixture writes a decodable WAV via stdlib `wave`.

**Verification (local, exact CI commands):** `mise run lint && mise run typecheck &&
mise run coverage` → 1166 passed, coverage 91.70% (gate 80). `mise run e2e` → 182 passed.
Decisions taken per the open questions: `console.error` stays (CI always builds the WASM
now); rust/wasm-pack pinned exact, matching the repo's pin style.
