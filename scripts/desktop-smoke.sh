#!/bin/sh
# Starts the desktop app for two seconds against a fake audio device and checks it exits cleanly.
#
# usage: desktop-smoke.sh x11|wayland   (BIN overrides the binary path)
#
# The app is started with `--smoke-test --fake-audio --data-dir <temp>`: it opens its
# window, closes itself after two seconds and must exit with status 0 and an empty
# stderr (apart from the lines the allow-list names, see $ALLOW below).
#
# The window opens with the Editor tab visible: the bottom area's Editor tab is the
# default (`Signals::new` starts `bottom_tab` at `BottomTab::Editor`, so `build_tree`
# shows the waveform lanes, ruler and region bar from the first frame). The default
# itself is pinned headless by `ui::tests::picking_a_stem_opens_the_rack_tab_through_
# the_heartbeat` (it starts from `bottom_tab == BottomTab::Editor` through `rooted()`);
# this smoke run covers the same views in a real window on the real display stack.
#
# The script is plain POSIX sh: it runs under dash on the CI runners as well as under
# bash on a developer machine.
set -eu

if [ "$#" -lt 1 ]; then
    echo "usage: $0 x11|wayland" >&2
    exit 2
fi
mode="$1"
case "$mode" in
x11 | wayland) ;;
*)
    echo "unknown mode $mode" >&2
    echo "  usage: $0 x11|wayland" >&2
    exit 2
    ;;
esac

bin="${BIN:-}"
root="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
if [ -z "$bin" ]; then
    # The default is where `cargo build -p infamous-desktop` puts the binary. When
    # CARGO_TARGET_DIR is set (an absolute path) the binary lives there instead.
    bin="$root/target/debug/infamous-audio-desktop"
    case "${CARGO_TARGET_DIR:-}" in
    /*) bin="${CARGO_TARGET_DIR%/}/debug/infamous-audio-desktop" ;;
    esac
fi

data="$(mktemp -d)"
err="$(mktemp)"
runtime=""
weston_pid=""

cleanup() {
    if [ -n "$weston_pid" ]; then
        kill "$weston_pid" 2>/dev/null || true
    fi
    if [ -n "$data" ]; then
        rm -rf "$data"
    fi
    if [ -n "$err" ]; then
        rm -f "$err"
    fi
    if [ -n "$runtime" ]; then
        rm -rf "$runtime"
    fi
}
trap cleanup EXIT

need() {
    # need <command> <where it comes from>
    if ! command -v "$1" >/dev/null 2>&1; then
        echo "desktop smoke test ($mode): '$1' is not installed but is needed." >&2
        echo "  $2" >&2
        exit 2
    fi
}

if [ ! -x "$bin" ]; then
    echo "desktop smoke test ($mode): no binary at $bin" >&2
    echo "  build it first: cargo build -p infamous-desktop" >&2
    exit 2
fi
need timeout "timeout is part of coreutils (Debian/Ubuntu: apt-get install coreutils)"

# The allow-list: one extended regular expression per line in $ALLOW, none by default.
# The lines that match are the only ones allowed on stderr.
allow_pattern="$(
    if [ -n "${ALLOW:-}" ]; then
        printf '%s\n' "$ALLOW" | awk 'NF { if (n++) printf "|"; printf "%s", $0 }'
    fi
)"

status=0
# The app's own files (settings, logs, status) go below $data because of --data-dir; the
# plugin layout — the crash ledger and the installed plugins — follows the platform's
# folders, which the XDG variables point at $data as well. So the run touches nothing
# outside its own temporary folder.
case "$mode" in
x11)
    need xvfb-run "the X11 smoke test needs Xvfb (Debian/Ubuntu: apt-get install xvfb; Arch: pacman -S xorg-server-xvfb)"
    export LIBGL_ALWAYS_SOFTWARE=1
    # winit (0.30) picks Wayland whenever WAYLAND_DISPLAY is set and only falls back to
    # X11 when it is not: so the Wayland variables are cleared and xvfb-run's DISPLAY
    # is what the app sees. (The old WINIT_UNIX_BACKEND variable was removed from
    # winit in 0.29.)
    unset WAYLAND_DISPLAY WAYLAND_SOCKET
    xvfb-run -a -s "-screen 0 1280x800x24" timeout 20 env HOME="$data" XDG_CONFIG_HOME="$data/config" XDG_DATA_HOME="$data/data" XDG_STATE_HOME="$data/state" "$bin" --smoke-test --fake-audio --data-dir "$data" 2>"$err" || status=$?
    ;;
wayland)
    need weston "the Wayland smoke test needs weston (Debian/Ubuntu: apt-get install weston; Arch: pacman -S weston)"
    export LIBGL_ALWAYS_SOFTWARE=1
    runtime="$(mktemp -d)"
    chmod 700 "$runtime"
    export XDG_RUNTIME_DIR="$runtime"
    weston --backend=headless --socket=smoke-0 --idle-time=0 &
    weston_pid=$!
    # weston needs a moment to create its socket; ten tries of half a second.
    waited=0
    while [ "$waited" -lt 10 ]; do
        if [ -S "$runtime/smoke-0" ]; then
            break
        fi
        waited=$((waited + 1))
        sleep 0.5
    done
    if [ ! -S "$runtime/smoke-0" ]; then
        echo "desktop smoke test ($mode): weston did not create the socket $runtime/smoke-0" >&2
        exit 2
    fi
    # WAYLAND_DISPLAY points at weston's socket; DISPLAY is emptied so winit cannot
    # fall back to X11 behind our back.
    unset WAYLAND_SOCKET
    WAYLAND_DISPLAY=smoke-0 DISPLAY= timeout 20 env HOME="$data" XDG_CONFIG_HOME="$data/config" XDG_DATA_HOME="$data/data" XDG_STATE_HOME="$data/state" "$bin" --smoke-test --fake-audio --data-dir "$data" 2>"$err" || status=$?
    ;;
esac

if [ "$status" -ne 0 ]; then
    if [ "$status" -eq 124 ]; then
        echo "desktop smoke test ($mode): the app did not exit within 20 s (timeout)" >&2
    else
        echo "desktop smoke test ($mode): the app exited with status $status" >&2
    fi
    if [ -s "$err" ]; then
        echo "--- stderr:" >&2
        cat "$err" >&2
    fi
    exit "$status"
fi

# anything on stderr must be on the allow-list
unexpected="$(
    if [ -n "$allow_pattern" ]; then
        grep -v -E "$allow_pattern" "$err" || true
    else
        cat "$err"
    fi | grep -v '^[[:space:]]*$' || true
)"
if [ -n "$unexpected" ]; then
    echo "unexpected output on stderr:" >&2
    printf '%s\n' "$unexpected" >&2
    exit 1
fi

echo "desktop smoke test ($mode) passed"
