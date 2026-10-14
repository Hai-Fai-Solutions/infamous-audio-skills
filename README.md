# infamous-audio

Tempo alignment and audio-to-MIDI transcription for multitrack band recordings, as a command
line tool plus Claude Code skills that know when and how to use it.

Rehearsal and live takes are played without a click, so nothing lines up with a DAW grid.
`infamous-audio` measures the drift, removes it (or makes the grid follow it), and turns the
drum and bass tracks into MIDI.

## Install

### CLI tool

```sh
uv tool install git+https://github.com/Hai-Fai-Solutions/infamous-audio-skills
```

`uv tool install` puts the command in `~/.local/bin`; run `uv tool update-shell` once if that
is not on your PATH.

Time-stretching needs the Rubber Band command line tool: `brew install rubberband` (macOS) or
`apt install rubberband-cli` (Debian/Ubuntu).

Transcoding formats that libsndfile cannot decode (WMA, M4A, AAC, RA, WebM, AMR) needs FFmpeg:
`brew install ffmpeg` (macOS) or `apt install ffmpeg` (Debian/Ubuntu). It is optional — formats
libsndfile already handles work without it.

### Web UI

A local browser UI for the same workflow (upload stems, analyze tempo, transcribe, export).
It opens in your default browser when started and keeps projects in `~/.infamous-audio/projects`.

- **No terminal needed:** download `infamous-audio-ui-<os>-<arch>` from the
  [latest release](https://github.com/Hai-Fai-Solutions/infamous-audio-skills/releases/latest)
  and run it.
- **With the CLI:** `infamous-audio ui` (options: `--port`, `--no-browser`).
- **From source:** `mise run ui`.

**Supported input formats:** WAV, MP3, FLAC, AIFF/AIF, OGG, M4A/AAC, MPEG/MPG/MPGA/MP2, WAVE,
WMA, RA, OPUS, WebM, AMR. Files that libsndfile cannot decode are transcoded to WAV at upload
time (FFmpeg required for those formats).

### Development setup

The project uses [mise](https://mise.jdx.dev) for task running and Python version management,
and [uv](https://docs.astral.sh/uv/) for dependency management.

```sh
# install uv (https://docs.astral.sh/uv/getting-started/installation/)
curl -LsSf https://astral.sh/uv/install.sh | sh   # macOS / Linux

# install mise (https://mise.jdx.dev/getting-started.html)
curl https://mise.run | sh   # macOS / Linux

# clone and set up
git clone https://github.com/Hai-Fai-Solutions/infamous-audio-skills
cd infamous-audio-skills
mise run install             # uv sync + skill install
mise run precommit-install   # git hooks (once after clone)
```

## Commands

```sh
infamous-audio tempo analyze take/*.wav --out beats.json      # beats and tempo curve of a take
                             [--no-report] [--md report.md]   #   suppress terminal / write Markdown
infamous-audio tempo compare mixdown.mp3 take/*.wav           # same take at a wrong sample rate?
infamous-audio tempo warp beats.json take/*.wav --outdir take_125bpm --bpm 125 \
    --stereo take/drums_L.wav,take/drums_R.wav                # stretch all tracks to one tempo
infamous-audio tempo midi beats.json --out tempo_map.mid      # or: tempo map so the grid follows
infamous-audio tempo verify take_125bpm/*.wav --bpm 125       # check a result against a grid

infamous-audio drums to-midi take_125bpm/drums_L.wav take_125bpm/drums_R.wav \
    --bpm 125 --first-beat 0.35 --out drums.mid [--quantize] [--kit gm|bfd3|sd3|ez]
infamous-audio bass to-midi take_125bpm/bass.wav \
    --bpm 125 --first-beat 0.35 --out bass.mid [--quantize]

infamous-audio skills install [--global]                      # install skills into Claude Code
```

Every command has `--help`. Originals are never modified; warped audio goes to a new folder.

## Skills

Three Claude Code skills ship with the tool (`tempo-align`, `drums-to-midi`, `bass-to-midi`).
They carry the judgment the tool cannot: what to check first, which fix to recommend, what to
ask about the kit or the tuning, and which parts of a transcription are guesses.

Install them automatically:

```sh
infamous-audio skills install            # project-level: .claude/skills/
infamous-audio skills install --global   # user-level:    ~/.claude/skills/
```

Or copy the folders from `src/infamous_audio/skills/` by hand.

See [CONTRIBUTING.md](CONTRIBUTING.md) for the development workflow and commit conventions, and
[ARCHITECTURE.md](ARCHITECTURE.md) for a detailed breakdown of each layer.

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
mise run install       # uv sync + skill install
mise run check         # lint, typecheck, test with coverage (parallel)
mise run test          # tests only (no coverage, fast)
mise run coverage      # tests + coverage report
mise run typecheck     # mypy --strict
mise run lint          # ruff check
mise run format        # ruff format
mise run precommit-install  # install git hooks (once after clone)
```
