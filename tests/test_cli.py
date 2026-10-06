"""CLI integration tests using Typer's CliRunner and container-level mocks."""

from __future__ import annotations

from pathlib import Path
from unittest.mock import patch

import numpy as np
from typer.testing import CliRunner

from infamous_audio.application.tempo import TakeAnalysis, TrackSummary, WarpResult
from infamous_audio.application.transcription import BassMidiResult, DrumMidiResult
from infamous_audio.cli.app import app
from infamous_audio.domain.beats import DetectedBeats, GridFit, SuspectInterval
from infamous_audio.domain.drums.transcription import DrumTranscription
from infamous_audio.domain.grid import BeatGrid
from infamous_audio.domain.pitch import Pitch
from infamous_audio.domain.speed import SpeedMatch
from infamous_audio.domain.time_map import TimeMap

runner = CliRunner()

RATE = 44100
N = 32


def _beats() -> DetectedBeats:
    times = 0.5 + np.arange(N) * 0.5
    return DetectedBeats(("bass.wav",), RATE, N / 2, times)


def _track(name: str = "bass.wav") -> TrackSummary:
    return TrackSummary(name, RATE, 16.0, -6.0, -20.0, 0.1, 15.9)


def _take_analysis(suspects: int = 0) -> TakeAnalysis:
    beats = _beats()
    slist = [SuspectInterval(i, float(i), 60.0) for i in range(suspects)]
    return TakeAnalysis(
        tracks=[_track()],
        beats=beats,
        tempo_estimate=120.0,
        window_tempos=[(0.5, 120.0), (8.5, 120.0)],
        max_drift_ms=2.0,
        suspects=slist,
    )


def _grid_fit() -> GridFit:
    return GridFit(119.0, 121.0, 1.0, 5.0, 0.5)


def _time_map() -> TimeMap:
    from infamous_audio.domain.time_map import build_time_map

    return build_time_map(_beats().times, 120, RATE, RATE * 16)


def _warp_result() -> WarpResult:
    return WarpResult(120.0, _time_map(), [Path("out/bass.wav")], True, [], _grid_fit())


def _drum_result() -> DrumMidiResult:
    from infamous_audio.adapters.midi.drum_maps.gm import GmDrumMapper

    grid = BeatGrid(120.0, 0.5)
    trans = DrumTranscription([], grid, 190.0, [], 4, 2, np.zeros(0), [])
    return DrumMidiResult(trans, None, GmDrumMapper())


def _bass_result() -> BassMidiResult:
    from infamous_audio.domain.bass import BassNote, BassTranscription

    notes = [BassNote(0.0, 0.5, 33, 80), BassNote(0.5, 1.0, 35, 70)]
    trans = BassTranscription(notes, 0, 0, 0.9, 5)
    return BassMidiResult(trans, None)


# ---------------------------------------------------------------------------
# Help — no mocking, no files needed
# ---------------------------------------------------------------------------


def test_app_help():
    assert runner.invoke(app, ["--help"]).exit_code == 0


def test_tempo_help():
    result = runner.invoke(app, ["tempo", "--help"])
    assert result.exit_code == 0
    assert "analyze" in result.output
    assert "warp" in result.output
    assert "midi" in result.output


def test_drums_help():
    result = runner.invoke(app, ["drums", "--help"])
    assert result.exit_code == 0


def test_bass_help():
    result = runner.invoke(app, ["bass", "--help"])
    assert result.exit_code == 0


def test_skills_help():
    result = runner.invoke(app, ["skills", "--help"])
    assert result.exit_code == 0


def test_tempo_analyze_help():
    assert runner.invoke(app, ["tempo", "analyze", "--help"]).exit_code == 0


def test_tempo_warp_help():
    assert runner.invoke(app, ["tempo", "warp", "--help"]).exit_code == 0


def test_tempo_midi_help():
    assert runner.invoke(app, ["tempo", "midi", "--help"]).exit_code == 0


def test_tempo_verify_help():
    assert runner.invoke(app, ["tempo", "verify", "--help"]).exit_code == 0


