//! The dock: every panel's id, title and place, and what the dock shows in each.
//!
//! The app layer owns the [`Workspace`] (view state); the dock gets it as a given binding and reports the user's
//! moves as actions, which [`show`] applies. All dock code stays in this module.

use craft::behavior::Axis;
use craft::behavior::dock::{Action, Column, DockEdge, Group, Layout, Node, PanelState, Permissions, SplitSize, Target, Workspace};
use std::sync::Arc;

use craft::ui::contract::{Bind, BodyCx, PlainData, ShowContainer as _, Tracked};
use craft::ui::docking::{DockConfig, DockPanels, GroupAt, PanelSpec, PanelSpecs};
use craft::ui::layout_components::Stack;
use craft::ui::patterns::dock::DockArea;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::runtime::focus;
use craft::ui::shell::CanvasPanel;
use egui::{Event, Key, Ui, ViewportId};

use crate::app::models::Models;
use crate::app::timing::time;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::edit::frame::panels as own;
use crate::{canvas, panels};

/// Every panel of the window. Add a variant, its id in [`PanelId::id`], its title in [`PanelWords`] and its arm in
/// [`Panels::body`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelId {
    /// The document area: the tab strip over Font View or the showing Edit View tab's canvas (`shell::tabs`).
    Document,
    Sidebar,
    /// The glyph part of the Info box: name, width and sidebearings.
    GlyphMetrics,
    InfoBox,
    Dimensions,
    FitCurve,
    Layers,
    Transformations,
    RelatedGlyphs,
    ReferenceFont,
    Selections,
    Measurements,
    PairsAndPhrases,
    Stroke,
    SmartComponent,
    Attributes,
    AnchorContext,
    Modules,
    /// The glyph's sources and how much each contributes (`palette.glyphSources`).
    GlyphSources,
    SelectionInfo,
    CommandConsole,
    HintingWaterfall,
    TextPreview,
    Preview,
    SpaceCenter,
    KerningWindow,
    KerningPairsPreview,
    KerningGroupsEditor,
    GlyphInfo,
    FontAudit,
    TableViewer,
    CompareFonts,
    CompareFamily,
    CompareInList,
    Project,
    FontInfo,
    ShapeOrder,
    /// The Bitmap Glyph Editor: one glyph of one strike, drawn pixel by pixel (`window.bitmapEditor`).
    BitmapEditor,
    /// A panel of Edit by its id, listed in `places::edit::frame::panels` and not in [`PanelId::ALL`].
    Own(&'static str),
}

impl PanelId {
    /// Every panel of the window with panels, in the Window menu's order.
    pub const ALL: &[PanelId] = &[
        PanelId::Document,
        PanelId::Sidebar,
        PanelId::GlyphMetrics,
        PanelId::InfoBox,
        PanelId::Dimensions,
        PanelId::FitCurve,
        PanelId::Layers,
        PanelId::Transformations,
        PanelId::RelatedGlyphs,
        PanelId::ReferenceFont,
        PanelId::Selections,
        PanelId::Measurements,
        PanelId::PairsAndPhrases,
        PanelId::Stroke,
        PanelId::SmartComponent,
        PanelId::Attributes,
        PanelId::AnchorContext,
        PanelId::Modules,
        PanelId::GlyphSources,
        PanelId::SelectionInfo,
        PanelId::CommandConsole,
        PanelId::HintingWaterfall,
        PanelId::TextPreview,
        PanelId::Preview,
        PanelId::SpaceCenter,
        PanelId::KerningWindow,
        PanelId::KerningPairsPreview,
        PanelId::KerningGroupsEditor,
        PanelId::GlyphInfo,
        PanelId::FontAudit,
        PanelId::TableViewer,
        PanelId::CompareFonts,
        PanelId::CompareFamily,
        PanelId::CompareInList,
        PanelId::Project,
        PanelId::FontInfo,
        PanelId::ShapeOrder,
        PanelId::BitmapEditor,
    ];

