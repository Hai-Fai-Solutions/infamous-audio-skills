# Tempo Analysis and Grid — beat tracking, tempo curve, bar grid, snapping (sub-project 6a)

**Date:** 2026-10-21 · **Branch:** `design/tempo-warp` (from `design/rust-rewrite`) · **Status:** approved 2026-10-21; plan written
**Depends on:** sub-project 5 (waveform editor, planned in `plans/2026-10-20-waveform-editor/`, **must be
merged before this plan starts**), and through it sub-projects 1–4
**Plan:** [`plans/2026-10-21-tempo-analysis/`](../plans/2026-10-21-tempo-analysis/README.md)
**Sibling:** sub-project 6b (live warp and speed) gets its own spec after this one

## Goal

Milestone M2 "Edit it", second half, part one: the app finds the band's beats by itself, shows the
real tempo and how it drifts, and lays a bar and beat grid over the editor so regions snap to it.
The audio is never changed — stretching to a constant tempo and slower practice playback are
sub-project 6b.

## Scope

In: an automatic, background, debounced tempo analysis of all included stems summed; a port of
librosa's beat tracking into `mir`; the tempo settings (excluded stems, ×2/÷2 factor, downbeat, beats
per bar) as undoable commands; the beat grid saved in `analysis/tempo.json`; tempo curve, median and
suspect beats; bar/beat grid lines, bar numbers on the ruler, a tempo curve lane, snapping of region
and loop drags; the bar position and BPM in the transport; `project.json` format 3.

Out (named so nobody builds them by accident):

- **Live warp, the speed control, warped export, verify** — sub-project 6b.
- **Tempo-map MIDI export** — a follow-up of sub-project 7 (transcription), which writes MIDI files anyway.
- Editing single beats (drag, add, delete).
- Automatic downbeat or meter detection (a neural model later, next to this tracker).
- Meter changes inside a song: one meter per project.
- Reading old projects' `beats.json` (they are analysed again; sub-project 5 already uses it to
  convert old regions).
- The old `compare` (sample-rate mismatch) check: every import is resampled to the project rate.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| T1 | **Sub-project 6 is split**: 6a tempo analysis and grid (this spec), 6b live warp and speed | Chosen by the user; 6a is useful alone and carries less risk; 6b's stretcher quality can be explored afterwards |
| T2 | **Purpose: a grid that follows the band**; the audio stays untouched | Chosen by the user (with B and C of the brainstorm going to 6b) |
| T3 | **The tracker hears all stems summed; stems can be excluded**; the exclusions are saved | Chosen by the user; the old app summed every track ("the full band tracks more reliably than drums alone") |
| T4 | **The analysis runs automatically** in a background job when stems become ready, and again **2 s** after the stem selection or the factor last changed; the 2-second wait lives in the desktop pump | Chosen by the user; the overview's "no waiting" rule; the session stays free of timers and testable |
| T5 | **Light corrections**: ×2 / ÷2 (a power-of-two factor on the start BPM, −2…2, re-analysed), "the bar starts here" (downbeat), beats per bar 2…7 (default 4); all undoable | Chosen by the user; covers the tracker's typical errors (octave errors, unknown downbeat) |
| T6 | **The editor shows** bar and beat lines, bar numbers on the ruler, a tempo curve lane with suspect marks, the BPM and bar position in the transport, a summary in the status bar | Chosen by the user (option B) |
| T7 | **No MIDI export, no `beats.json` import, no `compare`; `verify` goes to 6b** | Chosen by the user: MIDI comes with sub-project 7's MIDI writer |
| T8 | **The tracker is a port of librosa 0.11.0's algorithm** (onset strength, tempo estimate, DP beat tracker) into `mir`, checked by golden tests against v0.11.0 | Chosen by the user; overview decision (aubio is GPL); keeps continuity with the old app |
| T9 | **The analysis runs at the project rate** from the decoded `cache/`, no resampling; mono by the mean of the channels, the stems summed | What v0.11.0 did (`read_mono` at the native rate, `sum_signals`), so the goldens apply |
| T10 | **The user's settings go into `project.json`; the beat list goes into `analysis/tempo.json`**, written atomically on save; the two are tied by an **analysis key** | Chosen by the user: `project.json` stays small and readable; the beats survive a deleted `cache/` and travel with a copied project; save writes both, so they never disagree after a crash |
| T11 | **The downbeat is stored as a time (frame)**, mapped to the nearest beat | Survives a re-analysis that shifts the beats |
| T12 | **A finished analysis is not an undo step** but marks the project as having unsaved changes | Like a prepared stem: it is not a user edit, but its result must reach the file |
| T13 | **Snapping happens in the headless editor model**: a drag's result is snapped to the nearest beat (to the nearest bar when beats are closer than 12 px) before it becomes a command; **Alt** drags freely | Domain and commands stay in frames (sub-project 5 W2) |
| T14 | **One meter per song** | Chosen by the user "for now" |

