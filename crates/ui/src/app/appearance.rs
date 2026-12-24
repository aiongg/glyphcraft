//! Which appearance each part of the window is drawn in (`appearance.colorsPerSystemAppearance`).
//!
//! The window is light, dark or as the system is, as the theme's choice says (`app::suite`). Font View and Edit View
//! content follow it too, unless Settings › Appearance › Always use Light Mode keeps them
//! light under a dark window; then the view is shown in a light [`ThemeScope`] and the canvas takes the light colour
//! set. The window chrome, panels and sidebars stay in the window's mode.

use std::sync::Arc;

use craft::theme::{Mode, ModeChoice};
use craft::ui::runtime::env::{RootEnv, ThemeScope};
use glyphcraft_engine::settings::UserSettings;

use super::suite::Looks;
use crate::places::theme;

/// Always use Light Mode for Font View.
pub const FONT_VIEW_LIGHT: &str = "appearance.alwaysLightModeFontView";
/// Always use Light Mode for Edit View.
pub const EDIT_VIEW_LIGHT: &str = "appearance.alwaysLightModeEditView";

/// The root of a window until its first frame: GlyphCraft's own look, light or dark as the system is.
pub fn root() -> RootEnv {
    let root = RootEnv::new().mode(ModeChoice::System);
    match theme::own() {
        Some(own) => root.library_theme(Arc::clone(&own.def)),
        None => root,
    }
}

/// Whether `root` draws dark on `ctx`'s pass; `looks` are those of its theme. A theme that has only one of the two
/// stays as it is in the other mode.
pub fn system_dark(root: &RootEnv, ctx: &egui::Context, looks: &Looks) -> bool {
    let [light, dark] = looks;
    if root.resolved(ctx).mode == Mode::Dark { dark.dark } else { light.dark }
}

/// The appearance of the window and of the two document views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Appearance {
    /// The window is drawn dark.
    pub dark: bool,
    /// Always use Light Mode for Font View.
    pub font_view_light: bool,
    /// Always use Light Mode for Edit View.
    pub edit_view_light: bool,
}

impl Appearance {
    /// The appearance under `settings` while the window is dark when `dark`.
    pub fn of(settings: &UserSettings, dark: bool) -> Appearance {
        let on = |id: &str| settings.get_bool(id).unwrap_or(false);
        Appearance { dark, font_view_light: on(FONT_VIEW_LIGHT), edit_view_light: on(EDIT_VIEW_LIGHT) }
    }

    /// Whether Edit View's content, the canvas, is drawn dark: the colour set it takes.
    pub fn edit_view_dark(self) -> bool {
        self.dark && !self.edit_view_light
    }

    /// Whether Font View's content is drawn dark.
    pub fn font_view_dark(self) -> bool {
        self.dark && !self.font_view_light
    }

    /// The scope Font View's content is shown in: light while it is kept light under a dark window, else none.
    pub fn font_view_scope(self) -> Option<ThemeScope> {
        (self.dark && self.font_view_light).then(light)
    }

    /// The scope Edit View's content is shown in: light while it is kept light under a dark window, else none.
    pub fn edit_view_scope(self) -> Option<ThemeScope> {
        (self.dark && self.edit_view_light).then(light)
    }
}

fn light() -> ThemeScope {
    ThemeScope::new().mode(Mode::Light)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::*;
    use crate::app::{APP, GlyphCraftApp, Msg};
    use crate::canvas::tokens::Tokens;
    use crate::places::tokens::{DARK, LIGHT};

    fn app() -> GlyphCraftApp {
        GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()))
    }

    fn set(app: &mut GlyphCraftApp, id: &str, value: serde_json::Value) {
        app.run_now(Msg::run("settings.set", json!({ "id": id, "value": value })), false).unwrap();
    }

    /// The canvas takes the dark set under a dark window, and the light set again while Always use Light Mode for
    /// Edit View is on; the window itself stays dark.
    #[test]
    fn always_light_mode_for_edit_view_gives_the_light_canvas_under_a_dark_system() {
        let mut app = app();
        set(&mut app, "appearance.color.cornerNodes.dark", json!("#ff0000"));
        let light = Tokens::in_look(app.session.settings(), &LIGHT);
        let dark = Tokens::in_look(app.session.settings(), &DARK);
        assert_ne!(light.canvas, dark.canvas, "the two sets have different canvas defaults");
        assert_eq!(app.models.canvas_tokens.canvas, light.canvas, "a light window draws the light set");

        app.set_system_dark(true);
        app.drain();
        assert_eq!(app.models.canvas_tokens.canvas, dark.canvas);
        assert_eq!(app.models.canvas_tokens.node_corner, egui::Color32::from_rgb(0xff, 0, 0), "the stored dark color");
        assert!(app.models.appearance.edit_view_scope().is_none() && app.models.appearance.font_view_scope().is_none());

        set(&mut app, EDIT_VIEW_LIGHT, json!(true));
        assert_eq!(app.models.canvas_tokens.canvas, light.canvas, "Edit View is kept light");
        assert_eq!(app.models.canvas_tokens.node_corner, light.node_corner);
        assert!(app.models.appearance.edit_view_scope().is_some(), "the canvas is shown in a light scope");
        assert!(app.models.appearance.font_view_scope().is_none(), "Font View still follows the window");
        assert!(app.view.system_dark, "the window stays dark");

        set(&mut app, FONT_VIEW_LIGHT, json!(true));
        assert!(app.models.appearance.font_view_scope().is_some());
        app.set_system_dark(false);
        app.drain();
        assert!(app.models.appearance.font_view_scope().is_none(), "a light window needs no scope");
        assert_eq!(app.models.canvas_tokens.canvas, light.canvas);
    }
}
