//! Which appearance each part of the window is drawn in (`appearance.colorsPerSystemAppearance`).
//!
//! The window is light, dark or as the system is, as the theme's choice says (`app::suite`). Font View and Edit View
//! content follow it too, unless Settings › Appearance › Always use Light Mode keeps them
//! light under a dark window; then the view is shown in a light [`ThemeScope`] of the theme chosen for light, and the
//! canvas takes the light colour set. The window chrome, panels and sidebars stay in the window's mode, and so does what
//! opens over such a view as a layer of its own ([`in_window`]); the two value lists in the rows of Font View, in the
//! window without places, take the view's.

use std::sync::Arc;

use craft::theme::{Mode, ModeChoice, ThemeDef};
use craft::ui::list::CommandHighlight;
use craft::ui::runtime::env::{Env, RootEnv, ThemeScope};
use egui::{Id, Ui, UiBuilder};
use glyphcraft_engine::settings::UserSettings;

use crate::dialogs::windows;
use crate::places::theme;

/// Always use Light Mode for Font View.
pub const FONT_VIEW_LIGHT: &str = "appearance.alwaysLightModeFontView";
/// Always use Light Mode for Edit View.
pub const EDIT_VIEW_LIGHT: &str = "appearance.alwaysLightModeEditView";

/// The root of a window until its first frame: GlyphCraft's own look, light or dark as the system is.
pub fn root() -> RootEnv {
    let mut root = RootEnv::new().mode(ModeChoice::System);
    // The row of a menu under the pointer has a pale ground, as rows have elsewhere. On craft's accent the shortcut keeps
    // the ink it has at rest and can't be read.
    root.values.set(CommandHighlight::Hover);
    match theme::own() {
        Some(own) => root.library_theme(Arc::clone(&own.def)),
        None => root,
    }
}

/// Whether `root` draws dark on `ctx`'s pass. `Suite::frame` gave it the mode its theme is drawn in.
pub fn system_dark(root: &RootEnv, ctx: &egui::Context) -> bool {
    root.resolved(ctx).mode == Mode::Dark
}

/// Runs `add` in the look of the window where `ui` is in a view that is kept light under a dark window; elsewhere in `ui`
/// itself. craft hands the theme of a `Ui` on to every layer opened from it, so what opens a menu, a popover or a dialog
/// opens it in here: only the paper and what is drawn on it is light. `opener` is an id of the thing that opens, one per
/// opener in a pass. `add` may draw nothing into the `Ui` it gets but what has a layer of its own. What opens has the whole
/// window ([`windows::own_room`]).
pub fn in_window<R>(ui: &mut Ui, opener: Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    if Env::of(ui).view().mode() == Env::of_root(&ctx).view().mode() {
        return windows::own_room(ui, add);
    }
    let mut builder = UiBuilder::new().layer_id(ui.layer_id()).max_rect(ui.max_rect());
    if ui.is_sizing_pass() {
        builder = builder.sizing_pass();
    }
    if !ui.is_enabled() {
        builder = builder.disabled();
    }
    // A `Ui` with no parent has the values of the window's root.
    let mut window = Ui::new(ctx, Id::unique(("appearance.in window", opener)), builder);
    window.set_clip_rect(ui.clip_rect());
    add(&mut window)
}

/// The appearance of the window and of the two document views.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Appearance {
    /// The window is drawn dark.
    pub dark: bool,
    /// Always use Light Mode for Font View.
    pub font_view_light: bool,
    /// Always use Light Mode for Edit View.
    pub edit_view_light: bool,
    /// The theme a view kept light is drawn in; without one, the window's.
    light: Option<Arc<ThemeDef>>,
}

impl Appearance {
    /// The appearance under `settings` while the window is dark when `dark`, with `light` the theme of what is drawn light.
    pub fn of(settings: &UserSettings, dark: bool, light: Option<Arc<ThemeDef>>) -> Appearance {
        let on = |id: &str| settings.get_bool(id).unwrap_or(false);
        Appearance { dark, font_view_light: on(FONT_VIEW_LIGHT), edit_view_light: on(EDIT_VIEW_LIGHT), light }
    }

