# ui-kit — CI Notes (Task 24)

What the first CI run of `.github/workflows/ci.yml` (job `rust`) needs, how the Linux package
list was derived, and what to look at on that run. Written 2026-10-19; nothing here has been
proven by an actual GitHub Actions run yet.

## The package list in the workflow

```text
libasound2-dev libfontconfig1-dev libgl1-mesa-dev libx11-dev libxkbcommon-dev
libwayland-dev xvfb imagemagick libgl1-mesa-dri
```

- `libasound2-dev` — the pre-existing audio step, unchanged (the rest of the workspace needs it).
- The five `-dev` packages — the UI build (Step 1 mapping below).
- `xvfb`, `imagemagick`, `libgl1-mesa-dri` — the Xvfb smoke test only (`xvfb-run`, the
  `import` screenshot, software OpenGL).

## Step 1: how the list was derived (`ldd` mapping)

Run locally on 2026-10-19:

```bash
cargo build -p infamous-gallery
ldd target/debug/infamous-gallery | awk '{print $1}' | sort
readelf -d target/debug/infamous-gallery | grep NEEDED   # separates direct deps from the closure
```

The machine that did this runs CachyOS (Arch-based) — there is no `dpkg -S` here — so each
library was mapped to its Ubuntu package through the packages.ubuntu.com contents/package pages
for **noble (24.04)**, which is what `ubuntu-latest` resolves to.

Direct link-time dependencies (`DT_NEEDED`) and their `-dev` packages:

| `DT_NEEDED` | symlink from | `-dev` package | how the workflow gets it |
|---|---|---|---|
| `libfreetype.so.6` | `libfreetype.so` (libfreetype-dev) | `libfreetype-dev` | dependency of `libfontconfig-dev` (>= 2.8.1), which `libfontconfig1-dev` pulls in |
| `libfontconfig.so.1` | — | `libfontconfig1-dev` | in the list (dummy → `libfontconfig-dev`) |
| `libEGL.so.1` | `libEGL.so` (libegl-dev) | `libegl-dev` | dependency of `libglvnd-dev`, which `libgl1-mesa-dev` pulls in |
| `libGL.so.1` | `libGL.so` (libgl-dev) | `libgl-dev` | direct dependency of `libgl1-mesa-dev` (transitional dummy in noble) |
| `libstdc++.so.6`, `libgcc_s.so.1`, `libc.so.6`, `libm.so.6`, `ld-linux` | — | — | preinstalled on every runner |

Transitive runtime libraries in the `ldd` closure that need no `-dev` package of their own:

- `libGLX.so.0`, `libGLdispatch.so.0` — libglvnd runtime (`libglx0`, `libglvnd0`), pulled by the
  `-dev` chain above;
- `libX11.so.6`, `libxcb.so.1`, `libXau.so.6`, `libXdmcp.so.6` — reached through `libGLX_mesa`
  at run time (and X11 is on the runner image anyway); `libx11-dev` is in the list so the link
  symlink exists regardless of which component wants it;
- `libpng16.so.16`, `libbrotli*`, `libbz2`, `libexpat`, `libz` — dependencies of
  freetype/fontconfig already present on the image.

Loaded at **run time by `dlopen`, never link-time** (winit's `x11-dl`, `wayland-client`,
`xkbcommon`): the X11, Wayland and xkbcommon client libraries. `libx11-dev libxkbcommon-dev
libwayland-dev` stay in the list so the whole client stack (headers and libraries) is present
under the smoke test as well as the build.

## Skia download and the cache

The first build of `skia-bindings` downloads a prebuilt Skia archive (network required) and
compiles the debug crate — this is why `timeout-minutes` went from `30` to `45`. Caching is
`Swatinem/rust-cache@v2` with its default key (job + lockfile hash): the first run stores the
cargo registry and `target/`, later runs restore them and stay short.

## Xvfb and software GL