    /// The stable id commands and saved layouts use.
    pub fn id(self) -> &'static str {
        match self {
            PanelId::Document => "document",
            PanelId::Sidebar => "sidebar",
            PanelId::GlyphMetrics => "glyphMetrics",
            PanelId::InfoBox => "infoBox",
            PanelId::Dimensions => "dimensions",
            PanelId::FitCurve => "fitCurve",
            PanelId::Layers => "layers",
            PanelId::Transformations => "transformations",
            PanelId::RelatedGlyphs => "relatedGlyphs",
            PanelId::ReferenceFont => "referenceFont",
            PanelId::Selections => "selections",
            PanelId::Measurements => "measurements",
            PanelId::PairsAndPhrases => "pairsAndPhrases",
            PanelId::Stroke => "stroke",
            PanelId::SmartComponent => "smartComponent",
            PanelId::Attributes => "attributes",
            PanelId::AnchorContext => "anchorContext",
            PanelId::Modules => "modules",
            PanelId::GlyphSources => "glyphSources",
            PanelId::SelectionInfo => "selectionInfo",
            PanelId::CommandConsole => "commandConsole",
            PanelId::HintingWaterfall => "hintingWaterfall",
            PanelId::TextPreview => "textPreview",
            PanelId::Preview => "preview",
            PanelId::SpaceCenter => "spaceCenter",
            PanelId::KerningWindow => "kerningWindow",
            PanelId::KerningPairsPreview => "kerningPairsPreview",
            PanelId::KerningGroupsEditor => "kerningGroupsEditor",
            PanelId::GlyphInfo => "glyphInfo",
            PanelId::FontAudit => "fontAudit",
            PanelId::TableViewer => "tableViewer",
            PanelId::CompareFonts => "compareFonts",
            PanelId::CompareFamily => "compareFamily",
            PanelId::CompareInList => "compareInList",
            PanelId::Project => "project",
            PanelId::FontInfo => "fontInfo",
            PanelId::ShapeOrder => "shapeOrder",
            PanelId::BitmapEditor => "bitmapEditor",
            PanelId::Own(id) => id,
        }
    }

    pub fn from_id(id: &str) -> Option<PanelId> {
        PanelId::ALL.iter().copied().find(|p| p.id() == id).or_else(|| own::def(id).map(own::PanelDef::panel))
    }

    /// The panel's title in the user's language.
    pub fn title(self, words: &PanelWords) -> Label {
        let w = words;
        match self {
            PanelId::Document => w.document.clone(),
            PanelId::Sidebar => w.sidebar.clone(),
            PanelId::GlyphMetrics => w.glyph_metrics.clone(),
            PanelId::InfoBox => w.info_box.clone(),
            PanelId::Dimensions => w.dimensions.clone(),
            PanelId::FitCurve => w.fit_curve.clone(),
            PanelId::Layers => w.layers.clone(),
            PanelId::Transformations => w.transformations.clone(),
            PanelId::RelatedGlyphs => w.related_glyphs.clone(),
            PanelId::ReferenceFont => w.reference_font.clone(),
            PanelId::Selections => w.selections.clone(),
            PanelId::Measurements => w.measurements.clone(),
            PanelId::PairsAndPhrases => w.pairs_and_phrases.clone(),
            PanelId::Stroke => w.stroke.clone(),
            PanelId::SmartComponent => w.smart_component.clone(),
            PanelId::Attributes => w.attributes.clone(),
            PanelId::AnchorContext => w.anchor_context.clone(),
            PanelId::Modules => w.modules.clone(),
            PanelId::GlyphSources => w.glyph_sources.clone(),
            PanelId::SelectionInfo => w.selection_info.clone(),
            PanelId::CommandConsole => w.command_console.clone(),
            PanelId::HintingWaterfall => w.hinting_waterfall.clone(),
            PanelId::TextPreview => w.text_preview.clone(),
            PanelId::Preview => w.preview.clone(),
            PanelId::SpaceCenter => w.space_center.clone(),
            PanelId::KerningWindow => w.kerning_window.clone(),
            PanelId::KerningPairsPreview => w.kerning_pairs_preview.clone(),
            PanelId::KerningGroupsEditor => w.kerning_groups_editor.clone(),
            PanelId::GlyphInfo => w.glyph_info.clone(),
            PanelId::FontAudit => w.font_audit.clone(),
            PanelId::TableViewer => w.table_viewer.clone(),
            PanelId::CompareFonts => w.compare_fonts.clone(),
            PanelId::CompareFamily => w.compare_family.clone(),
            PanelId::CompareInList => w.compare_in_list.clone(),
            PanelId::Project => w.project.clone(),
            PanelId::FontInfo => w.font_info.clone(),
            PanelId::ShapeOrder => w.shape_order.clone(),
            PanelId::BitmapEditor => w.bitmap_editor.clone(),
            PanelId::Own(id) => own::def(id).map_or_else(|| Label::from(id), |def| (def.name)(w).clone()),
        }
    }

    /// What the user may do with the panel: the document area stays where it is.
    pub fn permissions(self) -> Permissions {
        match self {
            PanelId::Document => Permissions::PROTECTED,
            PanelId::Own(id) => own::def(id).map_or(Permissions::ALL, own::PanelDef::permissions),
            _ => Permissions::ALL,
        }
    }
}

/// Saved layouts name a panel by [`PanelId::id`].
impl serde::Serialize for PanelId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.id())
    }
}

impl<'de> serde::Deserialize<'de> for PanelId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = <String as serde::Deserialize>::deserialize(deserializer)?;
        PanelId::from_id(&id).ok_or_else(|| serde::de::Error::custom(format!("no panel `{id}`")))
    }
}

