//! The bundled typeface: Inter (SIL Open Font License 1.1), embedded so every platform lays text
//! out with the same widths.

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

    fn is_truetype(bytes: &[u8]) -> bool {
        bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) || bytes.starts_with(b"true")
    }

    #[test]
    fn both_weights_are_embedded_truetype_fonts() {
        assert!(is_truetype(REGULAR));
        assert!(is_truetype(SEMI_BOLD));
        assert!(REGULAR.len() > 20_000 && SEMI_BOLD.len() > 20_000);
    }
}
