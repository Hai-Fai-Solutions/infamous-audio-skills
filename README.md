# infamous-audio

A native audio workstation for band recordings: tempo alignment, stem separation and
audio-to-MIDI, built around a real-time engine in Rust. Work in progress (hard rewrite of the
Python version).

- Design: `docs/superpowers/specs/`
- Plans: `docs/superpowers/plans/`
- Last Python version: tag `v0.11.0`

## Development

```sh
mise install            # toolchain and tools
mise run rs-check       # fmt, clippy, tests, architecture rules, licence policy
infamous-audio logs settings   # (cargo run -p infamous-cli -- logs settings)
```

The Claude Code skills in `skills/` still describe the v0.11.0 commands and are updated in
sub-project 9.
