# Infamous Audio

Tempo alignment and audio-to-MIDI transcription for multitrack band recordings, as a CLI and a
local web UI.

- Install and usage: see the [README](https://github.com/Hai-Fai-Solutions/infamous-audio-skills#readme).
- Code layout: see
  [ARCHITECTURE.md](https://github.com/Hai-Fai-Solutions/infamous-audio-skills/blob/main/ARCHITECTURE.md).

## Contents

| Section | What it covers |
|---|---|
| [Stem separation](separation.md) | What the optional separator downloads, where it lives, offline use, updates and mirrors; [releasing it](separation-release.md) for maintainers |
| [Web UI deployment](deployment/index.md) | Where and how the web UI could be hosted, what it would cost, and what has to change in the code first |

!!! info "Status"
    The deployment pages are **research notes** (written 2026-10-05), not a decision. Prices and
    limits come mostly from third-party summaries and change often; check the official pages
    linked under [References](deployment/references.md) before committing to anything.

## Working on these docs

```bash
uv sync --group docs
uv run --group docs mkdocs serve    # http://127.0.0.1:8000 (stop the UI first, or pass -a 127.0.0.1:8001)
uv run --group docs mkdocs build    # writes ./site (git-ignored)
```
