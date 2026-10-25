# Task 11 review: sub-project 6a (tempo analysis), `audio-files` `FileTempoAnalyzer`

Reviewed: `a15198f..d24b01e` (worktree `ta-11`, branch `feat/tempo-analysis-task-11`).
Checked against: the task-11 brief, shared-constraints, spec §3, §4, §7 and T9, Task 9's `finish_tempo` / `BeatGrid::new`, and v0.11.0's `read_mono` / `sum_signals` (`git show v0.11.0:src/infamous_audio/...`).
Runs: `cargo test --release -p infamous-adapter-audio-files` passes (65 + 23 + 1). I also ran the 3-hour test, a per-stage profile and 16 mutants, all on a scratch copy outside the worktree. The worktree was not modified.

## Verdict

- **Spec compliance: ✅.**
  - The mix takes the mean over channels per stem, then sums the stems. The arithmetic is bit-identical to v0.11.0 for mono and stereo:
    - v0.11.0 does `data.mean(axis=1)` in float32 and then adds the stems in order.
    - Here the code does `sum/channels` in f32 and then `+=` per stem in the same order.
  - A rate mismatch is an error, and the error texts match the brief.
  - Beat samples are used as project frames. This is correct: stems all start at frame 0, and regions are only markers.
  - The factor reaches mir as `factor.value()`. mir does `estimate × 2^factor` (spec §3).
  - A read error wins over "cancelled".
  - Progress is monotonic and ends at 1.0.
  - Empty or too-short input returns `Ok` with no beats. This is correct:
    - `BeatGrid::new` accepts empty beats, and `BeatGrid::is_empty()` is `< 2 beats`.
    - Spec §7 says "Silence or fewer than 2 beats → 'No tempo found'; empty grid; no snapping". That is a valid grid shown as "No tempo found", not a `TempoFailed`.
    - "No stems" never reaches the adapter: the session's `AnalyseTempo` sends `TempoFailed "No stems for the tempo"` first.
- **Quality: not approved yet.**
  - I1 is a real performance bug in the adapter with a ~10-line fix: 3 h goes from 98.7 s to 62 s with identical results.
  - I2 is a test gap that lets I1-type and stale-buffer bugs through.
  - Everything else is minor.

## Findings

### Important

**I1. The block cache thrashes at every block edge: 9× the I/O the comment claims (`tempo.rs:151-155`).**
- The comment says "Blocks are aligned, so the overlapping STFT windows reuse them". That is not true at the edges:
  - Each STFT read is 2 048 samples at hop 256, so 8 consecutive windows straddle every 64 Ki boundary.
  - Each straddling window loads block k+1 for its tail. The next window starts in block k again and reloads it.
  - That is ~16 refills of 1 MiB (2 stems × stereo × 64 Ki × 4 B) per block instead of 1.
- Measured on 1 h × 2 stereo stems (release):

  | | one STFT-pattern read pass | whole `analyse` |
  |---|---|---|
  | as built | 7.03 s | 32.5 s |
  | in-memory `SliceSource` of the same mix | n/a | 19.8 s |
  | fixed (below) | 0.76 s (2 711 fills for 2 636 blocks) | 20.4 s |

  - On 3 h × 2 stereo stems the fixed version takes **61.97 s** instead of 98.7 s. The output is the same: 21 599 beats, 119.68 BPM, peak RSS 63 MB. All 15 unit tests still pass.
- Fix: fill from the start of the request when the request does not fit the current block (unaligned blocks):
  ```rust
  fn read(&mut self, start: usize, out: &mut [f32]) {
      let mut done = 0;
      while done < out.len() {
          let at = start.saturating_add(done);
          if at >= self.len {
              out[done..].fill(0.0);
              return;
          }
          // Forward reads of overlapping windows: refill from where the request starts.
          let end = at.saturating_add(out.len() - done).min(self.len);
          if !self.block_start.is_some_and(|b| at >= b && end <= b + BLOCK) {
              self.fill(at);
          }
          let block_start = self.block_start.unwrap_or(at);
          let offset = at - block_start;
          let n = (BLOCK - offset).min(out.len() - done).min(self.len - at);
          out[done..done + n].copy_from_slice(&self.block[offset..offset + n]);
          done += n;
      }
  }
  ```
  - Keep `fill(start)` as it is. It already handles any start.
  - Update the comment.
