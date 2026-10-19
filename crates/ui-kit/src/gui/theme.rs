//! Installing the shipped themes and switching them at runtime.

use std::path::PathBuf;

use vizia_core::prelude::*;

use crate::theme::{ThemeId, widgets_css};

/// Adds the widget rules, both token sets and the optional user stylesheet, and registers the
/// bundled Inter weights, then activates `theme`.
///
/// Both token sets are always loaded; the active one is chosen by a class on the window root, so
/// switching never has to remove a stylesheet. `user_css` is loaded last and can redefine tokens or
/// restyle any `ui-` class; it is read from disk, so the composition root can bind any key (say F5
/// in a debug build) to [`ThemeEvent::Reload`] to pick up edits — the kit itself binds no keys.
///
/// A `user_css` path that fails to load is ignored: nothing is logged (U14) and no error is
/// returned — the composition root should pass a path it has verified.
pub fn install(cx: &mut Context, theme: ThemeId, user_css: Option<PathBuf>) {
    super::fonts::register(cx);
    for id in ThemeId::ALL {
        cx.add_stylesheet(id.tokens()).ok();
    }
    cx.add_stylesheet(widgets_css()).ok();
    if let Some(path) = user_css {
        cx.add_stylesheet(path).ok();
    }
    activate(cx, theme);
    ThemeManager { active: theme }.build(cx);
}

/// Puts exactly the class of `theme` on the window root.
///
/// `Context::toggle_class` silently does nothing on an entity without a class list, and the root
/// has none, so this goes through an `EventContext`, which creates the list.
fn activate(cx: &mut Context, theme: ThemeId) {
    cx.with_current(Entity::root(), |cx| {
        let mut cx = EventContext::new(cx);
        for id in ThemeId::ALL {
            cx.toggle_class(id.class(), id == theme);
        }
    });
}

/// Events understood by the [`ThemeManager`] model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeEvent {
    /// Switch to another shipped theme.
    Select(ThemeId),
    /// Re-read the file-backed stylesheets.
    Reload,
}

/// The model that owns the active theme; emit [`ThemeEvent`]s to it.
pub struct ThemeManager {
    active: ThemeId,
}

impl ThemeManager {
    /// The active theme.
    pub fn active(&self) -> ThemeId {
        self.active
    }
}

impl Model for ThemeManager {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|e: &ThemeEvent, _| match e {
            ThemeEvent::Select(theme) => {
                self.active = *theme;
                cx.with_current(Entity::root(), |cx| {
                    for id in ThemeId::ALL {
                        cx.toggle_class(id.class(), id == *theme);
                    }
                });
            }
            ThemeEvent::Reload => {
                cx.reload_styles().ok();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::testing::Harness;

    const PROBE: &str = ".probe { background-color: var(--ui-surface); }";

    fn probe_colour(harness: &mut Harness, probe: Entity) -> Color {
        harness.backend.process_style_updates();
        harness
            .cx()
            .with_current(probe, |cx| EventContext::new(cx).background_color())
    }

    #[test]
    fn the_root_class_selects_which_token_set_a_widget_sees() {
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, None);
        harness.cx().add_stylesheet(PROBE).unwrap();
        let probe = Element::new(harness.cx()).class("probe").entity();
        assert_eq!(
            probe_colour(&mut harness, probe),
            Color::rgb(0x1b, 0x1d, 0x21)
        );
        harness.send(Entity::root(), ThemeEvent::Select(ThemeId::Light));
        assert_eq!(
            probe_colour(&mut harness, probe),
            Color::rgb(0xf4, 0xf5, 0xf7)
        );
    }

    #[test]
    fn a_user_stylesheet_loads_last_and_wins() {
        let dir = std::env::temp_dir().join(format!("ui-kit-theme-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user.css");
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #123456; }").unwrap();
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, Some(path));
        harness.cx().add_stylesheet(PROBE).unwrap();
        let probe = Element::new(harness.cx()).class("probe").entity();
        let colour = probe_colour(&mut harness, probe);
        assert_eq!(colour, Color::rgb(0x12, 0x34, 0x56));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reload_picks_up_edits_to_the_user_stylesheet() {
        let dir = std::env::temp_dir().join(format!("ui-kit-reload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user.css");
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #123456; }").unwrap();
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, Some(path.clone()));
        harness.cx().add_stylesheet(PROBE).unwrap();
        let probe = Element::new(harness.cx()).class("probe").entity();
        assert_eq!(
            probe_colour(&mut harness, probe),
            Color::rgb(0x12, 0x34, 0x56)
        );
        // Edit the file on disk; nothing changes until the theme is reloaded.
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #654321; }").unwrap();
        harness.send(Entity::root(), ThemeEvent::Reload);
        assert_eq!(
            probe_colour(&mut harness, probe),
            Color::rgb(0x65, 0x43, 0x21)
        );
        std::fs::remove_dir_all(dir).ok();
    }
}
