# Task 10 review: sub-project 6a (tempo analysis), `storage` format 3 and `analysis/tempo.json`

Reviewed: `5429234..b62202a` (worktree `ta-10`, branch `feat/tempo-analysis-task-10`).
Checked against: the task-10 brief, shared-constraints, spec §6/§7 (T10).
Runs: `cargo test --release -p infamous-adapter-storage -p infamous-domain` → 100 + 110 pass.
Experiments and 23 mutants were run on a scratch copy outside the worktree. The worktree was not modified.

## Verdict

- **Spec compliance: ✅.** Everything in the brief is met:
  - `FORMAT_VERSION` = 3; formats 1 and 2 read with the defaults; format 4 and above refused.
  - `TempoDto` and `TempoFileDto` match the brief, and so do `TEMPO_FILE` and `MAX_TEMPO_FILE`.
  - The grid goes through the blob path, so it is written before `project.json`, atomically and with fsync.
  - The stale file is removed.
  - `analysis/` goes through `ensure_dir`, which refuses a symlink, for saves and for autosaves.
  - The read is lenient: grid `None` and a warning.
  - The settings are checked strictly.
  - The deviations are documented in the brief's "As built" section.
- **Quality: not approved yet.** One test gap must be fixed (I1). I2 is a hang with a one-line fix. Everything else is minor.

## Findings

### Important

**I1. The 8 MiB cap is not tested at all. Mutants M1, M2 and M1+M2 survive.**
- Both oversize tests use content that fails to parse whatever its size:
  - `convert.rs:1144` uses `vec![b' '; MAX_TEMPO_FILE + 1]` (whitespace only).
  - `repository.rs:1814` uses a zero-filled sparse file.
- So these all keep every test green:
  - removing the per-path cap in the repository loader (`repository.rs:487`, `MAX_TEMPO_FILE as u64` → `MAX_STATE`);
  - removing the length check in `read_grid` (`convert.rs:348`);
  - removing both.
- The implementer's own concern was right. Worse, the test name `an_oversized_tempo_file_is_refused_by_its_size_not_read` claims something the test does not check.

Fix:
- (a) Pad a **valid** tempo.json with trailing whitespace to `MAX_TEMPO_FILE + 1` → expect `None`. Pad it to exactly `MAX_TEMPO_FILE` → expect the grid. Do this both in convert (through `read_with_tempo_file`) and on disk. I verified both behave correctly today, and the padded on-disk test kills M1+M2.
- (b) M1 alone (the read-time cap) is still masked by `read_grid`'s own check. The only observable difference is memory: without M1, a 200 MiB file is read in full before it is refused. To pin M1:
  - pull the loader out into a named function, e.g. `fn load_blob(dir, relative) -> Result<Vec<u8>, StorageError>` or `fn read_limit(relative) -> u64`;
  - test that it returns `Err` for `TEMPO_FILE` at `MAX_TEMPO_FILE + 1`, while a `plugin-state/…` file of the same size is `Ok`.
- Rename the sparse test, or replace it with (a).

**I2. A FIFO at `analysis/tempo.json` hangs the open forever.**
- Verified: the open was still blocked after more than 3 s.
- The cause: `read_limited` (`atomic.rs:57`) calls `File::open` on a FIFO, which blocks until a writer appears. The size check never runs.
- The spec says anything wrong with the tempo file is ignored. A hung open is the opposite, and it happens for a file name that is fixed and read on every open.
- This class of bug already exists for `project.json` and the `plugin-state/` files. Fixing `read_limited` fixes all of them.
- Fix:
  - before the open: `if !fs::metadata(path)?.is_file() { return Err(InvalidData) }`. This is racy but adequate; a symlink to a FIFO is already stopped by `resolve_inside` when it points outside;
  - after the open: also check `file.metadata()?.is_file()`.
  - A directory would then fail cleanly as well.
- This may be a follow-up task for all files, but it is cheap enough to do now.

### Minor

**m1. Derived data can block or misreport a save** (`repository.rs:282-298`).
- Verified with a directory standing at `analysis/tempo.json`:
  - every save with a grid fails ("Is a directory");
  - a save without a grid writes `project.json` and **then** returns `Err` from the stale-file removal (`repository.rs:297`). The save is reported as failed although it landed.
- Once `project.json` no longer names an analysis, the stale file is never read. So the removal should only log a warning (`tracing::warn!`) and carry on, never fail the save.
- Mutant M21 (swallowing that error) survives either way. Pin the chosen behaviour with a test.

**m2. The app can save a file it then refuses to open.**
- Verified: the domain's `set_tempo` accepts a downbeat above 2^40. It is saved, and on reopen the whole project fails with "the downbeat is out of range".
- It is unreachable in practice (2^40 frames is about 264 days at 48 kHz), but a write should never produce a file that cannot be opened. Either bound the downbeat in the domain, or drop it leniently on read.
- The same kind of problem: `excluded: [1, 1]` in a one-stem project fails with "excludes more stems than the project has".
  - The check at `convert.rs:482` counts duplicates.
  - It is also redundant: unknown ids fail in `restore`, and the JSON is already capped. That is why mutant M17 survives.
  - Deduplicate first, or drop the check.

**m3. A `-0.0` estimate is accepted and kept as `-0.0`.** Verified: `Some(-0.0)`. It could display as "-0.0 BPM". An estimate of 0 is accepted too. Normalise it (`bpm + 0.0`), or require it to be positive when there are at least 2 beats.

