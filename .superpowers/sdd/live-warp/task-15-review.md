# Task 15 review (sub-project 6b, live warp): Stretcher port and Signalsmith adapter

Reviewed: 469d861..437e114 (branch feat/live-warp-task-15, worktree lw-15). Brief: task-15-signalsmith.md
(corrected in 437e114) + shared-constraints.md; controller rulings 1–5.

- **Spec compliance: ✅.** The port, adapter, factory (Bungee errs), pin `=0.1.0`, default Signalsmith,
  g++/cmake in CI and mise, and the malloc-counter proof all match the rulings. The task-text corrections
  are justified: total delay = `input + output` (= window) is what the library does (`inputLatency =
  outputLatency = window/2`), `seek` keeps only block+interval, and `assert_no_alloc` does nothing in release.
- **Quality: not approved.** Two ways to reach memory corruption or a hang from the "safe" stretch-ffi API,
  both reproduced (C1, C2).

Verified: `cargo test --release -p infamous-adapter-stretch -p infamous-adapter-stretch-ffi` passes
(9 + 6 + 1). The malloc interposition really works: `nm -D` shows `malloc/calloc/aligned_alloc/
posix_memalign` exported from the test binary, and libstdc++ is linked dynamically. Repro programs are in
the reviewer's scratchpad. Nothing in lw-15 was changed.

## Findings

### C1 — Critical: `flush` → `seek` → `process` overflows a heap buffer from safe code
`crates/adapters/stretch-ffi/src/raw.rs:291-306` (`flush`), with `seek` at :272 and `process` at :243.
`flush` runs `stft += plainOutput` (up to the window size), which pushes the STFT's `validUntilIndex` up to
about `-window`. On the next `process`, the first `ensureValid` callback gets a negative `blockIndex`, so
`inputOffset = round(blockIndex·in/out) − window` can be as low as about −2·window. When `didSeek` is
set (any `seek` in between), signalsmith-stretch.h:165 runs `for (i = 0; i < -inputOffset; ++i)
timeBuffer[i] = …`, but `timeBuffer` holds only `fftSize` floats (6144 at 48 kHz). That writes past the
end of the heap block.
Concrete input (safe Rust only):
```rust
let mut s = PlanarStretcher::new(1, 48_000.0, Window::Standard, 2048, 512)?;
/* fill input_mut(0) with a sine */
s.process(512, 512)?; s.process(512, 512)?;
s.flush(512)?; s.seek(2048, 1.0)?; s.process(2048, 512)?;
```
→ in a release build, exit 139 (SIGSEGV, heap corruption found at drop). In debug or with
`-D_GLIBCXX_ASSERTIONS`, libstdc++ aborts on `__n < this->size()`. An instrumented copy shows
`inputOffset = −8192` while `fft = 6144`. Without the `flush` it exits 0. The crate's safety argument
(lib.rs:14-34) only covers the pointer lengths. It misses the library's own internal invariants, and this
breaks one of them.
Fix: nothing calls `flush` (the port has no flush), so remove it. If export needs it, make `flush` call
`self.inner.reset()` after the C++ flush, so `validUntilIndex = -1`, and document that "a flush ends the
stream". Add a regression test (in debug, libstdc++ assertions make it abort) and note this in the safety
docs. Consider reporting it upstream.

### C2 — Critical: a small sample rate crashes or hangs, reachable through the port
`raw.rs:141` accepts any finite `sample_rate > 0`. `presetDefault` sets block = `(int)(sr·0.12)` and
interval = `(int)(sr·0.03)`.
- `PlanarStretcher::new(1, 1.0, …)` and then `process(512, 512)` → SIGSEGV (block = interval = 0).
- `new(1, 20.0, …)` hangs before it returns (interval 0; the STFT advances `validUntilIndex += 0`).
- Both can be reached from safe code through `StretchFactory::create(…, SampleRate(1) / SampleRate(20), …)`
  (`SampleRate(pub u32)` is not validated).
- Very large rates also overflow the C++ float→int conversion (UB) when `sample_rate` is an f32 near
  f32::MAX. Through the adapter, a `u32` rate gives multi-GB buffers but no UB.

Fix: refuse rates outside a supported range in `new` (e.g. 8 000–768 000 Hz → `FfiError::Rate`). After
`configure`, assert `block_samples() > 0 && interval_samples() > 0` as a belt-and-braces check. Extend
`a_setup_the_library_cannot_take_is_an_error` (tests/signalsmith.rs:217) and `bad_construction_is_refused`
(planar.rs:20) with `SampleRate(1)` and `20.0`.

### I1 — Important: the pitch range is unbounded
`raw.rs:208-213`, `signalsmith.rs:114-117,159`. The adapter accepts any finite pitch > 0 in f64 and passes
`pitch as f32`.
- A huge f64 (> 3.4e38) becomes `inf` in f32. `set_transpose_factor` then drops it silently, keeps the
  *old* pitch, and `process` still returns `Ok`. A tiny f64 becomes `0.0` and is dropped the same way.
  The port says a bad pitch is a `StretchFault`, so this is a contract break.
- Large finite factors (e.g. 1e8 or 1e30, tested: no crash on x86) make `updateOutputMap` convert huge
  floats to `int` (`std::ceil(prev.output)`, `std::max<int>(0, peaks.back().output)`). That is UB in C++,
  and only harmless on x86 by accident.

