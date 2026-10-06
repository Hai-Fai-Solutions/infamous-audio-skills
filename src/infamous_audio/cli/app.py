"""The `infamous-audio` command line."""

from __future__ import annotations

from collections.abc import Callable
from pathlib import Path
from typing import Annotated

import typer

from infamous_audio.cli import container, reports
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.pitch import Pitch

app = typer.Typer(
    no_args_is_help=True, help="Tempo alignment and audio-to-MIDI for band recordings."
)
tempo = typer.Typer(no_args_is_help=True, help="Measure tempo drift and remove it.")
drums = typer.Typer(no_args_is_help=True, help="Drum recordings.")
bass = typer.Typer(no_args_is_help=True, help="Bass recordings.")
skills = typer.Typer(no_args_is_help=True, help="Install skills into AI agent harnesses.")
app.add_typer(tempo, name="tempo")
app.add_typer(drums, name="drums")
app.add_typer(bass, name="bass")
app.add_typer(skills, name="skills")

AudioFilesArg = Annotated[
    list[Path], typer.Argument(exists=True, dir_okay=False, help="Audio files of one take.")
]
BeatsArg = Annotated[
    Path, typer.Argument(exists=True, dir_okay=False, help="Beats file written by 'tempo analyze'.")
]


def _run(action: Callable[[], list[str]]) -> None:
    """Run a use case and print its report; turn expected failures into a clean exit."""
    try:
        lines = action()
    except AudioWorkflowError as error:
        typer.secho(f"error: {error}", fg=typer.colors.RED, err=True)
        raise typer.Exit(code=1) from error
    for line in lines:
        typer.echo(line)


def _parse_stereo_pair(text: str) -> tuple[Path, Path]:
    parts = text.split(",")
    if len(parts) != 2:
        raise typer.BadParameter(f"expected LEFT,RIGHT but got '{text}'", param_hint="--stereo")
    return Path(parts[0]), Path(parts[1])


@tempo.command("analyze")
def tempo_analyze(
    files: AudioFilesArg,
    out: Annotated[Path, typer.Option(help="Where to save the detected beats.")] = Path(
        "beats.json"
    ),
    bpm_hint: Annotated[
        float | None, typer.Option(help="Rough tempo, if the tracker picks half or double.")
    ] = None,
    report: Annotated[
        bool,
        typer.Option(
            "--report/--no-report",
            help="Print a human-readable summary to the terminal.",
        ),
    ] = True,
    md: Annotated[
        Path | None, typer.Option(help="Also write a Markdown report to this file.")
    ] = None,
) -> None:
    """Detect the beats of a take (all its tracks, summed) and report how the tempo moves."""
    try:
        result = container.analyze_take().execute(files, out, bpm_hint)
    except AudioWorkflowError as error:
        typer.secho(f"error: {error}", fg=typer.colors.RED, err=True)
        raise typer.Exit(code=1) from error
    if report:
        for line in reports.take_analysis(result, out):
            typer.echo(line)
    if md is not None:
        md.write_text(reports.take_analysis_md(result, out))
        typer.echo(f"markdown report written to {md}")


@tempo.command("compare")
def tempo_compare(
    reference: Annotated[
        Path, typer.Argument(exists=True, dir_okay=False, help="A mixdown or other reference.")
    ],
    files: AudioFilesArg,
) -> None:
    """Check whether a reference is the same take played at the wrong sample rate."""
    _run(lambda: reports.speed_matches(container.compare_speed().execute(reference, files)))


@tempo.command("warp")
def tempo_warp(
    beats: BeatsArg,
    files: AudioFilesArg,
    outdir: Annotated[
        Path, typer.Option(help="Folder for the stretched copies; originals are never changed.")
    ],
    bpm: Annotated[
        float | None, typer.Option(help="Target tempo. Default: the rounded median tempo.")
    ] = None,
    stereo: Annotated[
        list[str] | None,
        typer.Option(help="LEFT,RIGHT: two of the files that form a stereo pair. Repeatable."),
    ] = None,
    step: Annotated[int, typer.Option(help="Beats between warp anchors.")] = 4,
    semitones: Annotated[
        int, typer.Option(help="Shift the pitch of every track, in semitones.")
    ] = 0,
    cents: Annotated[
        int, typer.Option(help="Fine pitch shift on top of --semitones, in cents.")
    ] = 0,
    keep_tempo: Annotated[
        bool, typer.Option("--keep-tempo", help="Only shift the pitch; leave the tempo alone.")
    ] = False,
) -> None:
    """Stretch all tracks to a constant tempo and/or shift their pitch (needs rubberband)."""
    pairs = [_parse_stereo_pair(text) for text in stereo or []]

    def action() -> list[str]:
        result = container.warp_take().execute(
            beats,
            files,
            outdir,
            bpm,
            pairs,
            step,
            pitch=Pitch(semitones, cents),
            keep_tempo=keep_tempo,
        )
        return reports.warp(result, outdir)

    _run(action)


