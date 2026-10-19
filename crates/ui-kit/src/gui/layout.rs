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
        let root = panel(harness.cx(), "Compressor", |cx| {
            row(cx, |cx| {
                column(cx, |cx| {
                    Label::new(cx, "a");
                });
            });
        })
        .entity();
        // The panel class sits on the nested tree's root; each helper's own class lands
        // exactly once among its descendants.
        assert!(
            has_class(&mut harness, root, "ui-panel"),
            "the panel root carries ui-panel"
        );
        assert_eq!(
            with_class(&mut harness, root, "ui-row").len(),
            1,
            "exactly one ui-row"
        );
        assert_eq!(
            with_class(&mut harness, root, "ui-column").len(),
            1,
            "exactly one ui-column"
        );
    }

    /// Whether `entity` currently carries `class` (what the stylesheet matches on).
    fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
        EventContext::new_with_current(harness.cx(), entity)
            .get_entities_by_class(class)
            .contains(&entity)
    }

    /// Every entity in `entity`'s subtree carrying `class`, in tree order.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }
}
