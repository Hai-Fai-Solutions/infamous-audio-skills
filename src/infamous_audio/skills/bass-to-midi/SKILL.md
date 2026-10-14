---
name: bass-to-midi
description: Transcribe a recorded mono bass guitar track into a MIDI bass line (pitch, note starts, lengths, velocity), optionally quantized, for a bass sampler or for notation in a DAW. Use this whenever the user wants MIDI from the bass track, to replace or double the bass with a virtual instrument, to see which notes the bassist played, to find the key or tuning from the bass, or to quantize the bass line - even if they only say "can we get the bass as MIDI too".
---

# Bass audio to MIDI

Turns a mono bass track into a one-note-at-a-time MIDI line at sounding pitch (low E = MIDI 28; some DAWs label that E0, others E1). Pitch is dependable; how many repeated notes are found is the weak part.

## Before running

- **The audio has to be at a constant tempo** - use files produced by the `tempo-align` skill.
- **The `infamous-audio` command line tool** does the work. If `infamous-audio --help` fails, install it: `uv tool install git+https://github.com/Hai-Fai-Solutions/infamous-audio-skills`.
- **FFmpeg** (optional): needed only if the input files are in formats libsndfile cannot decode
  (WMA, M4A, AAC, RA, WebM, AMR). Install with `brew install ffmpeg` or `apt install ffmpeg`.
- **Use the drum grid.** If drum MIDI exists or is being made, pass the beat anchor that `infamous-audio drums to-midi` prints ("beat anchor ...s") as `--first-beat`, so quantized bass and drums land on the same grid and need the same audio offset. Without drums, use the first-beat time from the tempo-align output.

## Run

```sh
infamous-audio bass to-midi take_125bpm/bass.wav \
  --bpm 125 --first-beat 0.35 --out take_125bpm/bass_125bpm.mid
# second file snapped to 16ths:
infamous-audio bass to-midi take_125bpm/bass.wav \
  --bpm 125 --first-beat 0.35 --quantize --out take_125bpm/bass_125bpm_quantized16.mid
```

Deliver both files, one pair per tempo set, next to the audio they came from.

## How it works, and what to adjust

- **Pitch** is tracked with pYIN between `--fmin` and `--fmax`. The default `--fmin 40` suits a 4-string in standard tuning and keeps the tracker from inventing notes below the open E. Ask about the tuning if unknown: use 36 for Eb or drop D, 28 for a 5-string. A few notes just under the lowest string, or isolated very high notes, are usually tracking errors - mention them rather than hiding them.
- **Tuning offset** is measured and removed before rounding to semitones, so a band tuned a little sharp or flat still gets the right notes. Report the offset; a value near +/-50 cents means the rounding is ambiguous and the whole line may be a semitone off.
- **Repeated notes** are the hard part. A picked, distorted or compressed bass barely changes level between strokes, so re-attacks are found from spectral change in the bass's own range (30-400 Hz) with a low threshold (`--attack 0.05`). Compare the printed median note length with the length of the note value the bassist mostly plays: if it is close, most strokes were found; if it is much longer, strokes are being merged - lower `--attack`. If note starts scatter off the grid, it is too low.
- **Velocity** follows the level at each note start; on a compressed bass the range is narrow.

## Check and report

A good result: the most-used notes make musical sense together (they usually spell out the key), different tempo sets of the same take give nearly the same note counts, and quantizing moves starts by well under half a 16th. Report the note count, range, the most-used notes and likely key, the tuning offset, the audio offset for the quantized file, and that gaps in runs of repeated notes are the most likely errors. Say that nobody has listened to it against the audio.
