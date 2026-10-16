//! Factory presets of the compressor (the five of v0.11.0).

use infamous_units::{Db, Milliseconds};

use super::CompressorSettings;

/// A named starting point for a kind of material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompressorPreset {
    /// Drums and percussion.
    Drums,
    /// Bass guitar and bass synths.
    Bass,
    /// Vocals.
    Vocals,
    /// Guitars.
    Guitar,
    /// Gentle glue for a full mix.
    Master,
}

impl CompressorPreset {
    /// Every preset, in display order.
    pub const ALL: [Self; 5] = [
        Self::Drums,
        Self::Bass,
        Self::Vocals,
        Self::Guitar,
        Self::Master,
    ];

    /// Lower-case name, as v0.11.0 reported it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Drums => "drums",
            Self::Bass => "bass",
            Self::Vocals => "vocals",
            Self::Guitar => "guitar",
            Self::Master => "master",
        }
    }

    /// The settings of this preset (a fully wet compressor).
    pub fn settings(self) -> CompressorSettings {
        let (threshold, ratio, attack, release, makeup) = match self {
            Self::Drums => (-20.0, 4.0, 5.0, 100.0, 6.0),
            Self::Bass => (-24.0, 3.0, 30.0, 150.0, 4.0),
            Self::Vocals => (-18.0, 3.5, 10.0, 100.0, 5.0),
            Self::Guitar => (-22.0, 3.0, 15.0, 200.0, 4.0),
            Self::Master => (-16.0, 2.0, 25.0, 300.0, 3.0),
        };
        CompressorSettings {
            threshold: Db(threshold),
            ratio,
            attack: Milliseconds(attack),
            release: Milliseconds(release),
            makeup: Db(makeup),
            wet_pct: 100.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_inside_the_ranges() {
        for preset in CompressorPreset::ALL {
            let s = preset.settings();
            assert_eq!(s.clamped(), s, "{}", preset.name());
        }
    }

    #[test]
    fn drums_match_the_v0_11_0_table() {
        let s = CompressorPreset::Drums.settings();
        assert_eq!(s.threshold, Db(-20.0));
        assert_eq!(s.ratio, 4.0);
        assert_eq!(s.attack, Milliseconds(5.0));
        assert_eq!(s.release, Milliseconds(100.0));
        assert_eq!(s.makeup, Db(6.0));
        assert_eq!(s.wet_pct, 100.0);
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = CompressorPreset::ALL.iter().map(|p| p.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CompressorPreset::ALL.len());
    }
}