craft::ui::words! {
    /// The panels' titles.
    pub struct PanelWords {
        /// The dock's own name.
        dock: "glyphcraftPanel.dock" = "Panels";
        document: "glyphcraftPanel.document" = "Edit View";
        font_view: "glyphcraftPanel.fontView" = "Font View";
        sidebar: "glyphcraftPanel.sidebar" = "Sidebar";
        glyph_metrics: "glyphcraftPanel.glyphMetrics" = "Metrics";
        info_box: "glyphcraftPanel.infoBox" = "Info";
        dimensions: "glyphcraftPanel.dimensions" = "Dimensions";
        fit_curve: "glyphcraftPanel.fitCurve" = "Fit Curve";
        layers: "glyphcraftPanel.layers" = "Layers";
        transformations: "glyphcraftPanel.transformations" = "Transformations";
        related_glyphs: "glyphcraftPanel.relatedGlyphs" = "Related Glyphs & Characters";
        reference_font: "glyphcraftPanel.referenceFont" = "Reference Font";
        selections: "glyphcraftPanel.selections" = "Selections";
        measurements: "glyphcraftPanel.measurements" = "Measurements";
        pairs_and_phrases: "glyphcraftPanel.pairsAndPhrases" = "Pairs & Phrases";
        stroke: "glyphcraftPanel.stroke" = "Stroke";
        smart_component: "glyphcraftPanel.smartComponent" = "Smart Component";
        attributes: "glyphcraftPanel.attributes" = "Attributes";
        anchor_context: "glyphcraftPanel.anchorContext" = "Anchor Context";
        modules: "glyphcraftPanel.modules" = "Modules";
        glyph_sources: "glyphcraftPanel.glyphSources" = "Glyph Sources";
        selection_info: "glyphcraftPanel.selectionInfo" = "Selection Info";
        command_console: "glyphcraftPanel.commandConsole" = "Macro Panel";
        hinting_waterfall: "glyphcraftPanel.hintingWaterfall" = "Hinting Preview";
        text_preview: "glyphcraftPanel.textPreview" = "Text Preview";
        preview: "glyphcraftPanel.preview" = "Preview";
        space_center: "glyphcraftPanel.spaceCenter" = "Space Center";
        kerning_window: "glyphcraftPanel.kerningWindow" = "Kerning";
        kerning_pairs_preview: "glyphcraftPanel.kerningPairsPreview" = "Kerning Pairs Preview";
        kerning_groups_editor: "glyphcraftPanel.kerningGroupsEditor" = "Kerning Groups Editor";
        glyph_info: "glyphcraftPanel.glyphInfo" = "Glyph Info";
        font_audit: "glyphcraftPanel.fontAudit" = "Font Audit";
        table_viewer: "glyphcraftPanel.tableViewer" = "Table Viewer";
        compare_fonts: "glyphcraftPanel.compareFonts" = "Compare Fonts";
        compare_family: "glyphcraftPanel.compareFamily" = "Compare Family";
        compare_in_list: "glyphcraftPanel.compareInList" = "Compare Fonts in List";
        project: "glyphcraftPanel.project" = "Project";
        font_info: "glyphcraftPanel.fontInfo" = "Font Info";
        shape_order: "glyphcraftPanel.shapeOrder" = "Shape Order";
        bitmap_editor: "glyphcraftPanel.bitmapEditor" = "Bitmap Glyph Editor";
        // The panels of Edit (`places::edit::frame::panels`), and what each is for.
        edit_tools: "glyphcraftPanel.editTools" = "Tools";
        edit_tools_for: "glyphcraftPanel.editToolsFor" = "The tools";
        edit_letters: "glyphcraftPanel.editLetters" = "Glyphs";
        edit_letters_for: "glyphcraftPanel.editLettersFor" = "Find and insert glyphs";
        edit_pairs: "glyphcraftPanel.editPairs" = "Kerning";
        edit_pairs_for: "glyphcraftPanel.editPairsFor" = "Pairs, groups, collisions";
        edit_properties: "glyphcraftPanel.editProperties" = "Properties";
        edit_properties_for: "glyphcraftPanel.editPropertiesFor" = "Values of the selection";
        edit_layers: "glyphcraftPanel.editLayers" = "Layers";
        edit_layers_for: "glyphcraftPanel.editLayersFor" = "Drawing, versions, background";
        edit_weights: "glyphcraftPanel.editWeights" = "Axes";
        edit_weights_for: "glyphcraftPanel.editWeightsFor" = "Weight and size of the line";
        edit_transform: "glyphcraftPanel.editTransform" = "Transform";
        edit_transform_for: "glyphcraftPanel.editTransformFor" = "Transform, Align, Pathfinder";
        edit_text: "glyphcraftPanel.editText" = "Text";
        edit_text_for: "glyphcraftPanel.editTextFor" = "Words and sample texts";
        edit_used_in: "glyphcraftPanel.editUsedIn" = "Used In";
        edit_used_in_for: "glyphcraftPanel.editUsedInFor" = "Glyphs that share components";
        edit_preview: "glyphcraftPanel.editPreview" = "Preview";
        edit_preview_for: "glyphcraftPanel.editPreviewFor" = "Text small, inverted, blurred";
        edit_palettes: "glyphcraftPanel.editPalettes" = "Palettes";
        edit_palettes_for: "glyphcraftPanel.editPalettesFor" = "Colors of color fonts";
        edit_checks: "glyphcraftPanel.editChecks" = "Checks";
        edit_checks_for: "glyphcraftPanel.editChecksFor" = "Problems and repairs";
        edit_marks: "glyphcraftPanel.editMarks" = "Marks";
        edit_marks_for: "glyphcraftPanel.editMarksFor" = "Marks and their base glyphs";
        edit_history: "glyphcraftPanel.editHistory" = "History";
        edit_history_for: "glyphcraftPanel.editHistoryFor" = "Steps back";
        edit_batch: "glyphcraftPanel.editBatch" = "Batch Edit";
        edit_batch_for: "glyphcraftPanel.editBatchFor" = "Same steps for many glyphs";
        edit_compare: "glyphcraftPanel.editCompare" = "Compare";
        edit_compare_for: "glyphcraftPanel.editCompareFor" = "Two fonts or versions";
        edit_scripts: "glyphcraftPanel.editScripts" = "Scripts";
        edit_scripts_for: "glyphcraftPanel.editScriptsFor" = "Scripts and log";
        edit_modules: "glyphcraftPanel.editModules" = "Filter Modules";
        edit_modules_for: "glyphcraftPanel.editModulesFor" = "Installed modules";
        edit_bitmaps: "glyphcraftPanel.editBitmaps" = "Bitmaps";
        edit_bitmaps_for: "glyphcraftPanel.editBitmapsFor" = "Pixel sizes";
        edit_tables: "glyphcraftPanel.editTables" = "Tables";
        edit_tables_for: "glyphcraftPanel.editTablesFor" = "Tables of a font file";
        edit_instances: "glyphcraftPanel.editInstances" = "Preview of Instances";
        edit_instances_for: "glyphcraftPanel.editInstancesFor" = "Text in every instance";
        edit_text_preview: "glyphcraftPanel.editTextPreview" = "Text Preview";
        edit_text_preview_for: "glyphcraftPanel.editTextPreviewFor" = "Long texts, find, finished fonts";
        edit_hinting: "glyphcraftPanel.editHinting" = "Hinting Preview";
        edit_hinting_for: "glyphcraftPanel.editHintingFor" = "Glyphs as hinted pixels";
        edit_audit: "glyphcraftPanel.editAudit" = "Check Report";
        edit_audit_for: "glyphcraftPanel.editAuditFor" = "Every result, families, reports";
        edit_font_info: "glyphcraftPanel.editFontInfo" = "Font Info Tabs";
        edit_font_info_for: "glyphcraftPanel.editFontInfoFor" = "Masters, exports, order of parameters";
        edit_kerning_table: "glyphcraftPanel.editKerningTable" = "Kerning Table";
        edit_kerning_table_for: "glyphcraftPanel.editKerningTableFor" = "Pairs in every writing direction";
        edit_pair_lists: "glyphcraftPanel.editPairLists" = "Pairs & Phrases";
        edit_pair_lists_for: "glyphcraftPanel.editPairListsFor" = "Kerning by a list from a file";
        edit_info: "glyphcraftPanel.editInfo" = "Info";
        edit_info_for: "glyphcraftPanel.editInfoFor" = "Every number, also for vertical text";
        edit_names: "glyphcraftPanel.editNames" = "Selection Info";
        edit_names_for: "glyphcraftPanel.editNamesFor" = "Names, category, case, note";
        edit_layer_kinds: "glyphcraftPanel.editLayerKinds" = "Layer Kinds";
        edit_layer_kinds_for: "glyphcraftPanel.editLayerKindsFor" = "Intermediate, alternate and color layers";
        edit_sources: "glyphcraftPanel.editSources" = "Glyph Sources";
        edit_sources_for: "glyphcraftPanel.editSourcesFor" = "Where on the axes a glyph is drawn";
        edit_dimensions: "glyphcraftPanel.editDimensions" = "Dimensions";
        edit_dimensions_for: "glyphcraftPanel.editDimensionsFor" = "Notes of stems and widths";
    }
}

