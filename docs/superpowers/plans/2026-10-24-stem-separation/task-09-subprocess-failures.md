# Task 9 — `adapters/separation`: crash, hang, flood, cancel, `Busy`

> Task 9 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 8 · **Can run in parallel with:** 11, 12 · **Shared files:** none

Spec sections 4 and 7. Task 8 already kills the group, drains stderr and runs the two deadlines;
this task turns every way the child can misbehave into the typed error the job reports, caps what
the child can make the app hold, and proves the failure paths. It is what makes review focus 1 (the
app survives a GPU crash) and 5 (a frozen bar is impossible) true.

**Files:**
- Modify: `crates/adapters/separation/src/helper.rs`

**Interfaces:**
- `fn map_error(code: &str, message: String, limit: Option<u64>, actual: Option<u64>) -> SeparationError`
- `HelperCrashed { signal }` filled from `std::os::unix::process::ExitStatusExt::signal()` (unix
  only; `None` elsewhere)

**The whole code table** (spec section 4; an unknown code is a protocol error, never silence):

| helper `code` | `SeparationError` | note |
|---|---|---|
| `source-too-long` | `SourceTooLong { limit_s, actual_s }` | `limit`/`actual` are required; missing → `Protocol` |
| `no-gpu` | `NoGpu { message }` | |
| `bad-input` | `BadSource { message }` | |
| `decode` | `BadSource { message }` | the message keeps the decoder's one line |
| `internal` | `HelperFailed { message }` | |
| anything else | `Protocol { message }` | includes `helper-outdated`: the real version check is `--version` |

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
    for code in ["no-gpu", "bad-input", "decode", "internal"] {
        let (dir, out) = scratch();
        let program = script(dir.path(), &format!(
            "{VERSION}\necho '{{\\"event\\\":\"error\",\"code\":\"{code}\",\"message\":\"boom\"}}'"));
        let err = run(&program, &out, &CancelToken::new()).unwrap_err();
        let want = match code {
            "no-gpu" => matches!(err, SeparationError::NoGpu { .. }),
            "bad-input" | "decode" => matches!(err, SeparationError::BadSource { .. }),
            _ => matches!(err, SeparationError::HelperFailed { .. }),
        };
        assert!(want, "{code} → {err:?}");
    }
}

#[test]
fn the_cap_error_carries_both_numbers() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!(
        "{VERSION}\necho '{{\\"event\\\":\"error\",\"code\":\"source-too-long\",\"message\":\"m\",\"limit\":600,\"actual\":872}}'"));
    assert_eq!(run(&program, &out, &CancelToken::new()),
               Err(SeparationError::SourceTooLong { limit_s: 600, actual_s: 872 }));
}

#[test]
fn a_cap_error_without_numbers_and_an_unknown_code_are_protocol_errors() {
    for code in ["source-too-long", "future-thing"] {
        let (dir, out) = scratch();
        let program = script(dir.path(), &format!(
            "{VERSION}\necho '{{\\"event\\\":\"error\",\"code\":\"{code}\",\"message\":\"m\"}}'"));
        assert!(matches!(run(&program, &out, &CancelToken::new()), Err(SeparationError::Protocol { .. })),
                "{code}");
    }
}

#[test]
fn an_error_line_ends_the_run_even_if_the_helper_exits_zero() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!(
        "{VERSION}\necho '{{\\"event\\\":\"error\",\"code\":\"internal\",\"message\":\"m\"}}'\nexit 0"));
    assert!(matches!(run(&program, &out, &CancelToken::new()), Err(SeparationError::HelperFailed { .. })));
}

#[test]
fn an_exit_without_done_is_not_success() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!("{VERSION}\nexit 0"));
    assert!(matches!(run(&program, &out, &CancelToken::new()), Err(SeparationError::Protocol { .. })));
}

#[test]
fn an_unknown_event_is_ignored_and_the_run_still_succeeds() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!(
        "{VERSION}\necho '{{\\"event\\\":\"future-thing\",\"x\":1}}'\n{}", done_script(&out)));
    assert!(run(&program, &out, &CancelToken::new()).is_ok());
}

#[test]
fn a_fraction_outside_zero_to_one_is_clamped() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!(
        "{VERSION}\necho '{{\\"event\\\":\"progress\",\"fraction\\\":7.5}}'\n{}", done_script(&out)));
    let mut seen = Vec::new();
    run_with_progress(&program, &out, &mut |f| seen.push(f));
    assert!(seen.iter().all(|f| (0.0..=1.0).contains(f)), "{seen:?}");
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
        let pid_file = pid_file.clone();
        move || {
            for _ in 0..250 {
                if pid_file.exists() { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            cancel.cancel();
        }
    });
    let err = run(&program, &out, &cancel);
    handle.join().unwrap();
    assert_eq!(err, Err(SeparationError::Cancelled));
    let child: i32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    // Poll instead of sleeping a fixed time: the group SIGKILL is asynchronous.
    let mut gone = false;
    for _ in 0..50 {
        if !std::process::Command::new("kill").args(["-0", &child.to_string()])
            .status().unwrap().success() { gone = true; break; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(gone, "the forked descendant must be killed too");
}

#[test]
fn a_cancelled_before_the_spawn_is_cancelled() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!("{VERSION}\n{}", done_script(&out)));
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(run(&program, &out, &cancel), Err(SeparationError::Cancelled));
}

