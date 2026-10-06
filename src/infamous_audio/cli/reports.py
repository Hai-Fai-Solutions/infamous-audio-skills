"""Turning use-case results into the lines a person (or an agent) reads in the terminal."""

from __future__ import annotations

from datetime import date
from pathlib import Path

import numpy as np

from infamous_audio.application.ports import DrumMapper
from infamous_audio.application.tempo import TakeAnalysis, WarpResult
from infamous_audio.application.transcription import BassMidiResult, DrumMidiResult
from infamous_audio.domain.bass import pitch_name
from infamous_audio.domain.beats import GridFit
from infamous_audio.domain.drums.kit import REPORT_ORDER, TOMS, DrumPiece
from infamous_audio.domain.grid import QuantizeReport
from infamous_audio.domain.speed import SpeedMatch
from infamous_audio.domain.tempo_map import TempoMap

MAX_SUSPECTS_LISTED = 20
_SILENT_PEAK_DB = -70.0
_MANY_SUSPECTS_RATIO = 0.15
_TOM_INITIAL = {DrumPiece.FLOOR_TOM: "F", DrumPiece.MID_TOM: "M", DrumPiece.HIGH_TOM: "H"}


def take_analysis(result: TakeAnalysis, beats_path: Path) -> list[str]:
    lines = ["tracks:"]
    for track in result.tracks:
        lines.append(
            f"  {track.name:<28} {track.sample_rate:6d} Hz {track.duration:8.2f}s  "
            f"peak {track.peak_db:6.1f} dBFS  rms {track.rms_db:6.1f} dB  "
            f"active {track.active_from:.1f}-{track.active_to:.1f}s"
        )
    beats = result.beats
    tempos = [tempo for _, tempo in result.window_tempos]
    lines += [
        "",
        f"tempo: median {beats.median_bpm:.2f} BPM (raw estimate {result.tempo_estimate:.1f}), "
        f"{len(beats.times)} beats, {beats.times[0]:.2f}-{beats.times[-1]:.2f}s",
        f"16-beat windows: {min(tempos):.1f}..{max(tempos):.1f} BPM",
        "tempo curve: " + " ".join(f"{tempo:.0f}" for tempo in tempos),
        f"drift vs constant {beats.median_bpm:.2f} BPM grid: max {result.max_drift_ms:.0f} ms",
        f"suspect beat intervals (tracker errors or fills): {len(result.suspects)}",
    ]
    lines += [
        f"   beat {s.beat_index} at {s.time:.2f}s: {s.bpm:.1f} BPM"
        for s in result.suspects[:MAX_SUSPECTS_LISTED]
    ]
    lines.append(f"beats saved to {beats_path}")
    return lines


def _fmt_duration(seconds: float) -> str:
    m, s = divmod(int(seconds), 60)
    return f"{m}:{s:02d}"