## 1. Pieces

| Crate | New or changed |
|---|---|
| `mir` | `beats/{stft,mel,onset,tempo,track}.rs`: `onset_envelope`, `estimate_tempo`, `track_beats`; golden fixtures |
| `domain` | `tempo.rs`: `TempoSettings`, `TempoFactor`, `BeatsPerBar`, `AnalysisKey`, `BeatGrid` and its derived functions; `Project.tempo`, `Project.beat_grid` |
| `application` | `TempoAnalyzer` port; `session/tempo.rs` (commands, the analysis job, stale-result guard); events `TempoAnalysed`, `TempoFailed`, `TempoSettingsChanged` |
| `adapters/audio-files` | `FileTempoAnalyzer`: reads the decoded stems, folds and sums them, runs `mir` |
| `adapters/storage` | format 3 (`tempo` object), `analysis/tempo.json` written on save and read on open |
| `ui-kit::timeline` | `GridLine` thinning, bar-number ticks, `snap(frame, grid)`, tempo curve geometry |
| `ui-kit::gui` | `BeatGridOverlay`, `TempoCurve` views; `Ruler` learns bar labels |
| `apps/desktop` | the pump's 2-second wait; tempo controls in the Editor header; bar position and BPM in the transport; snapping in the editor model |
| workspace | `rustfft` (MIT/Apache) |

## 2. Domain

```rust
pub struct TempoFactor(i8);            // −2..=2: start BPM × 2^factor; 0 = as found
pub struct BeatsPerBar(u8);            // 2..=7, default 4

pub struct TempoSettings {
    pub excluded: BTreeSet<StemId>,    // stems the tracker does not hear
    pub factor: TempoFactor,
    pub downbeat: Option<FrameCount>,  // "the bar starts here", as a time (T11)
    pub beats_per_bar: BeatsPerBar,
}

pub struct AnalysisKey(String);        // "mir-beats-<algorithm version>|f<factor>|<cache keys of the
                                       //  included prepared stems, sorted, joined by '|'>"

pub struct BeatGrid {
    pub key: AnalysisKey,
    beats: Vec<FrameCount>,            // strictly increasing; empty = "no tempo found"
    pub estimate_bpm: f64,             // the tracker's tempo estimate (finite, > 0, or 0 when empty)
}
```

Rules and derived values (pure functions, `rate` = the project sample rate):

- `BeatGrid::new(key, beats, estimate)` refuses beats that are not strictly increasing or an estimate
  that is not finite.
- `median_bpm(rate)`: 60 · rate / median beat interval; `None` with fewer than 2 beats.
- `curve(rate) -> Vec<(FrameCount, f64)>`: BPM of every window of 4 beat intervals, placed at the
  window's first beat.
- `suspects() -> Vec<usize>`: indices of intervals more than 12 % away from the median interval (the
  old `SUSPECT_INTERVAL_TOLERANCE = 0.12`).
