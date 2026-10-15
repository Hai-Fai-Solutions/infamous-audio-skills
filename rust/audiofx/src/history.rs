use crate::types::CompressorParams;

#[derive(Debug, Clone)]
pub enum HistoryEntry {
    PresetApplied { preset_name: String, params: CompressorParams },
    ManualTweak { changed_keys: Vec<String>, params: CompressorParams },
}

#[derive(Debug, Clone)]
pub struct PluginHistory {
    entries: Vec<HistoryEntry>,
}

impl PluginHistory {
    pub fn new() -> Self {
        PluginHistory { entries: Vec::new() }
    }

    pub fn push_preset(&mut self, name: &str, params: CompressorParams) {
        self.entries.push(HistoryEntry::PresetApplied {
            preset_name: name.to_string(),
            params,
        });
    }

    pub fn push_tweak(&mut self, changed: Vec<String>, params: CompressorParams) {
        self.entries.push(HistoryEntry::ManualTweak {
            changed_keys: changed,
            params,
        });
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// Returns the params at `index` and the full entry for context.
    pub fn revert_to(&self, index: usize) -> Option<(&CompressorParams, &HistoryEntry)> {
        self.entries.get(index).map(|entry| match entry {
            HistoryEntry::PresetApplied { params, .. } => (params, entry),
            HistoryEntry::ManualTweak { params, .. } => (params, entry),
        })
    }
}

impl Default for PluginHistory {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::CompressorModel;

    fn dummy_params() -> CompressorParams {
        CompressorParams {
            model: CompressorModel::Vca,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 6.0,
            wet_pct: 100.0,
        }
    }

    #[test]
    fn new_history_is_empty() {
        let h = PluginHistory::new();
        assert!(h.entries().is_empty());
    }

    #[test]
    fn push_preset_adds_entry() {
        let mut h = PluginHistory::new();
        h.push_preset("Drums", dummy_params());
        assert_eq!(h.entries().len(), 1);
        assert!(matches!(&h.entries()[0], HistoryEntry::PresetApplied { .. }));
    }

    #[test]
    fn push_tweak_adds_entry() {
        let mut h = PluginHistory::new();
        h.push_tweak(vec!["threshold_db".to_string()], dummy_params());
        assert!(matches!(&h.entries()[0], HistoryEntry::ManualTweak { .. }));
    }

    #[test]
    fn revert_to_returns_params_and_entry() {
        let mut h = PluginHistory::new();
        let params = dummy_params();
        h.push_preset("Bass", params.clone());
        let (ret_params, entry) = h.revert_to(0).unwrap();
        assert_eq!(ret_params, &params);
        assert!(matches!(entry, HistoryEntry::PresetApplied { .. }));
    }

    #[test]
    fn revert_to_out_of_bounds_returns_none() {
        let h = PluginHistory::new();
        assert!(h.revert_to(0).is_none());
        assert!(h.revert_to(99).is_none());
    }
}