`xvfb-run -a -s "-screen 0 1280x800x24"` starts a virtual X server; the runner has no GPU, so
the step exports `LIBGL_ALWAYS_SOFTWARE=1`, which forces Mesa's software rasteriser (llvmpipe,
shipped by `libgl1-mesa-dri`) as the GL implementation behind the `libGL`/`libEGL` links.
`import -window root gallery.png` (imagemagick) captures the virtual screen after 4 s; the
gallery closes itself after 6 s of `SyncTick`s (`CloseAfterTicks`), and `timeout 60` is the
wall-clock guard — a window may run at most **one** started timer (the `modify_timer` busy-loop
hazard in `shared-constraints.md`), so if the tick source ever stops there is no second clock
to end the step with.

## First CI run — the three things to look at

**Prerequisite — the run needs a pull request.** The workflow triggers on `pull_request: [main]`
and `push: [main]`, and the `rust` job additionally carries the pre-existing gate
`if: github.event_name == 'pull_request'`: pushing the branch alone runs only the secrets job,
and even merging to `main` without a PR runs nothing. **Open a PR from `feat/ui-kit` into `main`**
for the first real run to happen at all.

1. **Job time** (45-min budget): the first run pays the Skia download and the cold cache; note
   the actual duration so the budget can be tightened later if it is comfortable.
2. **The headless guard step** (gating): `cargo test -p infamous-ui-kit --no-default-features`
   (96 unit + 6 contract tests) followed by
   `! cargo tree -p infamous-ui-kit --no-default-features -e normal,dev,build | grep -i -E "vizia|skia"`.
   Known asymmetry: the `mise` task's hardened form (Task 3, `out=$(cargo tree) || exit 1`) also
   fails when `cargo tree` itself fails, while in this workflow form a failing `cargo tree`
   leaves `grep` with empty input, and the negated pipeline then *passes*. Benign in practice —
   the `cargo test` on the same package and feature set gates the step immediately before — but
   worth knowing when reading the log.
3. **The screenshot artifact** `gallery-screenshot`: a non-black `gallery.png` of the running
   gallery (dark theme) from the virtual screen. The Linux and macOS smoke steps are
   `continue-on-error: true` until each has passed once on CI (spec section 11); after the first
   green run, remove the line on Linux. `if-no-files-found: ignore` keeps a missing capture from
   failing the step.

## What was verified locally (2026-10-19), and what was not

Verified:

- `python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))"` → `yaml ok`.
- `mise run ui-kit-headless` green (96 unit + 6 contract; the Vizia/Skia tree guard silent).
- `mise run rs-check` green: fmt, clippy `-D warnings`, 47 test suites, `arch-check`, `cargo deny check`.
- `cargo fmt --all --check` clean.
- The smoke step's inner command, minus `xvfb-run` (absent on this machine):
  `LIBGL_ALWAYS_SOFTWARE=1 timeout 60 target/debug/infamous-gallery --seconds 6` exits 0 in 7 s,
  so `wait $pid` propagates 0 well inside the guard.
- `mise run gallery` runs the gallery; `mise run gallery -- --smoke-test` passes the flag
  through (this needed the trailing `--` correction recorded in `task-24-ci-and-mise.md`).

Not verifiable from this machine (the human's first CI run covers them):

- `xvfb-run`/`Xvfb` are not installed here, so the exact CI line was never executed.
- `import -window root` fails against this machine's `xwayland-satellite` X display
  (`import: missing an image filename … error/import.c`) even with the gallery forced onto X11 —
  an environment quirk (the gallery itself still ran to exit 0 under the identical command).
  Under Xvfb's real root this capture is the standard pattern; the first CI run must confirm the
  artifact is an image of the gallery.
- The macOS job has never run (shared-constraints already records that nothing was run on macOS).
- GitHub Actions itself: this branch must not be pushed from the worker — the human runs CI
  after the push/merge, then reads the three points above.