/// The layout a new window starts with: the sidebar at the start, the edit view in the middle, the glyph panels at
/// the end. Every other panel starts hidden.
pub fn default_workspace() -> Workspace<PanelId> {
    let start = Column::new(vec![Group::new(vec![PanelId::Sidebar], 0)]);
    // Whole-point heights for all but the last group: groups that share the free height split it into fractions, and
    // a group at a fractional y draws its edges between pixels.
    let sized = |panels: Vec<PanelId>, height: f32| {
        let mut group = Group::new(panels, 0);
        group.height = Some(height);
        group
    };
    let end = Column::new(vec![
        sized(vec![PanelId::GlyphMetrics, PanelId::InfoBox], 300.0),
        sized(vec![PanelId::Layers], 200.0),
        Group::new(vec![PanelId::Dimensions, PanelId::Transformations, PanelId::FitCurve], 0),
    ]);
    let centre = Node::split(Axis::X, SplitSize::Ratio(0.8), Node::tabs(vec![PanelId::Document], 0), Node::dock(DockEdge::End, vec![end]));
    let root = Node::split(Axis::X, SplitSize::Ratio(0.15), Node::dock(DockEdge::Start, vec![start]), centre);
    Workspace::new(Layout::new(Some(root), Vec::new()))
}

/// The layout of the window with places: no dock around the document area. A panel that is opened in it stands over the
/// window (`places::frame::panels`).
pub fn bare_workspace() -> Workspace<PanelId> {
    Workspace::new(Layout::new(Some(Node::tabs(vec![PanelId::Document], 0)), Vec::new()))
}

/// The largest size a panel opened as a window starts at, in points.
const WINDOW_SIZE: egui::Vec2 = egui::vec2(820.0, 600.0);