- Add a regression test:
  - Build `from_readers` with a counting reader (count `read` calls).
  - Drive one STFT-pattern pass: `for t in 0..1+len/256 { read(t*256 - 1024 clamped, 2048) }`.
  - Assert `reads ≤ len / BLOCK + 2`.

**I2. The block-vs-slice test cannot see stale data past the end, or thrash (`tempo.rs:469-487`).**
- Mutant 13 survives: it removes `out[done..].fill(0.0)` (the past-end zeroing).
  - It survives only because the stale samples left in `out` from the previous read (at 191 000) happen to be silence in the click data.
  - mir reuses its `samples` buffer, so a regression here would feed old audio into the last STFT frames.
- Fix: before each `source.read`, fill `out` with a sentinel, e.g. `out.fill(f32::NAN)` or `out.fill(9.0)`.
- Add the fill-count assertion from I1.

### Minor

**M1. Padding the shorter stems is not what v0.11.0 did (`tempo.rs:29-33` doc, brief, spec T9).**
- v0.11.0's `sum_signals` says "Mix tracks of one take by adding them, **trimmed to the shortest**" (`domain/signal.py:57-64`).
- Zero-padding to the longest stem is the right choice for this app: the timeline is as long as the longest stem, and beats past a short stem's end are wanted. The goldens are single clips, so they are unaffected.
- But the doc comment presents the padding as v0.11.0's behaviour, and so does the brief ("as v0.11.0's read_mono and sum_signals did").
- Fix: reword the doc comment ("…summed as v0.11.0 did, but padded to the longest stem instead of trimmed to the shortest"). Note the deviation under T9 or in the ledger, so a later golden comparison over several stems is not surprised.

**M2. A cache file truncated after open reads as silence (`tempo.rs:117-126`; `cache.rs:295-306`).**
- Acceptable in practice:
  - Entries are written as `.part` and renamed, so a re-prepare replaces the inode and the open descriptor keeps the old data.
  - `validated_header` checks the length at open.
  - Only external damage can shorten an open file.
- But the fix is cheap and local, without changing `FileSourceReader`, which playback and peaks share:
  - Keep `frames: usize` in `Stem`.
  - In `fill`'s `Ok(frames)` branch:
    ```rust
    let expected = stem.frames.saturating_sub(start).min(BLOCK);
    if frames < expected {
        self.failure.get_or_insert_with(|| format!("{}: the cache entry ended early", stem.key));
        self.failed.store(true, Ordering::Relaxed);
    }
    ```
  - Test it by truncating the file between `MixSource::open` and the first read.
- Recommended, not blocking.

