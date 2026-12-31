//! The `com.glyphcraft.*` user-data keys: where GlyphCraft keeps the data of features that neither
//! `.glyphs` nor UFO has a field for, on the object the data belongs to. Both formats keep user
//! data they do not know, so these survive a round trip. Plan: `docs/plans/M13.md` § 3 (secondary
//! features' stored data). This list is fixed; a package that needs another key adds it here in
//! its own change.
//!
//! The lib keys that hold model fields a UFO or designspace has no place for are not user data and
//! not in this list: `glyphcraft_io_ufo` writes and reads them (`docs/spec/30-source-formats.md`
//! § 3.1a).
//!
//! Values are plist values (dictionaries, arrays, strings, numbers); each constant's doc gives
//! the shape and the package that reads and writes it.

/// The object a key is stored on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Font,
    Glyph,
    Layer,
    Path,
    Node,
    Anchor,
    Component,
    Guide,
    Master,
    /// The user settings store, not a document.
    Settings,
}

/// An anchor's position expressions: `{"x"?: "<expr>", "y"?: "<expr>"}` in `glyphcraft_geom::expr`
/// syntax (M13.16, `anchor.positionExpressions`).
pub const ANCHOR_EXPRESSIONS: &str = "com.glyphcraft.anchorExpressions";
/// A glyph's or layer's automatic layer recipe: a recipe string with directives (M13.16,
/// `glyph.setAutoLayerRecipe`).
pub const AUTO_LAYER_RECIPE: &str = "com.glyphcraft.autoLayerRecipe";
/// A glyph's stored selections: an array of `{"name", "nodes": [[shape, node]…], "anchors": […],
/// "components": […]}` (M13.32, `edit.storeSelection`).
pub const STORED_SELECTIONS: &str = "com.glyphcraft.storedSelections";
/// A path's contour name: a string (M13.27, `path.nameContour`).
pub const CONTOUR_NAME: &str = "com.glyphcraft.contourName";
/// A node's servant link: `{"axis": "x"|"y"|"both", "masters": [node indices]}` (M13.33,
/// `path.setServantNode`).
pub const SERVANT: &str = "com.glyphcraft.servant";
/// A node's stroke width for the Thickness tool: `[left, right]` in font units (M13.38).
pub const NODE_WIDTH: &str = "com.glyphcraft.nodeWidth";
/// The width points between the nodes of a stroke, on the node that ends their segment: an array of
/// `{"at", "left", "right"}`, the segment's parameter from 0 to 1 and widths in font units
/// (`path.addPenPoint`, `crate::width_points`).
pub const WIDTH_POINTS: &str = "com.glyphcraft.widthPoints";
/// The angle and the rates of a node's own stroke width (`crate::node_width`).
pub const NODE_PEN: &str = "com.glyphcraft.nodePen";
/// A corner that was cut, on its first node: `{"kind": "round"|"inkTrap"|"open"|"loop", "size": number, "before", "corner",
/// "after"}`, the last three `[now, was]`, each a flat list of coordinates from that node: the points of the curve before
/// the corner, of the corner and of the curve after it (`path.setCorner`).
pub const CORNER: &str = "com.glyphcraft.corner";
/// A guide's thickness, in font units (M13.36, `guide.setThickness`).
pub const GUIDE_THICKNESS: &str = "com.glyphcraft.guideThickness";
/// A guide's markers: an array of positions along the guide, in font units (M13.36,
/// `guide.addMarkers`).
pub const GUIDE_MARKERS: &str = "com.glyphcraft.guideMarkers";
/// A guide's appearance: `{"style"?: "solid"|"dashed"}`. Not written: a guide's colour is its own
/// `color` field (M13.36, `guide.setAppearance`).
pub const GUIDE_APPEARANCE: &str = "com.glyphcraft.guideAppearance";
/// How strongly a guide pulls dragged points: the snapping distance in screen points (M13.36,
/// `guide.setAppearance`; `crate::guide_data`).
pub const GUIDE_MAGNETIC: &str = "com.glyphcraft.guideMagnetic";
/// A power guide's links: an array of `[shape, node]` it moves, `[glyph, shape, node]` for a
/// global guide (M13.36, `guide.makePowerGuide`; `crate::guide_data`).
pub const POWER_GUIDE_LINKS: &str = "com.glyphcraft.powerGuideLinks";
/// The links of a master's metric lines and alignment zones: an array of
/// `[metric, zone, glyph, shape, node]`, `zone` 0 for the line and 1 for its zone's far edge
/// (`guide.makePowerGuide`; `crate::guide_data`).
pub const POWER_LINE_LINKS: &str = "com.glyphcraft.powerLineLinks";
/// A glyph's status: the integer code of one of the font's status definitions (M13.39,
/// `glyph.setStatus`).
pub const GLYPH_STATUS: &str = "com.glyphcraft.status";
/// The font's status definitions: an array of `{"code", "color": [r, g, b, a], "isDefault"?: 1,
/// "name"}` (M13.39, `font.setStatusDefinitions`).
pub const STATUS_DEFINITIONS: &str = "com.glyphcraft.statusDefinitions";
/// The user's export profiles: an array of `{"name", "params": {…}}` (M13.43,
/// `file.saveExportProfile`).
pub const EXPORT_PROFILES: &str = "com.glyphcraft.exportProfiles";
/// A glyph or master added from a linked source (Import Font, Import Master): the parameter's path as
/// written (M7.12). Never written to a file: saving leaves linked glyphs and masters out.
pub const LINKED_SOURCE: &str = "com.glyphcraft.linkedSource";
/// The font's audit settings: `{"defaultProfile"?, "config"?: {check: {threshold: number}},
/// "values"?: {name: value}, "ignored"?: [{"check", "glyph"?, "master"?, "location"?, "reason"?,
/// "date"?}], "profiles"?: [profile]}` (M12.59, `glyphcraft_audit::profile`).
pub const AUDIT: &str = "com.glyphcraft.audit";
/// The font's record: `{"made"?: {name: text}, "noted"?: {name: text}}`, each text a JSON value: what people made
/// in the window (sets, texts) and what the app noted by itself (`font.record.set`, `font.record.note`).
pub const RECORD: &str = "com.glyphcraft.record";
/// The font's cross-axis mappings: `{"description"?, "mappings": [{"description"?, "input": {tag:
/// number}, "output": {tag: number}}]}` in design coordinates (M13.48, `font.setCrossAxisMappings`).
pub const CROSS_AXIS_MAPPINGS: &str = "com.glyphcraft.crossAxisMappings";
/// The building blocks of style names: `{tag: [{"name", "place": number, "elidable"?: 0|1, "names"?: {language: text}}]}`
/// in design coordinates (`font.nameParticles.set`; `crate::particles`).
pub const NAME_PARTICLES: &str = "com.glyphcraft.nameParticles";
/// A component's own place in the design space: `{tag: number}` in design coordinates (M6.24,
/// `component.setInstanceLocation`; `crate::pinned`).
pub const COMPONENT_LOCATION: &str = "com.glyphcraft.componentLocation";

