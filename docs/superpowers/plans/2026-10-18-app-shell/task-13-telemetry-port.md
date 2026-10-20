# Task 13 — `EngineTelemetry` and engine notices

> Task 13 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 6 · **Can run in parallel with:** none (critical path) · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs)

The UI needs the playhead, peaks per stem and on the master, and the engine health 30 times a second
(spec S13). That is not a command (it changes nothing and runs at frame rate), so it is a small
read-only port with a `Send + Sync` handle: the pump reads it, the engine writes atomics. This task
defines the port and its fake; Task 15 implements it on the engine.

**Part B — engine notices.** `NativeEngine::poll()` (device lost, recovery, xruns, plugin restarts …)
must be called regularly on the main thread or nothing is logged and a lost device is never recovered.
The engine lives inside the session handler, so the pump cannot reach it: the `AudioEngine` port gets a
provided method `poll_notices` and the session a `PollEngine` command. Task 15 implements it on the real
engine.

**Files:**
- Create: `crates/application/src/telemetry_ports.rs`
- Modify: `crates/application/src/{lib.rs,fakes.rs,engine_ports.rs,command.rs,event.rs}`,
  `crates/application/src/session/mod.rs`

**Interfaces:**
- Consumes: `EngineHealth` (existing), `StemId`.
- Produces (`infamous_application`):
  - `Peak { pub left: f32, pub right: f32 }` (linear amplitude 0…∞, `Copy`, `Default` = silence,
    `Peak::max(self, Peak) -> Peak`, `Peak::to_db(self) -> Db` for the louder channel, `Db::FLOOR` at silence).
  - `TelemetrySnapshot { pub health: EngineHealth, pub master: Peak, pub stems: Vec<(StemId, Peak)> }` (`Debug, Clone, PartialEq`).
  - `trait EngineTelemetry: Send + Sync { fn snapshot(&self) -> TelemetrySnapshot; }`.
  - `fakes::FakeTelemetry` (`new()`, `set(TelemetrySnapshot)`; clones share state; implements `EngineTelemetry`).
  - `EngineNotice` (`Debug, Clone, PartialEq, Eq`): `DeviceLost`, `DeviceRecovered { sample_rate: u32, resampling: bool }`,
    `RecoveryFailed(String)`, `UnderrunsIncreased(u64)`, `SourceReadErrors(u64)`, `XrunsIncreased(u64)`,
    `PluginStateChanged { slot: SlotId }`, `PluginRestarted { slot: SlotId }`,
    `PluginRestartFailed { slot: SlotId, reason: String }`,
    `PluginProcessFailures { slot: SlotId, count: u64 }` — one per `EngineEvent` variant, same meaning.
  - `AudioEngine::poll_notices(&mut self) -> Vec<EngineNotice>` with the default body `Vec::new()`
    (so every existing implementer keeps compiling).
  - `Command::PollEngine` (target `Session`, kind `"PollEngine"`); `Event::EngineNotices(Vec<EngineNotice>)`
    (only emitted when the list is not empty).
  - `FakeEngine::push_notice(&self, EngineNotice)`.

- [ ] **Step 1: Write the failing tests**

In `telemetry_ports.rs` (only this module first; `mod telemetry_ports;` + `pub use telemetry_ports::{EngineTelemetry, Peak, TelemetrySnapshot};` in `lib.rs`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_units::Db;

    #[test]
    fn silence_is_the_default_and_sits_at_the_floor() {
        assert_eq!(Peak::default().to_db(), Db::FLOOR);
    }

    #[test]
    fn the_db_value_follows_the_louder_channel() {
        let peak = Peak { left: 0.5, right: 1.0 };
        assert!((peak.to_db().0 - 0.0).abs() < 1e-4);
        let half = Peak { left: 0.5, right: 0.1 };
        assert!((half.to_db().0 - (-6.0206)).abs() < 1e-3);
    }

    #[test]
    fn max_takes_each_channel_separately() {
        let m = Peak { left: 0.2, right: 0.9 }.max(Peak { left: 0.4, right: 0.1 });
        assert_eq!(m, Peak { left: 0.4, right: 0.9 });
    }

    #[test]
    fn non_finite_values_read_as_silence() {
        assert_eq!(Peak { left: f32::NAN, right: f32::INFINITY }.to_db(), Db::FLOOR);
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-application telemetry` (FAIL: `Peak` missing).

- [ ] **Step 3: Implement**

```rust
//! Read-only engine telemetry for the user interface (spec S13).

use infamous_domain::StemId;
use infamous_units::Db;

use crate::engine_ports::EngineHealth;

/// Peak amplitude of a stereo signal since the last read, linear.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Peak {
    /// Left channel.
    pub left: f32,
    /// Right channel.
    pub right: f32,
}

impl Peak {
    /// The larger of each channel.
    pub fn max(self, other: Peak) -> Peak {
        Peak { left: self.left.max(other.left), right: self.right.max(other.right) }
    }

    /// The louder channel in decibels; silence and non-finite values give [`Db::FLOOR`].
    pub fn to_db(self) -> Db {
        let loudest = [self.left, self.right]
            .into_iter()
            .filter(|v| v.is_finite())
            .fold(0.0_f32, f32::max);
        if loudest <= 0.0 { Db::FLOOR } else { Db::from_linear(loudest) }
    }
}

/// Everything the UI reads each tick.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetrySnapshot {
    /// Health, including the heard playhead position.
    pub health: EngineHealth,
    /// Master peak since the previous snapshot.
    pub master: Peak,
    /// Peak per stem since the previous snapshot.
    pub stems: Vec<(StemId, Peak)>,
}

