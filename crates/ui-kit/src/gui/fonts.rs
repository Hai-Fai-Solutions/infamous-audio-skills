//! The bundled typeface: Inter (SIL Open Font License 1.1), embedded so every platform lays text
//! out with the same widths. The cost of that determinism is permanent: the two `include_bytes!`
//! add 831 384 bytes (≈812 KiB) to every `gui` build of this crate.

use vizia_core::prelude::*;

/// Inter Regular.
pub const REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
/// Inter SemiBold.
pub const SEMI_BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");

/// Registers both weights with the context.
pub fn register(cx: &mut Context) {
    cx.add_font_mem(REGULAR);
    cx.add_font_mem(SEMI_BOLD);
}

#[cfg(test)]
mod tests {
    use super::*;
    use vizia_core::vg;

    fn is_truetype(bytes: &[u8]) -> bool {
        bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) || bytes.starts_with(b"true")
    }

    #[test]
    fn both_weights_are_embedded_truetype_fonts() {
        assert!(is_truetype(REGULAR));
        assert!(is_truetype(SEMI_BOLD));
        assert!(REGULAR.len() > 20_000 && SEMI_BOLD.len() > 20_000);

        // `Context::add_font_mem` does `new_from_data(..).unwrap()`, so a body Skia cannot parse
        // panics the app at startup: parse both bytes exactly the way `register` will, then pin
        // the family the stylesheet asks for and each file's real weight, so a corrupted body or
        // a copy-pasted const cannot silently reintroduce the platform fonts.
        let mgr = vg::FontMgr::default();
        let regular = mgr
            .new_from_data(REGULAR, None)
            .expect("Inter-Regular.ttf must parse as a font");
        let semibold = mgr
            .new_from_data(SEMI_BOLD, None)
            .expect("Inter-SemiBold.ttf must parse as a font");

        assert_eq!(regular.family_name(), "Inter");
        assert_eq!(semibold.family_name(), "Inter");
        assert_eq!(
            regular.font_style().weight(),
            vg::font_style::Weight::NORMAL
        );
        assert_eq!(
            semibold.font_style().weight(),
            vg::font_style::Weight::SEMI_BOLD
        );
    }
}
