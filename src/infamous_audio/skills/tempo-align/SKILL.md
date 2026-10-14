---
name: tempo-align
description: Measure and fix tempo drift in multitrack band recordings - detect beats, report the real tempo curve, stretch all tracks to a constant BPM with one shared time map, or build a MIDI tempo map so the DAW grid follows the band. Use this whenever the user mentions tempo, BPM, drift, tracks not lining up with the grid or click, quantizing or aligning a recording, tempo maps or tempo tracks, time-stretching takes, or asks "what tempo is this" about WAVs, a mixdown or a rehearsal/live take - even if they don't say "align".
---

# Tempo alignment for multitrack recordings

Rehearsal and live takes are played without a click, so the tempo wanders and nothing lines up with a DAW grid. This skill measures that drift and removes it one of two ways. Everything is done by the `infamous-audio tempo` commands; originals are never modified.

Which files belong to a take, which instrument each one is, and which two form a stereo pair are facts about the recording, not about this skill. Work them out from the file names and the analysis output, ask the user where it is unclear, and keep the answers in project memory.

## Setup (once per machine)

The work is done by the `infamous-audio` command line tool. Check it with `infamous-audio --help`; if it is missing:

```sh
uv tool install git+https://github.com/Hai-Fai-Solutions/infamous-audio-skills
```

uv puts the command in `~/.local/bin`; if that is not on the PATH, call `~/.local/bin/infamous-audio` directly or have the user run `uv tool update-shell`.

Stretching also needs Rubber Band: `brew install rubberband` on macOS, `apt install rubberband-cli` on Debian/Ubuntu.

Transcoding formats that libsndfile cannot decode (WMA, M4A, AAC, RA, WebM, AMR) needs FFmpeg:
`brew install ffmpeg` (macOS) or `apt install ffmpeg` (Debian/Ubuntu). It is optional — formats
libsndfile already handles work without it.

## Workflow

### 1. Analyze the take

```sh
infamous-audio tempo analyze take/bass.wav take/guitar.wav take/vocals.wav take/drums_L.wav take/drums_R.wav --out beats.json
```

Pass every track of one take; they are summed for beat detection (the full band tracks more reliably than drums alone). Keep `beats.json` in a scratch location unless the user wants it.

Optional flags:
- `--no-report` — suppress the terminal summary (useful in scripts or when only the JSON is needed).
- `--md REPORT.md` — also write a Markdown report alongside the beats file; includes a tracks table, the tempo curve, a suspect-intervals table, and auto-generated warnings for silent tracks, mismatched durations, and high suspect counts. Offer this when the user wants a document to share or keep with the session.

Read the output before doing anything else:

- **Lengths and sample rate.** Tracks from one recorder are identical in length and sample-locked. That means "drift" is the band's tempo against the grid, not tracks drifting against each other - no inter-track alignment is needed, and it is what makes one shared time map valid. If lengths differ, the files are not one take (or come from different devices) and this workflow does not apply as-is.
- **Activity and levels.** A track peaking around -80 dBFS is silent. A take whose drums are silent or whose instruments only play for part of it is not a full performance; say so and skip it rather than warping it.
- **Tempo curve.** Report the median plus how it moves (e.g. "starts at 118, settles at 124-127"), not just one number.
- **Suspect intervals.** A handful near fills or the ending is normal and gets smoothed away. Dozens, or a median near half/double what the music suggests, means the tracker locked onto the wrong level - rerun with `--bpm-hint`.

### 2. Check the playback speed before trusting any tempo number

```sh
infamous-audio tempo compare mixdown.mp3 take/*.wav
```

If the user quotes a tempo from a mixdown or from what they hear in the DAW and it disagrees with the analysis, suspect a sample-rate mismatch: 48 kHz files in a 44.1 kHz project play 8% slow and about 1.5 semitones flat (a 180 BPM take sounds like 165). `compare` correlates the onset patterns at true speed and at the common wrong speeds; a correlation above ~0.5 on one line identifies it. Tell the user plainly and have them fix the project sample rate - otherwise every aligned file will play slow too.

### 3. Choose the fix with the user

| | Tempo map (grid follows band) | Constant-tempo warp |
|---|---|---|
| Audio | untouched | time-stretched |
| Grid | bends, tempo changes every bar | rigid, one BPM |
| Good for | editing/overdubbing on the real take | loops, programmed parts, MIDI extraction, copy/paste between sections |
| Cost | none | stretch artifacts, worst on drums and cymbals |

Recommend the tempo map unless they need a rigid grid. For a warp, default the target to the rounded median tempo: stretch then averages near zero. A target far from what was played (more than ~5% away) costs audible quality - hits lose snap, cymbals go watery - so warn before doing it, and mention that a tape-style speed change (resampling) is the clean alternative if a pitch shift is acceptable.

### 4a. Constant-tempo warp

```sh
infamous-audio tempo warp beats.json take/*.wav \
  --stereo take/drums_L.wav,take/drums_R.wav \
  --outdir take_125bpm --bpm 125
```

- Write to a new folder named for the tempo. The DAW project references the originals, so never overwrite them.
- Declare every stereo pair with `--stereo L,R` (ask which mono files belong together if the names don't say). A pair has to go through the stretcher as one linked file; processed as independent channels the L/R correlation of a drum pair collapsed from 0.96 to 0.74 in testing, which smears the stereo image.
- The warp follows a smoothed beat curve with an anchor every 4 beats, so it removes drift but keeps the feel inside the bar. That is intentional: anchoring every raw beat would bake the tracker's jitter into the audio.
- The command re-detects beats on the result and prints the check. Good looks like: 16-beat tempo within about +/-2 BPM of the target, identical lengths, stereo correlation within ~0.01 of the original. A constant median offset of 10-30 ms is the tracker's latency, not drift.

### 4b. Tempo map for the DAW

```sh
infamous-audio tempo midi beats.json --out tempo_map.mid
```

Produces a standard MIDI file with one tempo change per bar and a side-stick click on every detected beat. DAW project files themselves are closed formats and should not be generated or patched; importing this MIDI file is the supported route. In Cubase:

1. Project sample rate must match the files (Project > Project Setup).
2. Use the original, unstretched files, starting at the very beginning of the project.
3. Set the audio tracks to linear time base so they don't move when the tempo changes.
4. File > Import > MIDI File, into the existing project. If no tempo changes arrive, turn off Preferences > MIDI > MIDI File > "Ignore Master Track Events on Merge" and import again.
5. Activate the Tempo Track in the transport.

Other DAWs have the same three requirements under different names: matching sample rate, audio locked to absolute time, and tempo-map import from MIDI. Note that imported MIDI is copied into the project; regenerated files have to be imported again.

The first detected beat is placed on bar 1 beat 2 (`--pickup 1`). The real downbeat is not detected, so tell the user the bar lines may be off by one to three beats; rerun with a different `--pickup` once they say where "one" is.

### 5. Verify and report

`infamous-audio tempo verify <files> --bpm N` re-checks any set of files against a grid. When reporting:

- Give the before/after tempo range and where the output is.
- State the DAW settings they need: tempo, sample rate, and where the first beat sits.
- Say what was not checked. The numbers prove timing, not sound - nobody has listened. Point at the most-stretched section and the ending (least certain beat detection) as the places to listen for artifacts.