@tempo.command("midi")
def tempo_midi(
    beats: BeatsArg,
    out: Annotated[Path, typer.Option(help="MIDI file to write.")],
    pickup: Annotated[int, typer.Option(help="Quarter notes before the first detected beat.")] = 1,
    step: Annotated[int, typer.Option(help="Beats per tempo change.")] = 4,
) -> None:
    """Write a MIDI tempo map (plus click track) that makes a DAW grid follow the band."""
    _run(
        lambda: reports.tempo_map(
            container.export_tempo_map().execute(beats, out, pickup, step), out
        )
    )


@tempo.command("verify")
def tempo_verify(
    files: AudioFilesArg,
    bpm: Annotated[float, typer.Option(help="Tempo of the grid to check against.")],
) -> None:
    """Measure how well files sit on a constant-tempo grid."""
    _run(lambda: reports.grid_fit(container.verify_grid().execute(files, bpm), bpm))


@drums.command("to-midi")
def drums_to_midi(
    files: Annotated[
        list[Path],
        typer.Argument(
            exists=True,
            dir_okay=False,
            help="One drum file (mono or stereo) or the two files of a pair.",
        ),
    ],
    bpm: Annotated[float, typer.Option(help="Constant tempo of the audio.")],
    first_beat: Annotated[
        float, typer.Option(help="Rough time of any beat, in seconds; refined from kick and snare.")
    ],
    out: Annotated[Path, typer.Option(help="MIDI file to write.")],
    quantize: Annotated[
        bool, typer.Option(help="Snap to 16ths, with the first beat on bar 1 beat 2.")
    ] = False,
    kit: Annotated[
        str,
        typer.Option(
            help="Target drum sampler note layout: gm (default), bfd3, sd3, or ez (EZDrummer)."
        ),
    ] = "gm",
) -> None:
    """Transcribe a kit recording to a MIDI drum track. The audio must be at a constant tempo."""
    mapper = container.drum_mapper(kit)
    _run(
        lambda: reports.drum_midi(
            container.transcribe_drums().execute(files, bpm, first_beat, out, quantize, mapper),
            out,
        )
    )


@bass.command("to-midi")
def bass_to_midi(
    file: Annotated[Path, typer.Argument(exists=True, dir_okay=False, help="Mono bass track.")],
    bpm: Annotated[float, typer.Option(help="Constant tempo of the audio.")],
    out: Annotated[Path, typer.Option(help="MIDI file to write.")],
    first_beat: Annotated[
        float | None,
        typer.Option(help="Time of a beat in seconds; use the drum beat anchor to share a grid."),
    ] = None,
    quantize: Annotated[
        bool, typer.Option(help="Snap note starts and ends to 16ths (needs --first-beat).")
    ] = False,
    fmin: Annotated[
        float,
        typer.Option(help="Lowest pitch in Hz: 40 standard 4-string, 36 Eb/drop D, 28 5-string."),
    ] = 40.0,
    fmax: Annotated[float, typer.Option(help="Highest pitch in Hz.")] = 260.0,
    attack: Annotated[
        float, typer.Option(help="Re-attack sensitivity; lower finds more repeated notes.")
    ] = 0.05,
) -> None:
    """Transcribe a bass track to a one-note-at-a-time MIDI line at sounding pitch."""
    _run(
        lambda: reports.bass_midi(
            container.transcribe_bass().execute(
                file, bpm, out, first_beat, quantize, fmin, fmax, attack
            ),
            out,
            bpm,
        )
    )


@skills.command("install")
def skills_install(
    harness: Annotated[str, typer.Option(help="Target harness: claude (default).")] = "claude",
    global_: Annotated[
        bool,
        typer.Option(
            "--global",
            help="Install to home directory (~/.claude/skills/) instead of current project.",
        ),
    ] = False,
) -> None:
    """Install infamous-audio skills into an AI agent harness."""
    base_dir = Path.home() if global_ else Path.cwd()
    from infamous_audio.application.skill_install import InstallSkills

    source = container.skill_source()
    installer = container.skill_installer(harness)
    result = InstallSkills().execute(source, installer, base_dir)
    for path in result.paths:
        typer.echo(f"  installed {path}")
    typer.echo(f"installed {len(result.paths)} skill(s) for {result.harness}")


if __name__ == "__main__":
    app()


@app.command("ui")
def ui(
    host: Annotated[str, typer.Option(help="Interface to bind.")] = "127.0.0.1",
    port: Annotated[int, typer.Option(help="Port to listen on.")] = 8000,
    no_browser: Annotated[bool, typer.Option(help="Do not open a browser.")] = False,
) -> None:
    """Start the local web UI and open it in the default browser."""
    from infamous_audio.ui.server import serve

    serve(host, port, open_browser=not no_browser)