- `downbeat_index(&TempoSettings)`: the beat nearest `downbeat`, or 0 when unset or the grid is empty.
- `bar_beat(index, &TempoSettings) -> (i64 bar, u8 beat)`: bar 1, beat 1 at the downbeat; the beats
  before it are a pickup in bar 0 (bar −1 before a full pickup bar).
- `nearest_beat(frame)`, `nearest_bar(frame, &TempoSettings)` → `Option<FrameCount>`.
- `AnalysisKey::for_project(&Project)`: from the included stems that are prepared; a stem that is
  excluded or unavailable does not count. `None` when no stem counts.
- `Project` gets `tempo: TempoSettings` (saved, undoable) and `beat_grid: Option<BeatGrid>` (stored
  in `analysis/tempo.json`, never undone).
- Removing a stem removes it from `excluded` (an undo restores both).

## 3. Commands, events and the analysis flow

| Command | Effect | Undo |
|---|---|---|
| `SetTempoFactor(i8)` | `tempo.factor` | yes |
| `SetDownbeat(Option<FrameCount>)` | `tempo.downbeat` | yes |
| `SetBeatsPerBar(u8)` | `tempo.beats_per_bar` | yes |
| `SetTempoExcluded { stem, excluded }` | adds/removes from `tempo.excluded` | yes |
| `AnalyseTempo` | checks the key and starts a job when needed | no |

Events: `TempoSettingsChanged(TempoSettings)`, `TempoAnalysing { key }`,
`TempoAnalysed { grid: Box<BeatGrid>, used, included }` (stems heard / stems included), `TempoFailed { reason }`.

```
stem ready / added / removed / unavailable, SetTempoExcluded, SetTempoFactor (and their undo/redo)
   └─ desktop pump: 2 s without another such event → Command::AnalyseTempo
session (AnalyseTempo):
   key = AnalysisKey::for_project(project)
   ├─ None (no stem counts)                       → TempoFailed "No stems for the tempo"; grid cleared
   ├─ key == beat_grid.key, or a job for key runs → nothing
   ├─ an included stem is still being prepared    → nothing (its StemReady triggers the pump again)
   └─ otherwise: cancel the running tempo job; start a new one; TempoAnalysing { key }
job (worker thread): TempoAnalyzer::analyse(cache_dir, &[CacheKey], factor, cancel, progress)
   = read every stem's decoded cache entry, mean over channels, sum (T9)
     → mir::onset_envelope → mir::estimate_tempo → start = hint × 2^factor
     → mir::track_beats → beat frames at the project rate (hop 256)
result: key == AnalysisKey::for_project(project) now → project.beat_grid = Some(grid), unsaved (T12)
        → TempoAnalysed; otherwise dropped (a newer run follows)
failure: TempoFailed { reason }; the old grid stays
```

Downbeat and meter changes need no analysis: they only renumber the beats.

## 4. The beat tracker (`mir`)

Facts of v0.11.0 (`src/infamous_audio/adapters/analysis/librosa_analysis.py`,
`application/tempo.py`), librosa **0.11.0**:

