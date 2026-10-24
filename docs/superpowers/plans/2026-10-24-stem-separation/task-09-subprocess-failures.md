# Task 9 — `adapters/separation`: crash, hang, flood, cancel, `Busy`

> Task 9 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 8 · **Can run in parallel with:** 11, 12 · **Shared files:** none

Spec sections 4 and 7. Every way the child can misbehave becomes one of the typed errors, and the
watchdog becomes two deadlines. This is the task that makes review focus 1 (the app survives a GPU
crash) and 5 (a frozen bar is impossible) true.

**Files:**
- Modify: `crates/adapters/separation/src/helper.rs`

**Interfaces:**
- `fn map_error(...) -> SeparationError`; `Limits::{progress, warmup}` used as two deadlines
- `HelperCrashed { signal }` filled from `std::os::unix::process::ExitStatusExt::signal()`

- [ ] **Step 1: Write the failing tests** (`#[cfg(unix)]`, using Task 8's `script`/`VERSION` helpers):

```rust
#[test]
fn a_crashing_helper_is_a_failed_job() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!("{VERSION}\nkill -SEGV $$"));
    let err = run(&program, &out, &CancelToken::new());
    assert!(matches!(err, Err(SeparationError::HelperCrashed { signal: Some(11), .. })), "{err:?}");
}

#[test]
fn a_silent_helper_is_killed() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!("{VERSION}\nsleep 30"));
    let started = std::time::Instant::now();
    let err = run(&program, &out, &CancelToken::new());
    assert_eq!(err, Err(SeparationError::HelperUnresponsive));
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "the watchdog must fire early in tests");
}

#[test]
fn every_error_code_has_a_type() {
    for (code, want) in [
        ("source-too-long", "too long"),
        ("no-gpu", "gpu"),
        ("bad-input", "bad"),
        ("decode", "bad"),
        ("internal", "failed"),
    ] { /* script emits {"event":"error","code":"<code>","message":"m"}; assert the variant */ }
    // source-too-long carries limit/actual: {"limit":600,"actual":872} → SourceTooLong { 600, 872 }
    // an unknown code ("future-thing") → Protocol
}

#[test]
fn cancel_kills_the_group_and_a_descendant() {
    let (dir, out) = scratch();
    let pid_file = dir.path().join("child.pid");
    let program = script(dir.path(), &format!(
        "{VERSION}\nsh -c 'sleep 60' &\necho $! > {}\nsleep 60", pid_file.display()));
    let cancel = CancelToken::new();
    let handle = std::thread::spawn({
        let cancel = cancel.clone();
        move || {
            // wait for the pid file, then cancel
            for _ in 0..100 { if pid_file.exists() { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
            cancel.cancel();
        }
    });
    let err = run(&program, &out, &cancel);
    handle.join().unwrap();
    assert_eq!(err, Err(SeparationError::Cancelled));
    let child: i32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!std::process::Command::new("kill").args(["-0", &child.to_string()]).status().unwrap().success(),
            "the forked descendant must be killed too");
}

#[test]
fn a_stdout_flood_is_cut_off() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!("{VERSION}\nwhile true; do echo '{{\"event\":\"progress\",\"fraction\":0.1}}'; done"));
    let limits = Limits { stdout: 4096, ..Limits::fast() };
    assert!(matches!(run_with(&program, &out, &CancelToken::new(), limits), Err(SeparationError::Protocol { .. })));
}

#[test]
fn a_path_outside_the_output_folder_is_refused() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!(
        "{VERSION}\necho '{{\"event\":\"done\",\"stems\":[{{\"kind\":\"drums\",\"path\":\"/tmp/evil.wav\"}}]}}'"));
    assert!(matches!(run(&program, &out, &CancelToken::new()), Err(SeparationError::Protocol { .. })));
}

#[test]
fn a_missing_helper_and_a_version_mismatch_are_distinct() {
    let (dir, out) = scratch();
    assert_eq!(run(&dir.path().join("nope"), &out, &CancelToken::new()), Err(SeparationError::HelperMissing));
    let program = script(dir.path(), "if [ \"$1\" = \"--version\" ]; then echo '{\"version\":\"9\",\"protocol\":99}'; exit 0; fi");
    assert_eq!(run(&program, &out, &CancelToken::new()),
               Err(SeparationError::HelperOutdated { found: 99, expected: HELPER_PROTOCOL }));
}

#[test]
fn a_chatty_stderr_does_not_deadlock() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!(
        "{VERSION}\nhead -c 300000 /dev/zero | tr '\\0' 'x' >&2\n{}", done_script(&out)));
    assert!(run(&program, &out, &CancelToken::new()).is_ok());
}

#[test]
fn a_second_separation_is_busy() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!("{VERSION}\nsleep 2"));
    let separator = std::sync::Arc::new(SubprocessSeparator::new(program));
    let first = std::thread::spawn({ let s = std::sync::Arc::clone(&separator); let out = out.clone();
        move || s.separate(&request(&out), &CancelToken::new(), &mut |_| {}, &mut |_| {}) });
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(separator.separate(&request(&out), &CancelToken::new(), &mut |_| {}, &mut |_| {}).err(),
               Some(SeparationError::Busy));
    let _ = first.join().unwrap();
}
```

The helpers (`scratch`, `run`, `run_with`, `request`, `done_script`) are small functions over Task
8's test harness — write them once.

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-separation`; several fail (wrong variants, hangs).

- [ ] **Step 3: Implement**

- Replace the single deadline with two: keep `last = Instant::now()`, updated on **every** line
  (`Phase` too, so a slow first line is not killed by the progress deadline); the deadline is
  `if saw_warmup { limits.warmup } else { limits.progress }`; on expiry kill the group and return
  `HelperUnresponsive`.
- `Line::Error { code, message, limit, actual }` → `map_error`:

```rust
fn map_error(code: &str, message: String, limit: Option<u64>, actual: Option<u64>) -> SeparationError {
    match code {
        "source-too-long" => SeparationError::SourceTooLong { limit_s: limit.unwrap_or(600), actual_s: actual.unwrap_or(0) },
        "no-gpu" => SeparationError::NoGpu { message },
        "bad-input" | "decode" => SeparationError::BadSource { message },
        "internal" => SeparationError::HelperFailed { message },
        "helper-outdated" => SeparationError::HelperOutdated { found: 0, expected: HELPER_PROTOCOL },
        _ => SeparationError::Protocol { message: format!("unknown helper error code {code}: {message}") },
    }
}
```

- `HelperCrashed` gets the real signal:

```rust
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
let signal = status.signal();
```

- The stderr drain caps at `limits.stderr`, keeps the **tail** (last N bytes, for the message) and
  never blocks: read into a fixed buffer, append while under the cap, else drop. The adapter writes
  the drained text to the log before returning an error.
- `kill_group` is already in Task 8; extend it to `kill(-pid, SIGKILL)` **then** `wait`, which reaps
  the direct child; the forked descendant is killed by the group signal.
- `Busy` needs no change (Task 8's `try_lock`), but assert the guard lives until `wait` (it does).

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-separation`; expect PASS, and the
  cancel test must not leave a `sleep 60` behind (`ps -ef | grep 'sleep 60'`).

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/separation/src/helper.rs
git commit -m "feat(separation): the helper's failures are typed, visible and cancellable"
```
