# Task 37 — Documentation and the sub-project 4 review

> Task 37 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first. Runs last,
> after every other task is `done` in the ledger and `mise run rs-check` plus `mise run desktop-headless`
> are green.
>
> **Depends on:** all other tasks · **Can run in parallel with:** none · **Shared files (append conflicts possible):** none

Two deliverables: the documentation a new contributor and a user of the MCP server need, and an
independent review of the whole branch written down in a file whose name and header state the
sub-project (project rule: every review document says which sub-project it covers).

**Files:**
- Modify: `ARCHITECTURE.md`, `README.md`, `CONTRIBUTING.md` (only if it lists Rust crates), `docs/superpowers/specs/2026-10-18-app-shell-design.md` (status line → "implemented; see the review")
- Create: `docs/superpowers/reviews/2026-10-18-subproject-4-app-shell-review.md`
- Possibly modify: any file a blocking finding touches (each in its own `fix(...)` commit)

**Interfaces:** none (documentation and review).

- [ ] **Step 1: `ARCHITECTURE.md`**

Add (keeping the file's existing style):

1. The new crates in the layout table: `adapters/storage`, `adapters/settings`, `adapters/jobs`,
   `adapters/legacy-import`, `adapters/mcp`, `apps/desktop`, with their one-line responsibilities from
   the spec section 1.
2. **The main-thread rule**, in its own subsection: *the process main thread owns the `Application`, the
   `NativeEngine` (and with it every hosted CLAP plugin instance) and the Vizia event loop; only job
   closures run on other threads and they communicate through `JobRunner::poll` and the 30 Hz pump.*
   State that no test can catch a violation and which files to read (`bootstrap.rs`, `pump.rs`,
   `crates/adapters/engine/src/clap/control.rs`). This closes review finding P8 of sub-project 2.
3. The data-flow diagram of spec section 2 (command → session → engine/repository/jobs; pump).
4. The project folder layout and format version rule (spec section 3, with the `autosave/` and `cache/` folders; say that `cache/` is derived data that may be deleted or left out of backups and that copying a project folder moves its decoded audio along).
5. A short "Where files live" table (settings, logs, status snapshot, per platform; from
   `Paths::for_os`).

- [ ] **Step 2: `README.md` — using the app and the diagnostics server**

Add sections: **Run the desktop app** (`cargo run -p infamous-desktop`, `--fake-audio` for machines
without a sound card, `--data-dir`), **Projects** (what `.infamous` folders contain, that audio is copied
in, autosave and recovery), **Plugins** (install/enable in the Plugins screen; third-party is
experimental), **Importing old projects**, and **Diagnostics for AI tools (MCP)**:

```sh
# Claude Code
claude mcp add infamous-audio -- infamous-audio mcp
# generic stdio configuration
{ "command": "infamous-audio", "args": ["mcp"] }
```

with the five tools (`logs_query`, `logs_info`, `plugins_list`, `engine_health`, `app_status`), the
statement that they are read-only, that they read the log files and the app's `status.json` (so they
work while the app is closed or has crashed, reporting `running: false`), and the example prompt
"Why did the audio drop out five minutes ago?".

Verify every command in the README by running it; paste no output you did not see.

- [ ] **Step 3: The review**

Dispatch **fresh** reviewers (not the workers who wrote the code), each given only the branch diff
against `design/rust-rewrite`, `shared-constraints.md` and the spec:

1. *Correctness and safety* — Review Focus items 1–8 of `shared-constraints.md`: for each, find the test
   named there, read it, and try to break the behaviour by hand (e.g. truncate `project.json`, symlink
   `audio/` out of the folder, start two instances, kill `-9` mid-gesture, import a 0-byte file, a
   16-channel file, a 3-hour file).
2. *Real time and threads* — Review Focus 9; every place `Rc`/`RefCell` crosses into a job closure (must
   be none), the audio-thread diff of Task 15 (no allocation, no lock), the main-thread rule.
3. *UI* — run the app (`--fake-audio` and real audio), walk the checklist below, attach screenshots in
   dark and light.
4. *MCP* — Review Focus 10: send garbage, oversized lines, concurrent tools; confirm nothing writes to
   stdout except JSON-RPC and no tool can change state.

UI walkthrough checklist (each line passes or becomes a finding): create a project; import three WAVs
and one MP3 and one corrupt file; stems appear as they finish; play, seek, loop; drag a fader and Undo
once; mute/solo; add the compressor to a stem and change Threshold while playing; Undo restores it in
one step; bypass; remove; save; close with unsaved changes (asked); reopen (stems prepared again, plugin
state restored); kill -9 and recover; export and listen; plugin manager install/enable/disable/uninstall
with a used plugin; legacy import of a real old project; settings change and restart; window resize to
900×600 and to 1920×1080; both themes; keyboard shortcuts.

Write the findings into `docs/superpowers/reviews/2026-10-18-subproject-4-app-shell-review.md` with this
header (the sub-project is named in the file name **and** the title):

```markdown
# Sub-project 4 (app shell) — review

**Date:** <today> · **Branch:** `feat/app-shell` · **Scope:** `design/rust-rewrite..feat/app-shell`
**Reviewers:** <who/what> · **Plan:** `plans/2026-10-18-app-shell/` · **Spec:** `specs/2026-10-18-app-shell-design.md`
```

and one section per finding: id (`A1`…), severity (blocking / should fix / note), where, what happens,
the input that triggers it, the fix or the decision needed. Fix every *blocking* finding in its own
`fix(...)` commit with a regression test (test-first, as always) and mark it fixed in the review;
*should fix* items are fixed or recorded as follow-ups with a reason.

- [ ] **Step 4: Record the known follow-ups**

The review must contain this list (add what the reviewers find; do not delete entries):

| # | Follow-up | Why not now |
|---|---|---|
| F1 | Plugin editor windows (floating, `set_transient`, overview D13) | needs the CLAP `gui` extension host and a Vizia plugin editor; own spec |
| F2 | Show the plugin's own value text (`-18.0 dB`) in the generic panel | ui-kit formats cannot take a host-supplied string |
| F3 | Real per-slot bypass without rebuilding the stem's chain | needs an engine message and a port method |
| F4 | Orphaned files in `audio/` after Undo of an import or removal of a stem | undo needs the file; clean up on save/close later |
| F5 | Audio device list in settings | needs `AudioBackend` enumeration |
| F6 | Control commands over MCP (a socket in the app) | own spec (overview D9) |
| F7 | Stem rename UI, input-slot UI, polarity switch | no text-entry widget in ui-kit v1 (U16); input slots unused so far |
| F8 | Windows | overview D3 |
| F9 | Packaging (AppImage, signed dmg) | sub-project 10 / release work |
| F10 | Waveforms and regions | sub-project 5 |

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
mise run desktop-headless
git add -A ARCHITECTURE.md README.md docs
git commit -m "docs(app-shell): architecture notes, user guide, MCP setup and the sub-project 4 review"
```

Then tell the human the branch is ready for the first CI run and for the review of the review; do not
push or merge.
