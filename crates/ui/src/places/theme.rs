//! GlyphCraft's own look as a theme of the family, the default until the person chooses another (`app::suite`), and the
//! sizes the window with places gives craft's fields, menus and dialogs.
//!
//! The theme pins what [`LIGHT`] and [`DARK`] say; craft derives the rest from its seeds. The colours craft has no token
//! for are in `looks.rs`.

use std::sync::{Arc, LazyLock, OnceLock};

use craft::theme::format::{to_file, write};
use craft::theme::{
    AppSizes, ColorToken, ModePins, ModeSeeds, Pins, RadiusSeed, Rgba, SeedOverrides, Seeds, ShapeSeed, Size, Status, ThemeDef, ThemeId, builtins,
};
use craft::theme_store::ThemeRecord;

use super::tokens::{DARK, LIGHT, Look, Sizes, part, size};

/// The id of the theme.
pub const ID: &str = "glyphcraft.theme";

fn rgba(c: egui::Color32) -> Rgba {
    Rgba(c.to_srgba_unmultiplied())
}

/// The tokens the theme fixes to `look`.
pub fn pins(look: &Look) -> [(ColorToken, Rgba); 16] {
    use ColorToken as T;
    [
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
    ]
    .map(|(token, colour)| (token, rgba(colour)))
}

/// The seeds of `look`.
fn seeds(look: &Look) -> Seeds {
    let [warn, bad, good] = look.marks.map(rgba);
    Seeds { neutral: rgba(look.quiet), accent: rgba(look.hold), status: Status { good, warn, bad, info: rgba(look.hold) } }
}

/// The theme.
pub struct Own {
    /// One `Arc` for good: craft finds the resolved tokens by it.
    pub def: Arc<ThemeDef>,
    /// The theme as a file of the library, for craft's list of themes.
    pub record: ThemeRecord,
}

/// The theme, over craft's first built-in one. `None` when craft refuses it, which a test rules out; the window then
/// shows the family's default.
pub fn own() -> Option<&'static Own> {
    static OWN: OnceLock<Option<Own>> = OnceLock::new();
    OWN.get_or_init(|| {
        let mut theme = builtins().first()?.clone();
        theme.id = ThemeId::parse(ID).ok()?;
        theme.name = "GlyphCraft".to_string();
        theme.version = 1;
        theme.based_on = None;
        theme.author = None;
        theme.description = Some("The look GlyphCraft comes with.".to_string());
        theme.seeds = seeds(&LIGHT);
        let dark = seeds(&DARK);
        let status = Status { good: Some(dark.status.good), warn: Some(dark.status.warn), bad: Some(dark.status.bad), info: Some(dark.status.info) };
        theme.mode_seeds =
            ModeSeeds { light: SeedOverrides::default(), dark: SeedOverrides { neutral: Some(dark.neutral), accent: Some(dark.accent), status } };
        theme.pins = ModePins { light: Pins::from_iter(pins(&LIGHT)), dark: Pins::from_iter(pins(&DARK)) };
        theme.high_contrast = ModePins::default();
        let radius =
            RadiusSeed { control: Some(LIGHT.radius), button: Some(LIGHT.radius), surface: Some(LIGHT.radius_menu), ..RadiusSeed::default() };
        theme.shape = Some(ShapeSeed { radius: Some(radius), radius_offset: None, edge: None, knob: None, wells: None });
        theme.apps.clear();
        let file = to_file(&theme).and_then(|file| write(&file));
        let record = file.and_then(|text| ThemeRecord::parse(text.as_bytes())).map_err(|e| log::error!("GlyphCraft's theme: {e}")).ok()?;
        Some(Own { def: Arc::new(theme), record })
    })
    .as_ref()
}

/// The sizes craft's controls have in the window with places, else craft's own. They stay the same under every theme.
/// The title bar of the window with places is its row of menus where it draws `menus`, with the row of the places in the
/// slot of an options bar under it; else it is the row of the places.
pub fn sizes(places: bool, menus: bool) -> Arc<AppSizes> {
    fn places_with(menus: bool) -> Arc<AppSizes> {
        let of = |interface: Size| {
            let sizes = Sizes::of(interface);
            serde_json::json!({
                "size.bar.title": if menus { sizes.menus } else { sizes.top },
                "size.bar.options": sizes.top,
                // The row with the arrows over a column of panels: the least craft allows, since the tabs are what one needs.
                "size.bar.column": 8.0,
                "size.panel_header": sizes.tabs(),
                "size.control.md": sizes.control,
                "size.row.menu": sizes.control,
                "typography.body.size": size::TEXT + sizes.words,
                // The words of craft's own controls are as large as those of a panel.
                "typography.label.size": part::TEXT + sizes.words,
            })
        };
        let sizes = serde_json::json!({ "compact": of(Size::Compact), "comfortable": of(Size::Comfortable) });
        Arc::new(AppSizes::parse_or_default(sizes.to_string().as_bytes()))
    }
    static UNDER_MENUS: LazyLock<Arc<AppSizes>> = LazyLock::new(|| places_with(true));
    static ALONE: LazyLock<Arc<AppSizes>> = LazyLock::new(|| places_with(false));
    static PANELS: LazyLock<Arc<AppSizes>> = LazyLock::new(Arc::default);
    Arc::clone(match (places, menus) {
        (true, true) => &UNDER_MENUS,
        (true, false) => &ALONE,
        (false, _) => &PANELS,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Craft takes the theme as a file, and the file holds the whole theme.
    #[test]
    fn the_theme_can_be_made() {
        let own = own().unwrap();
        assert_eq!(own.def.id.as_str(), ID);
        assert_eq!(own.record.theme, *own.def);
        for menus in [true, false] {
            assert!(!sizes(true, menus).is_empty(), "every size is one craft knows");
        }
    }
}
