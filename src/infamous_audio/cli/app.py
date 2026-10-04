"""The `infamous-audio` command line."""

from __future__ import annotations

from collections.abc import Callable
from pathlib import Path
from typing import Annotated

import typer

from infamous_audio.cli import container, reports
from infamous_audio.domain.errors import AudioWorkflowError

app = typer.Typer(
    no_args_is_help=True, help="Tempo alignment and audio-to-MIDI for band recordings."
)
tempo = typer.Typer(no_args_is_help=True, help="Measure tempo drift and remove it.")
drums = typer.Typer(no_args_is_help=True, help="Drum recordings.")
bass = typer.Typer(no_args_is_help=True, help="Bass recordings.")
app.add_typer(tempo, name="tempo")
app.add_typer(drums, name="drums")
app.add_typer(bass, name="bass")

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


def _parse_note_map(text: str) -> dict[int, int]:
    try:
        return {
            int(source): int(target)
            for source, target in (item.split("=") for item in text.split(",") if item)
        }
    except ValueError as error:
        raise typer.BadParameter(
            f"expected pairs like 47=48,50=48 but got '{text}'", param_hint="--map"
        ) from error


@tempo.command("analyze")
def tempo_analyze(
    files: AudioFilesArg,
    out: Annotated[Path, typer.Option(help="Where to save the detected beats.")] = Path(
        "beats.json"
    ),
    bpm_hint: Annotated[
        float | None, typer.Option(help="Rough tempo, if the tracker picks half or double.")
    ] = None,
) -> None:
    """Detect the beats of a take (all its tracks, summed) and report how the tempo moves."""
    _run(lambda: reports.take_analysis(container.analyze_take().execute(files, out, bpm_hint), out))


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
) -> None:
    """Stretch all tracks to a constant tempo with one shared time map (needs rubberband)."""
    pairs = [_parse_stereo_pair(text) for text in stereo or []]
    _run(
        lambda: reports.warp(
            container.warp_take().execute(beats, files, outdir, bpm, pairs, step), outdir
        )
    )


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
    note_map: Annotated[
        str,
        typer.Option(
            "--map", help="GM note remaps for the sampler, e.g. 47=48,50=48 or 42=51,46=51."
        ),
    ] = "",
) -> None:
    """Transcribe a kit recording to a GM drum track. The audio must be at a constant tempo."""
    mapping = _parse_note_map(note_map)
    _run(
        lambda: reports.drum_midi(
            container.transcribe_drums().execute(files, bpm, first_beat, out, quantize, mapping),
            out,
            mapping,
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


if __name__ == "__main__":
    app()