**M3. The cancel pre-check is dead code, and the reason given for it is wrong (`tempo.rs:194-196`; the brief's "As built" says "a very short input reports nothing").**
- `Stft::frame_count` is `1 + len/HOP ≥ 1`, and `onset_envelope` always calls `report(Spectrum, 0, frames)` at `t = 0`. So the callback always runs before any work, even for 0 samples.
- Mutant 7, which removes the pre-check, survives as an equivalent mutant.
- It is harmless: it skips nothing heavy, because `MixSource::open` runs before it. Either drop it, or keep it and fix the reason ("not waiting for mir's first report").

**M4. The progress bar stalls at 0.8 for about a third of the run (`tempo.rs:176-184, 200-202`).**
- mir runs the tempogram twice: once for the estimate, then again inside `track_beats`, which re-estimates the tempo with the hint as the prior. Both passes are `Stage::Tempo`.
- The second pass is clamped under `highest`, and `Beats` (≈0.2 s) gets 20 % of the bar.
- With I1 fixed, a 3 h run takes about 9 s spectrum, 9 s envelope, 21 s tempo, 21 s tempo again and 0.2 s beats. The bar sits at 0.8 for ~21 s of ~62 s.
- Suggested change:
  - Count the `Tempo` passes in the closure: a `Tempo` report whose fraction drops below the last `Tempo` fraction starts pass 2.
  - Map Spectrum 0–0.15, Envelope 0.15–0.3, Tempo pass 1 0.3–0.65, Tempo pass 2 0.65–0.98, Beats 0.98–1.
- Mutant 15 (shift the Beats base) also survives. If the weights change, add one assertion, e.g. "the first `Beats` report is ≥ 0.9".

**M5. Mutant 5 survives: the analysis is not shown to stop early on a read error (`tempo.rs:130`, test `tempo.rs:512-527`).**
- If `failed.store(true)` is removed, the run goes to completion and the remembered error is still returned, so the test passes.
- Fix: in `a_read_error_is_reported_instead_of_cancelled`, count the progress reports (or the `Failing` reads) and assert that the run stopped soon after the failure. With `ok_frames = 100_000` that is the Spectrum pass, so the last reported fraction should be < 0.2.

**M6. The short-input test only asserts properties an empty result has anyway (`tempo.rs:387-403`).**
- For `"one"` and `"tiny"`, "finite" and "increasing" are trivially true for empty beats.
- Assert `got.beats.is_empty()` and `got.estimate_bpm == 0.0` for those two. The 2-second `"short"` case can stay as it is.

**M7. The ignored 3-hour test asserts nothing (`tempo.rs:563-588`).**
- The name says "cost a few megabytes".
- Add assertions:
  - `got.beats.len()` is within ±2 of 21 600.
  - `(got.estimate_bpm - 120.0).abs() < 1.0`.
  - `peak_rss_kb() < 200_000`, gated on Linux.

  It then stays meaningful when someone runs it.

**M8. `.max(1)` on the channel count is dead code (`tempo.rs:80`).** `Channels::count()` is 1 or 2. Harmless, so it can stay as a guard against a zero divisor, but a reader may wonder why it is there.

## The 3-hour measurement

Total runtime, release build:
- As built: **98.7 s** (reproduced: 97.5 s).
- With I1 fixed: **62.0 s**.
- Spec §4/§7 says ≈30 s.

Per-stage times on 3 h × 2 stereo stems, as built (cumulative times in brackets):

| Stage | Time |
|---|---|
| Spectrum | 26.5 s |
| Envelope | 27.5 s (54.0) |
| Tempo × 2 | 43.4 s (97.4) |
| Beats DP | 0.2 s |

- Per hour, an in-memory `SliceSource` takes 2.2 s for the spectrum pass, 2.5 s for the envelope pass and 15 s for the two tempograms.
- **Envelope twice?** The STFT is computed twice: pass 1 finds the global maximum (`ref=np.max`), pass 2 builds the envelope. That is Task 3's design for streaming without holding the spectrogram, and it is not waste. Before the fix, the adapter's thrash (I1) made each pass ~4× slower.
- **Tempo twice?** Yes. `analyse` calls `estimate_tempo`, and then `track_beats` calls `estimate_tempo` again with the hint as the prior's centre (librosa's `beat_track` behaviour).
  - The autocorrelation sum (`tempo.rs:62-99` in mir) does not depend on the prior. Only the final pick (`tempo.rs:103-115`) does.
  - So the second ~21 s for 3 h is pure duplication.
  - **The cheap win is in mir, not the adapter:** split `estimate_tempo` into `tempogram(envelope) -> Vec<f64>` and `pick(&sum, frames, prior)`, and pass the sum into the tracker. The results are bit-identical.
  - Expected 3 h total: ~41 s. The rest is the FFTs in the two STFT passes and one tempogram.
  - This is outside Task 11's files. Recommend it as a mir follow-up (Task 4/5 owner) and record it in the ledger.
