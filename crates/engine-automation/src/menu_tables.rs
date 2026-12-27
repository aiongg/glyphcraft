//! Which menu rows fold into others, for the menu bar the engine describes (`menus.bar`).
//!
//! These are the engine-command rows of the window's own tables in `crates/ui/src/app/menu_alternates.rs`. The window
//! keeps its copy, which also pairs its own commands, until it is replaced; change both together. The pairs of window
//! commands are `alternate` in `crate::window_commands`.

use serde_json::{Value, json};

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
    ("path.clearLayer", "path.clearLayerForAllMasters"),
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
    "file.revertTo",
];

/// The rows of a command that needs a word or a number from the person: one per word, in place of the command's own row.
pub struct Variants {
    pub command: &'static str,
    /// The parameter that takes the word.
    pub param: &'static str,
    /// The rows sit in a submenu named after the command.
    pub submenu: bool,
    /// Each word with its row's label. A word of digits is a number.
    pub rows: &'static [(&'static str, &'static str)],
}

impl Variants {
    /// The parameters that the row of `word` gives.
    pub fn params(&self, word: &str) -> Value {
        json!({ self.param: word.parse::<u32>().map_or_else(|_| json!(word), |number| json!(number)) })
    }
}

/// The commands with a row per word, in both menu bars.
pub const VARIANTS: &[Variants] = &[
    Variants { command: "path.scaleToSameSize", param: "dimension", submenu: false, rows: &[("width", "Same Width"), ("height", "Same Height")] },
    Variants {
        command: "path.setServantNode",
        param: "axis",
        submenu: true,
        rows: &[("x", "Follow Horizontally"), ("y", "Follow Vertically"), ("both", "Follow in Both Directions"), ("none", "Do Not Follow")],
    },
    Variants {
        command: "transform.rotateClockwise",
        param: "angle",
        submenu: false,
        rows: &[("180", "Rotate 180°"), ("90", "Rotate 90° Clockwise")],
    },
    Variants { command: "transform.rotateCounterclockwise", param: "angle", submenu: false, rows: &[("90", "Rotate 90° Counterclockwise")] },
];

/// The rows per word of the command `id`, when it has them.
pub fn variants(id: &str) -> Option<&'static Variants> {
    VARIANTS.iter().find(|v| v.command == id)
}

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