/// How far a window opens from one whose corner it would lie on, right and down.
const APART: f32 = 28.0;

/// `rect` moved until its corner lies on that of no floating window: one that opens never hides another of its size.
fn free_corner(workspace: &Workspace<PanelId>, mut rect: egui::Rect) -> egui::Rect {
    let windows = &workspace.layout().floating;
    for _ in 0..windows.len() {
        if !windows.iter().any(|window| (window.rect.min - rect.min).abs().max_elem() < APART / 2.0) {
            break;
        }
        rect = rect.translate(egui::Vec2::splat(APART));
    }
    rect
}

/// Shows `panel` as a window of its own over `area` (the document area), or hides it: the panels the reference app
/// shows as windows or dialogs (spec rows with `location = "window"` or `"dialog"`). Docked into the palette's first
/// group they would get a few hundred points of height. A panel that shows already, or that was shown before and has a place recorded, goes there.
pub fn show_window(workspace: &mut Workspace<PanelId>, panel: PanelId, open: bool, area: egui::Rect) {
    let panel = own::standing(workspace, panel);
    let permissions = |p: &PanelId| p.permissions();
    let known = workspace.layout().contains(&panel) || workspace.hidden().iter().any(|(p, _)| *p == panel);
    if !open || known {
        // A refused move (the layout has no room) leaves the panel where it was.
        let _ = workspace.set_visible(panel, open, None, false, permissions);
        return;
    }
    let area = if area.is_finite() && area.width() >= 200.0 && area.height() >= 200.0 {
        area
    } else {
        egui::Rect::from_min_size(egui::pos2(160.0, 90.0), WINDOW_SIZE)
    };
    let size = egui::vec2(WINDOW_SIZE.x.min(area.width() - 40.0), WINDOW_SIZE.y.min(area.height() - 40.0)).round();
    let rect = free_corner(workspace, egui::Rect::from_center_size(area.center().round(), size));
    let actions = [Action::open(panel, None), Action::move_panel(panel, Target::float(rect)), Action::activate(panel)];
    if workspace.apply_all(actions, false, permissions).is_err() {
        let _ = workspace.set_visible(panel, true, None, false, permissions);
    }
}

/// Shows `panel` when it is hidden, hides it when it shows.
pub fn toggle(workspace: &mut Workspace<PanelId>, panel: PanelId) {
    let panel = own::standing(workspace, panel);
    let shown = workspace.layout().panel_state(&panel) != PanelState::Hidden;
    set_shown(workspace, panel, !shown);
}

/// Shows `panel` in front of its group, or hides it.
pub fn set_shown(workspace: &mut Workspace<PanelId>, panel: PanelId, show: bool) {
    let panel = own::standing(workspace, panel);
    // A refused move (a protected panel) leaves the layout as it was.
    let _ = workspace.set_visible(panel, show, None, false, |p| p.permissions());
}

/// What the dock reads of each panel: its title and whether it is the document canvas, and its permissions.
#[derive(PlainData)]
pub struct DockSpecs {
    #[plain_data(assume = "the window's panel words are made once per language and only read")]
    words: Arc<PanelWords>,
}

impl PanelSpecs<PanelId> for DockSpecs {
    fn spec(&self, panel: &PanelId) -> PanelSpec {
        let spec = PanelSpec::new(panel.title(&self.words));
        if *panel == PanelId::Document { spec.canvas() } else { spec }
    }

    fn permissions(&self, panel: &PanelId) -> Permissions {
        panel.permissions()
    }
}

/// The dock's specs over `words`, kept in `held` across passes so the dock reads them again only when the words change.
fn dock_specs<'a>(held: &'a mut Option<Tracked<DockSpecs>>, words: &Arc<PanelWords>) -> &'a Tracked<DockSpecs> {
    if !held.as_ref().is_some_and(|specs| Arc::ptr_eq(&specs.words, words)) {
        *held = Some(Tracked::new(DockSpecs { words: Arc::clone(words) }));
    }
    held.get_or_insert_with(|| Tracked::new(DockSpecs { words: Arc::clone(words) }))
}

/// What the panels read and write; the document area aside.
struct Parts<'a> {
    models: &'a Models,
    /// The Space Center preview's view and drag tool.
    space_preview: &'a mut crate::shell::space_center::drag::SpacePreview,
    /// The Bitmap Glyph Editor's pixel canvas: its view and pointer tool.
    bitmap_canvas: &'a mut crate::shell::bitmap_editor::BitmapCanvas,
    sent: &'a mut Vec<Msg>,
}

/// What the dock reads for each panel.
struct Panels<'a> {
    parts: Parts<'a>,
    canvas: canvas::CanvasProps<'a>,
    /// The Preview Area's height while it shows under the edit view.
    preview_area: Option<f32>,
}

/// The panels of small fields about what the canvas shows: Return in one of their fields ends the typing, and the keys
/// after it go to the canvas. In an OS window of its own the panel has no canvas to give them to.
const RETURN_TO_CANVAS: &[PanelId] = &[
    PanelId::GlyphMetrics,
    PanelId::InfoBox,
    PanelId::Dimensions,
    PanelId::Transformations,
    PanelId::FitCurve,
    PanelId::Attributes,
    PanelId::Stroke,
];