**m4. Mutant survivors besides I1:**
- **M9, a blob written without `write_atomic`.** This was already untested for the plugin states.
- **M10, the warning removed.** Nothing captures tracing. Suggestion: let `read_grid` return `Result<BeatGrid, Ignored>` with a reason enum, and test the reason. The warning then sits in one place at the call site.
- **M12, `ensure_dir` replaced by `create_dir_all`.** It survives because `resolve_inside` on the blob path also refuses the symlink. That is defence in depth, so it is fine, but the two symlinked-`analysis/` tests do not pin `ensure_dir`.
- **M20, `create` without `analysis/`.** Harmless: the save creates the folder.
- **M22, the tempo blob written after `project.json`.** It survives, and that is safe: after a crash between the two writes, the keys do not match and the grid is re-analysed. The ordering is not load-bearing.

**m5.** The doc comment at `format.rs:122` says "The meter, 2…12". The domain range is 2…7.

**m6.** A format 1 or 2 file that carries a `tempo` object honours it (verified: grid `Some`). The spec says older formats read with the defaults. This is harmless and consistent with how `regions` is handled; either document it or ignore the field for format 2 and below.

**m7. Style:**
- There are `use` statements in the middle of the test modules (`convert.rs:1003-1004`, `repository.rs:1720-1721`). The convert ones are redundant: `use super::*` already brings in `MAX_BEATS`, `AnalysisKey` and the others.
- The `to_file` doc comment has a line over 100 columns (around `convert.rs:146`).
- If `to_vec` failed, `convert.rs:209` would drop the grid silently while `project.json` still names its key. That is acceptable, because the read side then treats the file as missing, but the comment should say so.

**m8. Memory amplification (informational).** 8 MiB of `1,` parses into about 4 million `u64` values, roughly 32 MiB held briefly before the `MAX_BEATS` check refuses them. That is acceptable. A bounded `visit_seq` deserialiser would stop at `MAX_BEATS`.

## Checked and sound

- **`read_limited`:**
  - it checks the size with fstat on the **opened** handle, so there is no race between stat and open for the size;
  - `take(max+1)` bounds the read;
  - a file that grows between the metadata check and the read gets at most 8 MiB + 1 bytes, which `read_grid`'s length check then refuses.
  - The race between `resolve_inside` and `open` (a symlink swapped in between) exists for every blob; it is out of scope.
- **Hostile tempo.json → `None`, the project opens:**
  - a BOM, truncated JSON, nesting 1,000,000 deep (serde's recursion limit, no stack overflow), `NaN`, `1e999`, trailing garbage, duplicate `key`;
  - beats `[24000, 0]`, `[5, 5]`, negative or fractional beats, `u64::MAX`, a beat at 2^40 + 1 (2^40 exactly is accepted);
  - a directory at the path, non-UTF-8 bytes, a symlink out of the folder, a foreign key or rate, format 2.
- **Accepted on purpose:** unknown fields (forward compatible) and `beats: []` (the "No tempo found" grid).
- **Caps against the legitimate maximum:**
  - 3 h at 320 BPM is 57,600 beats, under 262,144;
  - 3 h at 192 kHz is 2.07e9 frames, and 3 h at 768 kHz is 8.3e9, both under 2^40 ≈ 1.1e12;
  - an estimate of 0…2000 BPM is generous;
  - a 64 KiB key is generous.
- **Format compatibility:**
  - v1 and v2 read with the defaults; v4 and above give `NewerFormat { supported: 3 }`;
  - an older (v2) build refuses v3 through its own `check_supported`, before reading any blob, so no data is silently lost.
- **Autosave:** it writes its own `autosave/analysis/tempo.json` behind its own `ensure_dir`, and recovery reads it.
- **`newer_autosave`:** it compares `project.json` bytes, and the `analysis` key in them covers the grid. Not comparing `tempo.json` itself is correct.
- **Partial failure:** the tempo blob is written before `project.json`. If `project.json` then fails, the old `project.json` names the old key (or none), so the new tempo.json is ignored. The state stays consistent.
- **Staleness:** storage only checks that `tempo.json` matches `tempo.analysis` in `project.json`. Deciding whether the grid is stale against the current inputs is Task 9's job. That split is right.
- **The grid is read once, after the shape and state passes.** Mutant M19 (an extra read) is killed by `the_tempo_file_is_read_once_and_only_when_named`.

## Mutants (23)

| Mutant | Result |
|---|---|
| M1 repository cap → `MAX_STATE` | **SURVIVED** (I1) |
| M2 length check in `read_grid` off | **SURVIVED** (I1) |
| M1+M2 | **SURVIVED** (I1); killed by the padded valid-JSON test |
| M3 `FORMAT_VERSION` = 2 | killed |
| M4 grid not written on save | killed (round trips, on-disk tests) |
| M5 key not compared / M6 rate not compared | killed |
| M7 strictly increasing → non-decreasing (domain) | killed |
| M8 estimate bound off / M8b upper bound off | killed |
| M9 blob write not atomic | **SURVIVED** (already untested before this task) |
| M10 warning not emitted | **SURVIVED** (m4) |
| M11 stale file not removed | killed |
| M12 `ensure_dir` → `create_dir_all` | **SURVIVED** (defence in depth, m4) |
| M13 `MAX_BEATS` off / M14 beat frame cap off | killed |
| M15 downbeat cap off / M16 key length cap off | killed |
| M17 excluded length cap off | **SURVIVED** (redundant check, m2) |
| M18 tempo format check off | killed |
| M19 grid read twice | killed |
| M20 `create` does not make `analysis/` | **SURVIVED** (harmless) |
| M21 removal error swallowed | **SURVIVED** (m1) |
| M22 tempo blob written after `project.json` | **SURVIVED** (safe because of the key, m4) |
