# Task 36 — Startup smoke tests (X11 and Wayland), mise tasks and CI

> Task 36 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first. The ui-kit
> CI task (sub-project 3, Task 24) already installed the Linux UI packages and the Xvfb gallery smoke
> test; this task adds the desktop app to the same job rather than creating a second one.
>
> **Depends on:** Task 28 · **Can run in parallel with:** 29–35 (touches no Rust source) · **Shared files (append conflicts possible):** .github/workflows/ci.yml, mise.toml

Overview section 8 requires for `apps/desktop`: *"startup smoke test on Linux under X11 (Xvfb) and
headless Wayland (`weston --backend=headless`)"*. Both run the real binary with `--smoke-test
--fake-audio --data-dir <temp>`; success is exit status 0 within 20 s and an empty `stderr` apart from
the lines the allow-list below names. A screenshot of the Xvfb root window is uploaded as a non-gating
artifact (no screenshot code in the app, ui-kit U17).

Also here: a **hard check that the headless build stays headless** (`cargo tree
--no-default-features` must not mention `vizia` or `skia`), and the CI step that runs the desktop
crate's tests without the GUI (fast, gating).

**Files:**
- Modify: `.github/workflows/ci.yml`, `mise.toml`, `apps/desktop/Cargo.toml` (only if the headless check finds a leak)
- Create: `scripts/desktop-smoke.sh`, `docs/superpowers/plans/2026-10-18-app-shell/CI-NOTES.md`

**Interfaces:**
- Consumes: `infamous-audio-desktop --smoke-test --fake-audio --data-dir` (Task 28).
- Produces: `mise run desktop-headless` (tests + the dependency guard), `mise run desktop-smoke-x11`,
  `mise run desktop-smoke-wayland`, `scripts/desktop-smoke.sh <x11|wayland>`; CI steps on Linux.

- [ ] **Step 1: The smoke script (testable locally)**

`scripts/desktop-smoke.sh`:

```sh
#!/bin/sh
# Starts the desktop app for two seconds against a fake audio device and checks it exits cleanly.
# usage: desktop-smoke.sh x11|wayland   (BIN overrides the binary path)
set -eu
mode="${1:?x11 or wayland}"
bin="${BIN:-target/debug/infamous-audio-desktop}"
data="$(mktemp -d)"
err="$(mktemp)"
trap 'rm -rf "$data" "$err"' EXIT

run() {
    # 20 s is ten times the app's own timeout: a hang fails the check instead of the job
    timeout 20 "$bin" --smoke-test --fake-audio --data-dir "$data" 2>"$err"
}

case "$mode" in
x11)
    export LIBGL_ALWAYS_SOFTWARE=1
    xvfb-run -a -s "-screen 0 1280x800x24" timeout 20 "$bin" --smoke-test --fake-audio --data-dir "$data" 2>"$err"
    ;;
wayland)
    export LIBGL_ALWAYS_SOFTWARE=1
    runtime="$(mktemp -d)"
    chmod 700 "$runtime"
    export XDG_RUNTIME_DIR="$runtime"
    weston --backend=headless --socket=smoke-0 --idle-time=0 &
    weston_pid=$!
    trap 'kill $weston_pid 2>/dev/null || true; rm -rf "$data" "$err" "$runtime"' EXIT
    for _ in 1 2 3 4 5 6 7 8 9 10; do [ -S "$runtime/smoke-0" ] && break; sleep 0.5; done
    WAYLAND_DISPLAY=smoke-0 WINIT_UNIX_BACKEND=wayland DISPLAY= run
    ;;
*)
    echo "unknown mode $mode" >&2
    exit 2
    ;;
esac

# anything on stderr must be on the allow-list (one extended regex per line in $ALLOW, default none)
unexpected="$(grep -v -E "${ALLOW:-^\$}" "$err" || true)"
if [ -n "$unexpected" ]; then
    echo "unexpected output on stderr:" >&2
    echo "$unexpected" >&2
    exit 1
