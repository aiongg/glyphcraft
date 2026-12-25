//! Menu rows greyed out because the font, the selection or the window lacks what their command works on, beyond the
//! rules on targets in `menu_states`: the reason is the row's tooltip. Commands with a dialog are listed here when the
//! dialog would have nothing to offer. Engine and shell commands alike.

use glyphcraft_engine::color::palette;

use super::GlyphCraftApp;
use crate::places::doors;
use crate::places::edit::layers::Peek;
use crate::places::edit::ligature;
use crate::places::make;

/// The commands [`missing`] has a rule for.
pub const NEEDS: &[&str] = &[
    "file.listVersions",
    "bitmap.exportStrikes",
    "window.bitmapEditor",
    "file.exportResults",
    "color.generateDarkPalette",
    "edit.copyMetrics",
    "component.copyTransformation",
    "edit.storeSelection",
    "script.saveActionSet",
    "view.leftPane",
    "view.rightPane",
    "view.resetWindow",
    crate::places::commands::SPLIT,
    make::MAKE,
    crate::places::commands::ONE_GLYPH,
    crate::places::commands::PREVIOUS,
    crate::places::commands::NEXT,
    doors::ADD,
    doors::REPLACE,
    ligature::MAKE,
    Peek::Similar.command(),
    Peek::Styles.command(),
    Peek::Saved.command(),
];

/// [`missing`] as this thread may know it: what is kept for somebody else counts as nothing, since a row that can run would tell
/// how their export went or what they built.
pub fn missing_told(app: &GlyphCraftApp, id: &str) -> Option<String> {
    match id {
        "file.exportResults" if !app.view.export_results.tells_here() => Some(super::export_results::NOTHING_YET.to_string()),
        "script.saveActionSet" if !app.view.actions.tells_set() => Some(NO_SET.to_string()),
        _ => missing(app, id),
    }
}

/// Why there is no action set to save.
const NO_SET: &str = "build an action set in Script › Actions first";

/// What is missing for the command `id`, as an instruction; `None` when it can run or has no rule. The engine's own
/// `enabled` greys out its commands while no font is open.
pub fn missing(app: &GlyphCraftApp, id: &str) -> Option<String> {
    let need = |lacking: bool, why: &str| lacking.then(|| why.to_string());
    if id == "script.saveActionSet" {
        return need(app.view.actions.set.is_empty(), NO_SET);
    }
    if id == "file.exportResults" {
        return need(app.view.export_results.rows.is_empty(), super::export_results::NOTHING_YET);
    }
    if crate::places::commands::ROWS.contains(&id) {
        let Some(places) = &app.places else { return need(true, "only the new window design has this") };
        return match id {
            "view.leftPane" => need(!places.has_pane(true), "nothing stands at the left here"),
            "view.rightPane" => need(!places.has_pane(false), "nothing stands at the right here"),
            crate::places::commands::SPLIT => need(places.doc.is_none(), "open a font first"),
            make::MAKE => make::lacks(app),
            crate::places::commands::ONE_GLYPH => need(places.one_glyph().is_none(), "go to Edit first"),
            crate::places::commands::PREVIOUS | crate::places::commands::NEXT if places.one_glyph().is_none() => need(true, "go to Edit first"),
            crate::places::commands::PREVIOUS => need(!places.has_in_line(false), "no glyph comes before it in the line"),
            crate::places::commands::NEXT => need(!places.has_in_line(true), "no glyph comes after it in the line"),
            doors::ADD | doors::REPLACE => doors::lacks(app, id),
            ligature::MAKE => ligature::lacks(app).map(str::to_string),
            _ => None,
        };
    }
    if let Some(peek) = Peek::of_command(id) {
        return crate::places::commands::peek_lacks(app, peek).map(str::to_string);
    }
    let Ok(font) = app.session.font() else { return need(id == "window.bitmapEditor", "open a font first") };
    let edits = app.targets_chosen() && !app.font_view_shows();
    match id {
        "file.listVersions" => need(app.session.active().is_some_and(|d| d.path.is_none()), "save the font to a file first"),
        "bitmap.exportStrikes" | "window.bitmapEditor" => {
            need(font.bitmap_strikes.is_empty(), "the font has no bitmap strikes: add one with Font › Bitmap Strikes… first")
        }
        "color.generateDarkPalette" => {
            need(palette::read(font, None).is_ok_and(|p| p.palettes().is_empty()), "the font has no color palettes: add one in Font Info first")
        }
        "edit.copyMetrics" => need(!app.targets_chosen(), "select the glyphs to change first"),
        "component.copyTransformation" if edits && app.view.edits_background() => {
            need(true, "this changes the foreground: leave the background first")
        }
        "component.copyTransformation" if !edits => need(true, "edit a glyph with two or more components first"),
        "component.copyTransformation" => {
            need(crate::dialogs::copy_to::shown_components(app) < 2, "the glyph has fewer than two components in this layer")
        }
        "edit.storeSelection" => {
            let s = &app.view.selected().selection;
            let nothing = s.points.is_empty() && s.shapes.is_empty() && s.anchors.is_empty();
            need(
                !edits || nothing,
                if edits { "select nodes, components or anchors first" } else { "edit a glyph and select nodes, components or anchors first" },
            )
        }
        _ => None,
    }
}
