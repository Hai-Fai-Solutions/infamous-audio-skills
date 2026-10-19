# Task 26 — Plugin editor embedding: a verification spike and the usage guide

> This is Task 26 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 26: Plugin editor embedding: a verification spike and the usage guide

**Files:**
- Create: `docs/superpowers/plans/2026-10-16-ui-kit/EDITOR-SPIKE.md`
- Modify: `ARCHITECTURE.md`

**Interfaces:**
- Consumes: the finished `ui-kit` (Tasks 3-25).
- Produces: a written, dated answer to spec decision **U2** (how a plugin editor embeds the
  widgets) and to the Wayland/baseview question of the overview (section 11), plus a "UI kit"
  section in `ARCHITECTURE.md` that tells plugin and app authors how to use the crate. No product
  code, no new crates: this is a spike that ends in a document and a **stop-and-ask** for the human.

The findings, not the plan, decide what sub-project 2 and 4 do next. Do not add a `baseview`
dependency to the workspace in this task.

- [ ] **Step 1: Find the editor backend and its source**

```bash
mkdir -p "${TMPDIR:-/tmp}/vizia-src" && cd "${TMPDIR:-/tmp}/vizia-src"
git clone --depth 1 https://github.com/vizia/vizia.git
cd vizia && git log -1 --format='%H %cs' && ls crates
grep -n "baseview" Cargo.toml crates/vizia_baseview/Cargo.toml
```

Record: whether `crates/vizia_baseview` exists on the default branch, which `baseview`
(`github.com/vizia/baseview`, a git revision) it uses, and which `vizia_core` it depends on (a path
or a version). Then check the other candidates named in the wiki:

```bash
curl -s -H "User-Agent: ui-kit-plan" https://codeberg.org/api/v1/repos/search?q=vizia-plug | head -c 600
```

and, if a `vizia-plug` repository is found, read its `Cargo.toml` for the `vizia`/`vizia_baseview`
and `nice-plug` dependencies and their git revisions. If none is reachable, write that down.

- [ ] **Step 2: The one-`vizia_core` question**

The widgets are built against `vizia_core` from crates.io (`=0.4.0`). An editor backend built from
git depends on *its* `vizia_core`. If the two are different packages, the views a plugin builds
(`Dial` implements `vizia_core::view::View` of crate A) are not the type the backend expects (crate B).
Determine, from the backend's `Cargo.toml`, whether it can resolve to the crates.io `vizia_core`
(for example by `[patch.crates-io]` pointing the registry package at the same git revision, or by
the backend depending on `vizia_core = "0.4"`). Write the exact `Cargo.toml` change that would make
`cargo tree -d` show a single `vizia_core` in a plugin that depends on `infamous-ui-kit` and the
backend, in `EDITOR-SPIKE.md`, without applying it to the repository.

- [ ] **Step 3: Wayland and X11 facts**

```bash
cd "${TMPDIR:-/tmp}/vizia-src"
grep -rn -i "wayland" --include=Cargo.toml --include=*.rs -l . | head
```

Look inside the `baseview` revision the backend pins (clone it, or use `cargo vendor` of a probe
crate) for `src/x11` and `src/wayland` or any Wayland feature, and write down: baseview's Linux
windowing (X11 only, or Wayland too), the GL context it creates, and macOS (Cocoa). If you have a
Wayland session (GNOME or KDE) and a plugin-editor test host, open one editor and note the
behaviour (placement, scaling at 125 % and 150 %); if you do not, write "not run" with the reason.
The generic `param_panel` stays the fallback either way (overview section 6).

- [ ] **Step 4: Write `EDITOR-SPIKE.md`**

Sections: date; sources and revisions; what the backend needs; the single-`vizia_core` answer with
the exact `Cargo.toml` lines; the licence of each git dependency (`deny.toml` `[sources]` would need an
`allow-git` entry for exactly that repository; list the entry); the Wayland/X11 findings; a
recommendation for U2 in one paragraph with the alternatives (a. git-pin the whole workspace to one
Vizia revision, b. keep crates.io for the app and a git copy only in plugins, c. no embedded editors
yet, plugins ship the `param_panel` in a floating window); and the open questions.

