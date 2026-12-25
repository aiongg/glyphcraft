//! The rows of Settings in the window with places: the section and group each stands in, what it shows, what a choice
//! writes and what Reset gives back. Nothing here draws.

use craft::theme::{APP_DEFAULT, ContrastChoice, ModeChoice, MotionChoice, Selection, Size, TextSize, ThemeId};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::settings::{GUIDE_OPACITY, LABEL_NAMES, POWER_GUIDE_KINDS, UserSettings};
use serde_json::{Map, Value, json};

use super::words::PrefsWords;
use crate::app::Msg;
use crate::app::models::color::{Rgba8, hex};
use crate::app::tongue;
use crate::canvas::tokens::{HEIGHT_OPACITY, color_id};
use crate::dialogs::settings_rows::set;

/// A section of the window, in the order the list shows them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    General,
    Theme,
    Appearance,
    Canvas,
    Editing,
    Export,
    Keys,
    SampleTexts,
    WordLists,
    Languages,
    Devices,
    /// Not on the web, where no program can reach the window.
    Agents,
    Extensions,
}

impl Page {
    pub const ALL: [Page; 13] = [
        Page::General,
        Page::Theme,
        Page::Appearance,
        Page::Canvas,
        Page::Editing,
        Page::Export,
        Page::Keys,
        Page::SampleTexts,
        Page::WordLists,
        Page::Languages,
        Page::Devices,
        Page::Agents,
        Page::Extensions,
    ];

    /// The sections this build has.
    pub fn listed() -> impl Iterator<Item = Page> {
        Page::ALL.into_iter().filter(|page| *page != Page::Agents || cfg!(not(target_arch = "wasm32")))
    }

    /// The id `app.settings` names the section by.
    pub fn id(self) -> &'static str {
        match self {
            Page::General => "userSettings",
            Page::Theme => "theme",
            Page::Appearance => "appearance",
            Page::Canvas => "canvas",
            Page::Editing => "editing",
            Page::Export => "export",
            Page::Keys => "shortcuts",
            Page::SampleTexts => "sampleStrings",
            Page::WordLists => "wordLists",
            Page::Languages => "languages",
            Page::Devices => "sharing",
            Page::Agents => "agents",
            Page::Extensions => "addons",
        }
    }

    pub fn of_id(id: &str) -> Option<Page> {
        Page::listed().find(|p| p.id() == id)
    }

    pub fn title(self, w: &PrefsWords) -> &str {
        match self {
            Page::General => w.general.as_str(),
            Page::Theme => w.theme.as_str(),
            Page::Appearance => w.appearance.as_str(),
            Page::Canvas => w.canvas.as_str(),
            Page::Editing => w.editing.as_str(),
            Page::Export => w.export.as_str(),
            Page::Keys => w.keys.as_str(),
            Page::SampleTexts => w.sample_texts.as_str(),
            Page::WordLists => w.word_lists.as_str(),
            Page::Languages => w.languages.as_str(),
            Page::Devices => w.devices.as_str(),
            Page::Agents => w.agents.as_str(),
            Page::Extensions => w.extensions.as_str(),
        }
    }

    /// A line stands above it in the list.
    pub fn starts_group(self) -> bool {
        matches!(self, Page::SampleTexts | Page::Devices)
    }

    /// Words the search finds a section by beside those of its rows: sections that hold lists, not rows.
    pub fn keywords(self) -> &'static str {
        match self {
            Page::Keys => "keys keyboard shortcut",
            Page::SampleTexts => "sample strings texts pangram groups",
            Page::WordLists => "words spacing kerning proof",
            Page::Languages => "letters alphabet marks script",
            Page::Devices => "external preview phone address show other devices network browser",
            Page::Agents => "ai agents assistant mcp script automation control port folder connect",
            Page::Extensions => "extension plugin manager scripts modules folder index sources log terminal",
            _ => "",
        }
    }

    /// Whether the section's rows can all be given their defaults with one button.
    pub fn resettable(self) -> bool {
        matches!(self, Page::Keys | Page::Agents) || Item::ALL.iter().any(|item| item.page() == self && item.resettable())
    }
}