    /// Whether Edit View's content, the canvas, is drawn dark: the colour set it takes.
    pub fn edit_view_dark(&self) -> bool {
        self.dark && !self.edit_view_light
    }

    /// Whether Font View's content is drawn dark.
    pub fn font_view_dark(&self) -> bool {
        self.dark && !self.font_view_light
    }

    /// The scope Font View's content is shown in: light while it is kept light under a dark window, else none.
    pub fn font_view_scope(&self) -> Option<ThemeScope> {
        (self.dark && self.font_view_light).then(|| self.light())
    }

    /// The scope Edit View's content is shown in: light while it is kept light under a dark window, else none.
    pub fn edit_view_scope(&self) -> Option<ThemeScope> {
        (self.dark && self.edit_view_light).then(|| self.light())
    }

    fn light(&self) -> ThemeScope {
        let scope = ThemeScope::new().mode(Mode::Light);
        match &self.light {
            Some(def) => scope.theme(Arc::clone(def)),
            None => scope,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::theme::{contrast_ratio, over};
    use craft::ui::contract::ShowContainer as _;
    use craft::ui::layout_components::Stack;
    use craft::ui::testing::Frames;
    use egui::{Rect, Sense, vec2};
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::*;
    use crate::app::{APP, GlyphCraftApp, Msg};
    use crate::canvas::tokens::Tokens;
    use crate::places::kit::panel;
    use crate::places::tokens::{DARK, LIGHT, Look};

    /// The shortcut of the marked row of a menu reads on the ground of the row, light and dark.
    #[test]
    fn the_shortcut_of_the_marked_row_of_a_menu_can_be_read() {
        for mode in [ModeChoice::Light, ModeChoice::Dark] {
            let mut frames = Frames::new();
            frames.root(root().mode(mode));
            let mut contrast = 0.0;
            frames.frame(Vec::new(), |ui| {
                assert_eq!(Env::of(ui).get::<CommandHighlight>(), CommandHighlight::Hover);
                let colors = &Env::of(ui).tokens.color;
                contrast = contrast_ratio(colors.text.muted, over(colors.state.hover, colors.surface.panel));
            });
            assert!(contrast >= 4.5, "{mode:?}: {contrast}");
        }
    }

    /// Only the paper of a view kept light is light, and what is drawn on it: a popover and a dialog opened from it are as
    /// dark as the window, and so is what they open in turn.
    #[test]
    fn what_opens_over_a_light_view_keeps_the_mode_of_the_window() {
        let scope = Appearance { dark: true, edit_view_light: true, ..Appearance::default() }.edit_view_scope().unwrap();
        for dialog in [false, true] {
            let mut frames = Frames::new();
            frames.root(root().mode(ModeChoice::Dark));
            let (mut paper, mut opened) = (None, None);
            for _ in 0..4 {
                frames.frame(Vec::new(), |ui| {
                    let _ = Stack::new().fill().theme(scope.clone()).show(ui, |ui, _| {
                        paper = Some(Look::of(ui).dark);
                        if dialog {
                            let _ = crate::places::glyphs::dialog::show(ui, "tests.over a light view", "Dialog", 200.0, |ui| {
                                opened = Some((Look::of(ui).dark, in_window(ui, Id::unique("tests.inner"), |ui| Look::of(ui).dark)));
                            });
                            return;
                        }
                        let at = Rect::from_min_size(ui.max_rect().min, vec2(40.0, 20.0));
                        let opener = ui.interact(at, Id::unique("tests.opener"), Sense::click());
                        panel::open(ui, &opener);
                        let _ = panel::popover(ui, &opener, "Popover", 120.0, |ui| opened = Some((Look::of(ui).dark, true)));
                    });
                });
            }
            assert_eq!(paper, Some(false), "the paper is light");
            assert_eq!(opened, Some((true, true)), "dialog: {dialog}");
        }
    }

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
