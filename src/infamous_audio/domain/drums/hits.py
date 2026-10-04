"""Finding drum hits in a kit recording and measuring what each one looks like."""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
from scipy.signal import find_peaks

from infamous_audio.domain.signal import MonoSignal
from infamous_audio.domain.spectrum import Spectrogram

# Bands a hit is measured in; the column order of `rise` and `level`.
SUB, BODY, PRESENCE, AIR = range(4)
BAND_EDGES_HZ = ((40, 100), (150, 400), (2000, 5000), (8000, 16000))

MIN_HIT_SPACING_SECONDS = 0.05
BODY_PITCH_RANGE_HZ = (65, 450)  # below 65 Hz is kick and mains hum
BODY_PITCH_WINDOW_SECONDS = 0.12
BODY_PITCH_FFT_SIZE = 8192


@dataclass(frozen=True)
class HitMeasurements:
    times: np.ndarray
    rise: np.ndarray  # dB jump per band at the hit, shape (hits, 4)
    level: np.ndarray  # dB peak per band just after the hit, shape (hits, 4)
    body_hz: np.ndarray  # strongest pitch of the drum body
    body_db: np.ndarray  # how far that pitch stands out from its surroundings

    def __len__(self) -> int:
        return len(self.times)


def detect_hits(spectrogram: Spectrogram) -> np.ndarray:
    """Frames where the whole spectrum gets louder at once, well clear of the noise floor."""
    flux = spectrogram.flux(35, 16000)
    median = np.median(flux)
    spread = np.median(np.abs(flux - median))
    frames: np.ndarray
    frames, _ = find_peaks(
        flux,
        height=median + 5 * spread,
        distance=spectrogram.frames(MIN_HIT_SPACING_SECONDS),
        prominence=4 * spread,
    )
    return frames


def measure_hits(
    spectrogram: Spectrogram, signal: MonoSignal, frames: np.ndarray
) -> HitMeasurements:
    bands = np.stack([spectrogram.band_level_db(low, high) for low, high in BAND_EDGES_HZ])
    before, after = spectrogram.frames(0.03), spectrogram.frames(0.04)
    level = np.array([bands[:, f : f + after].max(axis=1) for f in frames])
    floor = np.array(
        [bands[:, max(0, f - before - 2) : max(1, f - 2)].mean(axis=1) for f in frames]
    )
    body_hz, body_db = _body_pitches(signal, frames * spectrogram.hop)
    return HitMeasurements(
        times=frames * spectrogram.hop / spectrogram.sample_rate,
        rise=level - floor,
        level=level,
        body_hz=body_hz,
        body_db=body_db,
    )


def _body_pitches(signal: MonoSignal, hit_samples: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    frequencies = np.fft.rfftfreq(BODY_PITCH_FFT_SIZE, 1 / signal.sample_rate)
    in_range = (frequencies >= BODY_PITCH_RANGE_HZ[0]) & (frequencies <= BODY_PITCH_RANGE_HZ[1])
    window = int(BODY_PITCH_WINDOW_SECONDS * signal.sample_rate)
    pitch = np.zeros(len(hit_samples))
    prominence = np.zeros(len(hit_samples))
    for i, start in enumerate(hit_samples):
        segment = signal.samples[start : start + window]
        if len(segment) < 256:
            continue
        spectrum = np.abs(np.fft.rfft(segment * np.hanning(len(segment)), BODY_PITCH_FFT_SIZE))[
            in_range
        ]
        peak = np.argmax(spectrum)
        pitch[i] = frequencies[in_range][peak]
        prominence[i] = 20 * np.log10(spectrum[peak] / (np.median(spectrum) + 1e-9))
    return pitch, prominence
