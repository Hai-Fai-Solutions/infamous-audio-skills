# EDITOR-SPIKE — how a plugin editor embeds ui-kit widgets (decision U2)

- **Date:** 2026-10-19 (Task 26 execution; all facts below verified same day).
- **Status:** investigation only. No product code, no new crates, no `baseview` dependency was
  added to the workspace. The one probe crate lived outside the repository
  (`/tmp/opencode/editor-probe`, resolution checks only, never built, never committed).
- **Answers:** spec decision **U2** (backend route for embedded plugin editors) and the
  Wayland/baseview question of the overview, section 11.

## TL;DR

Baseview has changed since the plan was written: it is **published on crates.io** (from
`github.com/RustAudio/baseview`, first release 2026-05-03), and Vizia's default branch pins the
registry package `baseview = "0.2.2"` — the git fork survives only in older Vizia revisions.
The only git dependency an embedded editor needs today is therefore **Vizia itself** (one
repository, MIT), and the one-`vizia_core` problem has a verified one-line fix
(`[patch.crates-io]`). Baseview remains **X11-only on Linux** at every revision examined,
including the latest published `0.4.1`. Recommendation: **(c) now, (a) as the committed route**
— see the bottom.

## Sources and revisions

| Source | Revision | Date | Licence | Note |
|---|---|---|---|---|
| `github.com/vizia/vizia` default branch | `426d2e7b8533d485e78ab7f07f9f81d8324c256d` | 2026-08-21 | MIT | `crates/vizia_baseview` present; workspace version `0.4.0` |
| Vizia tag `0.4.0` (= the crates.io release our workspace pins) | `bfa4078ef4e3a9411d7276810b42006b4eb5c1ae` | 2026-04-23 | MIT | still pins baseview to the **git fork** |
| `baseview` on crates.io | `0.2.2` (2026-07-14); latest `0.4.1` (2026-10-09) | — | MIT OR Apache-2.0 | published from `github.com/RustAudio/baseview`; 18 versions, active |
| `github.com/vizia/baseview` fork | `77fec022db136fb771d5775ae13d088f4f166c04` (committer date 2026-03-19, pinned by the 0.4.0 tag); `70e4e05ba1de837970b5b5457a99893aae0b6cfa` (committer date 2026-04-29, pinned by `bbf98e6`) | — | MIT OR Apache-2.0 | the fork the plan expected; no longer used by Vizia's default branch; both are rebases of one author commit from 2025-02-03 ("Update keyboard-types") |
| `codeberg.org/Sekwah/vizia-plug` (mirror of `github.com/sekwah41/vizia-plug`) | `main`, updated 2026-05-28 | — | MIT | "An adapter to use VIZIA GUIs with NIH-plug"; by the Vizia author (`geom3trik@vizia.dev`); pins `vizia` git rev `bbf98e6` (2026-05-19) + `nice-plug` git rev `a732adb` |
| `codeberg.org/RustAudio/nice-plug` | pinned by vizia-plug at `a732adb543ba287aa14c6ab7e13562e87cdc8691` | — | ISC | our workspace already uses `nice-plug 0.4` **from crates.io** |

Skia pins differ per Vizia revision (relevant because `skia-bindings` `links = "skia"` forbids two
copies in one binary): crates.io `vizia 0.4.0` → `skia-safe 0.93.1`; rev `bbf98e6` → `0.97`;
default branch → `0.99`.

**Change since Task 0 / the plan:** on 2026-10-16 the plan could truthfully write "the baseview
editor backend is unpublished (git-pinned fork)". That was true for the `0.4.0` tag
(`baseview = { git = "https://github.com/vizia/baseview.git", rev = "77fec022…" }`), but baseview
was published from the RustAudio repository in May 2026 and Vizia's default branch has since
switched to the registry package. `vizia_baseview` and `vizia-plug` themselves are still **not**
on crates.io (re-confirmed via the crates.io API).

## What the backend needs

- `vizia_baseview::Application::new(app_closure)` builds the same `&mut vizia_core::Context` a
  winit window would; `.open_parented(&parent_window_handle)` runs it as a child window inside the
  host's editor parent and returns a `WindowHandle`. Builder methods: `ignore_default_theme`,
  `with_scale_policy(WindowScalePolicy)`, `title`, `inner_size`, `user_scale_factor`,
  `skia_resource_cache_limit`, `on_idle`. The ui-kit window setup (`gui::install`,
  `gui::start_sync`; `install` puts the `ui-surface` class on the window root) is backend-agnostic
  and unchanged.
- **Baseview creates the GL context itself** (the `opengl` feature): GLX on X11
  (`src/platform/x11/gl.rs`; default `GlConfig` 3.2 core, sRGB, double-buffered), `NSOpenGLView`
  on macOS, WGL on Windows. No glutin, no winit anywhere in the plugin editor binary;
  `vizia_baseview` renders Skia GL into that context (it depends on `skia-safe` + `gl-rs`).