/// One row of a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Language,
    StartScreen,
    GlyphNames,
    Components,
    Versions,
    Compress,
    Crash,
    AllSettings,
    // Goes in the change that removes the old window.
    NewWindow,
    Mode,
    Contrast,
    AppliesTo,
    LightTheme,
    DarkTheme,
    ImportTheme,
    TextSize,
    ControlSpacing,
    Motion,
    /// The name of a color label, by its place.
    LabelName(usize),
    NodeSize,
    Guides,
    Marks,
    Paper,
    Colors,
    SlowDrag,
    Suggest,
    LinkGlyph,
    LinkFont,
    LinkHeight,
    Method,
    Sidebearings,
    Ttfautohint,
    Install,
}

/// The colour items of the canvas, by their setting.
pub const COLOR_ITEMS: [&str; 7] =
    ["canvas", "foregroundStroke", "cornerNodes", "smoothNodes", "metricLines", "backgroundStroke", "otherLayersStroke"];

/// The name of the colour `item`.
pub fn color_name<'a>(w: &'a PrefsWords, item: &str) -> &'a str {
    match item {
        "canvas" => w.color_canvas.as_str(),
        "foregroundStroke" => w.color_outline.as_str(),
        "cornerNodes" => w.color_corner.as_str(),
        "smoothNodes" => w.color_smooth.as_str(),
        "metricLines" => w.color_height.as_str(),
        "backgroundStroke" => w.color_back.as_str(),
        _ => w.color_other.as_str(),
    }
}

/// What the color label at the place `nth` is called while the person gives it no name.
fn label_name(w: &PrefsWords, nth: usize) -> &str {
    match nth {
        0 => w.label_check.as_str(),
        1 => w.label_redraw.as_str(),
        2 => w.label_done.as_str(),
        3 => w.label_blue.as_str(),
        _ => w.label_purple.as_str(),
    }
}

/// How the value of a row is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// On or off.
    Switch,
    /// A few choices side by side.
    Segments,
    /// A list to pick from.
    List,
    /// A number to type, with its unit.
    Number,
    /// A slider with its number.
    Slider,
    /// A name to type.
    Text,
    /// A path with a button to choose the file.
    Path,
    /// A row the section draws itself.
    Own,
}

/// What the rows read: the settings as they are, the look as it is shown and the window that is up.
#[derive(Clone, Debug)]
pub struct State {
    pub settings: UserSettings,
    pub shown: Selection,
    /// The theme draft writes for all apps.
    pub all_apps: bool,
    /// Our own theme, the default for light and dark.
    pub own_theme: ThemeId,
    /// The languages of the window: code and name.
    pub languages: Vec<(String, String)>,
    /// The window OK leaves one with is the one with places: the one that is up until another is chosen here.
    pub new_window: bool,
}

/// The settings the three guide kinds that follow the slider are stored under.
const FOLLOW_SLIDER: [&str; 3] = ["appearance.guideOpacity.localGuides", "appearance.guideOpacity.globalGuides", "appearance.guideOpacity.hintBands"];
const PAPER: [&str; 2] = ["appearance.alwaysLightModeEditView", "appearance.alwaysLightModeFontView"];
const MEGABYTE: f64 = 1_048_576.0;
const KILOBYTE: f64 = 1024.0;
/// The one colour item with an opacity of its own.
const HEIGHT_LINES: &str = "metricLines";
/// The kinds of lines nodes can be linked to, in the order the setting lists them.
const LINK_KINDS: [&str; 4] = ["local", "global", "metric", "zone"];

impl Item {
    pub const ALL: [Item; 37] = [
        Item::Language,
        Item::StartScreen,
        Item::GlyphNames,
        Item::Components,
        Item::Versions,
        Item::Compress,
        Item::Crash,
        Item::AllSettings,
        Item::NewWindow,
        Item::Mode,
        Item::Contrast,
        Item::AppliesTo,
        Item::LightTheme,
        Item::DarkTheme,
        Item::ImportTheme,
        Item::TextSize,
        Item::ControlSpacing,
        Item::Motion,
        Item::LabelName(0),
        Item::LabelName(1),
        Item::LabelName(2),
        Item::LabelName(3),
        Item::LabelName(4),
        Item::NodeSize,
        Item::Guides,
        Item::Marks,
        Item::Paper,
        Item::Colors,
        Item::SlowDrag,
        Item::Suggest,
        Item::LinkGlyph,
        Item::LinkFont,
        Item::LinkHeight,
        Item::Method,
        Item::Sidebearings,
        Item::Ttfautohint,
        Item::Install,
    ];