- [ ] **Step 5: The usage guide in `ARCHITECTURE.md`**

Add a section "## UI kit" after the audio engine section, with this content (adjust only the
references that Step 1-3 proved wrong):

```markdown
## UI kit

`crates/ui-kit` provides the Vizia widgets for the app and the plugin editors: `Dial` (free-running
or stepped), `labeled_slider`, `Meter`, `Toggle`/`Toggle::bypass`, `Selector`, layout helpers and a
generated `param_panel`. Design: `docs/superpowers/specs/2026-10-16-ui-kit-design.md`.

- **Binding.** A widget drives a `ParamBinding` through a `Controller`. The host implements the
  trait: a plugin forwards to its framework's parameter setter (`begin_gesture`, `set_normalized`,
  `end_gesture`), the app sends `BeginGesture`/`SetParam`/`EndGesture` commands (spec section 3,
  parameter binding; the app-side adapter is sub-project 4 — the commands are not in
  `crates/application` yet).
  Everything runs on
  the GUI thread; implementations must not block. Pass an error handler to the `Controller` and log
  with the fields `ui.widget`, `ui.param.id`, `ui.gesture`, `ui.value.normalized`, `ui.theme`,
  `error.type`; `ui-kit` itself never logs.
- **Meters** read a wait-free `MeterSource` (atomics published by the engine or plugin).
- **Window setup.** In the build closure of the window: `gui::install(cx, ThemeId::Dark, user_css)`
  then `gui::start_sync(cx)`; give the root view the class `ui-surface`. Themes switch with
  `ThemeEvent::Select` (emit to the `ThemeManager` that `install` creates); a user CSS file
  overrides tokens (`.ui-theme-dark { --ui-accent: ... }`).
- **One timer per window.** `start_sync` starts Vizia's 30 Hz timer, and **a window may run at
  most one started timer**: a second `add_timer`+`start_timer` busy-loops one core at 100 %
  *before the window is created* (verified defect in `vizia_core 0.4.0`'s `modify_timer`; see
  `docs/superpowers/plans/2026-10-16-ui-kit/EDITOR-SPIKE.md` and the gallery's `CloseAfterTicks`
  for the pattern). Compose any other periodic work on the `SyncTick` event instead.
- **Headless core.** `cargo test -p infamous-ui-kit --no-default-features` (`mise run ui-kit-headless`)
  builds and tests everything except the views, without Vizia or Skia. The `gui` feature is on by
  default; a consumer with `default-features = false` gets only the headless core.
- **Editors in plugins.** See `docs/superpowers/plans/2026-10-16-ui-kit/EDITOR-SPIKE.md`.
```

- [ ] **Step 6: Gate, commit, and stop**

```bash
cargo fmt --all
mise run rs-check
git add ARCHITECTURE.md docs/superpowers/plans/2026-10-16-ui-kit/EDITOR-SPIKE.md
git commit -m "docs(ui-kit): record the plugin-editor embedding spike and add the usage guide"
```

**Stop and ask the human** with the recommendation for U2. Whatever the answer, sub-project 3 is
complete here: the widgets, the binding, the themes and the gallery do not depend on it.

**Correction applied 2026-10-19 (Task 26 execution):** Step 1 assumed Vizia's workspace pins
`baseview` to a git fork — true for the `0.4.0` release tag (`vizia/baseview` rev `77fec022`), but
on the default branch (`426d2e7`, 2026-08-21) the pin is the **crates.io package**
`baseview = "0.2.2"`: baseview was published from `github.com/RustAudio/baseview` in May 2026 and
the fork is no longer used. Step 3's inspection therefore ran against the crates.io `0.2.2`
source plus both git-fork revisions (all X11-only on Linux). Step 4's alternatives are unchanged;
the recommendation is (c) now with (a) as the committed route — see EDITOR-SPIKE.md.

**Expected output:** `rs-check` green; one commit; the human has the U2 recommendation.
