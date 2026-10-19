//! Installing the shipped themes and switching them at runtime.

use std::path::PathBuf;

use vizia_core::backend::{BackendContext, WindowDescription};
use vizia_core::prelude::*;

use crate::theme::{ThemeId, widgets_css};

/// Why [`install`] could not set the theme up.
///
/// The kit never logs (U14): a composition root that cannot install the theme gets the
/// reason and decides what to do with it.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    /// The user stylesheet could not be read.
    #[error("cannot read user css {path}: {source}")]
    Read {
        /// The stylesheet that could not be read.
        path: PathBuf,
        /// What the file system said.
        #[source]
        source: std::io::Error,
    },
    /// The stylesheet engine rejected a stylesheet.
    #[error("css rejected: {0}")]
    Css(String),
}

/// Adds the widget rules, both token sets and the optional user stylesheet, registers the
/// bundled Inter weights, marks the window root as a surface and activates `theme`.
///
/// Both token sets are always loaded; the active one is chosen by a class on the window root, so
/// switching never has to remove a stylesheet. `user_css` is loaded last and can redefine tokens or
/// restyle any `ui-` class; it is read from disk, so the composition root can bind any key (say F5
/// in a debug build) to [`ThemeEvent::Reload`] to pick up edits — the kit itself binds no keys.
///
/// The window root gets the class `ui-surface`, which carries the font and the background: a
/// composition root must not have to remember it.
///
/// A `user_css` path that cannot be read is reported as [`ThemeError::Read`] instead of being
/// ignored — a missing stylesheet used to look like an empty one. A stylesheet the engine
/// cannot parse is reported as [`ThemeError::Css`] — it would otherwise take the whole theme
/// with it, silently (the engine check below).
///
/// The user stylesheet is read and checked *before* the window is touched: a rejected
/// stylesheet leaves no half-installed theme behind.
pub fn install(
    cx: &mut Context,
    theme: ThemeId,
    user_css: Option<PathBuf>,
) -> Result<(), ThemeError> {
    let user_css = match user_css {
        Some(path) => {
            // `add_stylesheet` reads the file lazily and drops it silently when the read
            // fails, so a missing stylesheet would look like an empty one. Read it here to
            // report the failure.
            let css = std::fs::read_to_string(&path).map_err(|source| ThemeError::Read {
                path: path.clone(),
                source,
            })?;
            // The engine parses every stylesheet of the window as *one* document, so a user
            // stylesheet it cannot parse takes the shipped theme with it. Ask the engine first.
            if !engine_accepts(&css) {
                return Err(ThemeError::Css(format!(
                    "{} leaves a block open: the stylesheet engine swallows the rules that follow it",
                    path.display()
                )));
            }
            Some(path)
        }
        None => None,
    };

    super::fonts::register(cx);
    for id in ThemeId::ALL {
        cx.add_stylesheet(id.tokens()).map_err(css_error)?;
    }
    cx.add_stylesheet(widgets_css()).map_err(css_error)?;
    if let Some(path) = user_css {
        // The path, not the text: a reload still picks up edits to the file.
        cx.add_stylesheet(path).map_err(css_error)?;
    }
    activate(cx, theme);
    ThemeManager { active: theme }.build(cx);
    Ok(())
}

/// The stylesheet engine's error as a [`ThemeError`].
///
/// Vizia 0.4.0's `Context::add_stylesheet` never fails (its parser drops what it cannot read
/// without a word), so this arm is the kit's promise that an error of the engine is
/// *reported* if the engine ever grows one.
fn css_error(error: std::io::Error) -> ThemeError {
    ThemeError::Css(error.to_string())
}

/// Whether the stylesheet engine accepts `css` together with the shipped stylesheets.
///
/// Vizia 0.4.0's parser recovers from every rule-level error — an unknown property or an
/// invalid selector is skipped — so the engine accepts any text. What it does *not* survive
/// is a block that is never closed: the parser swallows the rules that follow it, and the
/// stylesheets of a window are parsed as one document. A user stylesheet like that would
/// silently take every stylesheet added after it — the theme included — with it.
///
/// The kit asks the engine itself, in a scratch window: a witness stylesheet follows the user
/// stylesheet, and the witness applies unless the user stylesheet swallowed it.
fn engine_accepts(css: &str) -> bool {
    let mut backend = BackendContext::new(Context::default());
    backend.add_main_window(Entity::root(), &WindowDescription::default(), 1.0);
    let cx = backend.context();
    for id in ThemeId::ALL {
        cx.add_stylesheet(id.tokens()).ok();
    }
    cx.add_stylesheet(widgets_css()).ok();
    cx.add_stylesheet(CSS::from_string(css)).ok();
    cx.add_stylesheet(CSS::from_string(WITNESS_CSS)).ok();
    let probe = Element::new(cx).entity();
    backend.process_style_updates();
    let colour = EventContext::new_with_current(backend.context(), probe).background_color();
    colour != Color::CurrentColor
}