- `onset_strength(y, sr, hop_length=256, aggregate=np.median)` with the defaults `n_fft=2048`,
  `n_mels=128`, `power_to_db(ref=max, top_db=80)`, `lag=1`, half-wave rectified, `center=True` with
  zero padding (`pad_mode="constant"`, librosa's default since 0.10).
- `feature.tempo(onset_envelope, sr, hop_length=256)`: autocorrelation tempogram over `ac_size=8 s`
  (1 500 frames at 48 kHz), log-normal prior (`start_bpm=120`, `std_bpm=1.0`), `max_tempo=320`; the estimate.
- `beat_track` re-estimates the tempo with the hint as the prior's centre, then runs the DP.
- `beat.beat_track(onset_envelope, sr, hop_length=256, start_bpm=hint or estimate, tightness=300,
  trim=True)`: Ellis 2007 dynamic programming.

| Module | Does | Checked by |
|---|---|---|
| `beats/stft.rs` | Hann window, centred with zero padding, `rustfft` power spectrum, read through a `SampleSource` | librosa on a sine |
| `beats/mel.rs` | Slaney mel filter bank (librosa's `htk=False`, `norm='slaney'`), power → dB | librosa's filter matrix as a fixture |
| `beats/onset.rs` | onset envelope (median aggregate) | golden envelope |
| `beats/tempo.rs` | tempogram, prior, estimate | golden BPM within 0.5 % |
| `beats/track.rs` | local score, DP, back-links, trimming | golden beats, F-measure ≥ 0.98 at ±70 ms |

- **Golden fixtures** (`crates/mir/tests/fixtures/`): a script run once against tag v0.11.0
  captures envelope, estimate and beats for four clips of 20–30 s (mono, 16-bit, ≈1 MB each): a click
  track, a drum loop, a tempo ramp and **a rehearsal excerpt supplied by the user**. Script and
  outputs are committed.
- Pure and deterministic; buffers allocated once per run; cancellation checked between stages and
  every 1 000 STFT frames; progress per stage.
- The input is read through a `SampleSource` trait and the envelope is built in two passes, so a
  3-hour rehearsal never sits in memory as one mix (the adapter mixes block by block).
- Cost: a 5-minute stereo stem at 48 kHz is ≈56 000 STFT frames (< 1 s); a 3-hour rehearsal ≈30 s,
  in the background with progress.

## 5. The editor

```
┌ [Editor] [Rack] ── zoom − + Fit · Follow ☑ · lanes S M L · Tempo: ÷2 ×2 · 4/4 ▾ · stems… ┐
│ ruler     1        2        3        4        5        (bar numbers when there is a grid)    │
│ tempo  ▁▂▂▃▃▃▄▄▃▃▃▃▄▄▄▅▅▄▄  126 ┆ ●suspect                                  (curve lane)    │
│ regions      [Verse 1    ][Chorus      ]                                                    │
│ drums  ┃▁▃▇┆▅▃┆▁▃┆▇▅┃▃▁▃┆▇▅┆▃▁┃     (bar lines ┃, beat lines ┆, over all lanes)             │
│ bass   ┃▂▃▄┆▃▂┆▃▄┆▃▂┃▃▄▃┆▂▃┆▄▃┃                                                            │
└──────────────────────────────────────────────────────────────────────────────────────────────┘
transport:  ▶  1:23.456  bar 34.2  ♩ 124.6        status: Tempo 118–127 BPM, median 124 · 3 suspect beats
```

- **Ruler:** bar numbers when there is a grid (bar 1 at the downbeat, the pickup is 0), time labels
  otherwise; label steps every 1, 2, 4, 8, … bars so labels never overlap.
- **Grid overlay** over the region bar and the lanes: bar lines `--ui-grid-bar`, beat lines
  `--ui-grid-beat`; beat lines hidden when closer than 6 px, bar lines thinned to every 2ⁿ bars when
  closer than 6 px.
- **Tempo curve lane** (28 px, hidden without a grid): the curve as a line scaled to the song's own
  range, the median written on it, suspect intervals as `--ui-warn` dots; hovering shows
  "bar 34: 126.2 BPM".
- **Snapping (T13):** region create/move/resize and the ruler's loop drag snap to the nearest beat,
  to the nearest bar when beats are closer than 12 px; Alt drags freely; no grid, no snapping.
- **Corrections:** ÷2 / ×2 (`SetTempoFactor`, the header shows "×2" when the factor is not 0);
  `4/4 ▾` (2/4 … 7/4, `SetBeatsPerBar`); "bar starts here" by right-clicking a beat line on the
  ruler, or a header button that uses the beat nearest the playhead (`SetDownbeat`); "stems…" — a
  list of toggles (`SetTempoExcluded`).
- **Transport:** `bar.beat` next to the time, and the curve's BPM at the playhead.
- **Status:** "Analysing tempo… 42 %", then the summary; "Tempo from 3 of 4 stems" when one is
  unavailable; "No tempo found" or the error on failure.

## 6. Storage

**`project.json` format 3:**

```json
"tempo": { "excluded": [3], "factor": 0, "downbeat": 96000, "beats_per_bar": 4,
           "analysis": "mir-beats-1|f0|key-a|key-b" }
```

Formats 1 and 2 read with the defaults (nothing excluded, factor 0, no downbeat, 4/4, no analysis);
writing is always format 3; an older build refuses format 3 with its "newer format" error.

**`analysis/tempo.json`**, written atomically on save next to `project.json` (like `plugin-state/`):

```json
{ "format": 1, "key": "mir-beats-1|f0|key-a|key-b", "sample_rate": 48000,
  "estimate_bpm": 124.3, "beats": [11520, 34752] }
```

- Read on open; used only when `key` equals `tempo.analysis` and `sample_rate` equals the project's.
- At most 8 MiB; beats strictly increasing; numbers finite; anything else → ignored, re-analysed.
- The `analysis/` folder goes through the same containment check as `audio/` (`resolve_inside`); a
  symlink that leaves the project is refused.
- A save with no grid removes a stale `analysis/tempo.json`.

## 7. Failure behaviour

| Situation | Behaviour |
|---|---|
| `analysis/tempo.json` missing, damaged, too large, other key or rate | ignored; the analysis runs again in the background |
| An included stem is still being prepared | no analysis yet; it starts when the stem is ready |
| An included stem is unavailable | analysed without it; status "Tempo from 3 of 4 stems" |
| Silence or fewer than 2 beats | "No tempo found"; empty grid; no snapping |
| Every stem excluded | no analysis; "No stems for the tempo"; grid cleared |
| The analysis fails (read error, cancelled) | `TempoFailed`; the old grid stays |
| Edits while the analysis runs | a result whose key is no longer current is dropped; the next run starts 2 s after the last change |
| The downbeat lies outside the grid | the nearest beat is used |
| A 3-hour project | the analysis takes ≈30 s with progress; playback and editing continue |

## 8. Testing

Test-first everywhere.

| Area | Tests |
|---|---|
| mir | STFT, mel, envelope, tempo, tracker against the v0.11.0 goldens (tolerances above); synthetic clicks at 60/120/180 BPM; silence; a 1-frame input; a tempo ramp; deterministic across runs |
| domain | settings ranges, the key (order of stems, exclusions, unprepared stems), curve, suspects, `bar_beat` with a pickup, nearest beat/bar, downbeat outside the grid, stem removal from `excluded` |
| application | every command and its undo; `AnalyseTempo` skips an unchanged key, waits for preparing stems, cancels a running job; a stale result is dropped; a result marks unsaved but is no undo step |
| storage | v2 → v3 read, v3 round trip, `analysis/tempo.json` written on save and read on open, mismatched/damaged/oversized files ignored, symlinked `analysis/` refused, stale file removed |
| audio-files | `FileTempoAnalyzer` folds and sums real cache files like v0.11.0 (mean over channels, then sum) |
| ui-kit | grid thinning, bar-number tick steps, `snap` (beat, bar, Alt, no grid), curve geometry |
| desktop | the pump's 2-second wait; headless walk: import → grid → ×2 → downbeat → snapped region → save → reopen with the grid at once |

## 9. Follow-ups

| # | Follow-up | Why not now |
|---|---|---|
| H1 | Tempo-map MIDI export | sub-project 7 writes MIDI files anyway (T7) |
| H2 | Editing single beats | more UI; a manual edit must survive re-analysis |
| H3 | Automatic downbeat and meter (neural model) | an ONNX runtime and a model licence |
| H4 | Meter changes inside a song | one meter per song for now (T14) |
| H5 | `verify` against a grid | checks warped results: 6b |
| H6 | Reading old `beats.json` | re-analysed instead |
| H7 | Live warp, speed control, warped export | sub-project 6b |