    pub fn page(self) -> Page {
        use Item as I;
        match self {
            I::Language | I::StartScreen | I::GlyphNames | I::Components | I::Versions | I::Compress | I::Crash | I::AllSettings | I::NewWindow => {
                Page::General
            }
            I::Mode | I::Contrast | I::AppliesTo | I::LightTheme | I::DarkTheme | I::ImportTheme => Page::Theme,
            I::TextSize | I::ControlSpacing | I::Motion | I::LabelName(_) => Page::Appearance,
            I::NodeSize | I::Guides | I::Marks | I::Paper | I::Colors => Page::Canvas,
            I::SlowDrag | I::Suggest | I::LinkGlyph | I::LinkFont | I::LinkHeight | I::Method | I::Sidebearings => Page::Editing,
            I::Ttfautohint | I::Install => Page::Export,
        }
    }

    /// The heading the row stands under.
    pub fn group(self, w: &PrefsWords) -> &str {
        use Item as I;
        match self {
            I::Language | I::StartScreen => w.app.as_str(),
            I::GlyphNames | I::Components => w.formats.as_str(),
            I::Versions | I::Compress => w.saving.as_str(),
            I::Crash | I::AllSettings => w.support.as_str(),
            I::NewWindow => w.window.as_str(),
            I::Mode | I::Contrast | I::AppliesTo => w.look.as_str(),
            I::LightTheme => w.light_theme.as_str(),
            I::DarkTheme => w.dark_theme.as_str(),
            I::ImportTheme => w.more_themes.as_str(),
            I::TextSize | I::ControlSpacing | I::Motion => w.interface.as_str(),
            I::LabelName(_) => w.label_names.as_str(),
            I::NodeSize | I::Guides | I::Marks | I::Paper => w.display.as_str(),
            I::Colors => w.colors.as_str(),
            I::SlowDrag | I::Suggest => w.dragging.as_str(),
            I::LinkGlyph | I::LinkFont | I::LinkHeight => w.linked.as_str(),
            I::Method | I::Sidebearings => w.spacing_auto.as_str(),
            I::Ttfautohint => w.hinting.as_str(),
            I::Install => w.test_fonts.as_str(),
        }
    }

    pub fn title(self, w: &PrefsWords) -> &str {
        use Item as I;
        match self {
            I::Language => w.language.as_str(),
            I::StartScreen => w.start_screen.as_str(),
            I::GlyphNames => w.glyph_names.as_str(),
            I::Components => w.components.as_str(),
            I::Versions => w.versions.as_str(),
            I::Compress => w.compress.as_str(),
            I::Crash => w.crash.as_str(),
            I::AllSettings => w.all_settings.as_str(),
            I::NewWindow => w.new_window.as_str(),
            I::Mode => w.mode.as_str(),
            I::Contrast => w.contrast.as_str(),
            I::AppliesTo => w.applies.as_str(),
            I::LightTheme => w.light_theme.as_str(),
            I::DarkTheme => w.dark_theme.as_str(),
            I::ImportTheme => w.theme_file.as_str(),
            I::TextSize => w.text_size.as_str(),
            I::ControlSpacing => w.control_spacing.as_str(),
            I::Motion => w.motion.as_str(),
            I::LabelName(nth) => label_name(w, nth),
            I::NodeSize => w.node_size.as_str(),
            I::Guides => w.guides.as_str(),
            I::Marks => w.marks.as_str(),
            I::Paper => w.paper.as_str(),
            I::Colors => w.colors.as_str(),
            I::SlowDrag => w.slow_drag.as_str(),
            I::Suggest => w.suggest.as_str(),
            I::LinkGlyph => w.link_glyph.as_str(),
            I::LinkFont => w.link_font.as_str(),
            I::LinkHeight => w.link_height.as_str(),
            I::Method => w.method.as_str(),
            I::Sidebearings => w.sidebearings.as_str(),
            I::Ttfautohint => w.ttfautohint.as_str(),
            I::Install => w.install.as_str(),
        }
    }

