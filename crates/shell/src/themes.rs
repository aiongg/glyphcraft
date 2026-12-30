//! 12.2.12 Which theme the window is drawn in. The library of themes and the choice all Craft apps share are craft's
//! (`SuiteFollow`); GlyphCraft's own theme is no file of that library, so where it is chosen is kept in GlyphCraft's
//! settings ([`Stored`]).

use std::collections::HashMap;
use std::sync::Arc;

use craft::theme::{AppDefaults, AppId, Contrast, Mode, ModeChoice, Size, ThemeDef, ThemeId, ThemePair, builtins};
use craft::theme_store::{AppearanceAction, AppearanceDraft, SelectionChange, Target};
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::shell::{Follows, SuiteFollow};
use egui::{Color32, Context};
use glyphcraft_kit::engine::settings::{Reserved, UserSettings};
use glyphcraft_kit::look::LIGHT;
use glyphcraft_kit::theme::{ID, look_of, own, worn};
use glyphcraft_kit::themes::{ThemeAsk, Themes, Tile};
use serde::{Deserialize, Serialize};

/// GlyphCraft's id among the Craft apps.
pub(crate) const APP: &str = "glyphcraft";

/// What the settings keep.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Stored {
    /// GlyphCraft's own theme is chosen for light, and for dark.
    #[serde(skip_serializing_if = "Option::is_none")]
    light: Option<Over>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dark: Option<Over>,
    all_apps: bool,
}

/// The theme the shared choice would show in the place of GlyphCraft's own. When it becomes another one, somebody chose
/// that theme afterwards, in another app or in the question after a theme file was added, and it counts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Over {
    over: Option<ThemeId>,
}

/// What the theme at the root was made of: its id, the library's state, and the accent the person chose.
type Made = (ThemeId, u64, Option<Color32>);

pub(crate) struct ThemeChoice {
    follow: Option<SuiteFollow>,
    app: Option<AppId>,
    worn: Option<(Made, Arc<ThemeDef>)>,
    /// The tiles of the Settings page, and what they were made of.
    tiles: Option<((u64, Option<Color32>, bool), Arc<Vec<Tile>>)>,
}

fn defaults() -> AppDefaults {
    AppDefaults {
        theme: ThemePair::same(ThemeId::parse(ID).unwrap_or_else(|_| ThemeId::suite_default())),
        mode: ModeChoice::System,
        size: Size::Compact,
        sizes: Default::default(),
        set: craft::theme::ComponentSet::Creative,
    }
}

impl ThemeChoice {
    /// The choice in the folder the Craft apps share on this computer.
    pub(crate) fn open(ctx: &Context, shared: bool) -> ThemeChoice {
        let app = AppId::parse(APP).ok();
        let follow = app.clone().filter(|_| shared).map(|app| SuiteFollow::open(ctx, app, defaults()).follows(Follows::Theme));
        ThemeChoice { follow, app, worn: None, tiles: None }
    }

    /// Takes the theme files dropped on the window, to add them.
    pub(crate) fn take_dropped(&mut self, output: &mut FrameOutput) {
        if let Some(follow) = &mut self.follow {
            follow.take_dropped(output);
        }
    }

    /// Carries out what the Settings page asked for.
    pub(crate) fn take_asked(&mut self, ctx: &Context, settings: &mut UserSettings) {
        for ask in glyphcraft_kit::themes::take_asked(ctx) {
            let mut stored = stored(settings);
            let Some(follow) = &mut self.follow else { return };
            match ask {
                ThemeAsk::Pick { id, dark } => {
                    let beneath = beneath(follow, self.app.as_ref());
                    let slot = if dark { &mut stored.dark } else { &mut stored.light };
                    if id == ID {
                        *slot = Some(Over { over: if dark { beneath.1 } else { beneath.0 } });
                    } else if let Ok(id) = ThemeId::parse(&id) {
                        *slot = None;
                        let change = match dark {
                            true => SelectionChange { theme_dark: Some(id), ..Default::default() },
                            false => SelectionChange { theme_light: Some(id), ..Default::default() },
                        };
                        commit(follow, stored.all_apps, change);
                    }
                }
                ThemeAsk::AllApps(on) => {
                    stored.all_apps = on;
                    let shown = follow.selection().theme.clone();
                    let chosen = |id: ThemeId, ours: &Option<Over>| Some(id).filter(|id| ours.is_none() && id.as_str() != ID);
                    let change = SelectionChange {
                        theme_light: chosen(shown.light, &stored.light),
                        theme_dark: chosen(shown.dark, &stored.dark),
                        ..Default::default()
                    };
                    if change != SelectionChange::default() {
                        commit(follow, on, change);
                    }
                }
                ThemeAsk::Add => follow.run(AppearanceAction::Import),
                ThemeAsk::Remove(id) => {
                    if let Ok(id) = ThemeId::parse(&id) {
                        follow.run(AppearanceAction::Remove(id));
                    }
                }
            }
            keep(settings, &stored);
        }
    }