- **Is 99 s acceptable?** Not against the spec's ≈30 s, and 37 s of it was the adapter (I1). After I1 the adapter adds ~1 s over an in-memory slice, which meets its own goal.
  - 62 s (or ~41 s with the mir fix) still exceeds the spec's estimate. The spec's figure was too optimistic: two STFT passes plus two tempograms.
  - It runs in the background with progress, so it is acceptable if the spec's §4/§7 figure is updated to the measured one.
- **Why 119.68 and not 120?** The tempogram picks a whole number of envelope frames per beat (the lag):
  - BPM = 60·48 000 / (256·lag).
  - 120 BPM would need lag 93.75.
  - The neighbours are lag 94 (119.68 BPM) and lag 93 (120.97 BPM). The prior centred at 120 picks 94.
  - librosa 0.11.0 does exactly the same, so this is expected, not a bug.
  - The beats themselves follow the clicks: 21 599 of 21 600, with the edge beat trimmed by `trim=True`.
- Memory: peak RSS is 63 MB. The adapter holds ~0.8 MB (a 256 KiB block plus a 512 KiB scratch, plus the reader's scratch). The rest is mir's 2.0 M-frame envelope and the test binary.

## Cancellation and progress

- The token is checked in every callback. mir reports every 1 000 STFT frames (a few ms) and every 1 000 envelope frames in the tempogram (~10 ms). Cancel latency during a 3 h run is therefore well under 0.1 s.
- No uninterruptible stretch is long enough to notice: `normalize` and `local_score` take ≈0.1 s.
- Progress is max-clamped, all values are in 0..=1, and the last value is 1.0. Mutants 9 and 12 are killed.

## Mutants (16, scratch copy, `cargo test --release -p infamous-adapter-audio-files --lib tempo::`)

| # | Mutant | Result |
|---|---|---|
| 1 | sum over channels instead of mean | killed |
| 2 | len = shortest stem (trim) | killed |
| 3 | stem read offset +1 | killed |
| 4 | read error swallowed (no failure, no flag) | killed |
| 5 | flag not raised (failure still remembered) | **survived** (M5) |
| 6 | cancel not checked in callback | killed |
| 7 | cancel pre-check removed | **survived**, equivalent (M3) |
| 8 | factor not applied (0) | killed |
| 9 | progress not monotonic | killed |
| 10 | beat frames +256 | killed |
| 11 | "cancelled" checked before the remembered failure | killed |
| 12 | final `progress(1.0)` dropped | killed |
| 13 | past-end not zeroed | **survived** (I2) |
| 14 | block not cleared before fill | killed |
| 15 | stage weights (Beats base 0.6) | **survived** (M4, cosmetic) |
| 16 | rate check removed | killed |

## Other checks (no finding)

- **Request handling in `read`:**
  - A read that starts mid-block, crosses a block edge, ends exactly at the end, starts past the end or is longer than a block is handled correctly. Past the end it returns zeros; the indices are `usize`, so there are no negative offsets.
  - mir does the centre zero-padding itself (`lead`), so the source never sees a negative start.
- **Mixed stems:**
  - Stems of different lengths and channel counts work. The content across the short stem's end is checked sample-exactly (`tempo.rs:338-352`).
  - Mono stems use exactly the input samples.
  - More than 2 channels cannot occur in the cache (`Channels` is Mono or Stereo), but the code is generic over the count.
- **Integration and errors:**
  - The `click_120` test goes through the real `SymphoniaDecoder`, `RubatoFactory` and `FileSourceCache` (the fixture is 48 kHz mono, 24 s). It checks 120 ± 1 BPM and the same beat count as a direct `analyse`, with every beat within one hop of it.
  - Read errors from `cache.open` (missing, corrupt or empty entries) are mapped to `PortError` as `"<key>: <error>"`. The rate mismatch text matches the brief exactly.
- **Style and gates:** the style matches `audio-files`: short doc comments, `PortError` strings and the `FileXxx` naming. The `lib.rs` re-export and the `Cargo.toml` dependency are as the brief asks.