/// Wait-free access to the engine's published values.
pub trait EngineTelemetry: Send + Sync {
    /// Reads (and resets the peaks of) the current values. Never blocks.
    fn snapshot(&self) -> TelemetrySnapshot;
}
```

Check `Db::from_linear` clamps at `FLOOR` (it exists in `crates/units`); if `to_db` of 1.0 is not
exactly 0, the tests use a tolerance already.

Fake in `fakes.rs`:

```rust
/// `EngineTelemetry` that returns what a test set; clones share state.
#[derive(Debug, Clone)]
pub struct FakeTelemetry {
    snapshot: Arc<Mutex<TelemetrySnapshot>>,
}

impl FakeTelemetry {
    /// Idle telemetry: no load, silence.
    pub fn new() -> Self {
        let health = FakeEngine::new().health();
        Self { snapshot: Arc::new(Mutex::new(TelemetrySnapshot { health, master: Peak::default(), stems: Vec::new() })) }
    }
    /// What the next `snapshot` returns.
    pub fn set(&self, snapshot: TelemetrySnapshot) { *locked(&self.snapshot) = snapshot; }
}

impl Default for FakeTelemetry { fn default() -> Self { Self::new() } }

impl EngineTelemetry for FakeTelemetry {
    fn snapshot(&self) -> TelemetrySnapshot { locked(&self.snapshot).clone() }
}
```

- [ ] **Step 4: Run to verify it passes** — `cargo test -p infamous-application --features fakes`.

- [ ] **Step 5: Engine notices — failing test, then implementation**

Add to the session tests in `session/mod.rs`:

```rust
    #[test]
    fn polling_the_engine_reports_its_notices_once() {
        let (mut h, engine) = handler();
        assert_eq!(run(&mut h, Command::PollEngine).unwrap(), vec![]);
        engine.push_notice(EngineNotice::XrunsIncreased(3));
        engine.push_notice(EngineNotice::DeviceLost);
        let events = run(&mut h, Command::PollEngine).unwrap();
        assert_eq!(events, vec![Event::EngineNotices(vec![EngineNotice::XrunsIncreased(3), EngineNotice::DeviceLost])]);
        assert_eq!(run(&mut h, Command::PollEngine).unwrap(), vec![]);
    }
```

Run it (FAIL: compile). Then: define `EngineNotice` in `telemetry_ports.rs` (re-export from `lib.rs`),
the provided method on `AudioEngine` in `engine_ports.rs`:

```rust
    /// Things that happened inside the engine since the last call (device events, counters). The
    /// composition root's pump calls this through `Command::PollEngine`.
    fn poll_notices(&mut self) -> Vec<EngineNotice> {
        Vec::new()
    }
```

`FakeEngine` gets `notices: Rc<RefCell<Vec<EngineNotice>>>`, `push_notice`, and overrides `poll_notices`
with `std::mem::take`. `SessionHandler::dispatch` gets

```rust
            Command::PollEngine => {
                let notices = self.engine.poll_notices();
                Ok(if notices.is_empty() { Vec::new() } else { vec![Event::EngineNotices(notices)] })
            }
```

Run: `cargo test -p infamous-application --features fakes` — Expected: all pass.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "feat(application): engine telemetry port and engine notices"
```