def test_drums_to_midi_help():
    assert runner.invoke(app, ["drums", "to-midi", "--help"]).exit_code == 0


def test_bass_to_midi_help():
    assert runner.invoke(app, ["bass", "to-midi", "--help"]).exit_code == 0


# ---------------------------------------------------------------------------
# skills install — mock the container, test the full install flow
# ---------------------------------------------------------------------------


def test_skills_install_project_level(tmp_path: Path) -> None:
    from infamous_audio.domain.skill import Skill

    with (
        patch("infamous_audio.cli.container.skill_source") as src,
        patch("infamous_audio.cli.container.skill_installer") as inst,
    ):
        src.return_value.skills.return_value = [Skill("tempo-align", "Align tempo", "# content")]
        inst.return_value.harness = "claude"
        inst.return_value.install.return_value = tmp_path / ".claude/skills/tempo-align/SKILL.md"

        result = runner.invoke(app, ["skills", "install"])
        assert result.exit_code == 0
        assert "claude" in result.output


# ---------------------------------------------------------------------------
# tempo analyze
# ---------------------------------------------------------------------------


def test_tempo_analyze_happy_path(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")
    beats_json = tmp_path / "beats.json"

    with patch("infamous_audio.cli.container.analyze_take") as mock:
        mock.return_value.execute.return_value = _take_analysis()
        result = runner.invoke(app, ["tempo", "analyze", str(wav), "--out", str(beats_json)])

    assert result.exit_code == 0
    assert "tempo" in result.output


def test_tempo_analyze_no_report(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")

    with patch("infamous_audio.cli.container.analyze_take") as mock:
        mock.return_value.execute.return_value = _take_analysis()
        result = runner.invoke(
            app, ["tempo", "analyze", str(wav), "--no-report", "--out", str(tmp_path / "b.json")]
        )

    assert result.exit_code == 0
    assert "tempo" not in result.output  # no terminal report


def test_tempo_analyze_writes_md_report(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")
    md = tmp_path / "report.md"

    with patch("infamous_audio.cli.container.analyze_take") as mock:
        mock.return_value.execute.return_value = _take_analysis()
        result = runner.invoke(
            app,
            ["tempo", "analyze", str(wav), "--out", str(tmp_path / "b.json"), "--md", str(md)],
        )

    assert result.exit_code == 0
    assert md.exists()
    assert "Tempo Analysis" in md.read_text()


def test_tempo_analyze_with_suspects_in_md(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")
    md = tmp_path / "report.md"

    with patch("infamous_audio.cli.container.analyze_take") as mock:
        mock.return_value.execute.return_value = _take_analysis(suspects=5)
        runner.invoke(
            app,
            ["tempo", "analyze", str(wav), "--out", str(tmp_path / "b.json"), "--md", str(md)],
        )

    content = md.read_text()
    assert "suspect" in content.lower()


def test_tempo_analyze_many_suspects_warning_in_md(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")
    md = tmp_path / "report.md"

    with patch("infamous_audio.cli.container.analyze_take") as mock:
        mock.return_value.execute.return_value = _take_analysis(suspects=10)
        runner.invoke(
            app,
            ["tempo", "analyze", str(wav), "--out", str(tmp_path / "b.json"), "--md", str(md)],
        )

    content = md.read_text()
    assert "bpm-hint" in content.lower()


def test_tempo_analyze_silent_track_warning_in_md(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")
    md = tmp_path / "report.md"

    silent_track = TrackSummary("bass.wav", RATE, 16.0, -90.0, -90.0, 0.1, 15.9)
    beats = _beats()
    analysis = TakeAnalysis([silent_track], beats, 120.0, [(0.5, 120.0)], 2.0, [])

    with patch("infamous_audio.cli.container.analyze_take") as mock:
        mock.return_value.execute.return_value = analysis
        runner.invoke(
            app,
            ["tempo", "analyze", str(wav), "--out", str(tmp_path / "b.json"), "--md", str(md)],
        )

    assert "silent" in md.read_text().lower()


def test_tempo_analyze_duration_mismatch_warning_in_md(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")
    md = tmp_path / "report.md"

    track_a = TrackSummary("bass.wav", RATE, 16.0, -6.0, -20.0, 0.1, 15.9)
    track_b = TrackSummary("drums.wav", RATE, 17.5, -6.0, -20.0, 0.1, 17.4)
    beats = _beats()
    analysis = TakeAnalysis([track_a, track_b], beats, 120.0, [(0.5, 120.0)], 2.0, [])

    with patch("infamous_audio.cli.container.analyze_take") as mock:
        mock.return_value.execute.return_value = analysis
        runner.invoke(
            app,
            ["tempo", "analyze", str(wav), "--out", str(tmp_path / "b.json"), "--md", str(md)],
        )

    assert "duration" in md.read_text().lower()


# ---------------------------------------------------------------------------
# tempo compare
# ---------------------------------------------------------------------------


def test_tempo_compare(tmp_path: Path) -> None:
    mix = tmp_path / "mix.mp3"
    wav = tmp_path / "bass.wav"
    mix.write_bytes(b"ID3")
    wav.write_bytes(b"RIFF")

    matches = [
        SpeedMatch("true speed", 1.0, 0.8, 0.0),
        SpeedMatch("tracks played as 44.1 kHz", 1.088, 0.1, 0.0),
    ]
    with patch("infamous_audio.cli.container.compare_speed") as mock:
        mock.return_value.execute.return_value = matches
        result = runner.invoke(app, ["tempo", "compare", str(mix), str(wav)])

    assert result.exit_code == 0
    assert "same take" in result.output


# ---------------------------------------------------------------------------
# tempo verify
# ---------------------------------------------------------------------------


def test_tempo_verify(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")

    with patch("infamous_audio.cli.container.verify_grid") as mock:
        mock.return_value.execute.return_value = _grid_fit()
        result = runner.invoke(app, ["tempo", "verify", str(wav), "--bpm", "120"])

    assert result.exit_code == 0
    assert "BPM" in result.output


# ---------------------------------------------------------------------------
# tempo warp
# ---------------------------------------------------------------------------


def test_tempo_warp(tmp_path: Path) -> None:
    beats_path = tmp_path / "beats.json"
    wav = tmp_path / "bass.wav"
    beats_path.write_text("{}")
    wav.write_bytes(b"RIFF")

    with patch("infamous_audio.cli.container.warp_take") as mock:
        mock.return_value.execute.return_value = _warp_result()
        result = runner.invoke(
            app,
            [
                "tempo",
                "warp",
                str(beats_path),
                str(wav),
                "--outdir",
                str(tmp_path / "out"),
                "--bpm",
                "120",
            ],
        )

    assert result.exit_code == 0


def test_tempo_warp_bad_stereo_pair(tmp_path: Path) -> None:
    beats_path = tmp_path / "beats.json"
    wav = tmp_path / "bass.wav"
    beats_path.write_text("{}")
    wav.write_bytes(b"RIFF")

    result = runner.invoke(
        app,
        ["tempo", "warp", str(beats_path), str(wav), "--outdir", str(tmp_path), "--stereo", "bad"],
    )
    assert result.exit_code != 0


# ---------------------------------------------------------------------------
# tempo midi
# ---------------------------------------------------------------------------


def test_tempo_midi(tmp_path: Path) -> None:
    beats_path = tmp_path / "beats.json"
    beats_path.write_text("{}")

    from infamous_audio.domain.tempo_map import build_tempo_map

    tm = build_tempo_map(_beats().times, 1, 4)
    with patch("infamous_audio.cli.container.export_tempo_map") as mock:
        mock.return_value.execute.return_value = tm
        result = runner.invoke(
            app, ["tempo", "midi", str(beats_path), "--out", str(tmp_path / "out.mid")]
        )

    assert result.exit_code == 0


# ---------------------------------------------------------------------------
# drums to-midi
# ---------------------------------------------------------------------------


def test_drums_to_midi(tmp_path: Path) -> None:
    wav = tmp_path / "drums.wav"
    wav.write_bytes(b"RIFF")

    with (
        patch("infamous_audio.cli.container.transcribe_drums") as mock_td,
        patch("infamous_audio.cli.container.drum_mapper") as mock_dm,
    ):
        mock_td.return_value.execute.return_value = _drum_result()
        mock_dm.return_value = _drum_result().mapper
        result = runner.invoke(
            app,
            [
                "drums",
                "to-midi",
                str(wav),
                "--bpm",
                "120",
                "--first-beat",
                "0.5",
                "--out",
                str(tmp_path / "drums.mid"),
            ],
        )

    assert result.exit_code == 0


# ---------------------------------------------------------------------------
# bass to-midi
# ---------------------------------------------------------------------------


def test_bass_to_midi(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")

    with patch("infamous_audio.cli.container.transcribe_bass") as mock:
        mock.return_value.execute.return_value = _bass_result()
        result = runner.invoke(
            app,
            ["bass", "to-midi", str(wav), "--bpm", "120", "--out", str(tmp_path / "bass.mid")],
        )

    assert result.exit_code == 0


# ---------------------------------------------------------------------------
# Error handling (_run with AudioWorkflowError)
# ---------------------------------------------------------------------------


def test_audio_workflow_error_exits_with_code_1(tmp_path: Path) -> None:
    wav = tmp_path / "bass.wav"
    wav.write_bytes(b"RIFF")

    from infamous_audio.domain.errors import AudioWorkflowError

    with patch("infamous_audio.cli.container.verify_grid") as mock:
        mock.return_value.execute.side_effect = AudioWorkflowError("test error")
        result = runner.invoke(app, ["tempo", "verify", str(wav), "--bpm", "120"])

    assert result.exit_code == 1


def test_tempo_warp_passes_pitch(tmp_path: Path) -> None:
    beats_path, wav = tmp_path / "beats.json", tmp_path / "bass.wav"
    beats_path.write_text("{}")
    wav.write_bytes(b"RIFF")
    with patch("infamous_audio.cli.container.warp_take") as mock:
        mock.return_value.execute.return_value = _warp_result()
        result = runner.invoke(
            app,
            [
                "tempo",
                "warp",
                str(beats_path),
                str(wav),
                "--outdir",
                str(tmp_path / "out"),
                "--bpm",
                "120",
                "--semitones",
                "2",
                "--cents",
                "15",
            ],
        )
    assert result.exit_code == 0
    kwargs = mock.return_value.execute.call_args.kwargs
    assert kwargs["pitch"] == Pitch(2, 15)
    assert kwargs["keep_tempo"] is False


def test_tempo_warp_keep_tempo_flag(tmp_path: Path) -> None:
    beats_path, wav = tmp_path / "beats.json", tmp_path / "bass.wav"
    beats_path.write_text("{}")
    wav.write_bytes(b"RIFF")
    with patch("infamous_audio.cli.container.warp_take") as mock:
        mock.return_value.execute.return_value = _warp_result()
        result = runner.invoke(
            app,
            [
                "tempo",
                "warp",
                str(beats_path),
                str(wav),
                "--outdir",
                str(tmp_path / "out"),
                "--keep-tempo",
                "--semitones",
                "-1",
            ],
        )
    assert result.exit_code == 0
    kwargs = mock.return_value.execute.call_args.kwargs
    assert kwargs["keep_tempo"] is True
    assert kwargs["pitch"] == Pitch(-1, 0)


def test_tempo_warp_pitch_out_of_range_exits_1(tmp_path: Path) -> None:
    beats_path, wav = tmp_path / "beats.json", tmp_path / "bass.wav"
    beats_path.write_text("{}")
    wav.write_bytes(b"RIFF")
    with patch("infamous_audio.cli.container.warp_take"):
        result = runner.invoke(
            app,
            [
                "tempo",
                "warp",
                str(beats_path),
                str(wav),
                "--outdir",
                str(tmp_path / "out"),
                "--semitones",
                "13",
            ],
        )
    assert result.exit_code == 1
