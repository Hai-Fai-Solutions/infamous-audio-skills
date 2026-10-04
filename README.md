# infamous-audio

Tempo alignment and audio-to-MIDI transcription for multitrack band recordings, as a command
line tool plus Claude Code skills that know when and how to use it.

Rehearsal and live takes are played without a click, so nothing lines up with a DAW grid.
`infamous-audio` measures the drift, removes it (or makes the grid follow it), and turns the
drum and bass tracks into MIDI.

## Install

```sh
uv tool install git+https://github.com/Hai-Fai-Solutions/infamous-audio-skills
# or, from a checkout:
uv venv && uv pip install -e ".[dev]"
```

`uv tool install` puts the command in `~/.local/bin`; run `uv tool update-shell` once if that is not
on your PATH.

Time-stretching needs the Rubber Band command line tool: `brew install rubberband` (macOS) or
`apt install rubberband-cli` (Debian/Ubuntu).

## Commands

```sh
infamous-audio tempo analyze take/*.wav --out beats.json      # beats and tempo curve of a take
infamous-audio tempo compare mixdown.mp3 take/*.wav           # same take at a wrong sample rate?
infamous-audio tempo warp beats.json take/*.wav --outdir take_125bpm --bpm 125 \
    --stereo take/drums_L.wav,take/drums_R.wav                # stretch all tracks to one tempo
infamous-audio tempo midi beats.json --out tempo_map.mid      # or: tempo map so the grid follows
infamous-audio tempo verify take_125bpm/*.wav --bpm 125       # check a result against a grid

infamous-audio drums to-midi take_125bpm/drums_L.wav take_125bpm/drums_R.wav \
    --bpm 125 --first-beat 0.35 --out drums.mid [--quantize] [--map 47=48,50=48]
infamous-audio bass to-midi take_125bpm/bass.wav \
    --bpm 125 --first-beat 0.35 --out bass.mid [--quantize]
```

Every command has `--help`. Originals are never modified; warped audio goes to a new folder.

## Skills

`.claude/skills/` holds three Claude Code skills (`tempo-align`, `drums-to-midi`,
`bass-to-midi`). They carry the judgment the tool cannot: what to check first, which fix to
recommend, what to ask about the kit or the tuning, and which parts of a transcription are
guesses. Copy the folders into a project's `.claude/skills/` or into `~/.claude/skills/`.

## Architecture

The code follows the onion model; dependencies point inwards only.

```
src/infamous_audio/
  domain/           the rules: beats, grids, time maps, drum and bass transcription, MIDI songs
  application/      use cases and the ports they need (ports.py)
  infrastructure/   adapters: librosa, soundfile, rubberband, MIDI and JSON files
  cli/              Typer commands, composition root (container.py), report formatting
```

- **domain** is pure computation. It reads no files and calls no audio library; numpy and scipy
  are allowed as numeric vocabulary. Thresholds live here as named constants.
- **application** orchestrates the domain through `Protocol` ports and returns result objects.
  It never prints.
- **infrastructure** implements the ports. Swapping the stretcher or the pitch tracker means
  writing one adapter.
- **cli** parses arguments, wires adapters to use cases and formats the results.

`tests/test_architecture.py` enforces the dependency direction.

## Development

```sh
uv pip install -e ".[dev]"
pytest
ruff check .
```