    /// The explanation at the "i" beside the label.
    pub fn help(self, w: &PrefsWords) -> Option<&str> {
        use Item as I;
        Some(match self {
            I::GlyphNames => w.glyph_names_help.as_str(),
            I::Components => w.components_help.as_str(),
            I::Versions => w.versions_help.as_str(),
            I::NewWindow => w.new_window_help.as_str(),
            I::NodeSize => w.node_size_help.as_str(),
            I::Guides => w.guides_help.as_str(),
            I::Paper => w.paper_help.as_str(),
            I::SlowDrag => {
                if cfg!(target_os = "macos") {
                    w.slow_drag_help.as_str()
                } else {
                    w.slow_drag_help_pc.as_str()
                }
            }
            I::LinkHeight => w.link_height_help.as_str(),
            I::Ttfautohint => w.ttfautohint_help.as_str(),
            I::Install => w.install_help.as_str(),
            _ => return None,
        })
    }

    /// English words the search finds the row by, beside its title and group.
    pub fn keywords(self) -> &'static str {
        use Item as I;
        match self {
            I::Language => "english german translation interface",
            I::StartScreen => "start window launch",
            I::GlyphNames => "import otf ttf rename",
            I::Components => "import automatic alignment accents",
            I::Versions => "backup browse versions history",
            I::Compress => "size zip",
            I::Crash => "privacy report",
            I::AllSettings => "text json file",
            I::NewWindow => "old window design panels",
            I::Mode => "dark light system night",
            I::Contrast => "high standard",
            I::AppliesTo => "all apps craft",
            I::LightTheme | I::DarkTheme => "color colour scheme",
            I::ImportTheme => "import crafttheme",
            I::TextSize => "font size ui",
            I::ControlSpacing => "size density compact",
            I::Motion => "animation",
            I::LabelName(_) => "color colour label mark status name orange red green",
            I::NodeSize => "handle size anchors points",
            I::Guides => "opacity transparency",
            I::Marks => "mark cloud accents preview",
            I::Paper => "always light grid canvas white",
            I::Colors => "canvas outline background other layers height lines metric corner smooth nodes hex color colour",
            I::SlowDrag => "lever ratio precision",
            I::Suggest => "snapping magnet smart guides",
            I::LinkGlyph | I::LinkFont | I::LinkHeight => "power guides link nodes metric zones",
            I::Method | I::Sidebearings => "auto space sidebearings optical tight percent em",
            I::Ttfautohint => "program path autohint",
            I::Install => "test install automation agents",
        }
    }

    pub fn kind(self) -> Kind {
        use Item as I;
        match self {
            I::NewWindow | I::StartScreen | I::Versions | I::Marks | I::LinkGlyph | I::LinkFont | I::LinkHeight | I::Install => Kind::Switch,
            I::GlyphNames | I::Components | I::Mode | I::Contrast | I::AppliesTo | I::TextSize | I::ControlSpacing | I::Motion => Kind::Segments,
            I::NodeSize | I::Paper | I::Method => Kind::Segments,
            I::Language | I::Compress | I::Suggest => Kind::List,
            I::SlowDrag | I::Sidebearings => Kind::Number,
            I::Guides => Kind::Slider,
            I::LabelName(_) => Kind::Text,
            I::Ttfautohint => Kind::Path,
            I::Crash | I::AllSettings | I::LightTheme | I::DarkTheme | I::ImportTheme | I::Colors => Kind::Own,
        }
    }

    /// The setting behind a row that has one; those of the look and the rows without a value have none.
    pub fn setting(self) -> Option<&'static str> {
        use Item as I;
        Some(match self {
            I::Language => tongue::SETTING,
            I::StartScreen => "start.showAtLaunch",
            I::NewWindow => crate::places::commands::SETTING,
            I::GlyphNames => "user.keepGlyphNamesFromImportedFiles",
            I::Components => "user.disableAutomaticAlignmentForImportedFiles",
            I::Versions => "user.useVersions",
            I::Compress => "files.compressNativeAbove",
            I::LabelName(nth) => return LABEL_NAMES.get(nth).copied(),
            I::NodeSize => "appearance.handleSize",
            I::Guides => GUIDE_OPACITY,
            I::Marks => "appearance.displayMarkCloud",
            I::Paper => PAPER[0],
            I::SlowDrag => "editing.leverRatio",
            I::Suggest => "snapping.suggestActivation",
            I::LinkGlyph | I::LinkFont | I::LinkHeight => POWER_GUIDE_KINDS,
            I::Method => "spacing.autoSpaceMethod",
            I::Sidebearings => "spacing.autoSpacePercent",
            I::Ttfautohint => "export.ttfAutohintBinary",
            I::Install => "export.testInstallFromAutomation",
            _ => return None,
        })
    }

    /// The settings a choice in the row writes.
    pub fn writes(self) -> Vec<&'static str> {
        match self {
            Item::Guides => std::iter::once(GUIDE_OPACITY).chain(FOLLOW_SLIDER).collect(),
            Item::Paper => PAPER.to_vec(),
            // OK writes it.
            Item::NewWindow => Vec::new(),
            _ => self.setting().into_iter().collect(),
        }
    }

    /// The commands that put back exactly what is stored for the row now: a setting nobody set is unset again.
    pub fn keep(self, state: &State) -> Vec<Msg> {
        self.writes().into_iter().map(|id| set(id, state.settings.stored().get(id).cloned().unwrap_or(Value::Null))).collect()
    }

    /// Whether the row shows at all.
    pub fn shows(self, state: &State) -> bool {
        match self {
            Item::Sidebearings => Item::Method.value(state) == json!("custom"),
            // While the paper stays light in dark mode, the light theme colours it there too.
            Item::LightTheme => state.shown.mode != ModeChoice::Dark || Item::Paper.value(state) == json!(true),
            Item::DarkTheme => state.shown.mode != ModeChoice::Light,
            _ => true,
        }
    }

    /// Whether the row holds a value Reset can give its default.
    pub fn resettable(self) -> bool {
        !matches!(self, Item::Crash | Item::AllSettings | Item::ImportTheme | Item::NewWindow)
    }

    /// What the row shows, as the JSON its choices are written with.
    pub fn value(self, state: &State) -> Value {
        use Item as I;
        let get = |id: &str| state.settings.get(id).unwrap_or(Value::Null);
        match self {
            I::Mode => json!(state.shown.mode),
            I::Contrast => json!(state.shown.contrast),
            I::AppliesTo => json!(state.all_apps),
            I::TextSize => json!(state.shown.text_size),
            I::ControlSpacing => json!(state.shown.size),
            I::Motion => json!(state.shown.motion),
            I::LightTheme => json!(state.shown.theme.light.as_str()),
            I::DarkTheme => json!(state.shown.theme.dark.as_str()),
            I::NewWindow => json!(state.new_window),
            // Neither choice is marked while the two views differ.
            I::Paper => match PAPER.map(|id| get(id).as_bool().unwrap_or(false)) {
                [a, b] if a == b => json!(a),
                _ => Value::Null,
            },
            I::LinkGlyph | I::LinkFont | I::LinkHeight => {
                let stored = get(POWER_GUIDE_KINDS);
                let on = kinds_of(stored.as_str().unwrap_or_default());
                json!(link_kinds(self).iter().all(|k| on.contains(k)))
            }
            _ => self.setting().map_or(Value::Null, get),
        }
    }

    /// The choices of a list or of segments: the JSON each writes and its name.
    pub fn choices(self, state: &State, w: &PrefsWords) -> Vec<(Value, String)> {
        use Item as I;
        let of = |all: &[(Value, &str)]| all.iter().map(|(v, name)| (v.clone(), (*name).to_string())).collect::<Vec<_>>();
        match self {
            I::Language => {
                let mut all = vec![(json!(tongue::SYSTEM), w.as_system.as_str().to_string())];
                all.extend(state.languages.iter().filter(|(code, _)| code != tongue::SYSTEM).map(|(code, name)| (json!(code), name.clone())));
                all
            }
            I::GlyphNames => of(&[(json!(false), w.readable.as_str()), (json!(true), w.in_file.as_str())]),
            I::Components => of(&[(json!(false), w.automatic.as_str()), (json!(true), w.in_file.as_str())]),
            I::Compress => {
                let mut all = of(&[(json!(0), w.never.as_str())]);
                all.extend([1.0_f64, 10.0, 50.0].map(|mb| (json!(mb * MEGABYTE), over(w, mb * MEGABYTE))));
                all.push((json!(1), w.always.as_str().to_string()));
                // A number another choice made stays a choice of its own until one picks another.
                let now = self.value(state);
                if !all.iter().any(|(v, _)| same(v, &now))
                    && let Some(bytes) = now.as_f64()
                {
                    all.push((now.clone(), over(w, bytes)));
                }
                all
            }
            I::Mode => of(&[(json!("system"), w.system.as_str()), (json!("light"), w.light.as_str()), (json!("dark"), w.dark.as_str())]),
            I::Contrast => of(&[(json!("system"), w.system.as_str()), (json!("standard"), w.standard.as_str()), (json!("high"), w.high.as_str())]),
            I::AppliesTo => of(&[(json!(false), w.this_app.as_str()), (json!(true), w.all_apps.as_str())]),
            I::TextSize => of(&[
                (json!("tiny"), w.tiny.as_str()),
                (json!("small"), w.small.as_str()),
                (json!("medium"), w.medium.as_str()),
                (json!("large"), w.large.as_str()),
            ]),
            I::ControlSpacing => of(&[(json!("compact"), w.compact.as_str()), (json!("comfortable"), w.comfortable.as_str())]),
            I::Motion => of(&[(json!("system"), w.system.as_str()), (json!("full"), w.full.as_str()), (json!("reduced"), w.reduced.as_str())]),
            I::NodeSize => of(&[(json!("small"), w.small.as_str()), (json!("regular"), w.regular.as_str()), (json!("large"), w.large.as_str())]),
            I::Paper => of(&[(json!(false), w.dark.as_str()), (json!(true), w.light.as_str())]),
            I::Suggest => of(&[
                (json!("immediately"), w.at_once.as_str()),
                (json!("onPointerIdle"), w.on_rest.as_str()),
                (json!("afterDelay"), w.after_delay.as_str()),
            ]),
            I::Method => of(&[(json!("optical"), w.optical.as_str()), (json!("tight"), w.tight.as_str()), (json!("custom"), w.fixed.as_str())]),
            _ => Vec::new(),
        }
    }

    /// The commands that give the row `value`.
    pub fn write(self, value: &Value, state: &State) -> Vec<Msg> {
        use Item as I;
        match self {
            I::Mode => look(state, "mode", value.clone()),
            I::Contrast => look(state, "contrast", value.clone()),
            I::TextSize => look(state, "textSize", value.clone()),
            I::ControlSpacing => look(state, "size", value.clone()),
            I::Motion => look(state, "motion", value.clone()),
            I::LightTheme => look(state, "themeLight", value.clone()),
            I::DarkTheme => look(state, "themeDark", value.clone()),
            I::AppliesTo => vec![appearance(Map::from_iter([("allApps".to_string(), value.clone())]))],
            // The window changes with OK, which the command of this window keeps it for.
            I::NewWindow => vec![Msg::Shell(CommandRef::with_params("app.settings", json!({ "newWindow": value })))],
            I::Paper => PAPER.map(|id| set(id, value.clone())).to_vec(),
            I::Guides => std::iter::once(set(GUIDE_OPACITY, value.clone())).chain(FOLLOW_SLIDER.map(|id| set(id, Value::Null))).collect(),
            I::LinkGlyph | I::LinkFont | I::LinkHeight => {
                let stored = state.settings.get(POWER_GUIDE_KINDS).unwrap_or(Value::Null);
                let mut on = kinds_of(stored.as_str().unwrap_or_default());
                on.retain(|k| !link_kinds(self).contains(k));
                if value.as_bool() == Some(true) {
                    on.extend(link_kinds(self));
                }
                let kept: Vec<&str> = LINK_KINDS.iter().copied().filter(|k| on.contains(k)).collect();
                vec![set(POWER_GUIDE_KINDS, json!(kept.join(", ")))]
            }
            _ => self.setting().map(|id| set(id, value.clone())).into_iter().collect(),
        }
    }

    /// Whether the value differs from the default, so that the row offers Reset.
    pub fn differs(self, state: &State) -> bool {
        use Item as I;
        let standard = UserSettings::new();
        let differs = |id: &str| state.settings.stored().contains_key(id) && !same_setting(&state.settings, &standard, id);
        match self {
            // Its default is the other window: a reset is no wish for that.
            I::NewWindow => false,
            I::Mode => state.shown.mode != ModeChoice::System,
            I::Contrast => state.shown.contrast != ContrastChoice::System,
            I::AppliesTo => state.all_apps,
            I::TextSize => state.shown.text_size != TextSize::Small,
            I::ControlSpacing => state.shown.size != Size::Compact,
            I::Motion => state.shown.motion != MotionChoice::System,
            I::LightTheme => !is_own(&state.shown.theme.light, state),
            I::DarkTheme => !is_own(&state.shown.theme.dark, state),
            I::Guides => differs(GUIDE_OPACITY) || FOLLOW_SLIDER.iter().any(|id| state.settings.stored().contains_key(*id)),
            I::Paper => PAPER.iter().any(|id| differs(id)),
            I::LinkGlyph | I::LinkFont | I::LinkHeight => self.value(state) != json!(true),
            I::Colors => COLOR_ITEMS.iter().any(|item| color_chosen(state, item)),
            _ => self.setting().is_some_and(differs),
        }
    }

    /// The commands that give the row its default.
    pub fn reset(self, state: &State) -> Vec<Msg> {
        use Item as I;
        match self {
            I::Mode => look(state, "mode", json!("system")),
            I::Contrast => look(state, "contrast", json!("system")),
            I::AppliesTo => vec![appearance(Map::from_iter([("allApps".to_string(), json!(false))]))],
            I::TextSize => look(state, "textSize", json!("small")),
            I::ControlSpacing => look(state, "size", json!("compact")),
            I::Motion => look(state, "motion", json!("system")),
            I::LightTheme => look(state, "themeLight", json!(state.own_theme.as_str())),
            I::DarkTheme => look(state, "themeDark", json!(state.own_theme.as_str())),
            I::Guides => std::iter::once(set(GUIDE_OPACITY, Value::Null)).chain(FOLLOW_SLIDER.map(|id| set(id, Value::Null))).collect(),
            I::Paper => PAPER.map(|id| set(id, Value::Null)).to_vec(),
            I::LinkGlyph | I::LinkFont | I::LinkHeight => self.write(&json!(true), state),
            I::Colors => COLOR_ITEMS.iter().flat_map(|item| reset_color(item)).collect(),
            _ => self.setting().map(|id| set(id, Value::Null)).into_iter().collect(),
        }
    }
}