impl Parts<'_> {
    fn show(&mut self, panel: &PanelId, ui: &mut Ui) {
        match panel {
            PanelId::GlyphMetrics => {
                panels::glyph_metrics::show(ui, panels::glyph_metrics::Props { model: &self.models.glyph_metrics, sent: self.sent });
            }
            PanelId::FontInfo => panels::font_info::show(ui, panels::font_info::Props { model: &self.models.font_info, sent: self.sent }),
            PanelId::RelatedGlyphs => {
                panels::related_glyphs::show(ui, panels::related_glyphs::Props { model: &self.models.related_glyphs, sent: self.sent });
            }
            PanelId::ReferenceFont => {
                panels::reference_font::show(ui, panels::reference_font::Props { model: &self.models.reference_font, sent: self.sent });
            }
            PanelId::Selections => panels::selections::show(ui, panels::selections::Props { model: &self.models.selections, sent: self.sent }),
            PanelId::Measurements => {
                panels::measurements::show(ui, panels::measurements::Props { model: &self.models.measurements, sent: self.sent });
            }
            PanelId::PairsAndPhrases => {
                panels::pairs_phrases::show(ui, panels::pairs_phrases::Props { model: &self.models.pairs_phrases, sent: self.sent });
            }
            PanelId::GlyphInfo => panels::glyph_info::show(ui, panels::glyph_info::Props { model: &self.models.glyph_info, sent: self.sent }),
            PanelId::HintingWaterfall => {
                panels::hinting_waterfall::show(ui, panels::hinting_waterfall::Props { model: &self.models.hinting_waterfall, sent: self.sent });
            }
            PanelId::Layers => panels::layers::show(ui, panels::layers::Props { model: &self.models.layers, sent: self.sent }),
            PanelId::CommandConsole => {
                panels::command_console::show(ui, panels::command_console::Props { model: &self.models.console, sent: self.sent });
            }
            PanelId::KerningWindow => {
                panels::kerning_window::show(ui, panels::kerning_window::Props { model: &self.models.kerning_window, sent: self.sent });
            }
            PanelId::KerningPairsPreview => panels::kerning_tools::pairs_preview::show(
                ui,
                panels::kerning_tools::pairs_preview::Props { model: &self.models.kerning_pairs_preview, sent: self.sent },
            ),
            PanelId::KerningGroupsEditor => panels::kerning_tools::groups_editor::show(
                ui,
                panels::kerning_tools::groups_editor::Props { model: &self.models.kerning_groups_editor, sent: self.sent },
            ),
            PanelId::Sidebar => panels::font_view::sidebar::show(
                ui,
                panels::font_view::sidebar::Props { model: &self.models.sidebar, inspector: &self.models.inspector, sent: self.sent },
            ),
            PanelId::SelectionInfo => {
                panels::selection_info::show(ui, panels::selection_info::Props { model: &self.models.selection_info, sent: self.sent });
            }
            PanelId::InfoBox => panels::info_box::show(
                ui,
                panels::info_box::Props { model: &self.models.palette.info_box, clock: self.models.sweep_position(), sent: self.sent },
            ),
            PanelId::Transformations => {
                panels::transformations::show(ui, panels::transformations::Props { model: &self.models.palette.transform, sent: self.sent });
            }
            PanelId::FitCurve => panels::fit_curve::show(ui, panels::fit_curve::Props { model: &self.models.palette.fit_curve, sent: self.sent }),
            PanelId::AnchorContext => {
                panels::anchor_context::show(ui, panels::anchor_context::Props { model: &self.models.palette.anchor_context, sent: self.sent });
            }
            PanelId::Modules => {
                panels::palette_modules::show(ui, panels::palette_modules::Props { model: &self.models.modules.model, sent: self.sent })
            }
            PanelId::GlyphSources => {
                panels::glyph_sources::show(ui, panels::glyph_sources::Props { model: &self.models.glyph_sources, sent: self.sent });
            }
            PanelId::Attributes => {
                panels::attributes::show(ui, panels::attributes::Props { model: &self.models.color.attributes, sent: self.sent });
            }
            PanelId::Stroke => panels::stroke::show(ui, panels::stroke::Props { model: &self.models.palette.stroke, sent: self.sent }),
            PanelId::SpaceCenter => panels::space_center::show(
                ui,
                panels::space_center::Props {
                    model: &self.models.space_center,
                    images: &self.models.space_images,
                    tokens: &self.models.canvas_tokens,
                    preview: self.space_preview,
                    sent: self.sent,
                },
            ),
            PanelId::TableViewer => {
                panels::table_viewer::show(ui, panels::table_viewer::Props { model: &self.models.table_viewer, sent: self.sent });
            }
            PanelId::CompareFonts => {
                panels::compare_fonts::show(ui, panels::compare_fonts::Props { model: &self.models.compare_fonts, sent: self.sent });
            }
            PanelId::CompareFamily => {
                panels::compare_family::show(ui, panels::compare_family::Props { model: &self.models.compare_family, sent: self.sent });
            }
            PanelId::CompareInList => {
                panels::compare_in_list::show(ui, panels::compare_in_list::Props { model: &self.models.compare_list, sent: self.sent });
            }
            PanelId::TextPreview => {
                panels::text_preview::show(ui, panels::text_preview::Props { model: &self.models.text_preview.view, sent: self.sent });
            }
            PanelId::FontAudit => panels::font_audit::show(ui, panels::font_audit::Props { model: &self.models.font_audit, sent: self.sent }),
            PanelId::SmartComponent => {
                panels::smart_component::show(ui, panels::smart_component::Props { model: &self.models.palette.smart, sent: self.sent })
            }
            PanelId::Project => panels::project::show(ui, panels::project::Props { model: &self.models.project.model, sent: self.sent }),
            PanelId::Preview => panels::preview::show(
                ui,
                panels::preview::Props { model: &self.models.preview_panel, target: crate::shell::preview::Target::Panel, sent: self.sent },
            ),
            PanelId::ShapeOrder => panels::shape_order::show(
                ui,
                panels::shape_order::Props { model: &self.models.shape_order, tokens: &self.models.canvas_tokens, sent: self.sent },
            ),
            PanelId::BitmapEditor => panels::bitmap_editor::show(
                ui,
                panels::bitmap_editor::Props {
                    model: &self.models.bitmap_editor,
                    tokens: &self.models.canvas_tokens,
                    canvas: self.bitmap_canvas,
                    sent: self.sent,
                },
            ),
            PanelId::Dimensions => panels::dimensions::show(ui, panels::dimensions::Props { model: &self.models.dimensions, sent: self.sent }),
            // Drawn by `group_view`, and by Edit.
            PanelId::Document | PanelId::Own(_) => {}
        }
    }

    /// Shows `panel` over the whole of `ui`.
    fn body(&mut self, panel: &PanelId, ui: &mut Ui) {
        time(panel.id(), || self.body_in(panel, ui));
    }

    fn body_in(&mut self, panel: &PanelId, ui: &mut Ui) {
        if !RETURN_TO_CANVAS.contains(panel) || ui.ctx().viewport_id() != ViewportId::ROOT {
            self.show(panel, ui);
            return;
        }
        let returned = ui.input(|input| {
            let pressed = |e: &Event| matches!(e, Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none());
            input.events.iter().any(pressed)
        });
        let ctx = ui.ctx().clone();
        let ((), inside) = focus::focus_in_run(&ctx, || self.show(panel, ui));
        if returned && inside.is_some() && focus::focused_rec(&ctx).is_some_and(|rec| focus::takes_letters(&rec.stop.keys)) {
            focus::release_keyboard(&ctx);
        }
    }
}