/// The witness stylesheet of [`engine_accepts`]: it follows the user stylesheet, so it is
/// applied unless that stylesheet swallowed it. It is not part of the shipped theme — the
/// colour is a probe value, not a theme token — and it matches the element rule, so it
/// needs no class of its own.
const WITNESS_CSS: &str = "element { background-color: #ff0000; }";

/// Puts exactly the class of `theme` on the window root, and the `ui-surface` class with it.
///
/// `Context::toggle_class` silently does nothing on an entity without a class list, and the root
/// has none, so this goes through an `EventContext`, which creates the list.
fn activate(cx: &mut Context, theme: ThemeId) {
    cx.with_current(Entity::root(), |cx| {
        let mut cx = EventContext::new(cx);
        for id in ThemeId::ALL {
            cx.toggle_class(id.class(), id == theme);
        }
        // The surface class carries the font and the background of the window.
        cx.toggle_class("ui-surface", true);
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

    /// Whether `entity` currently carries `class` (what the stylesheet matches on).
    fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
        EventContext::new_with_current(harness.cx(), entity)
            .get_entities_by_class(class)
            .contains(&entity)
    }

    #[test]
    fn the_root_class_selects_which_token_set_a_widget_sees() {
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, None).expect("the theme installs");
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
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("user.css");
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #123456; }").unwrap();
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, Some(path)).expect("the theme installs");
        harness.cx().add_stylesheet(PROBE).unwrap();
        let probe = Element::new(harness.cx()).class("probe").entity();
        let colour = probe_colour(&mut harness, probe);
        assert_eq!(colour, Color::rgb(0x12, 0x34, 0x56));
    }

    #[test]
    fn reload_picks_up_edits_to_the_user_stylesheet() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("user.css");
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #123456; }").unwrap();
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, Some(path.clone())).expect("the theme installs");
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
    }

    #[test]
    fn install_reports_a_missing_user_css_file() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let missing = dir.path().join("not-there.css");
        let mut harness = Harness::new();
        let error = install(harness.cx(), ThemeId::Dark, Some(missing.clone()))
            .expect_err("a user stylesheet that cannot be read is reported");
        assert!(
            matches!(&error, ThemeError::Read { path, .. } if path == &missing),
            "the error names the file that could not be read: {error:?}"
        );
    }

    #[test]
    fn install_reports_css_the_engine_rejects() {
        // The engine's own rejection: a block that is never closed. Vizia parses the
        // stylesheets of a window as one document, and such a block swallows the rules
        // that follow it — the shipped theme included, silently.
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("broken.css");
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #123456;").unwrap();
        let mut harness = Harness::new();
        let error = install(harness.cx(), ThemeId::Dark, Some(path.clone()))
            .expect_err("a stylesheet the engine cannot parse is reported");
        assert!(
            matches!(&error, ThemeError::Css(_)),
            "the error names the stylesheet the engine rejected: {error:?}"
        );

        // The install is atomic: a rejected stylesheet leaves no half-installed theme
        // behind, so the window is still without its theme class.
        assert!(
            !has_class(&mut harness, Entity::root(), ThemeId::Dark.class()),
            "a rejected stylesheet leaves the theme uninstalled"
        );
        assert!(
            !has_class(&mut harness, Entity::root(), "ui-surface"),
            "and no half-installed surface"
        );
    }

    #[test]
    fn a_user_stylesheet_the_engine_accepts_is_installed() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("user.css");
        std::fs::write(&path, ".ui-theme-dark { --ui-surface: #123456; }").unwrap();
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, Some(path)).expect("the theme installs");
        harness.cx().add_stylesheet(PROBE).unwrap();
        let probe = Element::new(harness.cx()).class("probe").entity();
        assert_eq!(
            probe_colour(&mut harness, probe),
            Color::rgb(0x12, 0x34, 0x56),
            "the user stylesheet applies"
        );
    }

    #[test]
    fn install_marks_the_root_as_a_surface() {
        let mut harness = Harness::new();
        install(harness.cx(), ThemeId::Dark, None).expect("the theme installs");
        assert!(
            has_class(&mut harness, Entity::root(), "ui-surface"),
            "the window root carries the surface class: it is what gives the window its \
             font and its background, and a composition root must not have to remember it"
        );
    }
}
