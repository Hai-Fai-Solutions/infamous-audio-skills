# Task 24 — CI for the UI: Linux packages, the headless guard, the Xvfb smoke test

> This is Task 24 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 24: CI for the UI: Linux packages, the headless guard, the Xvfb smoke test

**Files:**
- Modify: `.github/workflows/ci.yml`, `mise.toml`
- Create: `docs/superpowers/plans/2026-10-16-ui-kit/CI-NOTES.md`

**Interfaces:**
- Consumes: `apps/gallery` with `--smoke-test` / `--seconds N` (Task 23), the `ui-kit-headless` task
  (Task 3).
- Produces: a CI `rust` job that builds and tests the UI on Linux and macOS, runs the headless guard
  on Linux, runs the gallery under Xvfb on Linux (non-gating) and uploads a screenshot, runs the
  gallery on macOS (non-gating); `mise run gallery` for local use.

Nothing in this task can be proven locally without a Linux CI runner. The task therefore ends with
the workflow **ready for its first CI run**, and its acceptance criterion is "the gating steps
pass on CI". Do not push (rule of the whole plan): hand the branch to the human, who runs CI, and
record what the first run needs in `CI-NOTES.md`.

- [ ] **Step 1: Find the Linux packages the build needs**

On a Linux machine, build the gallery and list what it links and loads:

```bash
cargo build -p infamous-gallery
ldd target/debug/infamous-gallery | awk '{print $1}' | sort > ldd.txt
grep -E "fontconfig|freetype|X11|xkb|wayland|GL|EGL" ldd.txt
```

Expected on 2026-10-16: shared libraries for fontconfig/freetype (Skia's font manager), and
`libGL`/`libEGL` (glutin); X11 and Wayland client libraries are loaded at run time by winit
(`x11-dl`, `wayland-client` dlopen) and are not link-time dependencies. Map each library to its
Ubuntu `-dev` package (`dpkg -S` on Debian/Ubuntu, or the package search at packages.ubuntu.com) and
write the mapping into `CI-NOTES.md`. The candidate list to start with is:

```text
libfontconfig1-dev libgl1-mesa-dev libx11-dev libxkbcommon-dev libwayland-dev
```

plus, for the smoke test only: `xvfb imagemagick libgl1-mesa-dri` (software OpenGL for Xvfb;
`LIBGL_ALWAYS_SOFTWARE=1` forces it).

- [ ] **Step 2: Extend the workflow**

In `.github/workflows/ci.yml`, job `rust`:

1. Raise `timeout-minutes` from `30` to `45` (the first Skia build is slow; the cache keeps later
   runs short).
2. Replace the step `Audio development headers (Linux)` with:

```yaml
      - name: System packages (Linux)
        if: runner.os == 'Linux'
        run: >
          sudo apt-get update && sudo apt-get install -y
          libasound2-dev libfontconfig1-dev libgl1-mesa-dev libx11-dev libxkbcommon-dev
          libwayland-dev xvfb imagemagick libgl1-mesa-dri
```

   (Use the list that Step 1 produced; the audio package is the one already there.)
3. After the `Architecture rules` step add:

```yaml
      - name: ui-kit headless core (no Vizia, no Skia)
        if: runner.os == 'Linux'
        run: |
          cargo test -p infamous-ui-kit --no-default-features
          ! cargo tree -p infamous-ui-kit --no-default-features -e normal,dev,build | grep -i -E "vizia|skia"

      - name: Gallery smoke test (Linux, Xvfb, software GL)
        if: runner.os == 'Linux'
        continue-on-error: true
        run: |
          cargo build -p infamous-gallery
          # `timeout 60` is the wall-clock guard: the gallery closes itself by counting
          # SyncTicks (CloseAfterTicks), and a window may run at most ONE started timer
          # (the modify_timer busy-loop hazard in shared-constraints' verified facts), so
          # if the tick source ever stops there is no other clock to end the step with.
          xvfb-run -a -s "-screen 0 1280x800x24" sh -c '
            LIBGL_ALWAYS_SOFTWARE=1 timeout 60 target/debug/infamous-gallery --seconds 6 &
            pid=$!
            sleep 4
            import -window root gallery.png
            wait $pid'

      - name: Gallery screenshot
        if: runner.os == 'Linux'
        uses: actions/upload-artifact@v4
        with:
          name: gallery-screenshot
          path: gallery.png
          if-no-files-found: ignore

      - name: Gallery smoke test (macOS)
        if: runner.os == 'macOS'
        continue-on-error: true
        run: cargo run -p infamous-gallery -- --smoke-test
```

   The two smoke tests are `continue-on-error` until each has passed once on CI (spec section 11);
   after that, remove the line on Linux. The gating parts are the existing steps (fmt, clippy, tests,
   arch rules) and the headless guard.

- [ ] **Step 3: A local shortcut**

Add to `mise.toml` after `ui-kit-headless`:

```toml
[tasks.gallery]
description = "Run the ui-kit widget gallery"
run = "cargo run -p infamous-gallery --"
```

**Deviation (mirrored 2026-10-19, Step 3 executed):** the snippet above was corrected to
`run = "cargo run -p infamous-gallery --"` — mise appends user arguments raw to an inline
command (its documented behaviour), so without the separator `mise run gallery -- --smoke-test`
reaches cargo as `cargo run -p infamous-gallery --smoke-test` and cargo rejects it; with the
separator the gallery's own flags (`--light`, `--smoke-test`, `--seconds N`) pass through, and
a bare `mise run gallery` is unchanged. Verified locally both ways.

- [ ] **Step 4: Validate the YAML and the commands**

```bash
python3 -c "import yaml,sys; yaml.safe_load(open('.github/workflows/ci.yml')); print('yaml ok')"
mise run ui-kit-headless
mise run rs-check
```

Expected: `yaml ok`; the other two green. If `python3 -c` cannot import `yaml`, use
`uvx --from pyyaml python -c ...` or check with `actionlint` if installed.

- [ ] **Step 5: Write `CI-NOTES.md` and commit**

`CI-NOTES.md` records: the `ldd` mapping from Step 1, the package list in the workflow, the
Skia download (first build needs network; the cache key is the default of `Swatinem/rust-cache`),
the fact that Xvfb provides software GL through Mesa, and a section "First CI run" with the three
things to look at (job time, the headless guard step, the screenshot artifact).

```bash
git add .github/workflows/ci.yml mise.toml docs/superpowers/plans/2026-10-16-ui-kit/CI-NOTES.md
git commit -m "ci(ui-kit): build the UI on Linux and macOS, guard the headless core, smoke-test the gallery"
```

**Expected output:** local gates green; the workflow ready; the human runs the first CI pass.
