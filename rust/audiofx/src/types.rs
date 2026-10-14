#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "wasm", derive(serde::Serialize, serde::Deserialize))]
pub struct AudioBuffer {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "wasm", derive(serde::Serialize, serde::Deserialize))]
pub struct CompressorParams {
    pub model: CompressorModel,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
    pub wet_pct: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "wasm", derive(serde::Serialize, serde::Deserialize))]
pub enum CompressorModel {
    Vca,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "wasm", derive(serde::Serialize, serde::Deserialize))]
pub struct SuggestedPreset {
    pub name: String,
    pub params: CompressorParams,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Preset {
    Drums,
    Bass,
    Vocals,
    Guitar,
    Master,
}

impl Preset {
    pub fn params(&self) -> CompressorParams {
        use CompressorModel::Vca;
        match self {
            Preset::Drums => CompressorParams {
                model: Vca,
                threshold_db: -20.0,
                ratio: 4.0,
                attack_ms: 5.0,
                release_ms: 100.0,
                makeup_db: 6.0,
                wet_pct: 100.0,
            },
            Preset::Bass => CompressorParams {
                model: Vca,
                threshold_db: -24.0,
                ratio: 3.0,
                attack_ms: 30.0,
                release_ms: 150.0,
                makeup_db: 4.0,
                wet_pct: 100.0,
            },
            Preset::Vocals => CompressorParams {
                model: Vca,
                threshold_db: -18.0,
                ratio: 3.5,
                attack_ms: 10.0,
                release_ms: 100.0,
                makeup_db: 5.0,
                wet_pct: 100.0,
            },
            Preset::Guitar => CompressorParams {
                model: Vca,
                threshold_db: -22.0,
                ratio: 3.0,
                attack_ms: 15.0,
                release_ms: 200.0,
                makeup_db: 4.0,
                wet_pct: 100.0,
            },
            Preset::Master => CompressorParams {
                model: Vca,
                threshold_db: -16.0,
                ratio: 2.0,
                attack_ms: 25.0,
                release_ms: 300.0,
                makeup_db: 3.0,
                wet_pct: 100.0,
            },
        }
    }
}