/// A source layer left out of interpolation: the integer 1 (M9.37, `glyph.setSourceActive`,
/// `glyphcraft_interp::sources`). A layer without the key takes part.
pub const SOURCE_INACTIVE: &str = "com.glyphcraft.sourceInactive";

/// A master layer whose sides somebody set though it is as wide as a new one: the integer 1
/// (`spacing.listUnspaced`). Any other width says so by itself.
pub const SPACED: &str = "com.glyphcraft.spaced";

/// A form of an accent, such as `acutecomb.case`, that letters took when it was first drawn: the integer 1. Drawn again it
/// changes no letter (`glyphcraft_components`' forms).
pub const FORM_TAKEN: &str = "com.glyphcraft.formTaken";

/// What a glyph is a form for: `{letter: text, places: (text, …)}`, the part it stands for and the places it is drawn for,
/// such as `initial/right`; without places it is the normal drawing (`glyphcraft_components::build`).
pub const FORM_FOR: &str = "com.glyphcraft.formFor";

/// Every key with the object it is stored on.
pub const ALL: &[(&str, Owner)] = &[
    (ANCHOR_EXPRESSIONS, Owner::Anchor),
    (AUTO_LAYER_RECIPE, Owner::Layer),
    (STORED_SELECTIONS, Owner::Glyph),
    (CONTOUR_NAME, Owner::Path),
    (SERVANT, Owner::Node),
    (NODE_WIDTH, Owner::Node),
    (WIDTH_POINTS, Owner::Node),
    (NODE_PEN, Owner::Node),
    (CORNER, Owner::Node),
    (GUIDE_THICKNESS, Owner::Guide),
    (GUIDE_MARKERS, Owner::Guide),
    (GUIDE_APPEARANCE, Owner::Guide),
    (GUIDE_MAGNETIC, Owner::Guide),
    (POWER_GUIDE_LINKS, Owner::Guide),
    (POWER_LINE_LINKS, Owner::Master),
    (GLYPH_STATUS, Owner::Glyph),
    (STATUS_DEFINITIONS, Owner::Font),
    (EXPORT_PROFILES, Owner::Settings),
    (LINKED_SOURCE, Owner::Glyph),
    (AUDIT, Owner::Font),
    (RECORD, Owner::Font),
    (CROSS_AXIS_MAPPINGS, Owner::Font),
    (NAME_PARTICLES, Owner::Font),
    (COMPONENT_LOCATION, Owner::Component),
    (SOURCE_INACTIVE, Owner::Layer),
    (SPACED, Owner::Layer),
    (FORM_TAKEN, Owner::Glyph),
    (FORM_FOR, Owner::Glyph),
];

/// Whether `key` is one of GlyphCraft's own keys.
pub fn is_glyphcraft_key(key: &str) -> bool {
    key.starts_with("com.glyphcraft.")
}