/// Shows `panel` over the whole of `ui`, outside the dock. The document area shows nothing here.
pub fn show_panel(ui: &mut Ui, app: &mut GlyphCraftApp, panel: PanelId) {
    let GlyphCraftApp { models, sent, space_preview, bitmap_canvas, .. } = app;
    Parts { models, space_preview, bitmap_canvas, sent }.body(&panel, ui);
}

impl DockPanels<PanelId> for Panels<'_> {
    fn body(&mut self, panel: &PanelId, ui: &mut Ui, _: &mut BodyCx<'_>) {
        craft_ext::ui::runtime::pointer::end_lost_press(ui.ctx());
        self.parts.body(panel, ui);
    }

    fn group_view(&mut self, panels: &[PanelId], _: usize, ui: &mut Ui, at: GroupAt, _: &mut BodyCx<'_>) -> Option<f32> {
        if !panels.contains(&PanelId::Document) {
            return None;
        }
        match at {
            GroupAt::Show(rect) => {
                let models = self.parts.models;
                let font_view = models.tabs.active.is_none();
                let (mut strip_sent, mut area_sent) = (Vec::new(), Vec::new());
                let strip = |ui: &mut Ui, _: &mut BodyCx<'_>| {
                    panels::tab_strip::show(ui, panels::tab_strip::Props { model: &models.tabs, sent: &mut strip_sent });
                };
                let preview_area = self.preview_area.filter(|_| !font_view);
                let (canvas, sent) = (&mut self.canvas, &mut *self.parts.sent);
                // Always use Light Mode keeps a view's content light under a dark window (`app::appearance`).
                let scope = if font_view { models.appearance.font_view_scope() } else { models.appearance.edit_view_scope() };
                let mut body = |ui: &mut Ui, _: &mut BodyCx<'_>| {
                    let mut content = |ui: &mut Ui| {
                        if font_view {
                            panels::font_view::show(
                                ui,
                                panels::font_view::Props { model: &models.font_view, images: &models.cell_images, sent: &mut *sent },
                            );
                        } else {
                            time("canvas", || canvas::show(ui, &mut *canvas, &mut *sent));
                        }
                    };
                    match scope.clone() {
                        Some(scope) => {
                            let _ = Stack::new().fill().theme(scope).show(ui, |ui, _| content(ui));
                        }
                        None => content(ui),
                    }
                };
                // The framework's canvas panel gives the strip and the document area their rooms. The dock gives the
                // group's view no height of its own, so a container that fills in its flow would take none.
                CanvasPanel::new().tabs(strip).show(ui, |ui, cx| match preview_area {
                    // The Preview Area sits under the canvas, which takes the room it leaves.
                    Some(height) => {
                        let area_out = &mut area_sent;
                        let area = move |ui: &mut Ui, _: &mut BodyCx<'_>| {
                            let target = crate::shell::preview::Target::Area;
                            let props = panels::preview::Props { model: &models.preview_area, target, sent: &mut *area_out };
                            panels::preview::show_area(ui, props, height);
                        };
                        Stack::new().fill().footer(area).show(ui, &mut body);
                    }
                    None => body(ui, cx),
                });
                self.parts.sent.extend(strip_sent);
                self.parts.sent.extend(area_sent);
                Some(rect.height())
            }
            // The protected document group never sits in a flyout, which is what measures.
            GroupAt::Measure(_) => None,
        }
    }
}

