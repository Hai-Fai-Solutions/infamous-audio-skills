---
name: drums-to-midi
description: Transcribe a recorded drum track (stereo pair or mono) into a MIDI drum track (kick, snare, toms, hi-hat, crashes) on GM notes, optionally quantized, ready for a drum sampler. Use this whenever the user wants drum MIDI from audio, drum replacement or triggering, a MIDI version of the drums, to map drum hits to notes, to fix or redo the hi-hat/crash/tom guesses, or mentions a drum sampler, GM drum mapping or quantizing the drums - even if they just say "can we get the drums as MIDI".
---

# Drum audio to MIDI

Turns the drum recording of a take into a GM drum MIDI file. It is a best guess from an overall kit recording (stereo pair, overheads or room), not a clean transcription: kick and snare are dependable, everything else is inferred. Be upfront about that split when reporting.

## Before running

- **The audio has to be at a constant tempo.** The tool writes one tempo and places cymbal strokes on an eighth-note grid, so run it on tempo-aligned files (the `tempo-align` skill produces them). On an unaligned take the grid-based parts are meaningless.
- **The `infamous-audio` command line tool** does the work. If `infamous-audio --help` fails, install it: `uv tool install git+https://github.com/Hai-Fai-Solutions/infamous-audio-skills`.
- **FFmpeg** (optional): needed only if the input files are in formats libsndfile cannot decode
  (WMA, M4A, AAC, RA, WebM, AMR). Install with `brew install ffmpeg` or `apt install ffmpeg`.
- **Ask about the kit and the sampler if unknown.** Which cymbals and how many toms the drummer has, and which notes the sampler responds to, change the output more than any threshold. Get the sampler's note mapping (a screenshot of its MIDI page is enough), check which GM notes it has no sound for, and keep both in project memory.

## Run

```sh
infamous-audio drums to-midi \
  take_125bpm/drums_L.wav take_125bpm/drums_R.wav \
  --bpm 125 --first-beat 0.35 \
  --out take_125bpm/drums_gm_125bpm.mid
```

- Input is one file (mono or stereo) or the two mono files of a stereo pair.
- `--first-beat` is any beat time in seconds; take it from the tempo-align output ("first beat stays at ..."). It only needs to be within a quarter beat - the tool refines it from the kick and snare hits and prints the refined anchor. Reuse that anchor for other instruments' MIDI so everything shares one grid.
- `--map` rewrites GM notes for the target sampler, e.g. `--map 47=48,50=48` when only one rack tom is loaded, or `--map 42=51,46=51` when the steady cymbal is a ride rather than a hi-hat.
- Add `--quantize` for a second file snapped to 16ths (name it `..._quantized16.mid`). Deliver both: the unquantized one lines up with the audio as-is; the quantized one puts the first beat on bar 1 beat 2 and prints how many ms the audio must be moved later to match. Pass that number on to the user.
- Put the MIDI next to the audio it was made from, and make one per tempo set - hit times differ between sets.

## How each piece is decided

Knowing this lets you explain results and adjust when the user says a guess is wrong.

| Piece | GM note | Evidence | Trust |
|---|---|---|---|
| Kick | 36 | sudden rise below 100 Hz | good |
| Snare | 38 | rise at 150-400 Hz without the low thump; its pitch is measured and reused | good |
| Floor / mid / high tom | 43 / 47 / 50 | tonal body below (or above) the snare pitch | fair - pitches are relative, kit size unknown |
| Hi-hat closed / open | 42 / 46 | cymbal onset on an eighth-note slot; per stroke, open if the 8-16 kHz level is still within 11 dB of its peak just before the next stroke, closed if it has died away | pattern fair, open/closed fair |
| Crash | 49 | cymbal band jumps 8 dB and stays up half a second | only after stops and quiet spots |
| Faint / uncertain | 44 | hit detected but not identifiable | parking spot |

Things that are assumed, not observed - say so:

- **Hat on snare beats.** A snare makes its own high-frequency burst, so a hat there is inferred from the on-beat pattern. Off-beat slots that coincide with a snare or tom get no hat for the same reason.
- **Open means "rings through".** The output includes the decay histogram and the closed-hat passages. A loose, sloshy hat reads as open on nearly every stroke, which is right for that playing but sounds washy in a sampler; a semi-open articulation, if the sampler has one, is often closer. If the histogram has no dip near 11 dB, the open/closed split is not meaningful for that take; say so.
- **Steady cymbal is written as hi-hat.** Hat, ride and a ridden crash cannot be told apart in an overall kit recording, so ask what the drummer plays. For a ride, remap with `--map`; if it changes by section, the user moves those notes in the editor.
- **Crashes inside a loud section are not findable** against a constant cymbal wash. A looser threshold produced dozens of false crashes in testing; if the user knows the arrangement (crash on the "one" of each section), placing them by rule is better than lowering the threshold.
- **Fast fills thin out.** Hits closer than 50 ms merge, so 16ths survive at typical tempos but 32nds, flams and rolls collapse to single hits.

Note 44 is deliberately a parking spot: the user can select that pitch in the editor and delete or reassign everything on it at once. Mention this, because in most samplers those notes are audible as a hi-hat pedal.

## Check and report

Validate the file opens and count notes per pitch (the command prints this). A healthy result: kick/snare hits within ~10 ms median of the grid when quantizing, tom notes clustered in short runs rather than scattered, hi-hat mostly on the beat, and - if several tempo sets exist - the same passages showing up in each. Scattered toms or hats on nearly every 16th point at a wrong tempo, wrong `--first-beat`, or unaligned audio.

Report the per-piece counts with the confidence split above, the crash times, the audio offset for the quantized file, and that nobody has listened to it against the audio. Remind the user that a DAW copies imported MIDI into the project, so a regenerated file has to be imported again.
