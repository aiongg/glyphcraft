//! The user's settings: setting ids to JSON values, kept for every document and every session
//! (`settings.get`, `settings.set`; `docs/plans/M4.md` § 3, the owner's decision on where filters
//! and recent documents live).
//!
//! Two kinds of id:
//! - **Live settings** ([`SETTINGS`]): ids of the settings GlyphCraft implements, each
//!   with a kind that `settings.set` checks and a default that `settings.get` returns while
//!   nothing is stored.
//! - **Reserved ids** ([`Reserved`]): structured data that belongs to other commands (filters,
//!   visible scripts, recent documents, the Start Window's picks, sample strings).
//!   `settings.get` reads them; only their own commands write them, through
//!   [`UserSettings::set_reserved`].
//!
//! The store is untrusted input twice over: from the settings file and from command parameters.
//! Every id, value and file is checked against the limits below; a corrupt file loads as the
//! defaults with a problem report ([`UserSettings::load`]), never a crash.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// Most ids one store holds.
pub const MAX_ENTRIES: usize = 1024;
/// Longest setting id, in bytes.
pub const MAX_ID_BYTES: usize = 128;
/// Largest value, as compact JSON.
pub const MAX_VALUE_BYTES: usize = 1 << 20;
/// Largest settings file, and the most all values take as compact JSON.
pub const MAX_FILE_BYTES: usize = 8 << 20;
/// Deepest nesting of arrays and objects in one value.
pub const MAX_DEPTH: usize = 64;
/// Longest value of a text setting, in bytes.
pub const MAX_TEXT_BYTES: usize = 4096;
/// The settings file's format version.
pub const FILE_VERSION: u64 = 1;
/// Most documents kept in [`Reserved::RecentDocuments`].
pub const MAX_RECENT_DOCUMENTS: usize = 10;
/// Longest path kept in the recent documents, in bytes.
pub const MAX_RECENT_PATH_BYTES: usize = 4096;

/// The longest name the person gives something in a setting ([`Kind::Name`]), in characters.
pub const MAX_NAME_CHARS: usize = 40;

/// The twelve numbered color labels of glyphs, in the order of their numbers.
pub const COLOR_LABELS: [&str; 12] =
    ["Red", "Orange", "Brown", "Yellow", "Light Green", "Dark Green", "Cyan", "Blue", "Purple", "Pink", "Light Gray", "Dark Gray"];

/// The settings that hold what the person calls each color label, in the same order. Empty for the color's own name.
pub const LABEL_NAMES: [&str; 12] = [
    "appearance.labelName.red",
    "appearance.labelName.orange",
    "appearance.labelName.brown",
    "appearance.labelName.yellow",
    "appearance.labelName.lightGreen",
    "appearance.labelName.green",
    "appearance.labelName.cyan",
    "appearance.labelName.blue",
    "appearance.labelName.purple",
    "appearance.labelName.pink",
    "appearance.labelName.lightGray",
    "appearance.labelName.darkGray",
];

/// The colour settings of Settings › Appearance start with this; each item has a `.light` and a `.dark` id.
pub const COLOR_PREFIX: &str = "appearance.color.";

/// The ids of the colour settings of Settings › Appearance, both sets.
pub fn color_ids() -> impl Iterator<Item = &'static str> {
    SETTINGS.iter().filter(|d| d.kind == Kind::Color && d.id.starts_with(COLOR_PREFIX)).map(|d| d.id)
}

/// What values a live setting takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Bool,
    /// One of these strings.
    Choice(&'static [&'static str]),
    /// A finite number in this range.
    Number {
        min: f64,
        max: f64,
    },
    /// A string of at most [`MAX_TEXT_BYTES`].
    Text,
    /// A name in one line: at most [`MAX_NAME_CHARS`] characters, none of them a control character or one that turns the
    /// direction of the text. It can be empty ([`name_shows`]).
    Name,
    /// A colour as `#rrggbb` or `#rrggbbaa` (hexadecimal, alpha last).
    Color,
}

impl Kind {
    /// The kind as a settings screen needs it: `{kind: "bool"|"choice"|"number"|"text"|"color"}`, with `choices` for a
    /// choice, `min` and `max` for a number and `maxChars` for a name, which is a text of one line.
    pub fn describe(&self) -> Value {
        match *self {
            Kind::Bool => json!({"kind": "bool"}),
            Kind::Choice(choices) => json!({"kind": "choice", "choices": choices}),
            Kind::Number { min, max } => json!({"kind": "number", "min": min, "max": max}),
            Kind::Text => json!({"kind": "text"}),
            Kind::Name => json!({"kind": "text", "maxChars": MAX_NAME_CHARS}),
            Kind::Color => json!({"kind": "color"}),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Bool => "true or false",
            Kind::Choice(_) => "one of the listed choices",
            Kind::Number { .. } => "a number",
            Kind::Text => "text",
            Kind::Name => "a name in one line",
            Kind::Color => "a color as #rrggbb or #rrggbbaa",
        }
    }
}

