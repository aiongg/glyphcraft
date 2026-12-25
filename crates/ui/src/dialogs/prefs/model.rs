//! What the window shows, copied from the app each pass.

use craft::theme::SuiteChoice;
use craft::theme_store::Target;
use egui::Color32;

use super::table::{COLOR_ITEMS, Page, State};
use crate::app::models::color::{Rgba8, parse_hex};
use crate::app::suite::{self, Suite};
use crate::app::{GlyphCraftApp, shortcuts, tongue};
use crate::canvas::tokens::color_id;
use crate::dialogs::languages::LanguagesModel;
use crate::dialogs::settings::SharingModel;
use crate::dialogs::word_lists::WordListsModel;
use crate::places::edit::drawing::drawn;
use crate::places::tokens::Look;
use crate::shell::extension_manager::{self, IndexesModel};
use crate::shell::settings::{self as settings_state, Group};

/// The colours of [`COLOR_ITEMS`] as Edit in the window with places draws them, in the light set and in the dark one.
pub struct Colors([[Option<Rgba8>; COLOR_ITEMS.len()]; 2]);

impl Colors {
    fn of(app: &GlyphCraftApp, state: &State) -> Colors {
        let sets = [false, true].map(|dark| {
            let drawn = drawn(&state.settings, app.view.look(dark), COLOR_ITEMS);
            let mut colors = drawn.map(|color| color.map(|c| c.to_srgba_unmultiplied()));
            for ((color, shown), item) in colors.iter_mut().zip(drawn).zip(COLOR_ITEMS) {
                // A chosen colour that Edit draws shows digit by digit: the canvas's own form of a pale one rounds.
                let chosen = state.settings.stored().get(&color_id(item, dark)).and_then(|v| v.as_str()).and_then(parse_hex);
                if let Some(chosen @ [r, g, b, a]) = chosen
                    && shown == Some(Color32::from_rgba_unmultiplied(r, g, b, a))
                {
                    *color = Some(chosen);
                }
            }
            colors
        });
        Colors(sets)
    }

    /// The colour of `item`, in the dark set when `dark`.
    pub fn get(&self, item: &str, dark: bool) -> Option<Rgba8> {
        let Colors([light, dark_set]) = self;
        let set = if dark { dark_set } else { light };
        COLOR_ITEMS.iter().zip(set).find(|(own, _)| **own == item).and_then(|(_, color)| *color)
    }
}

impl State {
    pub fn of(app: &GlyphCraftApp) -> State {
        let settings = &app.view.settings;
        let standard = suite::defaults();
        State {
            settings: app.session.settings().clone(),
            shown: app.suite.as_ref().map_or_else(|| SuiteChoice::default().with_defaults(&standard), Suite::selection),
            all_apps: settings.draft.target == Target::AllApps,
            own_theme: standard.theme.light.clone(),
            languages: tongue::choices(app.host.i18n(), ""),
            new_window: settings.design.unwrap_or(app.places.is_some()),
        }
    }
}

pub struct Model {
    pub page: Page,
    /// A font is open: the settings can be edited as text.
    pub has_font: bool,
    /// The window with places shows.
    pub places: bool,
    pub state: State,
    pub groups: Vec<Group>,
    /// The group the Sample Texts section shows.
    pub group: usize,
    pub languages: LanguagesModel,
    pub word_lists: WordListsModel,
    pub sharing: SharingModel,
    pub indexes: IndexesModel,
    /// What agents may do; `None` in a window that has no agents.
    #[cfg(not(target_arch = "wasm32"))]
    pub agents: Option<super::agents::AgentsModel>,
    pub colors: Colors,
    /// The theme in use, light and dark.
    pub looks: [Look; 2],
    /// A command has a shortcut of the person's own.
    pub own_shortcuts: bool,
    /// The commands that lost their shortcut to a reset just now.
    pub lost_shortcut: Vec<String>,
    /// Another app changed the theme while ours was on its way.
    pub conflict: bool,
    /// Why the theme could not be kept.
    pub failure: Option<String>,
    /// The theme picked for all apps is one only GlyphCraft has.
    pub stays_here: bool,
}

impl Model {
    pub fn of(app: &GlyphCraftApp) -> Model {
        let settings = &app.view.settings;
        let page = Page::of_id(&settings.section).unwrap_or_default();
        let state = State::of(app);
        Model {
            page,
            has_font: app.session.active().is_some(),
            places: app.places.is_some(),
            colors: Colors::of(app, &state),
            looks: [*app.view.look(false), *app.view.look(true)],
            own_shortcuts: shortcuts::overrides(app.catalog.custom()).iter().next().is_some(),
            lost_shortcut: settings.lost_shortcut.clone(),
            state,
            groups: settings_state::groups(&app.session),
            group: settings.group,
            languages: LanguagesModel::of(app, page.id()),
            word_lists: WordListsModel::of(app, page.id()),
            sharing: SharingModel::of(app),
            indexes: extension_manager::indexes_model(app),
            #[cfg(not(target_arch = "wasm32"))]
            agents: app.control.agents.as_ref().map(super::agents::AgentsModel::of),
            conflict: app.suite.as_ref().is_some_and(Suite::conflict),
            failure: app.suite.as_ref().and_then(|suite| suite.failure().map(ToString::to_string)),
            stays_here: Suite::stays_here(&settings.draft),
        }
    }
}