- On Linux/macOS the plugin framework supplies the parent handle and scale factor. Note
  `vizia-plug`'s editor forces scale `1.0` on non-macOS when the host sets none (its source
  documents the "tiny but not cut off" trade-off) — fractional-scaling behaviour in real hosts is
  an open question below.

## The one-`vizia_core` question — verified, with a hard constraint

`crates/ui-kit` implements its views against crates.io `vizia_core = "=0.4.0"`. A git-built
backend brings its **own** `vizia_core`; if the two are different packages, `Dial` implements the
wrong `View` trait. The fix is `[patch.crates-io]`, and it works:

```toml
# workspace root Cargo.toml of the consuming plugin/app workspace
[patch.crates-io]
vizia_core = { git = "https://github.com/vizia/vizia.git", rev = "426d2e7b8533d485e78ab7f07f9f81d8324c256d" }
```

```toml
# the plugin crate
[dependencies]
infamous-ui-kit = { path = "../crates/ui-kit" }
vizia = { git = "https://github.com/vizia/vizia.git", rev = "426d2e7b8533d485e78ab7f07f9f81d8324c256d", default-features = false, features = ["baseview"] }
```

Evidence (out-of-tree probe, resolution only — `cargo tree`, nothing compiled):

- **With the patch:** `cargo tree -i vizia_core` shows exactly **one** `vizia_core v0.4.0 (git …)`
  instance, reached from `infamous-ui-kit`, `vizia` and `vizia_baseview` alike; `cargo tree -d`
  lists no `vizia_*` or `skia-*` duplicates (only mundane build-vs-normal-dependency transitives
  like `fastrand`/`syn`). The git package's version (`0.4.0`) satisfies ui-kit's `=0.4.0`.
- **Without the patch (control):** resolution **fails outright** — not "two `vizia_core`s", but a
  hard `links = "skia"` conflict: registry `skia-bindings 0.93.1` (via crates.io `vizia_core`)
  versus git `skia-bindings 0.99.0` (via git `vizia`) may not coexist in one build graph.
- Consequence: a plugin cannot mix the crates.io Vizia stack and a git Vizia stack **in one cargo
  workspace at all**. And since `[patch]` is workspace-global, applying it to the plugins moves
  `apps/*` (the app, the gallery) onto the same git revision — that is precisely alternative (a).

### Re-running the check

The probe was out-of-tree and never committed; it is reproducible in a few minutes (network
needed for the git fetch — set `net.git-fetch-with-cli = true` in the probe's `.cargo/config.toml`
if cargo's internal fetcher falls back to SSH for github.com):

```bash
mkdir -p /tmp/editor-probe && cd /tmp/editor-probe && cargo init --name probe --lib -q
cat >> Cargo.toml <<'TOML'

[dependencies]
infamous-ui-kit = { path = "/home/chris/develop/hai-fa-solutions/infamous-audio-skills/crates/ui-kit" }
vizia = { git = "https://github.com/vizia/vizia.git", rev = "426d2e7b8533d485e78ab7f07f9f81d8324c256d", default-features = false, features = ["baseview"] }
vizia_baseview = { git = "https://github.com/vizia/vizia.git", rev = "426d2e7b8533d485e78ab7f07f9f81d8324c256d" }

[patch.crates-io]
vizia_core = { git = "https://github.com/vizia/vizia.git", rev = "426d2e7b8533d485e78ab7f07f9f81d8324c256d" }
TOML
cargo fetch
cargo tree -i vizia_core        # expect exactly one git vizia_core
cargo tree -d | grep -iE 'vizia|skia'   # expect no output
# control: comment out the [patch.crates-io] block, `rm Cargo.lock`, then
cargo metadata -q >/dev/null   # expect the hard links = "skia" resolution failure
```

When re-checking for a NEWER revision, swap the four `rev` values together (they must be one
revision) and repeat; also re-read the baseview version that revision pins (crates.io vs git).

## Licences and `deny.toml`

Every dependency on the editor route is licence-clean: Vizia git = MIT; `baseview 0.2.2` =
MIT OR Apache-2.0 (both allowed); `vizia-plug` = MIT; `nice-plug` = ISC (already a workspace
dependency from crates.io). The repo's `deny.toml` has `unknown-git = "deny"` and no `allow-git`
list today. For the direct-backend variant of (a) it would need exactly one entry:

```toml
[sources]
allow-git = ["https://github.com/vizia/vizia"]
```

Using `vizia-plug` instead would additionally need `https://codeberg.org/Sekwah/vizia-plug`,
`https://codeberg.org/RustAudio/nice-plug` and — because its older `vizia` rev `bbf98e6` still
pins the git fork — `https://github.com/vizia/baseview`. That is four allow-git entries versus
one, one reason to prefer calling `vizia_baseview` directly.

## Wayland and X11 findings (overview section 11)

- **Baseview is X11-only on Linux**, at every revision examined: the crates.io `0.2.2` source
  (`src/platform/` = `x11`, `macos`, `win`; Linux deps `x11-dl`, `x11rb`, `xkbcommon-dl`,
  `polling`; zero matches for "wayland" in the whole crate), both git-fork revisions
  (`77fec022`, `70e4e05` — same three platform directories, zero wayland matches), and even the
  newest published `0.4.1` (2026-10-09, which adds `calloop`/`libloading` but still no wayland
  dependency). macOS is Cocoa (`objc2-app-kit`), Windows is Win32.
- Consequences: on a Wayland session an embedded editor runs through **XWayland** (blurry at
  fractional scaling; the compositor places child windows). Stronger than the overview's
  phrasing: a **Wayland-native DAW cannot embed an X11 child window at all**, so inside Wayland
  sessions D13's floating window is the only route regardless of Vizia; X11 sessions (and XWayland
  DAWs) can embed. On X11 the baseview path is real and mature.