/// The Preview Area's height while it is open.
fn preview_area_height(view: &crate::app::ViewState) -> Option<f32> {
    let tokens = panels::preview::PreviewTokens::standard();
    view.preview.area_open.then(|| view.preview.area_height(tokens.area_height, tokens.area_min_height) as f32)
}

/// Shows the dock and applies what the user did to it.
pub fn show(ui: &mut Ui, app: &mut GlyphCraftApp) {
    let words = Env::of(ui).words::<PanelWords>();
    let GlyphCraftApp { view, models, sent, status, active_tool, space_preview, bitmap_canvas, tools, overlays, dock_specs: held, .. } = app;
    let hinting = canvas::hinting::HintPaint { model: &models.hint_canvas, view: &view.hinting, tokens: &models.hint_tokens };
    let given = Arc::new(view.workspace.clone());
    let label = words.dock.clone();
    let specs = dock_specs(held, &words);
    let preview_area = preview_area_height(view);
    let (display, edit_background) = (canvas::text::display(view), view.edits_background());
    let mut panels = Panels {
        parts: Parts { models, space_preview, bitmap_canvas, sent },
        canvas: canvas::CanvasProps {
            view: &mut view.canvas,
            placed: None,
            model: &models.canvas,
            tokens: &models.canvas_tokens,
            display,
            edit_background,
            tools: &tools.view,
            text: &models.text,
            compatibility: &models.compatibility,
            tool: active_tool.as_mut(),
            overlays: &overlays.data,
            note: &mut overlays.note,
            anchor: &mut overlays.anchor,
            hinting,
            in_place: false,
            aside: false,
            under: &|_, _| {},
        },
        preview_area,
    };
    let out = DockArea::new(label, Bind::given(given), specs, &mut panels, DockConfig::default().native_windows(cfg!(not(target_arch = "wasm32"))))
        .show(ui);
    let actions: Vec<_> = out.actions.into_iter().chain(out.requested).collect();
    if !actions.is_empty()
        && let Err(error) = view.workspace.apply_all(actions, false, |p| p.permissions())
    {
        *status = format!("{error:?}");
    }
}

#[cfg(test)]
mod tests {
    use craft::ui::runtime::commands::CommandRef;
    use serde_json::{Value, json};

    use crate::app::Msg;
    use crate::testing::TestApp;

    /// Return in a field beside the canvas stores the value and frees the keyboard, so the next letter picks a tool;
    /// Tab goes on to another field.
    #[test]
    fn return_in_a_panel_field_gives_the_keyboard_to_the_canvas() {
        let mut t = TestApp::new();
        t.app.sent.push(Msg::Shell(CommandRef::with_params("view.newTab", json!({"glyphs": ["A"]}))));
        t.frames(3);
        let focused = |t: &mut TestApp| {
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            let field = |e: &Value| ["textInput", "spinButton"].iter().any(|role| e["role"] == *role);
            all["elements"].as_array().unwrap().iter().any(|e| e["focused"] == true && field(e))
        };
        let type_width = |t: &mut TestApp, width: &str, end: &str| {
            let all = t.ok("ui.elements", json!({"prefix": "width"}));
            // The sidebar, on the other side of the canvas, has a Width field too.
            let beside = |e: &&Value| e["label"] == "Width" && e["rect"][0].as_f64().unwrap() > 900.0;
            let field: Value = all["elements"].as_array().unwrap().iter().find(beside).cloned().unwrap_or_else(|| panic!("{all}"));
            t.ok("ui.click", json!({"element": field["id"]}));
            t.frames(6);
            assert!(focused(t));
            for (method, params) in
                [("ui.key", json!({"key": "A", "cmd": true})), ("ui.text", json!({"text": width})), ("ui.key", json!({"key": end}))]
            {
                t.ok(method, params);
                t.frames(3);
            }
            t.app.session.font().unwrap().glyph("A").unwrap().layers[0].width
        };
        assert_eq!(type_width(&mut t, "641", "Return"), 641.0);
        assert!(!focused(&mut t));
        t.ok("ui.key", json!({"key": "P"}));
        t.frames(3);
        assert_eq!(t.ok("ui.inspect", json!({}))["tool"], "draw");

        assert_eq!(type_width(&mut t, "642", "Tab"), 642.0);
        assert!(focused(&mut t));
    }
}
