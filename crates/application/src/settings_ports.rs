//! Port for persisting the user's settings.

use infamous_domain::AppSettings;

use crate::ports::PortError;

/// Writes the settings file. Reading happens once at startup in the composition root.
pub trait SettingsRepository {
    /// Stores `settings` atomically; on error the previous file is untouched.
    fn save(&self, settings: &AppSettings) -> Result<(), PortError>;
}