/// Whether [`reset_page`] would change a row of `page`. The keyboard shortcuts are no rows.
pub fn page_differs(page: Page, state: &State) -> bool {
    Item::ALL.into_iter().any(|item| item.page() == page && item.resettable() && item != Item::AppliesTo && item.differs(state))
}

/// The commands that give every row of `page` its default.
pub fn reset_page(page: Page, state: &State) -> Vec<Msg> {
    let mut sent = Vec::new();
    let mut linked = false;
    for item in Item::ALL.into_iter().filter(|item| item.page() == page && item.resettable()) {
        // The three switches of linking share one setting.
        if matches!(item, Item::LinkGlyph | Item::LinkFont | Item::LinkHeight) {
            if !std::mem::replace(&mut linked, true) {
                sent.push(set(POWER_GUIDE_KINDS, Value::Null));
            }
            continue;
        }
        // Where the look is kept comes from the other rows' choices, not from Reset.
        if item != Item::AppliesTo {
            sent.extend(item.reset(state));
        }
    }
    if page == Page::Keys {
        sent.push(Msg::run("settings.resetShortcut", json!({})));
    }
    sent
}

/// Whether the colour `item` has an opacity stored apart from it that changes how it is drawn.
pub fn is_faded(state: &State, item: &str) -> bool {
    item == HEIGHT_LINES
        && state.settings.stored().contains_key(HEIGHT_OPACITY)
        && !same_setting(&state.settings, &UserSettings::new(), HEIGHT_OPACITY)
}

