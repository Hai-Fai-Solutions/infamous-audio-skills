//! Layout helpers: they attach classes and nothing else; spacing lives in the stylesheet.

use vizia_core::prelude::*;

/// A titled group of controls.
pub fn panel<'a>(
    cx: &'a mut Context,
    title: &str,
    content: impl FnOnce(&mut Context) + 'static,
) -> Handle<'a, VStack> {
    let title = title.to_owned();
    VStack::new(cx, move |cx| {
        Label::new(cx, title)
            .class("ui-panel-title")
            .hoverable(false);
        content(cx);
    })
    .class("ui-panel")
}

/// Children side by side.
pub fn row(cx: &mut Context, content: impl FnOnce(&mut Context) + 'static) -> Handle<'_, HStack> {
    HStack::new(cx, content).class("ui-row")
}

/// Children stacked.
pub fn column(
    cx: &mut Context,
    content: impl FnOnce(&mut Context) + 'static,
) -> Handle<'_, VStack> {
    VStack::new(cx, content).class("ui-column")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::testing::Harness;

    #[test]
    fn helpers_nest() {
        let mut harness = Harness::new();
        panel(harness.cx(), "Compressor", |cx| {
            row(cx, |cx| {
                column(cx, |cx| {
                    Label::new(cx, "a");
                });
            });
        });
    }
}