- **Live editor test: NOT RUN.** This machine is a niri Wayland session (X via xwayland-satellite)
  with **no plugin-editor test host** — no DAW and no CLAP GUI-embedding host installed
  (only `gamescopereaper`, which is not one). Building a host was out of this task's scope. The
  125 %/150 % fractional-scaling behaviour therefore stays unmeasured; the generic `param_panel`
  remains the fallback either way (overview section 6, D13).

## Recommendation for U2

**DECIDED 2026-10-19 by the human: accepted as written — (c) now, (a) as the committed route,
(b) rejected.**

**(c) now, with (a) as the committed route; (b) rejected.** Ship v1 with D13 exactly as decided:
plugins open a floating window containing the generic `ui-kit` `param_panel`; no editor backend,
no git dependencies, no `deny.toml` exception. When sub-project 2's "Plugin GUIs" follow-up
actually builds embedded editors, adopt (a): pin the **whole workspace** to one immutable Vizia
revision with the single `[patch.crates-io]` line above (verified to give one `vizia_core`), one
`allow-git` entry for `github.com/vizia/vizia`, and call `vizia_baseview::Application` directly
rather than taking on `vizia-plug` (it pins an older Vizia revision that still needs the git
baseview fork plus a git `nice-plug`, unverified against our crates.io `nice-plug 0.4`; the
adapter surface we would reimplement is small — parent handle, scale policy, size sync). (b) is
not merely unattractive but **impossible inside one cargo workspace**: the mixed graph fails to
resolve on `links = "skia"` (verified), and the only workable variant — a second workspace with
its own lockfile compiling ui-kit twice against two `vizia_core`s — breaks every ui-kit type that
crosses the boundary and doubles the maintenance (a); deferring costs nothing because ui-kit is
backend-agnostic by construction (`vizia_core` only). Adopting (a) is deferred to the follow-up
because it moves the app and gallery off the published `=0.4.0` onto git head (Skia 0.93.1 →
0.99, months of unverified API drift) and must be gated on re-running this spike's resolution
check **plus** a compile of ui-kit + gallery at the chosen revision **plus** a live editor test in
a real host.

## The one-timer rule is not in this document

`ARCHITECTURE.md` used to cite this spike for Vizia's "one started timer per window" rule. That was
wrong: this spike is about the editor backend (decision U2) and never mentioned the rule. The rule
and its remedy live in `ARCHITECTURE.md` ("One timer per window"): a window may run at most one
started Vizia timer, because `vizia_core 0.4.0`'s `Context::modify_timer` busy-loops when a second
timer is started while another one runs. Periodic or delayed work goes through `gui::Ticker`
(`Ticker::every`, `Ticker::after`, `Ticker::cancel`) instead of a second timer; the upstream defect
is written up as a **draft that has not been filed** in `docs/upstream/vizia-modify-timer.md`.

## Open questions

1. **Compilation at a git revision is unproven** — this spike verified resolution (`cargo tree`),
   not compilation. At `426d2e7` the Skia bump (0.93.1 → 0.99) and four months of API drift past
   the released 0.4.0 may need ui-kit changes; verify when (a) is adopted.
2. **Which revision, and `vizia-plug`'s maintenance:** `vizia-plug` (last touched 2026-05-28) pins
   rev `bbf98e6` (2026-05-19); it is unclear whether it tracks Vizia head. If we later want it
   anyway, it may need a bump or a fork.
3. **Fractional scaling (125 %/150 %) under XWayland** in a real host — not measured (no test
   host here); `vizia-plug`'s forced 1.0 scale on non-macOS is a known wart.
4. **Upstream may publish `vizia_baseview` to crates.io** (baseview's own 2026 publishing shows
   the ecosystem moving that way), which would remove the git pin entirely — re-check before
   adopting (a).