/// Whether the colour `item` was chosen for light or dark, its own opacity included.
pub fn color_chosen(state: &State, item: &str) -> bool {
    is_faded(state, item) || [false, true].iter().any(|dark| state.settings.stored().contains_key(&color_id(item, *dark)))
}

/// Takes the choice of the colour `item` away, for light and dark together, so it follows the theme again.
pub fn reset_color(item: &str) -> Vec<Msg> {
    let opacity = (item == HEIGHT_LINES).then(|| set(HEIGHT_OPACITY, Value::Null));
    [false, true].into_iter().map(|dark| set(&color_id(item, dark), Value::Null)).chain(opacity).collect()
}

/// Gives the colour `item` the value `picked`, for dark when `dark`. A field shows a colour as it is drawn, so an opacity
/// stored apart from it moves into the colours: this one is drawn as it was picked, and the one of the other set, which is
/// drawn as `other`, stays as it was.
pub fn write_color(state: &State, item: &str, dark: bool, picked: Rgba8, other: Option<Rgba8>) -> Vec<Msg> {
    let mut sent = vec![set(&color_id(item, dark), json!(hex(picked)))];
    if is_faded(state, item) {
        sent.extend(other.map(|other| set(&color_id(item, !dark), json!(hex(other)))));
        sent.push(set(HEIGHT_OPACITY, Value::Null));
    }
    sent
}

