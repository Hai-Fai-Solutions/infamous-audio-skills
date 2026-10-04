"""Deciding which drum a hit is, from its spectral shape."""

from __future__ import annotations

import numpy as np

from infamous_audio.domain.drums.hits import BODY, SUB, HitMeasurements
from infamous_audio.domain.drums.kit import DrumPiece

UNCERTAIN_VELOCITY = 35
_UNASSIGNED = 0


def classify_hits(hits: HitMeasurements) -> tuple[np.ndarray, float]:
    """Returns the piece of every hit (as GM note numbers) and the measured snare pitch."""
    kick = _is_kick(hits)
    snare = ~kick & _is_snare(hits)
    snare_hz = float(np.median(hits.body_hz[snare])) if snare.any() else float("nan")

    pieces = np.full(len(hits), _UNASSIGNED)
    pieces[kick] = DrumPiece.KICK
    pieces[snare] = DrumPiece.SNARE
    tonal_drum = _is_tonal_drum(hits)
    for i in range(len(hits)):
        pieces[i] = _refine(pieces[i], hits, i, snare_hz, tonal_drum[i])
    pieces[pieces == _UNASSIGNED] = DrumPiece.UNCERTAIN
    return pieces, snare_hz


def _is_kick(hits: HitMeasurements) -> np.ndarray:
    loud_enough = hits.level[:, SUB] >= np.percentile(hits.level[:, SUB], 90) - 14
    result: np.ndarray = (hits.rise[:, SUB] >= 8) & loud_enough
    return result


def _is_snare(hits: HitMeasurements) -> np.ndarray:
    loud_enough = hits.level[:, BODY] >= np.percentile(hits.level[:, BODY], 90) - 9
    result: np.ndarray = (hits.rise[:, BODY] >= 15) & loud_enough
    return result


def _is_tonal_drum(hits: HitMeasurements) -> np.ndarray:
    rises = np.maximum(hits.rise[:, SUB], hits.rise[:, BODY]) >= 7
    loud_enough = hits.level[:, BODY] >= np.percentile(hits.level[:, BODY], 90) - 16
    result: np.ndarray = rises & loud_enough & (hits.body_db >= 20)
    return result


def _refine(piece: int, hits: HitMeasurements, i: int, snare_hz: float, tonal_drum: bool) -> int:
    """Toms hide among kicks and snares; the pitch of the drum body gives them away."""
    hz = hits.body_hz[i]
    if piece == DrumPiece.KICK:
        tonal_low_body = 75 <= hz < 130 and hits.body_db[i] >= 25
        body_as_loud_as_thump = hits.level[i, BODY] >= hits.level[i, SUB] - 8
        return DrumPiece.FLOOR_TOM if tonal_low_body and body_as_loud_as_thump else piece
    if piece == DrumPiece.SNARE:
        return DrumPiece.MID_TOM if 115 <= hz < snare_hz * 0.85 else piece
    if tonal_drum:
        return _piece_for_pitch(hz, snare_hz)
    return piece


def _piece_for_pitch(hz: float, snare_hz: float) -> DrumPiece:
    if hz < 130:
        return DrumPiece.FLOOR_TOM
    if hz < snare_hz * 0.85:
        return DrumPiece.MID_TOM
    if hz < snare_hz * 1.2:
        return DrumPiece.SNARE
    return DrumPiece.HIGH_TOM


def hit_velocities(hits: HitMeasurements, pieces: np.ndarray) -> np.ndarray:
    """Louder hits get higher velocities, scaled within each family of drums."""
    velocities = np.zeros(len(hits), int)
    families = (
        ((DrumPiece.KICK, DrumPiece.FLOOR_TOM), hits.level[:, SUB]),
        ((DrumPiece.SNARE, DrumPiece.MID_TOM, DrumPiece.HIGH_TOM), hits.level[:, BODY]),
    )
    for members, loudness in families:
        selected = np.isin(pieces, members)
        if selected.any():
            velocities[selected] = _scale(loudness, selected)[selected]
    velocities[pieces == DrumPiece.UNCERTAIN] = UNCERTAIN_VELOCITY
    return velocities


def _scale(loudness: np.ndarray, selected: np.ndarray) -> np.ndarray:
    quiet, loud = np.percentile(loudness[selected], 5), np.percentile(loudness[selected], 95)
    result: np.ndarray = np.clip(
        45 + (loudness - quiet) / (loud - quiet + 1e-9) * 75, 30, 127
    ).astype(int)
    return result