def take_analysis_md(result: TakeAnalysis, beats_path: Path) -> str:
    beats = result.beats
    tempos = [tempo for _, tempo in result.window_tempos]
    warnings: list[str] = []

    # --- tracks table ---
    track_rows = []
    durations = {t.duration for t in result.tracks}
    for t in result.tracks:
        if t.peak_db < _SILENT_PEAK_DB:
            warnings.append(f"**{t.name}** appears silent (peak {t.peak_db:.1f} dBFS).")
        track_rows.append(
            f"| {t.name} | {_fmt_duration(t.duration)} | {t.sample_rate:,} Hz "
            f"| {t.peak_db:.1f} dBFS | {t.rms_db:.1f} dB "
            f"| {t.active_from:.1f}–{t.active_to:.1f} s |"
        )
    if len(durations) > 1:
        warnings.append(
            "Track durations differ — these may not be sample-locked. "
            "A shared time map may not apply."
        )

    # --- suspect guidance ---
    n_suspects = len(result.suspects)
    n_beats = len(beats.times)
    if n_suspects == 0:
        suspect_summary = "None — tracker looks clean."
    elif n_suspects / max(n_beats, 1) > _MANY_SUSPECTS_RATIO:
        suspect_summary = (
            f"**{n_suspects}** suspect intervals — unusually high "
            f"({n_suspects / n_beats:.0%} of beats). Consider rerunning with `--bpm-hint`."
        )
        warnings.append(suspect_summary)
    else:
        suspect_summary = (
            f"{n_suspects} suspect intervals — normal level (near fills or ending). "
            "No `--bpm-hint` needed."
        )

    suspect_table = ""
    if result.suspects:
        rows = "\n".join(
            f"| {s.beat_index} | {s.time:.2f} s | {s.bpm:.1f} |"
            for s in result.suspects[:MAX_SUSPECTS_LISTED]
        )
        suspect_table = "\n\n| Beat | Time | BPM |\n|------|------|-----|\n" + rows
        if n_suspects > MAX_SUSPECTS_LISTED:
            suspect_table += f"\n| … | ({n_suspects - MAX_SUSPECTS_LISTED} more not shown) | |"

    # --- assemble ---
    curve = " ".join(f"{t:.0f}" for t in tempos)
    warnings_block = (
        ("\n\n## Warnings\n\n" + "\n".join(f"- {w}" for w in warnings)) if warnings else ""
    )

    return f"""\
# Tempo Analysis — {date.today()}

## Tracks

| File | Duration | Sample Rate | Peak | RMS | Active |
|------|----------|-------------|------|-----|--------|
{chr(10).join(track_rows)}

## Tempo

**Median:** {beats.median_bpm:.2f} BPM · **Raw estimate:** {result.tempo_estimate:.1f} BPM
**Beat count:** {n_beats} · **Span:** {beats.times[0]:.2f}–{beats.times[-1]:.2f} s
**16-beat windows:** {min(tempos):.1f}–{max(tempos):.1f} BPM
**Max drift vs constant grid:** {result.max_drift_ms:.0f} ms

**Tempo curve:** {curve}

## Suspect Intervals

{suspect_summary}{suspect_table}

## Output

Beats saved to `{beats_path}`{warnings_block}
"""


def speed_matches(matches: list[SpeedMatch]) -> list[str]:
    lines = [
        "onset-pattern match between reference and tracks (near 0 = unrelated, >0.5 = same take):"
    ]
    for match in matches:
        verdict = "  <- same take" if match.is_same_take else ""
        lines.append(
            f"  {match.label:<28} corr {match.correlation:.3f}  "
            f"(speed x{match.speed_factor:.4f}, offset {match.offset_seconds:+.2f}s){verdict}"
        )
    return lines


def grid_fit(fit: GridFit, bpm: float) -> list[str]:
    return [
        f"check vs {bpm:.2f} BPM grid: 16-beat tempo {fit.lowest_window_bpm:.1f}..{fit.highest_window_bpm:.1f} BPM; "
        f"beat offset median {fit.median_offset_ms:+.0f} ms, spread (95%) {fit.spread_ms:.0f} ms",
        f"first beat at {fit.first_beat:.3f}s",
    ]


def warp(result: WarpResult, output_dir: Path) -> list[str]:
    time_map = result.time_map
    lines = []
    if result.target_bpm is not None:
        lines.append(
            f"target {result.target_bpm:.2f} BPM, stretch ratio "
            f"{time_map.slowest_ratio:.3f}..{time_map.fastest_ratio:.3f}, "
            f"first beat stays at {time_map.first_beat:.4f}s"
        )
    if not result.pitch.is_zero:
        lines.append(f"pitch {result.pitch.label} ({result.pitch.total_semitones:+g} semitones)")
    lines += [
        f"stereo pair {pair.left}/{pair.right}: L/R correlation "
        f"{pair.correlation_before:.3f} -> {pair.correlation_after:.3f}"
        for pair in result.stereo_pairs
    ]
    lengths = "identical" if result.lengths_identical else "DIFFER"
    lines.append(f"wrote {len(result.outputs)} files to {output_dir}, lengths {lengths}")
    if result.target_bpm is None or result.grid_fit is None:
        return lines
    return lines + grid_fit(result.grid_fit, result.target_bpm)


