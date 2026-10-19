//! Layout helpers: they attach classes and nothing else; spacing lives in the stylesheet.
//! The one exception is [`spacer`], which is invisible and sizes itself with layout
//! modifiers, so that it needs no rule in the stylesheet.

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

/// An invisible element that takes all the space its stack leaves over.
///
/// The spacer grows along the main axis of its parent (flex-grow 1) and fills the cross
/// axis, so in a row it pushes what follows it to the far end, and in a column it pushes
/// what follows it to the bottom.
///
/// It is sized with layout modifiers rather than with a class, so `widgets.css` stays
/// untouched and no theme rule is needed. It is not hoverable and not focusable, and it
/// carries no accessibility role: a purely visual gap must not be a mouse or keyboard
/// target, and assistive technology must not announce it.
pub fn spacer(cx: &mut Context) -> Handle<'_, Element> {
    Element::new(cx)
        .width(Stretch(1.0))
        .height(Stretch(1.0))
        .hoverable(false)
        .focusable(false)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::gui::testing::Harness;
    use vizia_core::backend::IntoNode;

    /// A stylesheet that sizes a bare element to its content.
    ///
    /// It stands in for the stylesheet a real application brings: without it the layout
    /// would size an unsized element to fill its parent, and a test could not tell a
    /// spacer's own sizing from that default.
    const AUTO_SIZED_ELEMENTS: &str = "element { width: auto; height: auto; }";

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

    #[test]
    fn a_spacer_stretches_on_both_axes() {
        let mut harness = Harness::new();
        harness
            .cx()
            .add_stylesheet(AUTO_SIZED_ELEMENTS)
            .expect("the test stylesheet parses");

        let spacer_ref = Rc::new(Cell::new(Entity::null()));
        let capture = spacer_ref.clone();
        let stack_entity = {
            let stack = column(harness.cx(), move |cx| {
                capture.set(spacer(cx).entity());
            })
            .width(Pixels(400.0))
            .height(Pixels(300.0));
            stack.entity()
        };

        harness.backend.process_style_updates();
        harness.backend.process_visual_updates();

        let stack_bounds = harness.backend.cache().get_bounds(stack_entity);
        assert!(
            (stack_bounds.w - 400.0).abs() < 0.5 && (stack_bounds.h - 300.0).abs() < 0.5,
            "the stack is the box the spacer fills: {stack_bounds:?}"
        );

        let bounds = harness.backend.cache().get_bounds(spacer_ref.get());
        assert!(
            (bounds.w - 400.0).abs() < 0.5,
            "the spacer takes the width its stack leaves over: {bounds:?}"
        );
        assert!(
            (bounds.h - 300.0).abs() < 0.5,
            "the spacer takes the height its stack leaves over: {bounds:?}"
        );
    }

    #[test]
    fn a_spacer_is_not_hoverable_or_focusable() {
        let mut harness = Harness::new();

        let control = Rc::new(Cell::new(Entity::null()));
        let control_capture = control.clone();
        let spacer_ref = Rc::new(Cell::new(Entity::null()));
        let spacer_capture = spacer_ref.clone();
        let target = Rc::new(Cell::new(Entity::null()));
        let target_capture = target.clone();
        let row_entity = {
            let row = row(harness.cx(), move |cx| {
                control_capture.set(
                    Element::new(cx)
                        .width(Pixels(100.0))
                        .height(Pixels(50.0))
                        .entity(),
                );
                spacer_capture.set(spacer(cx).entity());
                target_capture.set(
                    Element::new(cx)
                        .width(Pixels(20.0))
                        .height(Pixels(20.0))
                        .navigable(true)
                        .entity(),
                );
            })
            .width(Pixels(400.0))
            .height(Pixels(100.0));
            row.entity()
        };

        harness.backend.process_visual_updates();

        let row_bounds = harness.backend.cache().get_bounds(row_entity);
        assert!(
            (row_bounds.w - 400.0).abs() < 0.5 && (row_bounds.h - 100.0).abs() < 0.5,
            "the row is the box the spacer shares: {row_bounds:?}"
        );

        let control_bounds = harness.backend.cache().get_bounds(control.get());
        let spacer_bounds = harness.backend.cache().get_bounds(spacer_ref.get());
        assert!(
            control_bounds.w > 0.0 && spacer_bounds.w > 0.0,
            "the row laid its children out: {control_bounds:?} {spacer_bounds:?}"
        );

        // The control takes the hover; the spacer is passed over.
        harness.move_to(centre(control_bounds).0, centre(control_bounds).1);
        assert_eq!(
            hovered(&mut harness),
            control.get(),
            "the control takes the hover"
        );
        harness.move_to(centre(spacer_bounds).0, centre(spacer_bounds).1);
        assert_ne!(
            hovered(&mut harness),
            spacer_ref.get(),
            "the spacer is not a hover target"
        );

        // The spacer is not a keyboard destination either: its access node offers no
        // focus action, while a navigable view in the same row does.
        assert!(
            access_node(&mut harness, target.get()).supports_action(Action::Focus),
            "a navigable view is a focus target"
        );
        assert!(
            !access_node(&mut harness, spacer_ref.get()).supports_action(Action::Focus),
            "the spacer is not a focus target"
        );
    }

    #[test]
    fn a_row_with_a_spacer_between_two_labels_builds() {
        let mut harness = Harness::new();
        let spacer_ref = Rc::new(Cell::new(Entity::null()));
        let capture = spacer_ref.clone();
        let row_entity = {
            let row = row(harness.cx(), move |cx| {
                Label::new(cx, "left");
                capture.set(spacer(cx).entity());
                Label::new(cx, "right");
            });
            row.entity()
        };

        harness.backend.process_visual_updates();

        let children = children_of(&mut harness, row_entity);
        assert_eq!(
            children.len(),
            3,
            "the row holds two labels and the spacer: {children:?}"
        );
        assert_eq!(
            children[1],
            spacer_ref.get(),
            "the spacer sits between the labels"
        );
    }

    #[test]
    fn a_spacer_has_no_accessibility_role() {
        let mut harness = Harness::new();
        let spacer_ref = Rc::new(Cell::new(Entity::null()));
        let capture = spacer_ref.clone();
        let stack_entity = {
            let stack = column(harness.cx(), move |cx| {
                capture.set(spacer(cx).entity());
            });
            stack.entity()
        };

        // The stack around the spacer is a generic container ...
        assert_eq!(
            access_node(&mut harness, stack_entity).role(),
            Role::GenericContainer,
            "the stack is a generic container"
        );
        // ... the spacer carries no role at all: there is nothing to announce.
        assert_eq!(
            access_node(&mut harness, spacer_ref.get()).role(),
            Role::Unknown,
            "the spacer has no role"
        );
    }

    /// The view the mouse is over.
    fn hovered(harness: &mut Harness) -> Entity {
        EventContext::new_with_current(harness.cx(), Entity::root()).hovered()
    }

    /// The middle of `bounds`, the point the mouse is moved to.
    fn centre(bounds: BoundingBox) -> (f32, f32) {
        (bounds.x + bounds.w / 2.0, bounds.y + bounds.h / 2.0)
    }

    /// The children of `entity`, in tree order.
    fn children_of(harness: &mut Harness, entity: Entity) -> Vec<Entity> {
        let cx = EventContext::new_with_current(harness.cx(), entity);
        let mut children = Vec::new();
        let mut index = 0;
        while let Some(child) = cx.nth_child(index) {
            children.push(child);
            index += 1;
        }
        children
    }

    /// The accesskit node of `entity`.
    ///
    /// The last node carrying the entity's id is the one the accessibility system built:
    /// building a view also pushes a placeholder node for it.
    fn access_node(harness: &mut Harness, entity: Entity) -> accesskit::Node {
        harness.backend.process_tree_updates();
        let nodes: Vec<accesskit::Node> = harness
            .cx()
            .tree_updates
            .iter()
            .flatten()
            .flat_map(|update| update.nodes.iter())
            .filter(|(id, _)| *id == entity.accesskit_id())
            .map(|(_, node)| node.clone())
            .collect();
        nodes
            .last()
            .cloned()
            .expect("the entity has a node in the accessibility tree")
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
