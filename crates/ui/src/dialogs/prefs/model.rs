//! What the window shows, copied from the app each pass.

use craft::theme::SuiteChoice;
use craft::theme_store::Target;

use super::table::{Page, State};
use crate::app::suite::{self, Suite};
use crate::app::{GlyphCraftApp, tongue};
use crate::dialogs::languages::LanguagesModel;
use crate::dialogs::settings::SharingModel;
use crate::dialogs::settings_appearance::AppearanceModel;
use crate::dialogs::word_lists::WordListsModel;
use crate::shell::extension_manager::{self, IndexesModel};
use crate::shell::settings::{self as settings_state, Group};

pub struct Model {
    pub page: Page,
    /// A font is open: the settings can be edited as text.
    pub has_font: bool,
    pub state: State,
    pub groups: Vec<Group>,
    /// The group the Sample Texts section shows.
    pub group: usize,
    pub languages: LanguagesModel,
    pub word_lists: WordListsModel,
    pub sharing: SharingModel,
    pub indexes: IndexesModel,
    /// The colours as the canvas draws them.
    pub colors: AppearanceModel,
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
        let standard = suite::defaults();
        let own_theme = standard.theme.light.clone();
        let shown = app.suite.as_ref().map_or_else(|| SuiteChoice::default().with_defaults(&standard), Suite::selection);
        let state = State {
            settings: app.session.settings().clone(),
            shown,
            all_apps: settings.draft.target == Target::AllApps,
            own_theme,
            languages: tongue::choices(app.host.i18n(), ""),
        };
        Model {
            page,
            has_font: app.session.active().is_some(),
            state,
            groups: settings_state::groups(&app.session),
            group: settings.group,
            languages: LanguagesModel::of(app, page.id()),
            word_lists: WordListsModel::of(app, page.id()),
            sharing: SharingModel::of(app),
            indexes: extension_manager::indexes_model(app),
            colors: AppearanceModel::of(app),
            conflict: app.suite.as_ref().is_some_and(Suite::conflict),
            failure: app.suite.as_ref().and_then(|suite| suite.failure().map(ToString::to_string)),
            stays_here: Suite::stays_here(&settings.draft),
        }
    }
}
