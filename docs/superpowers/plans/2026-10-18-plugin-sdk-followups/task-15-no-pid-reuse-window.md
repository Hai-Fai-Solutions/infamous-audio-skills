# Task 15 — M4: never signal a process group through a reaped leader's pid

> Task 15 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 (V4: the `rustix` names) · **Can run in parallel with:** everything except tasks editing `process_scanner.rs` · **Shared files (append conflicts possible):** `crates/adapters/plugins/src/process_scanner.rs` only
> **Gates sub-project 4:** no (it matters more once Task 14 runs several helpers at once)

**The gap (review M4).** `ProcessScanner::scan` puts the helper in its own process group (`process_group(0)`),
so its group id equals its pid, and kills that group to take down anything the bundle forked. But the loop
that waits for the helper uses `child.try_wait()`, which **reaps** it. From that moment the pid is free for the
kernel to hand to a new process; the later `kill_group(pgid)` (which is how descendants that outlive the
helper are killed) may then signal a process group that now belongs to somebody else — for example another
scan helper started by the parallel scans of Task 14, which also calls `process_group(0)`, so its pgid is
its pid. A kernel does not reuse a pid while any process still uses it as a group id, so the window exists
only when the group became empty — but then the kill is aimed at a stranger.

**The fix.** Do not reap until the group has been killed. Detect the helper's exit with
`waitid(P_PID, WEXITED | WNOHANG | WNOWAIT)` — it reports an exited child *without* consuming it (the child
stays a zombie, its pid stays reserved) — kill the group while the leader is still unreaped, and only then
`child.wait()` for the status. Non-Unix builds keep `try_wait` (there is no group to kill there).

**Files:**
- Modify: `crates/adapters/plugins/src/process_scanner.rs` (`has_exited`, the wait loop and the tail of `scan`, test)

**Interfaces:**
- Consumes: `rustix::process::{Pid, WaitId, WaitIdOptions, waitid}` (`api-inventory.md` V4: `waitid<'a, Id: Into<WaitId<'a>>>(id, WaitIdOptions) -> rustix::io::Result<Option<WaitIdStatus>>`, `WaitId::Pid(Pid)`, `WaitIdOptions::{EXITED, NOHANG, NOWAIT}`).
- Produces: private `fn has_exited(child: &mut Child) -> io::Result<bool>` — true once the child has exited; on Unix it does **not** reap it.

- [ ] **Step 1: Write the failing test**

In the `#[cfg(all(test, unix))] mod tests` of `process_scanner.rs`:

```rust
    /// Review finding M4: exit detection must leave the helper unreaped, so its pid stays
    /// reserved until the group has been killed. `waitid(…NOWAIT)` again after `has_exited`
    /// still finds the zombie; a reaping probe would give ECHILD here.
    #[test]
    fn the_group_is_killed_while_the_leader_is_still_unreaped() {
        use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

        let mut child = Command::new("sh")
            .args(["-c", "exit 3"])
            .spawn()
            .expect("spawn sh");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !has_exited(&mut child).expect("probe the child") {
            assert!(Instant::now() < deadline, "sh never exited");
            thread::sleep(POLL_INTERVAL);
        }

        let pid = Pid::from_raw(i32::try_from(child.id()).expect("pid fits"))
            .expect("a child has a valid pid");
        let still_there = waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        );
        assert!(
            matches!(still_there, Ok(Some(_))),
            "the probe reaped the child; its pid could be reused before the group is killed: {still_there:?}"
        );
        // And the status is still there to collect.
        assert_eq!(child.wait().expect("wait").code(), Some(3));
    }
```

(`Command` is in scope through `use super::*`.)

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-adapter-plugins --lib the_group_is_killed`
Expected: FAIL to compile (`cannot find function has_exited`). Add the function **with a `try_wait`
body** first (`child.try_wait().map(|status| status.is_some())`) and run again: the test now FAILS with
`the probe reaped the child … Err(ECHILD)` — the exact defect. Then replace the body (Step 3).

- [ ] **Step 3: Implement**

Add above `kill_group`:

```rust
/// True once the helper has exited. On Unix this **does not reap it**: `waitid` with `WNOWAIT`
/// reports the exit and leaves the zombie in place, so the helper's pid cannot be handed to
/// another process while the group it leads is still to be killed (review finding M4). The
/// caller reaps with `child.wait()` after `kill_group`.
#[cfg(unix)]
fn has_exited(child: &mut Child) -> std::io::Result<bool> {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

    let pid = i32::try_from(child.id())
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| std::io::Error::other("the helper has no valid process id"))?;
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    waitid(WaitId::Pid(pid), options)
        .map(|status| status.is_some())
        .map_err(std::io::Error::from)
}

/// Without process groups there is no pid-reuse hazard to avoid: `try_wait` is enough.
#[cfg(not(unix))]
fn has_exited(child: &mut Child) -> std::io::Result<bool> {
    child.try_wait().map(|status| status.is_some())
}
```

In `scan`, replace the wait loop and move the reaping behind the group kill:

```rust
        let deadline = Instant::now() + self.timeout;
        loop {
            match has_exited(&mut child) {
                Ok(true) => break,
                Ok(false) if Instant::now() >= deadline => {
                    stop(&mut child, pgid);
                    return Err(timed_out(self.timeout, "the helper did not exit"));
                }
                Ok(false) => thread::sleep(POLL_INTERVAL),
                Err(e) => {
                    stop(&mut child, pgid);
                    return Err(ScanError(format!("cannot wait for the scan: {e}")));
                }
            }
        }
```

and, after the line `kill_group(pgid);` that follows the two `join_until` calls (it now runs while the
helper is still unreaped), add the reaping, then keep the overflow and exit-status checks as they are:

```rust
        kill_group(pgid);
        let status = match child.wait() {
            Ok(status) => status,
            Err(e) => return Err(ScanError(format!("cannot collect the scan result: {e}"))),
        };
```

(The old `let status = loop { … };` binding disappears; `status` is used further down exactly as before.
`stop()` stays: it kills the group, kills the child and waits, which is correct on every error path because
none of them has reaped yet.) Update the module comment of `kill_group` — "once `try_wait` has reaped the
helper" — to say the helper is reaped only after the group kill.

- [ ] **Step 4: Run to verify it passes**

Run: `cargo test -p infamous-adapter-plugins`
Expected: PASS — in particular the existing group-kill tests
(`a_forked_grandchild_holding_the_pipes_does_not_hang_the_scan`,
`a_forked_descendant_is_killed_when_the_helper_exits_cleanly`) and `real_helper`.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/plugins
git commit -m "fix(plugins): kill the scan helper's group before reaping its leader"
```
