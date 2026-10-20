# App shell — CI Notes (Task 36)

What the first CI run of `.github/workflows/ci.yml` (job `rust`) needs for the desktop app, and
what was verified locally before the branch was handed over. Written 2026-10-20; nothing here has
been proven by an actual GitHub Actions run yet.

## What was added

| Piece | Where | Gating? |
|---|---|---|
| `scripts/desktop-smoke.sh x11\|wayland` | new file | — |
| `mise run desktop-headless` (tests + the dependency guard) | `mise.toml` | yes |
| `mise run desktop-smoke-x11` | `mise.toml` | yes |
| `mise run desktop-smoke-wayland` | `mise.toml` | yes |
| "Desktop headless tests and guard (Linux)" | `.github/workflows/ci.yml` | yes |
| "Desktop smoke test (Linux, X11 under Xvfb, software GL)" | `.github/workflows/ci.yml` | yes |
| "Desktop smoke test (Linux, headless weston)" | `.github/workflows/ci.yml` | no (`continue-on-error`) |
| "Desktop screenshot (Linux, non-gating)" + the artifact upload | `.github/workflows/ci.yml` | no |
| "Desktop smoke test (macOS, non-gating)" | `.github/workflows/ci.yml` | no |

The desktop steps were **added to the existing `rust` job** of the workflow, not to a second one:
the ui-kit (Task 24) already installs the Linux UI packages and runs the gallery's Xvfb smoke
test there, and the desktop app needs the same packages.

## The package list

The ui-kit's list is unchanged; `weston` was added to it:

```text
libasound2-dev libfontconfig1-dev libgl1-mesa-dev libx11-dev libxkbcommon-dev
libwayland-dev xvfb imagemagick libgl1-mesa-dri weston
```

- `weston` — the headless Wayland compositor the Wayland smoke test starts. It is the only
  package the desktop task adds; everything else (`xvfb`, `imagemagick`, `libgl1-mesa-dri`,
  the five `-dev` packages) was already there for the gallery.

`weston` went into the **existing** "System packages (Linux)" step rather than into a separate
`apt-get install` step: the plan's snippet had its own step, but the runner has already run
`apt-get update` by then, so a second step is a slower way of saying the same thing.

## The smoke script

`scripts/desktop-smoke.sh` is plain POSIX `sh` (it runs under dash on the runners). It takes the
mode as its first argument and honours `BIN` (the path of the binary; the default is
`target/debug/infamous-audio-desktop`, or `$CARGO_TARGET_DIR/debug/...` when `CARGO_TARGET_DIR`
is set). Both modes run the real binary with `--smoke-test --fake-audio --data-dir <temp>`
under `timeout 20` — ten times the app's own two-second timeout, so a hang fails the check
instead of the job.

What the script checks, and what it prints when something is missing:

| Situation | Exit | Message |
|---|---|---|
| the app closed itself in time, nothing on stderr | 0 | `desktop smoke test (x11) passed` |
| the app hung | 124 | `the app did not exit within 20 s (timeout)` |
| the app failed | the app's status | `the app exited with status N` + its stderr |
| something on stderr that is not allowed | 1 | `unexpected output on stderr:` + the lines |
| `xvfb-run` / `weston` is not installed | 2 | `'<tool>' is not installed but is needed.` + the package name |
| the binary is not there | 2 | `no binary at <path>` + `cargo build -p infamous-desktop` |

The allow-list is `$ALLOW`: **one extended regular expression per line**, none by default. The
lines that match are the only ones allowed on stderr; blank lines never count as output.

### How the script picks the backend

winit 0.30 (the version vizia 0.4 uses) chooses **Wayland whenever `WAYLAND_DISPLAY` is set**
and falls back to X11 only when it is not; the old `WINIT_UNIX_BACKEND` variable was removed
from winit in 0.29 and does nothing. So the script clears the variables of the backend it is
not testing: the X11 branch unsets `WAYLAND_DISPLAY`/`WAYLAND_SOCKET` (xvfb-run's `DISPLAY` is
what the app sees), and the Wayland branch empties `DISPLAY`. Without that, the X11 smoke test
on a machine that happens to have a Wayland session would silently test Wayland instead.

## The stderr allow-list actually needed

**None — the app is silent.** The app writes its log to `$data/logs/infamous.<date>.jsonl`
inside the data folder, not to stderr; a healthy start and exit produced an empty stderr in
every local run (both backends, see below).

So `$ALLOW` is **not set** in the workflow: the CI check is the strict one (nothing on stderr).

What to do if the first CI run fails on the X11 step with "unexpected output on stderr": the
lines are Mesa/Skia talking under the software rasteriser, not the app. Copy the **exact** lines
the run prints into the `ALLOW` environment variable of that workflow step — do not widen it to
"anything containing Mesa". The likely candidates are `libGL error: ...`, `Mesa warning: ...`
and `failed to load swrast`.

## The headless guard

`mise run desktop-headless` runs two things:

1. `cargo test -p infamous-desktop --no-default-features` — the crate's own tests without the
   GUI (the headless stack test, the CSS contract test and the unit tests). Fast: no Skia.
2. the guard: `cargo tree -p infamous-desktop --no-default-features -e normal,dev,build` must
   not mention `vizia`, `skia`, `accesskit` or `rfd`. It is the twin of the ui-kit's
   `ui-kit-headless` guard, with `rfd` added (the file chooser is a GUI-only dependency of the
   desktop crate, exactly like Vizia).

`apps/desktop/Cargo.toml` already had the right shape (`infamous-ui-kit` with
`default-features = false`, and the `gui` feature pulling `vizia`, `rfd` and
`infamous-ui-kit/gui`), so **no Rust source and no Cargo.toml had to be changed**. The guard
passes on the tree as it is.

### A trap worth knowing

`cargo test -p infamous-desktop --no-default-features` rebuilds the **binary** without the GUI
feature and leaves it at `target/debug/infamous-audio-desktop`; such a binary refuses to start
with `this build of infamous-audio-desktop has no window: build it with the 'gui' feature`.
The workflow rebuilds the binary (`cargo build -p infamous-desktop`) before every smoke test,
which restores the GUI build — cargo re-links the right artefact. Verified locally five times
in a row. Should that ever stop being true, the smoke test fails loudly with exactly that
message.

## How long the build took

- Locally (warm target directory): `cargo build -p infamous-desktop` is a no-op, 0.2 s.
- On CI: **not measured yet** — the number has to be read off the first run. The first build of
  the job downloads the prebuilt Skia (see the notes in the workflow and in
  `docs/superpowers/plans/2026-10-16-ui-kit/CI-NOTES.md`); the cached builds after that are the
  ones to look at. The desktop app adds one crate and one link on top of the gallery's build.

## The local runs (Steps 1–2)

Machine: **CachyOS Linux** (Arch-based), kernel 7.2.11, AMD Ryzen 5 5600, 12 cores, glibc
2.44. Not a CI runner, and — importantly — **without Xvfb and without weston**:

```console
$ command -v Xvfb xvfb-run weston wlr-headless sway
(nothing)
```

What could be verified, and what could not:

| Check | Result |
|---|---|
| the script's own logic (pass, app failure, hang → 124, unexpected stderr, allow-list, unknown mode, missing binary, missing `xvfb-run`/`weston`) | **verified** with stand-ins: a fake `xvfb-run` (a pass-through), a fake `weston` (it creates the socket) and a fake binary that exits 0, exits 3, hangs or writes to stderr |
| the real binary, X11 path | **verified** against this machine's real X server (Xwayland, `DISPLAY=:1`) with the pass-through `xvfb-run` on `PATH` — the app opened its window, closed itself after two seconds, exit 0, empty stderr |
| the real binary, Wayland path | **verified** against this machine's real Wayland compositor (`WAYLAND_DISPLAY=wayland-1`) with a `weston` stand-in that publishes the real socket under the smoke socket name — exit 0, empty stderr |
| the real binary on **Xvfb** | **not verified**: Xvfb is not installed here |
| the real binary on **headless weston** | **not verified**: weston is not installed here |
| software GL (llvmpipe) | **not verified**: this machine has a real GPU, and the smoke test forces `LIBGL_ALWAYS_SOFTWARE=1` |

`mise run desktop-headless` is green locally, and so are `mise run desktop-smoke-x11` and
`mise run desktop-smoke-wayland` (with the stand-ins above).

## What the first CI run must show

1. **"Desktop headless tests and guard (Linux)"** — green. If the guard fires, the message
   `desktop-headless: a GUI-only crate leaked into the headless tree` names the culprit; the fix
   is in `apps/desktop/Cargo.toml` (the `gui` feature must own `vizia` and `rfd`, and
   `infamous-ui-kit` must stay `default-features = false`).
2. **"Desktop smoke test (Linux, X11 under Xvfb, software GL)"** — green, and this one gates.
   This is the first time the app runs under Xvfb and under llvmpipe, so it is the step most
   likely to need an `ALLOW` entry (see above).
3. **"Desktop smoke test (Linux, headless weston)"** — may be red once: winit's Wayland path
   under headless weston is the least-trodden of the two. It carries `continue-on-error` until
   it has been seen green; then remove it (review date 2026-11-19, like the gallery's).
4. **"Desktop screenshot (Linux, non-gating)"** — the artifact `desktop-screenshot` should hold
   a `desktop.png` with the app's window on the Xvfb root window. It is a picture, not a test:
   the app has no screenshot code (ui-kit U17); the runner takes it with imagemagick's
   `import`, exactly as the gallery's screenshot is taken.
5. **"Desktop smoke test (macOS, non-gating)"** — may be red (a macOS runner has no display;
   the step exists to see whether the app can start at all there).

## Nothing to push

The branch is handed over for the first CI run; the plan forbids pushing.