def tempo_map(result: TempoMap, output: Path) -> list[str]:
    tempos = result.tempos
    clicks = len(result.song.tracks[0].notes)
    return [
        f"wrote {output}: {len(result.song.tempo_changes)} tempo events "
        f"({min(tempos):.1f}..{max(tempos):.1f} BPM), {clicks} click notes",
        f"first detected beat at {result.first_beat:.4f}s sits on quarter {result.pickup_quarters} "
        f"(bar 1 beat {result.pickup_quarters + 1} in 4/4)",
    ]


def _quantize(report: QuantizeReport | None) -> list[str]:
    if report is None:
        return []
    return [
        f"quantized to 16ths: {report.notes} notes; starts moved median {report.median_move_ms:.0f} ms, "
        f"90% < {report.move_within_ms_for_90_percent:.0f} ms; "
        f"audio must move later by {report.audio_shift_ms:.1f} ms"
    ]


def drum_midi(result: DrumMidiResult, output: Path) -> list[str]:
    transcription = result.transcription
    mapper: DrumMapper = result.mapper
    counts = transcription.counts()

    def describe(piece: DrumPiece) -> str:
        gm_note = int(piece)
        target = mapper.note(piece)
        moved = f"->{target}" if target != gm_note else ""
        return f"{piece.label} ({gm_note}{moved}) x{counts[piece]}"

    histogram = np.histogram(transcription.hat_decay_db, bins=np.arange(0, 26, 2))[0]
    toms = " ".join(
        f"{s.time:.1f}s/{_TOM_INITIAL[s.piece]}" for s in transcription.strokes if s.piece in TOMS
    )
    passages = " ".join(
        f"{p.start:.1f}-{p.end:.1f}s({p.strokes})" for p in transcription.closed_hat_passages
    )
    crashes = " ".join(f"{crash.time:.1f}s" for crash in transcription.crashes)
    lines = [
        f"{output.name}: {len(transcription.strokes)} notes -> "
        + ", ".join(describe(piece) for piece in REPORT_ORDER if counts[piece]),
        f"snare pitch ~{transcription.snare_hz:.0f} Hz; tom hits at: {toms or 'none'}",
        f"crashes at: {crashes or 'none'}",
        f"hi-hat slots: {transcription.hat_on_beat_slots} on the beat, "
        f"{transcription.hat_off_beat_slots} on off-beat eighths; beat anchor {transcription.grid.anchor:.4f}s",
        f"hi-hat decay to next stroke, dB (2 dB bins from 0): {histogram}  -> open below 11 dB",
        f"closed-hat passages (3+ strokes in a row): {passages or 'none'}",
    ]
    return lines + _quantize(result.quantize)


def bass_midi(result: BassMidiResult, output: Path, bpm: float) -> list[str]:
    transcription = result.transcription
    counts = transcription.pitch_counts()
    eighth_ms = 60.0 / bpm / 2 * 1e3
    most_used = ", ".join(f"{pitch_name(pitch)} x{count}" for pitch, count in counts.most_common(8))
    lines = [
        f"{output.name}: {len(transcription.notes)} notes, range {pitch_name(min(counts))}-{pitch_name(max(counts))}, "
        f"voiced {100 * transcription.voiced_share:.0f}% of the track",
        f"tuning: {transcription.tuning_cents:+.0f} cents from A=440 "
        f"(spread {transcription.tuning_spread_cents:.0f} cents)",
        f"most used notes: {most_used}",
        f"note length: median {transcription.median_note_seconds * 1e3:.0f} ms (an eighth is {eighth_ms:.0f} ms); "
        f"notes split by a re-attack: {transcription.notes_from_reattacks}",
    ]
    return lines + _quantize(result.quantize)