Fix: clamp or refuse outside a musical range (e.g. 1/16 to 16) in the ffi layer. Have the adapter's
`valid_pitch` use the same bound so that out-of-range values return `StretchFault`. Test it.

### I2 — Important: the unsafe scan and the docs disagree about where `unsafe` may appear
`xtask/src/unsafe_scan.rs:19` allows the whole directory `crates/adapters/stretch-ffi/`, including lib.rs,
build.rs and tests. But the crate docs (`stretch-ffi/src/lib.rs:30-31`) say "The only module that may
contain `unsafe` is `raw`; `cargo xtask arch-check` fails if any other module … contains the keyword".
That is not true. `stretch-ffi/Cargo.toml:14-15` also says "the single `unsafe` block lives in
`src/raw.rs`", but there are three blocks plus an `unsafe impl`.
Fix: narrow ALLOWED to `crates/adapters/stretch-ffi/src/raw.rs` and
`crates/adapters/stretch-ffi/tests/no_c_allocations.rs`. Add an `!is_allowed("crates/adapters/stretch-ffi/src/lib.rs")`
case to `only_the_listed_places_may_use_it`, and fix the Cargo.toml comment.

### M1 — Minor: the scan can be bypassed in the two relaxed crates
`unsafe_scan.rs:109-124` reads only `*.rs` files. In engine or stretch-ffi (`deny`, not `forbid`), this
gets past it: a scanned `.rs` file carries `#[allow(unsafe_code)]` (the token is `unsafe_code`, not
`unsafe`, so the scan passes), and `include!("x.in")` or `#[path = "x.txt"] mod x;` pulls in a file that
has the `unsafe` code. A cheap fix that closes this: also flag any `unsafe_code` lint attribute
(`allow`/`expect`/`warn`) outside ALLOWED, with a test. Other bypass routes I checked are fine:
- raw strings, nested comments, char literals: handled, with tests;
- `unsafe impl` / `#[unsafe(..)]` / `unsafe extern`: tested;
- `cfg_attr` / macros: the compiler `forbid` covers every other crate.

### M2 — Minor: `prefill` does not check for whole frames
`signalsmith.rs:137-138`. If `input.len()` is not a multiple of `channels`, `tail` starts mid-frame. For
example, stereo with `len = 5` gives `tail = input[1..]`, which swaps L and R. Use
`input.len() - input.len() % ch` as the end, or refuse.

### M3 — Minor: the stereo tests cannot catch a channel mix-up
`tests/signalsmith.rs:76-84`. Both channels carry the same sine and only channel 0 is measured. A bug that
writes channel 0 to both outputs, or swaps them, would pass. Use a different frequency per channel and
check both.

### M4 — Minor: gaps in the malloc-counter test
`tests/no_c_allocations.rs:98-135`.
- The test is valid. The `made > 10` sanity check really needs C++ allocations, because the Rust side of
  `new` makes only 2. But it only uses `Window::Standard` and 2 channels, and never takes the
  silence branch of `process` (input energy < 1e-15 for 2 windows). Add a stretch of silent blocks and a
  `Wide` instance.
- On macOS/musl the file is compiled out, so it passes without testing anything (this is documented).

### M5 — Minor: the frame-count cast
`raw.rs:232-239`. The comment says "Both are <= MAX_FRAMES" but `seek`'s limit is `input_stride`, not
`MAX_FRAMES`. The `as i32` cast is still safe today, because the history comes from an i32. Prefer
`i32::try_from(..).map_err(|_| FfiError::Size)` and drop the reasoning. The `(usize, usize)` tuple
parameter, and `flush` passing `(0, 0)`, read awkwardly; two plain arguments or two small helpers would be
clearer.

### M6 — Minor: the C++ standard in the comments
The ci.yml, Cargo.toml and mise.toml comments say C++17. `ssstretch`'s build.rs compiles with
`-std=c++14` (a C++17 compiler is of course enough). Cosmetic.

## Checked and fine
- Pointer validity, lengths vs. channel count, aliasing, lifetimes: the pointers come from the struct's own
  Vecs, which are never resized. `ins[..ch]` / `outs[..ch]` have exactly `ch` entries, and ssstretch asserts
  `len >= channels`, which `ch` always meets. Input and output are separate fields. `&mut self` rules out
  re-entry. The C++ code keeps no pointer after the call.
- In steady state, C++ `process` reads input indices ≤ `round((out-1)·in/out) − 1 < in`. History reads go
  to its own circular buffer (masked). Zero-length in or out is fine.
- `Send`: no statics, TLS or globals in Signalsmith/dsp (the RNG and FFT live in the instance).
  `UniquePtr<opaque>` keeps it `!Sync`.
- Panics or C++ exceptions across the FFI boundary: nothing can throw on the process path (no allocation),
  and cxx terminates on a throw.
- Drop order: no back-pointers.
- The adapter's process path: no allocation, lock or log. An oversized, odd or bad-pitch block → zeroed
  output + `StretchFault` (tested).
- The lint override is limited to stretch-ffi and pinned in `lints.rs`. Only `unsafe_code` differs from the
  workspace table.
- Ffi layer edges: tested both ways.
- The latency test is not vacuous: an all-zero output would put the peak at the last index.
- The frequency tolerances are about 1% over more than 2.5 s of zero crossings: reasonable.
- `assert_no_alloc` is active in CI, which runs debug tests.
- CI/mise: g++ is added to apt, and cmake is pinned in mise and installed via mise-action. Adding it early
  for Task 16 is acceptable.
- The naming and comment density match the surrounding crates.
