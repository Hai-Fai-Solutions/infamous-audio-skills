//! The bundled typeface: Inter (SIL Open Font License 1.1), embedded so every platform lays text
//! out with the same widths. The cost of that determinism is permanent: the `include_bytes!`
//! adds 411 640 bytes (≈402 KiB) to every `gui` build of this crate.
//!
//! Only the regular weight is embedded: no rule in `widgets.css` asks for a bolder face, so a
//! second weight would cost 419 744 bytes of binary for nothing.

use vizia_core::prelude::*;

/// Inter Regular.
pub const REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

/// Registers the bundled weight with the context.
pub fn register(cx: &mut Context) {
    cx.add_font_mem(REGULAR);
}

#[cfg(test)]
mod tests {
    use super::*;
    use vizia_core::vg;

    fn is_truetype(bytes: &[u8]) -> bool {
        bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) || bytes.starts_with(b"true")
    }

    #[test]
    fn the_regular_weight_is_an_embedded_truetype_font() {
        assert!(is_truetype(REGULAR));
        assert!(REGULAR.len() > 20_000);

        // `Context::add_font_mem` does `new_from_data(..).unwrap()`, so a body Skia cannot parse
        // panics the app at startup: parse the bytes exactly the way `register` will, then pin
        // the family the stylesheet asks for and the file's real weight, so a corrupted body or
        // a copy-pasted const cannot silently reintroduce the platform fonts.
        let mgr = vg::FontMgr::default();
        let regular = mgr
            .new_from_data(REGULAR, None)
            .expect("Inter-Regular.ttf must parse as a font");

        assert_eq!(regular.family_name(), "Inter");
        assert_eq!(
            regular.font_style().weight(),
            vg::font_style::Weight::NORMAL
        );
    }
}
