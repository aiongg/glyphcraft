//! Which menu rows fold into others, for the menu bar the engine describes (`menus.bar`).
//!
//! These are the engine-command rows of the window's own tables in `crates/ui/src/app/menu_alternates.rs`. The window
//! keeps its copy, which also pairs its own commands, until it is replaced; change both together. The pairs of window
//! commands are `alternate` in `crate::window_commands`.

/// `(base, alternate)`: the command a row runs, and the one it runs while Option (Alt) is held. The alternate has no
/// row of its own.
pub const ALTERNATES: &[(&str, &str)] = &[
    ("path.tidyUpPaths", "path.tidyUpPathsForAllMasters"),
    ("path.correctPathDirection", "path.correctPathDirectionForAllMasters"),
    ("path.reverseContours", "path.reverseContoursForAllMasters"),
    ("path.roundCoordinates", "path.roundCoordinatesForAllMasters"),
    ("path.alignSelection", "path.alignSelectionInAllMasters"),
    ("path.removeOverlap", "path.removeOverlapForAllMasters"),
    ("glyph.setAnchors", "glyph.setAnchorsForAllMasters"),
    ("glyph.resetAnchors", "glyph.resetAnchorsForAllMasters"),
    ("glyph.decomposeGlyph", "glyph.decomposeGlyphForAllMasters"),
    ("glyph.updateMetrics", "glyph.updateMetricsForAllMasters"),
    ("path.addExtremes", "path.forceExtremes"),
    ("path.selectionToBackground", "path.addSelectionToBackground"),
    ("path.assignBackground", "path.clearBackground"),
    ("view.closeTab", "view.reopenLastClosedTab"),
];

/// Engine commands whose menu row a dialog's row takes: the dialog runs the command and shows its result. The command
/// keeps its id for keys, the command palette and agents.
pub const DIALOG_ROWS: &[&str] = &[
    "kerning.auditExceptions",
    "kerning.matchAcrossMasters",
    "kerning.autoKern",
    "kerning.kernToDistance",
    "kerning.removePairsByRule",
    "kerning.verticalFromHorizontal",
    "font.overlayFonts",
];

/// The menus of the menu bar, in order. A row whose path starts elsewhere is not shown.
pub const MENU_ORDER: &[&str] = &["File", "Edit", "Font", "Glyph", "Path", "Filter", "View", "Script", "Window", "Help"];

/// The command the row of `id` runs while Option is held.
pub fn alternate(id: &str) -> Option<&'static str> {
    ALTERNATES.iter().find(|(base, _)| *base == id).map(|(_, alt)| *alt)
}

/// Whether `id` is the Option alternate of another row, and so has none of its own.
pub fn is_alternate(id: &str) -> bool {
    ALTERNATES.iter().any(|(_, alt)| *alt == id)
}

/// Whether a dialog's row takes the place of the row of `id`.
pub fn row_taken_by_dialog(id: &str) -> bool {
    DIALOG_ROWS.contains(&id)
}