    /// Puts the chosen theme into the frame's `input`, and what the Settings page shows where the page finds it.
    /// `accent` is the color the person chose, if any.
    pub(crate) fn frame(&mut self, ctx: &Context, settings: &mut UserSettings, accent: Option<Color32>, input: &mut FrameInput) {
        let mut stored = stored(settings);
        let mut selection = None;
        let mut library = 0;
        if let Some(follow) = &mut self.follow {
            let changed = follow.frame(ctx, input);
            // Another theme chosen after GlyphCraft's own takes its place.
            if changed && follow.client().selection_read() {
                let beneath = beneath(follow, self.app.as_ref());
                let before = stored.clone();
                stored.light.take_if(|ours| ours.over != beneath.0);
                stored.dark.take_if(|ours| ours.over != beneath.1);
                if stored != before {
                    keep(settings, &stored);
                }
            }
            selection = Some(follow.selection().theme.clone());
            library = follow.client().snapshot().generation;
        }
        let ours = || ThemeId::parse(ID).unwrap_or_else(|_| ThemeId::suite_default());
        let light = selection.as_ref().filter(|_| stored.light.is_none()).map_or_else(ours, |pair| pair.light.clone());
        let dark = selection.as_ref().filter(|_| stored.dark.is_none()).map_or_else(ours, |pair| pair.dark.clone());

        let mode = input.root.resolved(ctx).mode;
        let id = if mode == Mode::Dark { dark.clone() } else { light.clone() };
        let made: Made = (id, library, accent);
        if self.worn.as_ref().is_none_or(|(of, _)| *of != made) {
            let theme = match self.find(&made.0).filter(|def| def.variants.mode_for(mode) == mode) {
                Some(def) => Some(worn(&def, accent)),
                None => own(accent.unwrap_or(LIGHT.fill)),
            };
            if let Some(theme) = theme {
                self.worn = Some((made, theme));
                ctx.request_repaint();
            }
        }
        // A theme without this side shows GlyphCraft's own, so the choice has it too.
        let Some((made, theme)) = &self.worn else { return };
        input.root.set_library_theme(Arc::clone(theme));

        let own_shown = theme.id.as_str() == ID;
        let theme_accent = match own_shown {
            true => LIGHT.fill,
            false => self.find(&made.0).map_or(LIGHT.fill, |def| look_of(&def, mode, Contrast::Standard).fill),
        };
        let has_side = |id: &ThemeId, mode: Mode| self.find(id).is_some_and(|def| def.variants.mode_for(mode) == mode);
        let shown = |id: ThemeId, mode: Mode| if has_side(&id, mode) { id.as_str().to_owned() } else { ID.to_owned() };
        let themes = Themes {
            light: shown(light, Mode::Light),
            dark: shown(dark, Mode::Dark),
            all_apps: stored.all_apps,
            own: own_shown,
            accent: theme_accent,
            tiles: self.tiles(library, accent, input.root.contrast == craft::theme::ContrastChoice::High),
        };
        themes.show_in(ctx);
    }

    /// The theme with this id in the shared library; `None` for GlyphCraft's own.
    fn find(&self, id: &ThemeId) -> Option<ThemeDef> {
        if id.as_str() == ID {
            return None;
        }
        let built_in = builtins().iter().find(|def| def.id == *id).cloned();
        built_in.or_else(|| self.follow.as_ref()?.client().preview(id))
    }

    /// GlyphCraft's own theme first, then those of the shared library.
    fn tiles(&mut self, library: u64, accent: Option<Color32>, high: bool) -> Arc<Vec<Tile>> {
        let of = (library, accent, high);
        if let Some((made, tiles)) = &self.tiles
            && *made == of
        {
            return Arc::clone(tiles);
        }
        let contrast = if high { Contrast::High } else { Contrast::Standard };
        let tile = |def: &ThemeDef, worn: &ThemeDef, added: bool| {
            let side = |mode: Mode| (def.variants.mode_for(mode) == mode).then(|| look_of(worn, mode, contrast));
            Tile { id: def.id.as_str().to_owned(), name: def.name.clone(), light: side(Mode::Light), dark: side(Mode::Dark), added }
        };
        let mut tiles: Vec<Tile> = own(accent.unwrap_or(LIGHT.fill)).iter().map(|def| tile(def, def, false)).collect();
        for def in self.follow.iter().flat_map(SuiteFollow::themes) {
            if tiles.iter().all(|known| known.id != def.id.as_str()) {
                let added = builtins().iter().all(|built_in| built_in.id != def.id);
                tiles.push(tile(&def, &worn(&def, accent), added));
            }
        }
        let tiles = Arc::new(tiles);
        self.tiles = Some((of, Arc::clone(&tiles)));
        tiles
    }
}

/// What the shared choice shows for light and for dark without GlyphCraft's own theme, changes on their way included.
fn beneath(follow: &SuiteFollow, app: Option<&AppId>) -> (Option<ThemeId>, Option<ThemeId>) {
    let Some(app) = app else { return (None, None) };
    let choice = follow.client().shown_with(app, &AppearanceDraft::default());
    (choice.theme_light, choice.theme_dark)
}

fn commit(follow: &mut SuiteFollow, all_apps: bool, change: SelectionChange) {
    let target = if all_apps { Target::AllApps } else { Target::ThisApp };
    follow.commit(AppearanceDraft { target, change, ..Default::default() });
}

fn stored(settings: &UserSettings) -> Stored {
    settings.reserved(Reserved::OwnTheme).ok().flatten().unwrap_or_default()
}

fn keep(settings: &mut UserSettings, stored: &Stored) {
    if *stored == Stored::default() {
        settings.clear_reserved(Reserved::OwnTheme);
    } else if let Err(problem) = settings.set_reserved(Reserved::OwnTheme, stored) {
        log::error!("the chosen theme isn't kept: {problem}");
    }
}