/// A live setting's default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DefaultValue {
    Bool(bool),
    Text(&'static str),
    Number(f64),
    /// Whatever this other live setting holds, so one setting can stand for several finer ones
    /// until they are set one by one. The other setting has a fixed default of the same kind.
    Setting(&'static str),
}

impl DefaultValue {
    /// The fixed default; `null` for [`DefaultValue::Setting`], which needs the store
    /// ([`UserSettings::get`] resolves it).
    fn value(self) -> Value {
        match self {
            DefaultValue::Bool(b) => json!(b),
            DefaultValue::Text(s) => json!(s),
            DefaultValue::Number(n) => json!(n),
            DefaultValue::Setting(_) => Value::Null,
        }
    }
}

/// The setting every guide opacity defaults to: one value for all item types.
pub const GUIDE_OPACITY: &str = "appearance.guideOpacity";

/// The item types with an opacity of their own: the key `view.getDisplayOptions` reports each
/// under, and its setting id. Each defaults to [`GUIDE_OPACITY`] but that of the height lines, which have their own.
pub const GUIDE_OPACITY_KINDS: [(&str, &str); 5] = [
    ("metricLines", "appearance.guideOpacity.metricLines"),
    ("zones", "appearance.guideOpacity.zones"),
    ("localGuides", "appearance.guideOpacity.localGuides"),
    ("globalGuides", "appearance.guideOpacity.globalGuides"),
    ("hintBands", "appearance.guideOpacity.hintBands"),
];

/// Which kinds of line may take power-guide links: `local`, `global`, `metric` and `zone`,
/// separated by commas.
pub const POWER_GUIDE_KINDS: &str = "guides.powerGuideKinds";

/// Whether the app looks for a new version when it starts.
pub const CHECK_AUTOMATICALLY: &str = "updates.checkAutomatically";
/// Whether test versions count as new versions. A test version counts them from the start.
pub const TEST_VERSIONS: &str = "updates.testVersions";
/// When the app last looked by itself, in seconds since 1970.
pub const LAST_CHECK: &str = "updates.lastCheck";

/// Whether `version` names a test version: `1.0.0-beta.2`.
const fn is_test_version(version: &str) -> bool {
    let mut rest = version.as_bytes();
    while let [first, after @ ..] = rest {
        if *first == b'-' {
            return true;
        }
        rest = after;
    }
    false
}

/// A live setting: its id, kind and default.
#[derive(Clone, Copy, Debug)]
pub struct SettingDef {
    pub id: &'static str,
    pub kind: Kind,
    pub default: DefaultValue,
}

/// The settings GlyphCraft implements. Add an entry here when the setting's behaviour
/// lands.
pub const SETTINGS: &[SettingDef] = &[
    SettingDef { id: "addons.alternatePluginRepos", kind: Kind::Text, default: DefaultValue::Text("") },
    SettingDef { id: "addons.useSystemConsoleForScriptOutput", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.accent", kind: Kind::Color, default: DefaultValue::Text("#6e2541") },
    SettingDef { id: "appearance.alwaysLightModeEditView", kind: Kind::Bool, default: DefaultValue::Bool(true) },
    SettingDef { id: "appearance.alwaysLightModeFontView", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.color.alignmentZones.dark", kind: Kind::Color, default: DefaultValue::Text("#6ea3ff12") },
    SettingDef { id: "appearance.color.alignmentZones.light", kind: Kind::Color, default: DefaultValue::Text("#1a5fd612") },
    SettingDef { id: "appearance.color.backgroundStroke.dark", kind: Kind::Color, default: DefaultValue::Text("#b9aedb99") },
    SettingDef { id: "appearance.color.backgroundStroke.light", kind: Kind::Color, default: DefaultValue::Text("#5d567099") },
    SettingDef { id: "appearance.color.canvas.dark", kind: Kind::Color, default: DefaultValue::Text("#17191b") },
    SettingDef { id: "appearance.color.canvas.light", kind: Kind::Color, default: DefaultValue::Text("#ffffff") },
    SettingDef { id: "appearance.color.characterSquare.dark", kind: Kind::Color, default: DefaultValue::Text("#5b93ee") },
    SettingDef { id: "appearance.color.characterSquare.light", kind: Kind::Color, default: DefaultValue::Text("#2a6fc4") },
    SettingDef { id: "appearance.color.cornerNodes.dark", kind: Kind::Color, default: DefaultValue::Text("#6ea3ff") },
    SettingDef { id: "appearance.color.cornerNodes.light", kind: Kind::Color, default: DefaultValue::Text("#1a5fd6") },
    SettingDef { id: "appearance.color.foregroundStroke.dark", kind: Kind::Color, default: DefaultValue::Text("#e4e6e9") },
    SettingDef { id: "appearance.color.foregroundStroke.light", kind: Kind::Color, default: DefaultValue::Text("#15171a") },
    SettingDef { id: "appearance.color.globalGuides.dark", kind: Kind::Color, default: DefaultValue::Text("#ff7266") },
    SettingDef { id: "appearance.color.globalGuides.light", kind: Kind::Color, default: DefaultValue::Text("#c0271b") },
    SettingDef { id: "appearance.color.grid.dark", kind: Kind::Color, default: DefaultValue::Text("#6ea3ff2e") },
    SettingDef { id: "appearance.color.grid.light", kind: Kind::Color, default: DefaultValue::Text("#1a5fd62e") },
    SettingDef { id: "appearance.color.kerningGlyphText.dark", kind: Kind::Color, default: DefaultValue::Text("#e0b445") },
    SettingDef { id: "appearance.color.kerningGlyphText.light", kind: Kind::Color, default: DefaultValue::Text("#8f6500") },
    SettingDef { id: "appearance.color.kerningGroupText.dark", kind: Kind::Color, default: DefaultValue::Text("#6ea8ff") },
    SettingDef { id: "appearance.color.kerningGroupText.light", kind: Kind::Color, default: DefaultValue::Text("#1c5fd0") },
    SettingDef { id: "appearance.color.kerningNegative.dark", kind: Kind::Color, default: DefaultValue::Text("#2c4a7c") },
    SettingDef { id: "appearance.color.kerningNegative.light", kind: Kind::Color, default: DefaultValue::Text("#bcd3f8") },
    SettingDef { id: "appearance.color.kerningPositive.dark", kind: Kind::Color, default: DefaultValue::Text("#6b5420") },
    SettingDef { id: "appearance.color.kerningPositive.light", kind: Kind::Color, default: DefaultValue::Text("#f6d88c") },
    SettingDef { id: "appearance.color.letterFill.dark", kind: Kind::Color, default: DefaultValue::Text("#e4e6e91f") },
    SettingDef { id: "appearance.color.letterFill.light", kind: Kind::Color, default: DefaultValue::Text("#15171a1f") },
    SettingDef { id: "appearance.color.localGuides.dark", kind: Kind::Color, default: DefaultValue::Text("#6ea3ff") },
    SettingDef { id: "appearance.color.localGuides.light", kind: Kind::Color, default: DefaultValue::Text("#1a5fd6") },
    SettingDef { id: "appearance.color.metricLines.dark", kind: Kind::Color, default: DefaultValue::Text("#6ea3ff2e") },
    SettingDef { id: "appearance.color.metricLines.light", kind: Kind::Color, default: DefaultValue::Text("#1a5fd62e") },
    SettingDef { id: "appearance.color.otherLayersStroke.dark", kind: Kind::Color, default: DefaultValue::Text("#6d747c") },
    SettingDef { id: "appearance.color.otherLayersStroke.light", kind: Kind::Color, default: DefaultValue::Text("#9aa1a9") },
    SettingDef { id: "appearance.color.smoothNodes.dark", kind: Kind::Color, default: DefaultValue::Text("#6ea3ff") },
    SettingDef { id: "appearance.color.smoothNodes.light", kind: Kind::Color, default: DefaultValue::Text("#1a5fd6") },
    SettingDef { id: "appearance.density", kind: Kind::Choice(&["compact", "comfortable"]), default: DefaultValue::Text("compact") },
    SettingDef { id: "appearance.dimensionTargets", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.displayMarkCloud", kind: Kind::Bool, default: DefaultValue::Bool(true) },
    SettingDef { id: "appearance.displayUnicodeValue", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.featureCodes", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.guideOpacity", kind: Kind::Number { min: 0.0, max: 100.0 }, default: DefaultValue::Number(100.0) },
    SettingDef {
        id: "appearance.guideOpacity.globalGuides",
        kind: Kind::Number { min: 0.0, max: 100.0 },
        default: DefaultValue::Setting(GUIDE_OPACITY),
    },
    SettingDef {
        id: "appearance.guideOpacity.hintBands",
        kind: Kind::Number { min: 0.0, max: 100.0 },
        default: DefaultValue::Setting(GUIDE_OPACITY),
    },
    SettingDef {
        id: "appearance.guideOpacity.localGuides",
        kind: Kind::Number { min: 0.0, max: 100.0 },
        default: DefaultValue::Setting(GUIDE_OPACITY),
    },
    SettingDef { id: "appearance.guideOpacity.metricLines", kind: Kind::Number { min: 0.0, max: 100.0 }, default: DefaultValue::Number(100.0) },
    SettingDef { id: "appearance.guideOpacity.zones", kind: Kind::Number { min: 0.0, max: 100.0 }, default: DefaultValue::Setting(GUIDE_OPACITY) },
    SettingDef { id: "appearance.handleSize", kind: Kind::Choice(&["small", "regular", "large"]), default: DefaultValue::Text("regular") },
    SettingDef { id: "appearance.highContrast", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.labelName.blue", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.brown", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.cyan", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.darkGray", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.green", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.lightGray", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.lightGreen", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.orange", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.pink", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.purple", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.red", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.labelName.yellow", kind: Kind::Name, default: DefaultValue::Text("") },
    SettingDef { id: "appearance.lessMotion", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.mode", kind: Kind::Choice(&["system", "light", "dark"]), default: DefaultValue::Text("system") },
    SettingDef { id: "appearance.newWindow", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.slantedBox", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "appearance.textSize", kind: Kind::Choice(&["normal", "large", "larger"]), default: DefaultValue::Text("normal") },
    SettingDef { id: "appearance.textViewWidth", kind: Kind::Number { min: 1.0, max: 100_000.0 }, default: DefaultValue::Number(10_000.0) },
    SettingDef { id: "editing.leverRatio", kind: Kind::Number { min: 1.0, max: 100.0 }, default: DefaultValue::Number(6.0) },
    SettingDef { id: "editing.powerNudge", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "editing.moveAlongSlant", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "export.testInstallFromAutomation", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "export.ttfAutohintBinary", kind: Kind::Text, default: DefaultValue::Text("") },
    SettingDef { id: "files.compressNativeAbove", kind: Kind::Number { min: 0.0, max: 536_870_912.0 }, default: DefaultValue::Number(0.0) },
    SettingDef { id: "files.keepTabsWithFont", kind: Kind::Bool, default: DefaultValue::Bool(true) },
    SettingDef { id: "sharing.enableExternalPreview", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "spacing.autoSpaceMethod", kind: Kind::Choice(&["optical", "tight", "custom"]), default: DefaultValue::Text("optical") },
    SettingDef { id: "spacing.autoSpacePercent", kind: Kind::Number { min: -100.0, max: 100.0 }, default: DefaultValue::Number(5.0) },
    SettingDef {
        id: "snapping.suggestActivation",
        kind: Kind::Choice(&["immediately", "onPointerIdle", "afterDelay"]),
        default: DefaultValue::Text("immediately"),
    },
    SettingDef { id: "start.showAtLaunch", kind: Kind::Bool, default: DefaultValue::Bool(true) },
    SettingDef { id: "user.disableAutomaticAlignmentForImportedFiles", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: POWER_GUIDE_KINDS, kind: Kind::Text, default: DefaultValue::Text("local, global, metric, zone") },
    SettingDef { id: CHECK_AUTOMATICALLY, kind: Kind::Bool, default: DefaultValue::Bool(true) },
    SettingDef { id: LAST_CHECK, kind: Kind::Number { min: 0.0, max: 1e12 }, default: DefaultValue::Number(0.0) },
    SettingDef { id: TEST_VERSIONS, kind: Kind::Bool, default: DefaultValue::Bool(is_test_version(env!("CARGO_PKG_VERSION"))) },
    SettingDef { id: "user.crashReportEmail", kind: Kind::Text, default: DefaultValue::Text("") },
    SettingDef { id: "user.crashReportName", kind: Kind::Text, default: DefaultValue::Text("") },
    SettingDef { id: "user.language", kind: Kind::Text, default: DefaultValue::Text("system") },
    SettingDef { id: "user.disableLocalization", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "user.keepGlyphNamesFromImportedFiles", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "user.sendCrashReports", kind: Kind::Bool, default: DefaultValue::Bool(false) },
    SettingDef { id: "user.useVersions", kind: Kind::Bool, default: DefaultValue::Bool(false) },
];

/// A section of the settings screen.
#[derive(Clone, Copy, Debug)]
pub struct SectionDef {
    pub id: &'static str,
    pub label: &'static str,
    /// Why GlyphCraft has no such section; `None` when it has.
    pub unbuilt: Option<&'static str>,
}

/// The sections in the order a settings screen lists them.
pub const SECTIONS: &[SectionDef] = &[
    SectionDef { id: "updates", label: "Updates", unbuilt: Some("This window does not look for new versions by itself.") },
    SectionDef { id: "userSettings", label: "General", unbuilt: None },
    SectionDef { id: "appearance", label: "Appearance", unbuilt: None },
    SectionDef { id: "editing", label: "Editing", unbuilt: None },
    SectionDef { id: "export", label: "Export", unbuilt: None },
    SectionDef { id: "sampleStrings", label: "Sample Strings", unbuilt: None },
    SectionDef { id: "languages", label: "Languages", unbuilt: None },
    SectionDef { id: "wordLists", label: "Word Lists", unbuilt: None },
    SectionDef { id: "sharing", label: "Sharing", unbuilt: None },
    SectionDef { id: "addons", label: "Extensions", unbuilt: None },
    SectionDef { id: "shortcuts", label: "Keyboard Shortcuts", unbuilt: None },
];

/// How a settings screen presents one live setting.
#[derive(Clone, Copy, Debug)]
pub struct ScreenDef {
    pub id: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    /// A heading within the section.
    pub group: &'static str,
    /// An id of [`SECTIONS`].
    pub section: &'static str,
    /// A change shows after the app restarts.
    pub restart: bool,
    /// Why the stored value changes nothing.
    pub inert: Option<&'static str>,
}

impl ScreenDef {
    const fn restart(mut self) -> Self {
        self.restart = true;
        self
    }

    const fn inert(mut self, reason: &'static str) -> Self {
        self.inert = Some(reason);
        self
    }
}

const fn screen(id: &'static str, label: &'static str, help: &'static str, group: &'static str, section: &'static str) -> ScreenDef {
    ScreenDef { id, label, help, group, section, restart: false, inert: None }
}

/// Every live setting once, in the order a screen lists them.
pub const SCREEN: &[ScreenDef] = &[
    screen("start.showAtLaunch", "Show the Start Window at Launch", "When GlyphCraft starts without a font.", "Start", "userSettings"),
    screen(
        "user.keepGlyphNamesFromImportedFiles",
        "Keep Glyph Names from Imported Files",
        "Off, the glyphs of an opened OTF or TTF get readable names. A UFO or designspace always keeps its own.",
        "Opening Other Formats",
        "userSettings",
    ),
    screen(
        "user.disableAutomaticAlignmentForImportedFiles",
        "Disable Automatic Alignment for Imported Files",
        "Components of an opened font stay where the file places them.",
        "Opening Other Formats",
        "userSettings",
    ),
    screen(
        "user.useVersions",
        "Use Versions",
        "Each save keeps what the file held before, and closing a font saves it. File › Browse Versions… lists the earlier versions.",
        "Saving",
        "userSettings",
    ),
    screen(
        "files.keepTabsWithFont",
        "Keep Tabs with the Font",
        "The tabs, their texts and names are saved in the font and open with it, also on another computer.",
        "Saving",
        "userSettings",
    ),
    screen(
        "files.compressNativeAbove",
        "Compress Files Larger Than",
        "Size in bytes from which a new GlyphCraft file is compressed; 0 never compresses.",
        "Saving",
        "userSettings",
    ),
    screen("user.language", "Language", "The language of menus, buttons and messages. It changes at once.", "Language", "userSettings"),
    screen(
        "user.disableLocalization",
        "Disable Localization",
        "Keeps the interface in English. Takes effect after a restart.",
        "Language",
        "userSettings",
    )
    .restart()
    .inert("The setting Language has English."),
    screen("user.sendCrashReports", "Send Crash Reports", "Sends diagnostic data to the developers after a crash.", "Crash Reports", "userSettings")
        .inert("GlyphCraft sends no crash reports."),
    screen("user.crashReportName", "Name", "The name sent with a crash report.", "Crash Reports", "userSettings")
        .inert("GlyphCraft sends no crash reports."),
    screen("user.crashReportEmail", "Email", "The address sent with a crash report.", "Crash Reports", "userSettings")
        .inert("GlyphCraft sends no crash reports."),
    screen(CHECK_AUTOMATICALLY, "Check Automatically", "At the start of the app, at most once a day.", "Updates", "updates"),
    screen(TEST_VERSIONS, "Include Test Versions", "Alpha, beta and release candidates count as new versions.", "Updates", "updates"),
    screen(LAST_CHECK, "Last Check", "When the app last looked for a new version by itself.", "Updates", "updates"),
    screen("appearance.mode", "Mode", "System, light or dark. System follows the computer.", "Window", "appearance"),
    screen("appearance.accent", "Accent Color", "The color of buttons and of what is chosen in the window.", "Window", "appearance"),
    screen(
        "appearance.highContrast",
        "High Contrast",
        "Darker words and lines; without it the window does as the computer is set.",
        "Window",
        "appearance",
    ),
    screen("appearance.textSize", "Text Size", "The size of the window's words and controls.", "Window", "appearance"),
    screen("appearance.density", "Density", "How high the rows and fields of the window are, and the room between them.", "Window", "appearance"),
    screen("appearance.lessMotion", "Less Motion", "No animations; without it the window does as the computer is set.", "Window", "appearance"),
    screen(
        "appearance.newWindow",
        "New Window Design",
        "The window with places (Glyphs, Draw, Space) instead of the one with panels. It changes when you choose OK.",
        "Window",
        "appearance",
    ),
    screen(
        "appearance.featureCodes",
        "Show Feature Codes",
        "Chips that switch features show the code of four letters instead of the name.",
        "Features",
        "appearance",
    ),
    screen(
        "appearance.displayUnicodeValue",
        "Display Unicode Value",
        "Font View cells show the code point instead of a small marker.",
        "Font View",
        "appearance",
    ),
    screen(
        "appearance.alwaysLightModeFontView",
        "Always Light in Font View",
        "Keeps the glyph cells light while the window is dark.",
        "Font View",
        "appearance",
    ),
    screen("appearance.handleSize", "Handle Size", "How large nodes, handles and anchors are drawn.", "Edit View", "appearance"),
    screen(
        "appearance.textViewWidth",
        "Text View Width",
        "Text in Edit View wraps at this length, in thousandths of an em, whatever the units per em of the font.",
        "Edit View",
        "appearance",
    ),
    screen(
        "appearance.displayMarkCloud",
        "Display Mark Cloud",
        "While an anchor is selected, the marks that attach there show on every glyph of the text.",
        "Edit View",
        "appearance",
    ),
    screen(
        "appearance.alwaysLightModeEditView",
        "Always Light in Edit View",
        "Keeps the canvas light while the window is dark.",
        "Edit View",
        "appearance",
    ),
    screen(
        GUIDE_OPACITY,
        "All",
        "In percent. An item below that has no value of its own takes this one, except Metric Lines.",
        "Opacity of Guides and Zones",
        "appearance",
    ),
    screen(
        "appearance.guideOpacity.metricLines",
        "Metric Lines",
        "Opacity of metric lines, in percent.",
        "Opacity of Guides and Zones",
        "appearance",
    ),
    screen(
        "appearance.guideOpacity.zones",
        "Alignment Zones",
        "Opacity of alignment zones, in percent.",
        "Opacity of Guides and Zones",
        "appearance",
    ),
    screen(
        "appearance.guideOpacity.localGuides",
        "Glyph Guides",
        "Opacity of the guides of one glyph, in percent.",
        "Opacity of Guides and Zones",
        "appearance",
    ),
    screen(
        "appearance.guideOpacity.globalGuides",
        "Font Guides",
        "Opacity of the guides of the whole font, in percent.",
        "Opacity of Guides and Zones",
        "appearance",
    ),
    screen("appearance.guideOpacity.hintBands", "Hint Bands", "Opacity of hint bands, in percent.", "Opacity of Guides and Zones", "appearance"),
    screen(
        "appearance.color.letterFill.light",
        "Fill of a Letter, Light",
        "Color of the fill of the open letter in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.letterFill.dark",
        "Fill of a Letter, Dark",
        "Color of the fill of the open letter in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.characterSquare.light",
        "Character Square, Light",
        "Color of the center lines, the square and the face box behind a character in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.characterSquare.dark",
        "Character Square, Dark",
        "Color of the center lines, the square and the face box behind a character in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen("appearance.color.grid.light", "Grid, Light", "Color of the grid behind a character in the light appearance.", "Colors", "appearance"),
    screen("appearance.color.grid.dark", "Grid, Dark", "Color of the grid behind a character in the dark appearance.", "Colors", "appearance"),
    screen(
        "appearance.color.localGuides.light",
        "Guides of a Letter, Light",
        "Color of the guides of one glyph in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.localGuides.dark",
        "Guides of a Letter, Dark",
        "Color of the guides of one glyph in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.globalGuides.light",
        "Guides of the Font, Light",
        "Color of the guides of the whole font in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.globalGuides.dark",
        "Guides of the Font, Dark",
        "Color of the guides of the whole font in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen("appearance.color.cornerNodes.light", "Corner Nodes, Light", "Color of corner nodes in the light appearance.", "Colors", "appearance"),
    screen("appearance.color.cornerNodes.dark", "Corner Nodes, Dark", "Color of corner nodes in the dark appearance.", "Colors", "appearance"),
    screen("appearance.color.smoothNodes.light", "Smooth Nodes, Light", "Color of smooth nodes in the light appearance.", "Colors", "appearance"),
    screen("appearance.color.smoothNodes.dark", "Smooth Nodes, Dark", "Color of smooth nodes in the dark appearance.", "Colors", "appearance"),
    screen(
        "appearance.color.alignmentZones.light",
        "Alignment Zones, Light",
        "Color of alignment zones in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.alignmentZones.dark",
        "Alignment Zones, Dark",
        "Color of alignment zones in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.metricLines.light",
        "Metric Lines, Light",
        "Color of the baseline, x-height, cap height, ascender and descender lines in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.metricLines.dark",
        "Metric Lines, Dark",
        "Color of the baseline, x-height, cap height, ascender and descender lines in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.foregroundStroke.light",
        "Foreground Stroke, Light",
        "Color of the outline of the edited layer in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.foregroundStroke.dark",
        "Foreground Stroke, Dark",
        "Color of the outline of the edited layer in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.backgroundStroke.light",
        "Not in Font, Light",
        "Color of what is never in the exported font, such as backgrounds and versions, in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.backgroundStroke.dark",
        "Not in Font, Dark",
        "Color of what is never in the exported font, such as backgrounds and versions, in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.otherLayersStroke.light",
        "Other Layers Stroke, Light",
        "Color of the outlines of other visible layers in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.otherLayersStroke.dark",
        "Other Layers Stroke, Dark",
        "Color of the outlines of other visible layers in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen("appearance.color.canvas.light", "Canvas, Light", "Color of the Edit View canvas in the light appearance.", "Colors", "appearance"),
    screen("appearance.color.canvas.dark", "Canvas, Dark", "Color of the Edit View canvas in the dark appearance.", "Colors", "appearance"),
    screen(
        "appearance.color.kerningNegative.light",
        "Negative Kerning, Light",
        "Color of a gap that kerning closes in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.kerningNegative.dark",
        "Negative Kerning, Dark",
        "Color of a gap that kerning closes in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.kerningPositive.light",
        "Positive Kerning, Light",
        "Color of a gap that kerning opens in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.kerningPositive.dark",
        "Positive Kerning, Dark",
        "Color of a gap that kerning opens in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.kerningGroupText.light",
        "Kerning Group Names, Light",
        "Color of group names in the Kerning window in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.kerningGroupText.dark",
        "Kerning Group Names, Dark",
        "Color of group names in the Kerning window in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.kerningGlyphText.light",
        "Kerning Glyph Names, Light",
        "Color of glyph names in the Kerning window in the light appearance.",
        "Colors",
        "appearance",
    ),
    screen(
        "appearance.color.kerningGlyphText.dark",
        "Kerning Glyph Names, Dark",
        "Color of glyph names in the Kerning window in the dark appearance.",
        "Colors",
        "appearance",
    ),
    screen("appearance.labelName.red", "Red Label", "What the red label of glyphs is called. Empty: Red.", "Names of Labels", "appearance"),
    screen(
        "appearance.labelName.orange",
        "Orange Label",
        "What the orange label of glyphs is called. Empty: Orange.",
        "Names of Labels",
        "appearance",
    ),
    screen("appearance.labelName.brown", "Brown Label", "What the brown label of glyphs is called. Empty: Brown.", "Names of Labels", "appearance"),
    screen(
        "appearance.labelName.yellow",
        "Yellow Label",
        "What the yellow label of glyphs is called. Empty: Yellow.",
        "Names of Labels",
        "appearance",
    ),
    screen(
        "appearance.labelName.lightGreen",
        "Light Green Label",
        "What the light green label of glyphs is called. Empty: Light Green.",
        "Names of Labels",
        "appearance",
    ),
    screen(
        "appearance.labelName.green",
        "Dark Green Label",
        "What the dark green label of glyphs is called. Empty: Dark Green.",
        "Names of Labels",
        "appearance",
    ),
    screen("appearance.labelName.cyan", "Cyan Label", "What the cyan label of glyphs is called. Empty: Cyan.", "Names of Labels", "appearance"),
    screen("appearance.labelName.blue", "Blue Label", "What the blue label of glyphs is called. Empty: Blue.", "Names of Labels", "appearance"),
    screen(
        "appearance.labelName.purple",
        "Purple Label",
        "What the purple label of glyphs is called. Empty: Purple.",
        "Names of Labels",
        "appearance",
    ),
    screen("appearance.labelName.pink", "Pink Label", "What the pink label of glyphs is called. Empty: Pink.", "Names of Labels", "appearance"),
    screen(
        "appearance.labelName.lightGray",
        "Light Gray Label",
        "What the light gray label of glyphs is called. Empty: Light Gray.",
        "Names of Labels",
        "appearance",
    ),
    screen(
        "appearance.labelName.darkGray",
        "Dark Gray Label",
        "What the dark gray label of glyphs is called. Empty: Dark Gray.",
        "Names of Labels",
        "appearance",
    ),
    screen("editing.powerNudge", "Power Nudge", "Nudging a node adjusts the neighboring handles with it.", "Nodes", "editing"),
    screen("editing.moveAlongSlant", "Move Along Slant", "The up and down keys follow the italic angle.", "Nodes", "editing"),
    screen("editing.leverRatio", "Lever Ratio", "How much lever dragging slows the pointer; 1 switches it off.", "Nodes", "editing"),
    screen("snapping.suggestActivation", "Show Suggestions", "When a drag starts to snap to suggested places.", "Snapping", "editing"),
    screen(POWER_GUIDE_KINDS, "Lines That Nodes Can Be Linked To", "A linked node moves with its line.", "Power Guides", "editing"),
    screen(
        "spacing.autoSpaceMethod",
        "Method",
        "How Auto Space sets sidebearings: optically, tightly, or as a percentage of the em.",
        "Auto Space",
        "editing",
    ),
    screen("spacing.autoSpacePercent", "Percentage", "The percentage of the em the Custom method uses.", "Auto Space", "editing"),
    screen(
        "export.ttfAutohintBinary",
        "Trusted ttfautohint Program",
        "Full path of the one ttfautohint program that exports may run.",
        "Hinting",
        "export",
    ),
    screen(
        "export.testInstallFromAutomation",
        "Test Install from Automation",
        "Lets scripts and agents that are limited to certain folders install test fonts in your font folder.",
        "Test Install",
        "export",
    ),
    screen(
        "sharing.enableExternalPreview",
        "Enable External Preview",
        "Lets a browser on a device in the same local network watch the glyph being edited. Each device has to be accepted here first.",
        "External Preview",
        "sharing",
    ),
    screen(
        "addons.useSystemConsoleForScriptOutput",
        "Also Write the Extension Log to Standard Error",
        "Writes script and module output to standard error too.",
        "Console Output",
        "addons",
    ),
    screen(
        "addons.alternatePluginRepos",
        "Extension Indexes",
        "More extension indexes, one HTTPS address or full file path per line.",
        "Indexes",
        "addons",
    ),
];

/// Ids that hold other commands' data. `settings.set` refuses them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reserved {
    /// The Filters section of Font View's sidebar: smart filters, list filters and folders.
    Filters,
    /// The scripts the Languages section of the sidebar shows.
    VisibleScripts,
    /// Which sets of the sidebar show the glyphs the font lacks, where that was chosen.
    ShowMissing,
    /// Recently opened or saved documents, newest first.
    RecentDocuments,
    /// The Start Window's last choice of scripts and glyph sets.
    ChooserPicks,
    /// All that was chosen for the last new font, `{scripts, languages}` (`file.newFromGlyphSets`).
    NewFont,
    /// The groups of sample strings Edit View offers, `[{name, strings}]`.
    SampleStrings,
    /// What the user changed of the word lists, `{words, removed, own}` ([`crate::word_lists`]).
    WordLists,
    /// What the user changed of the languages, `{corrected, own}` ([`crate::language_list`]).
    Languages,
    /// The user's audit profiles and the application's default audit profile,
    /// `{default?, profiles: [profile]}` (`audit.profile.*`).
    AuditProfiles,
    /// The user's export profiles, `[{name, params}]` (`file.saveExportProfile`).
    ExportProfiles,
    /// The devices trusted to see External Preview, `[IP address]`, oldest first
    /// (`sharing.answerDevice`, `settings.resetTrustedDevices`).
    TrustedDevices,
    /// The reporter modules Edit View draws, `[module id]`, in the order they were switched on
    /// (`view.showReporter`).
    ShownReporters,
    /// The Export dialog's settings of each saved document's last successful export,
    /// `[{path, otf?, variable?}]`, newest first (`file.exportSettings`).
    ExportSettings,
    /// The user's keyboard shortcuts, `[{command, shortcut}]` (`settings.setShortcut`).
    Shortcuts,
    /// The commands each script module may run, `[{module, sha256, commands}]` (`script.allowCommands`).
    ScriptCommands,
    /// Whether the window's own theme is the one chosen for light and for dark, `{light?: {over}, dark?: {over}}`, where
    /// `over` is the theme of the family it was chosen over, or null (`app.appearance`).
    OwnTheme,
    /// The filter command that ran last, `[command, params]` (`filter.repeatLastFilter`).
    LastFilter,
    /// The steps the filter window ran last, `[{filter, values}]`, for Rerun in the menu Filter.
    LastSteps,
    /// The steps kept under a name in the filter window, `[{name, steps: [{filter, values}]}]`.
    FilterSteps,
    ProofChoices,
}

impl Reserved {
    pub const ALL: [Reserved; 21] = [
        Reserved::Filters,
        Reserved::VisibleScripts,
        Reserved::ShowMissing,
        Reserved::RecentDocuments,
        Reserved::ChooserPicks,
        Reserved::NewFont,
        Reserved::SampleStrings,
        Reserved::WordLists,
        Reserved::Languages,
        Reserved::AuditProfiles,
        Reserved::ExportProfiles,
        Reserved::TrustedDevices,
        Reserved::ShownReporters,
        Reserved::ExportSettings,
        Reserved::Shortcuts,
        Reserved::ScriptCommands,
        Reserved::OwnTheme,
        Reserved::LastFilter,
        Reserved::LastSteps,
        Reserved::FilterSteps,
        Reserved::ProofChoices,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Reserved::Filters => "fontView.filters",
            Reserved::VisibleScripts => "fontView.visibleScripts",
            Reserved::ShowMissing => "fontView.showMissing",
            Reserved::RecentDocuments => "file.recentDocuments",
            Reserved::ChooserPicks => "start.chooserPicks",
            Reserved::NewFont => "start.newFont",
            Reserved::SampleStrings => "sampleStrings.groups",
            Reserved::WordLists => "words.lists",
            Reserved::Languages => "languages.list",
            Reserved::AuditProfiles => "audit.userProfiles",
            Reserved::ExportProfiles => glyphcraft_model::fc_keys::EXPORT_PROFILES,
            Reserved::TrustedDevices => "sharing.trustedDevices",
            Reserved::ShownReporters => "view.shownReporters",
            Reserved::ExportSettings => "export.keptSettings",
            Reserved::Shortcuts => "shortcuts.custom",
            Reserved::ScriptCommands => "script.allowedCommands",
            Reserved::OwnTheme => "appearance.ownTheme",
            Reserved::LastFilter => "filter.last",
            Reserved::LastSteps => "filter.lastSteps",
            Reserved::FilterSteps => "filter.savedSteps",
            Reserved::ProofChoices => "proof.choices",
        }
    }

    /// What writes it, for the error `settings.set` gives.
    fn owner(self) -> &'static str {
        match self {
            Reserved::Filters => "the fontView filter commands",
            Reserved::VisibleScripts => "fontView.setVisibleScripts",
            Reserved::ShowMissing => "fontView.setShowMissing",
            Reserved::RecentDocuments => "opening and saving documents",
            Reserved::ChooserPicks => "the Start Window",
            Reserved::NewFont => "file.newFromGlyphSets",
            Reserved::SampleStrings => "the Sample Strings settings",
            Reserved::WordLists => "the Word Lists settings",
            Reserved::Languages => "the Languages settings",
            Reserved::AuditProfiles => "the audit.profile commands",
            Reserved::ExportProfiles => "file.saveExportProfile and file.removeExportProfile",
            Reserved::TrustedDevices => "sharing.answerDevice and settings.resetTrustedDevices",
            Reserved::ShownReporters => "view.showReporter",
            Reserved::ExportSettings => "file.exportStatic and file.exportVariable when they succeed",
            Reserved::Shortcuts => "settings.setShortcut, settings.removeShortcut and settings.resetShortcut",
            Reserved::ScriptCommands => "script.allowCommands",
            Reserved::OwnTheme => "app.appearance and the theme in Settings",
            Reserved::LastFilter => "the filter commands",
            Reserved::LastSteps => "the filter window",
            Reserved::FilterSteps => "Save Steps in the filter window",
            Reserved::ProofChoices => "font.setProofChoices",
        }
    }

    pub fn of_id(id: &str) -> Option<Reserved> {
        Reserved::ALL.into_iter().find(|r| r.id() == id)
    }
}

/// The live setting with this id.
pub fn setting(id: &str) -> Option<&'static SettingDef> {
    SETTINGS.iter().find(|d| d.id == id)
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SettingsError {
    #[error("there is no setting `{0}`")]
    UnknownId(String),
    #[error("setting `{id}` is written by {owner}, not by settings.set")]
    ReservedId { id: String, owner: &'static str },
    #[error("setting `{id}` must be {expected}, got {got}")]
    BadValue { id: String, expected: String, got: String },
    #[error("{what} is too large: {size} is over the limit of {limit}")]
    TooLarge { what: String, size: usize, limit: usize },
    #[error("setting `{id}` holds a value that cannot be read: {message}")]
    Unreadable { id: String, message: String },
    #[error("the settings file cannot be read: {0}")]
    File(String),
}

/// The store. Cloning it copies one pointer, so a command's rollback snapshot is cheap.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct UserSettings {
    values: Arc<BTreeMap<String, Value>>,
    revision: u64,
}

fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// Whether `v` nests no deeper than `limit`.
fn depth_ok(v: &Value, limit: usize) -> bool {
    match v {
        Value::Array(a) => limit > 0 && a.iter().all(|x| depth_ok(x, limit - 1)),
        Value::Object(o) => limit > 0 && o.values().all(|x| depth_ok(x, limit - 1)),
        _ => true,
    }
}

/// How many bytes a value takes as compact JSON.
fn json_size(v: &Value) -> usize {
    serde_json::to_vec(v).map_or(usize::MAX, |b| b.len())
}

/// Checks a value against the size and depth limits.
fn check_size(id: &str, v: &Value) -> Result<(), SettingsError> {
    if !depth_ok(v, MAX_DEPTH) {
        return Err(SettingsError::TooLarge { what: format!("setting `{id}`'s nesting"), size: MAX_DEPTH + 1, limit: MAX_DEPTH });
    }
    let size = json_size(v);
    if size > MAX_VALUE_BYTES {
        return Err(SettingsError::TooLarge { what: format!("setting `{id}`"), size, limit: MAX_VALUE_BYTES });
    }
    Ok(())
}

/// Whether `s` reads as `#rrggbb` or `#rrggbbaa`.
fn is_color(s: &str) -> bool {
    s.strip_prefix('#').is_some_and(|hex| (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Whether `s` can be a [`Kind::Name`].
fn is_name(s: &str) -> bool {
    s.chars().count() <= MAX_NAME_CHARS && !s.chars().any(steers)
}

/// Whether `c` breaks a line or turns the direction of the text around it, besides the control characters.
fn steers(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whether a [`Kind::Name`] has something one can see. One of spaces and invisible characters alone counts as empty.
pub fn name_shows(name: &str) -> bool {
    let unseen = |c: char| {
        matches!(
            c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        ) || matches!(c, '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}')
            || matches!(c, '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
    };
    name.chars().any(|c| !c.is_whitespace() && !steers(c) && !unseen(c))
}

/// Checks a value against a live setting's kind.
fn check_kind(def: &SettingDef, v: &Value) -> Result<(), SettingsError> {
    let bad = |expected: String| SettingsError::BadValue { id: def.id.to_string(), expected, got: kind_of(v).to_string() };
    match (def.kind, v) {
        (Kind::Bool, Value::Bool(_)) => Ok(()),
        (Kind::Choice(choices), Value::String(s)) if choices.contains(&s.as_str()) => Ok(()),
        (Kind::Choice(choices), Value::String(s)) => Err(SettingsError::BadValue {
            id: def.id.to_string(),
            expected: format!("one of {}", choices.join(", ")),
            got: format!("`{}`", s.chars().take(64).collect::<String>()),
        }),
        (Kind::Number { min, max }, Value::Number(n)) => match n.as_f64() {
            Some(x) if x.is_finite() && (min..=max).contains(&x) => Ok(()),
            _ => Err(bad(format!("a number from {min} to {max}"))),
        },
        (Kind::Text, Value::String(s)) if s.len() <= MAX_TEXT_BYTES => Ok(()),
        (Kind::Text, Value::String(s)) => {
            Err(SettingsError::TooLarge { what: format!("setting `{}`", def.id), size: s.len(), limit: MAX_TEXT_BYTES })
        }
        (Kind::Name, Value::String(s)) if is_name(s) => Ok(()),
        (Kind::Name, Value::String(s)) => Err(SettingsError::BadValue {
            id: def.id.to_string(),
            expected: format!("one line of at most {MAX_NAME_CHARS} characters without control characters"),
            got: if s.chars().count() > MAX_NAME_CHARS { "a longer one".to_string() } else { "one with a control character".to_string() },
        }),
        (Kind::Color, Value::String(s)) if is_color(s) => Ok(()),
        (kind, _) => Err(bad(kind.name().to_string())),
    }
}

impl UserSettings {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bumped by every change; the app saves the store when it differs from the saved one.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// A live setting's value (its default while none is stored), or a reserved id's stored
    /// value (`null` while none is stored).
    pub fn get(&self, id: &str) -> Result<Value, SettingsError> {
        if let Some(def) = setting(id) {
            return Ok(self.values.get(id).cloned().unwrap_or_else(|| self.default_of(def)));
        }
        if Reserved::of_id(id).is_some() {
            return Ok(self.values.get(id).cloned().unwrap_or(Value::Null));
        }
        Err(SettingsError::UnknownId(id.chars().take(MAX_ID_BYTES).collect()))
    }

    /// What a live setting reads as while nothing is stored for it. A [`DefaultValue::Setting`]
    /// reads the other setting one level deep, never further, so a chain cannot loop.
    fn default_of(&self, def: &SettingDef) -> Value {
        match def.default {
            DefaultValue::Setting(other) => match setting(other) {
                Some(o) => self.values.get(other).cloned().unwrap_or_else(|| o.default.value()),
                None => Value::Null,
            },
            fixed => fixed.value(),
        }
    }

    /// Each item type's guide opacity, from 0 to 100, by its key in [`GUIDE_OPACITY_KINDS`].
    pub fn guide_opacities(&self) -> Map<String, Value> {
        GUIDE_OPACITY_KINDS
            .iter()
            .map(|(key, id)| ((*key).to_string(), self.get(id).ok().filter(Value::is_number).unwrap_or_else(|| json!(100.0))))
            .collect()
    }

    /// What each color label is called, in the order of their numbers: the person's name for it, else the color's.
    pub fn label_names(&self) -> [String; 12] {
        let mut names = COLOR_LABELS.map(str::to_owned);
        for (name, id) in names.iter_mut().zip(LABEL_NAMES) {
            if let Some(own) = self.values.get(id).and_then(Value::as_str).filter(|own| name_shows(own)) {
                own.clone_into(name);
            }
        }
        names
    }

    /// A live setting's value as a boolean (its default when the stored value is not one).
    pub fn get_bool(&self, id: &str) -> Option<bool> {
        self.get(id).ok().and_then(|v| v.as_bool())
    }

    /// Every live setting and every stored reserved id, by id.
    pub fn all(&self) -> Map<String, Value> {
        let mut out = Map::new();
        for def in SETTINGS {
            out.insert(def.id.to_string(), self.values.get(def.id).cloned().unwrap_or_else(|| self.default_of(def)));
        }
        for r in Reserved::ALL {
            if let Some(v) = self.values.get(r.id()) {
                out.insert(r.id().to_string(), v.clone());
            }
        }
        out
    }

    /// Sets a live setting; `null` returns it to its default. Reserved and unknown ids are
    /// refused. A refused value changes nothing.
    pub fn set(&mut self, id: &str, value: Value) -> Result<(), SettingsError> {
        if let Some(r) = Reserved::of_id(id) {
            return Err(SettingsError::ReservedId { id: id.to_string(), owner: r.owner() });
        }
        let def = setting(id).ok_or_else(|| SettingsError::UnknownId(id.chars().take(MAX_ID_BYTES).collect()))?;
        if value.is_null() {
            self.remove(id);
            return Ok(());
        }
        check_kind(def, &value)?;
        self.put(id, value)
    }

    /// A reserved id's value, read as `T`. `None` while nothing is stored; an error names the id
    /// when the stored value is not a `T` (a file from another version, or edited by hand).
    pub fn reserved<T: DeserializeOwned>(&self, r: Reserved) -> Result<Option<T>, SettingsError> {
        match self.values.get(r.id()) {
            None => Ok(None),
            Some(v) => T::deserialize(v).map(Some).map_err(|e| SettingsError::Unreadable { id: r.id().to_string(), message: e.to_string() }),
        }
    }

    /// Stores a reserved id's value. Only the commands that own the id call this. Checked
    /// against the size and depth limits; a refused value changes nothing.
    pub fn set_reserved<T: Serialize + ?Sized>(&mut self, r: Reserved, value: &T) -> Result<(), SettingsError> {
        let v = serde_json::to_value(value).map_err(|e| SettingsError::Unreadable { id: r.id().to_string(), message: e.to_string() })?;
        check_size(r.id(), &v)?;
        self.put(r.id(), v)
    }

    /// Removes a reserved id's value.
    pub fn clear_reserved(&mut self, r: Reserved) {
        self.remove(r.id());
    }

    /// The stored recent documents, newest first, without entries no command would have written.
    pub fn stored_recent_documents(&self) -> Vec<String> {
        let list = self.reserved::<Vec<String>>(Reserved::RecentDocuments).ok().flatten().unwrap_or_default();
        list.into_iter().filter(|p| !p.is_empty() && p.len() <= MAX_RECENT_PATH_BYTES).take(MAX_RECENT_DOCUMENTS).collect()
    }

    /// The recent documents whose files still exist, newest first.
    pub fn recent_documents(&self) -> Vec<String> {
        self.stored_recent_documents().into_iter().filter(|p| std::path::Path::new(p).exists()).collect()
    }

    /// Puts `path` first in the recent documents, as an absolute path, once, keeping at most
    /// [`MAX_RECENT_DOCUMENTS`]. `file.open`, `file.save` and `file.saveAs` call it.
    pub fn remember_document(&mut self, path: &std::path::Path) -> Result<(), SettingsError> {
        let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned();
        if full.is_empty() || full.len() > MAX_RECENT_PATH_BYTES {
            return Err(SettingsError::TooLarge { what: "a recent document's path".into(), size: full.len(), limit: MAX_RECENT_PATH_BYTES });
        }
        let mut list = self.stored_recent_documents();
        list.retain(|p| *p != full);
        list.insert(0, full);
        list.truncate(MAX_RECENT_DOCUMENTS);
        self.set_reserved(Reserved::RecentDocuments, &list)
    }

    fn put(&mut self, id: &str, value: Value) -> Result<(), SettingsError> {
        check_size(id, &value)?;
        if self.values.get(id) == Some(&value) {
            return Ok(());
        }
        if !self.values.contains_key(id) && self.values.len() >= MAX_ENTRIES {
            return Err(SettingsError::TooLarge { what: "the number of settings".into(), size: self.values.len() + 1, limit: MAX_ENTRIES });
        }
        // A value that gets smaller is taken whatever the others take.
        let (old, new) = (self.values.get(id).map_or(0, json_size), json_size(&value));
        if new > old {
            let others = self.values.iter().filter(|(k, _)| *k != id).map(|(k, v)| k.len().saturating_add(json_size(v)));
            let size = others.fold(id.len().saturating_add(new), usize::saturating_add);
            if size > MAX_FILE_BYTES {
                return Err(SettingsError::TooLarge { what: "all settings together".into(), size, limit: MAX_FILE_BYTES });
            }
        }
        Arc::make_mut(&mut self.values).insert(id.to_string(), value);
        self.revision += 1;
        Ok(())
    }

    fn remove(&mut self, id: &str) {
        if self.values.contains_key(id) {
            Arc::make_mut(&mut self.values).remove(id);
            self.revision += 1;
        }
    }

    /// The ids whose stored values differ from `before`'s (set, changed or removed), sorted.
    pub fn changed_keys(&self, before: &UserSettings) -> Vec<String> {
        if Arc::ptr_eq(&self.values, &before.values) {
            return Vec::new();
        }
        let mut keys: Vec<String> = self.values.iter().filter(|(k, v)| before.values.get(*k) != Some(*v)).map(|(k, _)| k.clone()).collect();
        keys.extend(before.values.keys().filter(|k| !self.values.contains_key(*k)).cloned());
        keys.sort();
        keys
    }

    /// The stored ids and values, without the defaults: what a settings file keeps.
    pub fn stored(&self) -> &BTreeMap<String, Value> {
        &self.values
    }

    /// Gives the entry `id` the value it has in `before`, or none when it has none there.
    pub fn put_back(&mut self, id: &str, before: &UserSettings) {
        if self.values.get(id) == before.values.get(id) {
            return;
        }
        let values = Arc::make_mut(&mut self.values);
        match before.values.get(id) {
            Some(value) => values.insert(id.to_string(), value.clone()),
            None => values.remove(id),
        };
        self.revision = self.revision.saturating_add(1);
    }

    /// The settings file: `{"version": 1, "settings": {id: value…}}`, ids sorted.
    pub fn to_json(&self) -> Vec<u8> {
        let file = json!({ "version": FILE_VERSION, "settings": self.values.as_ref() });
        serde_json::to_vec_pretty(&file).unwrap_or_default()
    }

    /// Reads a settings file. The file as a whole must be well-formed and within the limits;
    /// single entries that are not are dropped and reported, so one bad value does not lose the
    /// others. Ids GlyphCraft does not know are kept as they are (a newer version's settings
    /// survive a session of an older one).
    pub fn from_json(bytes: &[u8]) -> Result<(UserSettings, Vec<String>), SettingsError> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(SettingsError::TooLarge { what: "the settings file".into(), size: bytes.len(), limit: MAX_FILE_BYTES });
        }
        let file: Value = serde_json::from_slice(bytes).map_err(|e| SettingsError::File(e.to_string()))?;
        let Some(obj) = file.as_object() else { return Err(SettingsError::File(format!("expected an object, found {}", kind_of(&file)))) };
        match obj.get("version").and_then(Value::as_u64) {
            Some(v) if v <= FILE_VERSION => {}
            Some(v) => return Err(SettingsError::File(format!("version {v} is newer than this GlyphCraft reads ({FILE_VERSION})"))),
            None => return Err(SettingsError::File("it has no version".into())),
        }
        let entries = match obj.get("settings") {
            Some(Value::Object(m)) => m,
            None => return Ok((UserSettings::new(), Vec::new())),
            Some(other) => return Err(SettingsError::File(format!("`settings` must be an object, found {}", kind_of(other)))),
        };
        UserSettings::from_entries(entries)
    }

    /// The store of the ids and values another file layout holds (`config.toml`), checked as [`UserSettings::from_json`]
    /// checks them.
    pub fn from_entries(entries: &Map<String, Value>) -> Result<(UserSettings, Vec<String>), SettingsError> {
        if entries.len() > MAX_ENTRIES {
            return Err(SettingsError::TooLarge { what: "the number of settings".into(), size: entries.len(), limit: MAX_ENTRIES });
        }
        let mut values = BTreeMap::new();
        let mut problems = Vec::new();
        for (id, value) in entries {
            if id.len() > MAX_ID_BYTES {
                problems.push(SettingsError::TooLarge { what: "a setting id".into(), size: id.len(), limit: MAX_ID_BYTES }.to_string());
                continue;
            }
            let checked = check_size(id, value).and_then(|()| match setting(id) {
                Some(def) => check_kind(def, value),
                None => Ok(()),
            });
            match checked {
                Ok(()) => {
                    values.insert(id.clone(), value.clone());
                }
                Err(e) => problems.push(format!("{e}; the default is used")),
            }
        }
        Ok((UserSettings { values: Arc::new(values), revision: 0 }, problems))
    }

    /// [`UserSettings::from_json`] that always gives a store: the defaults when the file cannot
    /// be read, with the reason among the problems.
    pub fn load(bytes: &[u8]) -> (UserSettings, Vec<String>) {
        match UserSettings::from_json(bytes) {
            Ok(loaded) => loaded,
            Err(e) => (UserSettings::new(), vec![format!("{e}; the default settings are used")]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_and_reload() {
        let mut s = UserSettings::new();
        assert_eq!(s.get("appearance.displayUnicodeValue").unwrap(), json!(false));
        s.set("appearance.displayUnicodeValue", json!(true)).unwrap();
        s.set_reserved(Reserved::VisibleScripts, &["latin", "greek"]).unwrap();
        let (back, problems) = UserSettings::load(&s.to_json());
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.get("appearance.displayUnicodeValue").unwrap(), json!(true));
        assert_eq!(back.reserved::<Vec<String>>(Reserved::VisibleScripts).unwrap(), Some(vec!["latin".to_string(), "greek".to_string()]));
        // null returns a setting to its default.
        let mut back = back;
        back.set("appearance.displayUnicodeValue", Value::Null).unwrap();
        assert_eq!(back.get("appearance.displayUnicodeValue").unwrap(), json!(false));
    }

    #[test]
    fn an_old_file_with_one_guide_opacity_fades_all_but_the_height_lines() {
        let old = br#"{"version": 1, "settings": {"appearance.guideOpacity": 40}}"#;
        let (s, problems) = UserSettings::load(old);
        assert!(problems.is_empty(), "{problems:?}");
        let all = s.guide_opacities();
        assert_eq!(all.len(), 5);
        assert!(all.iter().all(|(kind, v)| *v == if kind == "metricLines" { json!(100.0) } else { json!(40) }), "{all:?}");
        assert_eq!(UserSettings::new().guide_opacities().values().next(), Some(&json!(100.0)));
    }

    #[test]
    fn reserved_values_are_size_limited_and_checked_on_read() {
        let mut s = UserSettings::new();
        let deep = (0..100).fold(json!(0), |v, _| json!([v]));
        assert!(matches!(s.set_reserved(Reserved::Filters, &deep), Err(SettingsError::TooLarge { .. })));
        let big = "x".repeat(MAX_VALUE_BYTES + 1);
        assert!(matches!(s.set_reserved(Reserved::Filters, &big), Err(SettingsError::TooLarge { .. })));
        assert_eq!(s, UserSettings::new(), "refused values change nothing");
        assert!(matches!(s.reserved::<Vec<String>>(Reserved::Filters), Ok(None)));
        s.set_reserved(Reserved::Filters, &json!({"not": "a list"})).unwrap();
        assert!(matches!(s.reserved::<Vec<String>>(Reserved::Filters), Err(SettingsError::Unreadable { .. })));
    }

    #[test]
    fn all_settings_together_are_limited() {
        let mut s = UserSettings::new();
        let big = |bytes: usize| Value::String("a".repeat(bytes));
        let taken = (0..16).take_while(|i| s.put(&format!("big.{i}"), big(MAX_VALUE_BYTES - 2)).is_ok()).count();
        assert_eq!(taken, MAX_FILE_BYTES / MAX_VALUE_BYTES - 1);
        assert!(matches!(s.put("big.more", big(MAX_VALUE_BYTES - 2)), Err(SettingsError::TooLarge { .. })));
        assert!(s.put("big.0", big(10)).is_ok() && s.put("big.more", big(10)).is_ok());
    }

    #[test]
    fn corrupt_files_give_defaults_and_a_report() {
        for bytes in [&b"{not json"[..], b"[]", b"{\"settings\": {}}", b"{\"version\": 99}", &[0xff, 0xfe, 0x00][..], &vec![b'['; 10_000][..]] {
            let (s, problems) = UserSettings::load(bytes);
            assert_eq!(s, UserSettings::new());
            assert_eq!(problems.len(), 1, "{problems:?}");
        }
        // One bad entry is dropped; the others and unknown ids are kept.
        let file = br#"{"version": 1, "settings": {"appearance.displayUnicodeValue": 3, "start.showAtLaunch": false, "later.setting": [1]}}"#;
        let (s, problems) = UserSettings::load(file);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("appearance.displayUnicodeValue"), "{problems:?}");
        assert_eq!(s.get("appearance.displayUnicodeValue").unwrap(), json!(false));
        assert_eq!(s.get_bool("start.showAtLaunch"), Some(false));
        assert!(String::from_utf8(s.to_json()).unwrap().contains("later.setting"));
    }
}