fi
echo "desktop smoke test ($mode) passed"
```

`chmod +x scripts/desktop-smoke.sh`. Locally (Linux with Xvfb): `cargo build -p infamous-desktop && 
scripts/desktop-smoke.sh x11` — Expected: prints `desktop smoke test (x11) passed`. Record the stderr
lines the app prints on a healthy start (probably none; if Skia/GL prints warnings under software GL,
list them in `ALLOW` in the CI step, not in the script).

- [ ] **Step 2: mise tasks**

In `mise.toml`:

```toml
[tasks.desktop-headless]
description = "Desktop crate without the GUI: tests, and a guard that no Vizia/Skia sneaks into the headless build"
run = [
    "cargo test -p infamous-desktop --no-default-features",
    "sh -c '! cargo tree -p infamous-desktop --no-default-features -e normal,dev,build | grep -i -E \"vizia|skia|rfd\"'",
]

[tasks.desktop-smoke-x11]
description = "Start the desktop app under Xvfb for two seconds (needs xvfb, a debug build)"
run = ["cargo build -p infamous-desktop", "scripts/desktop-smoke.sh x11"]

[tasks.desktop-smoke-wayland]
description = "Start the desktop app under headless weston for two seconds (needs weston, a debug build)"
run = ["cargo build -p infamous-desktop", "scripts/desktop-smoke.sh wayland"]
```

Run `mise run desktop-headless` — Expected: green. If the guard prints a match, `infamous-ui-kit` is
being pulled with its `gui` feature in the headless build: in `apps/desktop/Cargo.toml` the dependency
must be `infamous-ui-kit = { workspace = true, default-features = false }` and the `gui` feature
`gui = ["dep:vizia", "dep:rfd", "infamous-ui-kit/gui"]` (Task 28). Fix it there.

- [ ] **Step 3: CI**

In the `rust` job, after the ui-kit steps:

```yaml
      - name: Desktop headless tests and guard (Linux)
        if: runner.os == 'Linux'
        run: mise run desktop-headless

      - name: Packages for the Wayland smoke test (Linux)
        if: runner.os == 'Linux'
        run: sudo apt-get install -y weston

      - name: Desktop smoke test, X11 (Linux, Xvfb)
        if: runner.os == 'Linux'
        run: |
          cargo build -p infamous-desktop
          scripts/desktop-smoke.sh x11

      - name: Desktop smoke test, Wayland (Linux, headless weston)
        if: runner.os == 'Linux'
        continue-on-error: true
        run: scripts/desktop-smoke.sh wayland

      - name: Desktop screenshot (Linux, non-gating)
        if: runner.os == 'Linux'
        continue-on-error: true
        run: |
          xvfb-run -a -s "-screen 0 1280x800x24" sh -c '
            LIBGL_ALWAYS_SOFTWARE=1 target/debug/infamous-audio-desktop --seconds 6 --fake-audio --data-dir "$(mktemp -d)" &
            pid=$!; sleep 4; import -window root desktop.png; wait $pid'

      - uses: actions/upload-artifact@v4
        if: runner.os == 'Linux' && always()
        continue-on-error: true
        with:
          name: desktop-screenshot
          path: desktop.png
          if-no-files-found: ignore
```

The X11 smoke test is **gating**; the Wayland one is non-gating until it has been seen green once on CI
(winit's Wayland path under weston headless is the least-trodden); when it has, remove its
`continue-on-error`. On macOS the existing build and test steps cover the crate; add a non-gating
`target/debug/infamous-audio-desktop --smoke-test --fake-audio --data-dir "$(mktemp -d)"` step.

- [ ] **Step 4: Write `CI-NOTES.md`**

Record: what the first CI run must show (X11 smoke green; Wayland allowed to be red once), the stderr
allow-list actually needed, the extra packages (`weston`), how long the cached build took, and the
result of the local runs from Steps 1–2 with the machine they ran on.

- [ ] **Step 5: Gate and commit**

Do not push (plan rule); hand the branch to the human for the first CI run.

```bash
mise run rs-check
mise run desktop-headless
git add -A .github mise.toml scripts docs/superpowers/plans/2026-10-18-app-shell/CI-NOTES.md
git commit -m "ci(desktop): headless guard and startup smoke tests under X11 and headless Wayland"
```
