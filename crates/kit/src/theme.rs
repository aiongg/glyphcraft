//! The app's own theme: craft draws its panels, menus and controls in the colors of [`LIGHT`] and [`DARK`]. The theme pins
//! what they say; craft derives the rest from its seeds.

use std::sync::{Arc, LazyLock};

use craft::theme::{
    AppSizes, ColorToken, ModePins, ModeSeeds, Pins, RadiusSeed, Rgba, SeedOverrides, Seeds, ShapeSeed, Status, ThemeDef, ThemeId, builtins,
};
use craft::ui::runtime::env::RootEnv;

use crate::look::{DARK, LIGHT, Look, size};

/// The id of the theme.
pub const ID: &str = "glyphcraft.theme";

fn rgba(c: egui::Color32) -> Rgba {
    Rgba(c.to_srgba_unmultiplied())
}

fn pins(look: &Look) -> Pins {
    use ColorToken as T;
    let pinned = [
        (T::SurfaceBackground, look.frame),
        (T::SurfaceChrome, look.frame),
        (T::SurfaceTitle, look.frame),
        (T::SurfacePage, look.paper),
        (T::SurfacePanel, look.pane),
        (T::SurfaceRaised, look.paper),
        (T::SurfaceControl, look.paper),
        (T::SurfaceSunken, look.paper),
        (T::TextNormal, look.text),
        (T::TextMuted, look.quiet),
        (T::AccentIndicator, look.hold),
        (T::AccentText, look.hold),
        (T::AccentSoft, look.soft),
        (T::LineControlEdge, look.edge),
        (T::LineDivider, look.line),
        (T::LineFocus, look.hold),
    ];
    Pins::from_iter(pinned.map(|(token, color)| (token, rgba(color))))
}

fn seeds(look: &Look) -> Seeds {
    let [warn, bad, good] = look.marks.map(rgba);
    Seeds { neutral: rgba(look.quiet), accent: rgba(look.hold), status: Status { good, warn, bad, info: rgba(look.hold) } }
}

/// The theme, over craft's first built-in one.
fn own() -> Option<Arc<ThemeDef>> {
    let mut theme = builtins().first()?.clone();
    theme.id = ThemeId::parse(ID).ok()?;
    "GlyphCraft".clone_into(&mut theme.name);
    theme.version = 1;
    theme.based_on = None;
    theme.author = None;
    theme.description = Some("The look GlyphCraft comes with.".to_owned());
    theme.seeds = seeds(&LIGHT);
    let dark = seeds(&DARK);
    let status = Status { good: Some(dark.status.good), warn: Some(dark.status.warn), bad: Some(dark.status.bad), info: Some(dark.status.info) };
    theme.mode_seeds =
        ModeSeeds { light: SeedOverrides::default(), dark: SeedOverrides { neutral: Some(dark.neutral), accent: Some(dark.accent), status } };
    theme.pins = ModePins { light: pins(&LIGHT), dark: pins(&DARK) };
    theme.high_contrast = ModePins::default();
    let radius = RadiusSeed { control: Some(size::RADIUS), button: Some(size::RADIUS), surface: Some(size::RADIUS_MENU), ..RadiusSeed::default() };
    theme.shape = Some(ShapeSeed { radius: Some(radius), radius_offset: None, edge: None, knob: None, wells: None });
    theme.apps.clear();
    Some(Arc::new(theme))
}

/// The sizes craft gives the fixed parts of the window, where they are the app's own.
fn sizes() -> Arc<AppSizes> {
    static SIZES: LazyLock<Arc<AppSizes>> = LazyLock::new(|| {
        let sizes = serde_json::json!({ "all": { "size.bar.options": size::BAR } });
        Arc::new(AppSizes::parse_or_default(sizes.to_string().as_bytes()))
    });
    Arc::clone(&SIZES)
}

/// `root` with the app's own look. Without a theme craft accepts it keeps craft's.
pub fn dress(mut root: RootEnv) -> RootEnv {
    root.sizes = sizes();
    match own() {
        Some(theme) => root.library_theme(theme),
        None => {
            log::error!("the app's own theme can't be made");
            root
        }
    }
}
