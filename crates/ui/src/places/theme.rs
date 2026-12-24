//! The look as a craft theme: craft's fields, menus and dialogs in the colours and sizes of [`super::tokens`].

use std::sync::Arc;

use craft::theme::{ColorToken, ModePins, Pins, Rgba, ThemeDef, ThemeId, builtins};
use craft::ui::runtime::env::RootEnv;

use super::tokens::{DARK, LIGHT, Look, size};

/// The id of the theme.
const ID: &str = "glyphcraft.places";

fn rgba(c: egui::Color32) -> Rgba {
    Rgba(c.to_srgba_unmultiplied())
}

fn pins(look: &Look) -> Pins {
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
    .into_iter()
    .map(|(token, colour)| (token, rgba(colour)))
    .collect()
}

/// The theme, over craft's first built-in one.
fn theme() -> Option<ThemeDef> {
    let mut theme = builtins().first()?.clone();
    theme.id = ThemeId::parse(ID).ok()?;
    theme.pins = ModePins { light: pins(&LIGHT), dark: pins(&DARK) };
    theme.apps.clear();
    Some(theme)
}

/// `root` with the look of the new window.
pub fn dress(root: RootEnv) -> RootEnv {
    let Some(theme) = theme() else { return root };
    let mut root = root.library_theme(Arc::new(theme));
    let sizes = serde_json::json!({ "all": {
        "size.bar.title": size::TOP,
        "size.control.md": size::CONTROL,
        "size.row.menu": size::CONTROL,
        "radius.control": size::RADIUS,
        "radius.button": size::RADIUS,
        "radius.surface": size::RADIUS_MENU,
        "typography.body.size": size::TEXT,
    }});
    root.sizes = Arc::new(craft::theme::AppSizes::parse_or_default(sizes.to_string().as_bytes()));
    root
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_can_be_made() {
        assert_eq!(theme().unwrap().id.as_str(), ID);
        assert!(!dress(RootEnv::new()).sizes.is_empty(), "every size is one craft knows");
    }
}