/// The name of the choice "over `bytes`", in the largest unit of which there is at least one.
fn over(w: &PrefsWords, bytes: f64) -> String {
    let (words, unit) = if bytes >= MEGABYTE {
        (&w.over, MEGABYTE)
    } else if bytes >= KILOBYTE {
        (&w.over_kilobytes, KILOBYTE)
    } else {
        (&w.over_bytes, 1.0)
    };
    let size = format!("{:.2}", bytes / unit);
    words.fill(&[("size", size.trim_end_matches('0').trim_end_matches('.'))])
}

/// Whether two JSON values are the same, numbers by their value.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() < 1e-9,
        _ => a == b,
    }
}

fn same_setting(a: &UserSettings, b: &UserSettings, id: &str) -> bool {
    matches!((a.get(id), b.get(id)), (Ok(a), Ok(b)) if same(&a, &b))
}

fn is_own(theme: &ThemeId, state: &State) -> bool {
    *theme == state.own_theme || theme.as_str() == APP_DEFAULT
}

/// The kinds the setting's text names, parted by commas and in capitals or not, as the engine reads it.
fn kinds_of(text: &str) -> Vec<&'static str> {
    LINK_KINDS.iter().copied().filter(|kind| text.split(',').any(|part| part.trim().eq_ignore_ascii_case(kind))).collect()
}

/// The kinds one switch of linking holds.
fn link_kinds(item: Item) -> &'static [&'static str] {
    match item {
        Item::LinkGlyph => &["local"],
        Item::LinkFont => &["global"],
        _ => &["metric", "zone"],
    }
}

fn appearance(params: Map<String, Value>) -> Msg {
    Msg::Shell(CommandRef::with_params("app.appearance", Value::Object(params)))
}

/// A change of one field of the look; where it is written stays as it is.
fn look(state: &State, key: &str, value: Value) -> Vec<Msg> {
    vec![appearance(Map::from_iter([(key.to_string(), value), ("allApps".to_string(), json!(state.all_apps))]))]
}