#[test]
fn a_stdout_flood_is_cut_off() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!("{VERSION}\nwhile true; do echo '{{\\"event\\\":\"progress\",\"fraction\\\":0.1}}'; done"));
    let limits = Limits { stdout: 4096, ..Limits::fast() };
    assert!(matches!(run_with(&program, &out, &CancelToken::new(), limits), Err(SeparationError::Protocol { .. })));
}

#[test]
fn a_single_line_over_the_line_cap_is_cut_off() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!("{VERSION}\nhead -c 200000 /dev/zero | tr '\\0' 'x'\necho"));
    let limits = Limits { line: 4096, ..Limits::fast() };
    assert!(matches!(run_with(&program, &out, &CancelToken::new(), limits),
                     Err(SeparationError::Protocol { .. } | SeparationError::HelperUnresponsive)));
}

#[test]
fn a_path_outside_the_output_folder_is_refused() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!(
        "{VERSION}\necho '{{\\"event\\\":\"done\",\"stems\\\":[{{\\"kind\\\":\"drums\",\"path\\\":\"/tmp/evil.wav\"}}]}}'"));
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
fn a_chatty_stderr_does_not_deadlock_and_keeps_only_the_tail() {
    let (dir, out) = scratch();
    let program = script(dir.path(), &format!(
        "{VERSION}\nhead -c 300000 /dev/zero | tr '\\0' 'x' >&2\n{}", done_script(&out)));
    assert!(run(&program, &out, &CancelToken::new()).is_ok());

    // A crash after a flood: the message carries the tail (and is bounded).
    let program = script(dir.path(), &format!(
        "{VERSION}\nhead -c 300000 /dev/zero | tr '\\0' 'x' >&2\nkill -SEGV $$"));
    let err = run(&program, &out, &CancelToken::new()).unwrap_err();
    let SeparationError::HelperCrashed { stderr, .. } = err else { panic!("{err:?}") };
    assert!(stderr.len() <= Limits::default().stderr + 1, "the tail is bounded");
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

The helpers (`scratch`, `run`, `run_with`, `run_with_progress`, `request`, `done_script`) are small
functions over Task 8's test harness — write them once. The group kill is `rustix`'s safe
`kill_process_group` (Task 8); this task never calls `libc` and never uses `unsafe`.

The helpers (`scratch`, `run`, `run_with`, `request`, `done_script`) are small functions over Task
8's test harness — write them once.

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-separation`; several fail (wrong variants, hangs).

- [ ] **Step 3: Implement**

- `Line::Error` maps through `map_error`:

```rust
fn map_error(code: &str, message: String, limit: Option<u64>, actual: Option<u64>) -> SeparationError {
    match code {
        "source-too-long" => match (limit, actual) {
            (Some(limit_s), Some(actual_s)) => SeparationError::SourceTooLong { limit_s, actual_s },
            _ => SeparationError::Protocol {
                message: format!("a cap error without its numbers: {message}") },
        },
        "no-gpu" => SeparationError::NoGpu { message },
        "bad-input" | "decode" => SeparationError::BadSource { message },
        "internal" => SeparationError::HelperFailed { message },
        _ => SeparationError::Protocol { message: format!("unknown helper error code {code}: {message}") },
    }
}
```

The number of the cap is the helper's own `MAX_SEPARATION_SECONDS` as a `u64`; `source-too-long`
without both numbers is a protocol error, not a guessed 600 (a wrongly reported limit is worse than
a refusal).

- `HelperCrashed` gets the real signal (`use std::os::unix::process::ExitStatusExt;` inside the
  function, `#[cfg(unix)]`):

```rust
#[cfg(unix)]
let signal = status.signal();
#[cfg(not(unix))]
let signal = None;
```

- The stderr drain (Task 8's `spawn_stderr_drain`) caps at `limits.stderr`: it appends while under
  the cap and then drops the rest, so a flood can neither grow memory nor block the pipe. The tail is
  what `HelperCrashed`'s message carries; `tracing::debug!` writes it to the log as well (never to
  stdout, which is reserved for the protocol in the helper itself).
- `kill_group`, the deadlines, `Unknown` tolerance and the fraction clamp are Task 8's; this task
  adds only the code table and the caps. The `_slot` guard in Task 8 lives until `wait`, so `Busy`
  covers the whole child lifetime.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-separation`; expect PASS, and the
  cancel test must not leave a `sleep 60` behind (`pgrep -af 'sleep 60'` prints nothing).

- [ ] **Step 5: Commit**

```bash
git add crates/adapters/separation/src/helper.rs
git commit -m "feat(separation): the helper's failures are typed, visible and cancellable"
```
