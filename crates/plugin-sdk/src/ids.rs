//! Identity of the plugins.

/// Prefix of every CLAP plugin id of this project.
pub const CLAP_ID_PREFIX: &str = "com.hai-fai.infamous.";
/// Vendor name reported to hosts.
pub const VENDOR: &str = "Hai-Fai Solutions";
/// Vendor web page.
pub const URL: &str = "https://github.com/Hai-Fai-Solutions/infamous-audio-skills";
/// Support address.
pub const EMAIL: &str = "christian.polzer@gmail.com";

/// The CLAP id `com.hai-fai.infamous.<name>` as a `&'static str` constant.
///
/// ```
/// const ID: &str = infamous_plugin_sdk::clap_id!("compressor");
/// assert_eq!(ID, "com.hai-fai.infamous.compressor");
/// ```
#[macro_export]
macro_rules! clap_id {
    ($name:literal) => {
        concat!("com.hai-fai.infamous.", $name)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_macro_agrees_with_the_prefix_constant() {
        assert_eq!(clap_id!("x"), format!("{CLAP_ID_PREFIX}x"));
    }
}
