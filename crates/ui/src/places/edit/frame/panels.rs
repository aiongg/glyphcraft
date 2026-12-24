//! The panels of Edit: one entry of [`PANELS`] each. To add, rename or remove a panel, change its entry and its title in
//! [`PanelWords`]; a kept workspace that names a panel which is gone still opens.
//!
//! A panel of the window with panels that a command opens in Edit goes to the entry that names it: as its content
//! ([`Body::Old`]) or as what it takes the place of ([`PanelDef::replaces`]). One that no entry names (Project, the
//! three that compare) opens as itself, in a window over the canvas.
//!
//! Nothing an old panel could do is lost: one whose replacement lacks a part of it is also the content of an entry in
//! Window › More.

use craft::behavior::Axis;
use craft::behavior::dock::{Column, DockEdge, Group, Layout, Node, PanelState, Permissions, SplitSize, Workspace};
use craft::ui::runtime::env::Label;
use egui::Ui;

use super::super::Edit;
use super::bodies;
use crate::places::PlaceCx;
use crate::places::tokens::size;
use crate::shell::dock::{PanelId, PanelWords};

/// A panel of Edit.
pub struct PanelDef {
    /// Its name in commands and in what is kept; never shown. It begins with `edit.`, apart from the old panels' names.
    pub id: &'static str,
    /// Its title, on its tab and in the menu.
    pub name: fn(&PanelWords) -> &Label,
    /// The one thing it is for, as the menu's hint and over the button of [`Body::Opens`].
    pub purpose: fn(&PanelWords) -> &Label,
    /// The drawing it shows as while its column is collapsed.
    pub icon: &'static str,
    /// Where it stands when it opens and has no place yet.
    pub stands: Stands,
    /// The button of the tool that brings it in front of the panels it shares tabs with.
    pub with: Option<&'static str>,
    /// Old panels whose place it takes, beside those of [`Body::Old`]: their commands open this one.
    pub replaces: &'static [PanelId],
    pub body: Body,
}

/// Where a panel stands at first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stands {
    /// In the column of the tools.
    Rail,
    /// Beside Letters.
    Left,
    /// Beside Layers, never over Properties, which is used all the time.
    Right,
    /// Over the lower edge of the canvas, this wide and high.
    Over(f32, f32),
    /// Over the canvas and in the menu under More. The command opens it, where one does more than show it.
    More(Option<&'static str>),
    /// As [`Stands::More`], as narrow as a docked panel.
    Narrow,
    /// Under the canvas. craft's dock has no bottom edge, so this is a part of the frame which one can only hide.
    Under,
}

/// What a panel shows.
pub enum Body {
    /// Something of Edit's own.
    Own(fn(&mut Edit, &mut Ui, &mut PlaceCx<'_>)),
    /// Panels of the window with panels, from top to bottom.
    Old(&'static [PanelId]),
    /// A button that goes to a place.
    Opens(&'static str),
}

pub const TOOLS: PanelId = PanelId::Own("edit.tools");
pub const LETTERS: PanelId = PanelId::Own("edit.letters");
pub const PAIRS: PanelId = PanelId::Own("edit.pairs");
pub const PREVIEW: PanelId = PanelId::Own("edit.kerningPreview");
pub const PROPERTIES: PanelId = PanelId::Own("edit.properties");
pub const LAYERS: PanelId = PanelId::Own("edit.layers");
pub const WEIGHTS: PanelId = PanelId::Own("edit.weights");

/// The panels, in the order of the Window menu.
#[rustfmt::skip]
pub const PANELS: &[PanelDef] = &[
    PanelDef { id: "edit.tools", name: |w| &w.edit_tools, purpose: |w| &w.edit_tools_for, icon: "panes", stands: Stands::Rail, with: None, replaces: &[], body: Body::Own(super::rail::show) },
    PanelDef { id: "edit.letters", name: |w| &w.edit_letters, purpose: |w| &w.edit_letters_for, icon: "view-grid", stands: Stands::Left, with: None, replaces: &[PanelId::Sidebar], body: Body::Own(bodies::letters) },
    PanelDef { id: "edit.pairs", name: |w| &w.edit_pairs, purpose: |w| &w.edit_pairs_for, icon: "kerning", stands: Stands::Left, with: Some("kern"), replaces: &[PanelId::KerningWindow, PanelId::KerningPairsPreview, PanelId::KerningGroupsEditor], body: Body::Own(bodies::pairs) },
    PanelDef { id: "edit.kerningPreview", name: |w| &w.edit_kerning_preview, purpose: |w| &w.edit_kerning_preview_for, icon: "kerning", stands: Stands::Right, with: None, replaces: &[], body: Body::Own(bodies::kerning_preview) },
    PanelDef { id: "edit.properties", name: |w| &w.edit_properties, purpose: |w| &w.edit_properties_for, icon: "settings", stands: Stands::Right, with: None, replaces: &[PanelId::GlyphMetrics, PanelId::InfoBox, PanelId::Stroke, PanelId::Attributes, PanelId::SmartComponent, PanelId::AnchorContext, PanelId::Selections], body: Body::Own(bodies::properties) },
    PanelDef { id: "edit.layers", name: |w| &w.edit_layers, purpose: |w| &w.edit_layers_for, icon: "letter-behind", stands: Stands::Right, with: None, replaces: &[PanelId::Layers, PanelId::ShapeOrder, PanelId::ReferenceFont], body: Body::Own(bodies::layers) },
    PanelDef { id: "edit.weights", name: |w| &w.edit_weights, purpose: |w| &w.edit_weights_for, icon: "weights", stands: Stands::Under, with: None, replaces: &[], body: Body::Old(&[]) },
    PanelDef { id: "edit.transform", name: |w| &w.edit_transform, purpose: |w| &w.edit_transform_for, icon: "rotate-clockwise", stands: Stands::Right, with: None, replaces: &[], body: Body::Old(&[PanelId::Transformations, PanelId::FitCurve]) },
    PanelDef { id: "edit.text", name: |w| &w.edit_text, purpose: |w| &w.edit_text_for, icon: "tool-type", stands: Stands::Right, with: None, replaces: &[], body: Body::Own(super::super::words::show) },
    PanelDef { id: "edit.features", name: |w| &w.edit_features, purpose: |w| &w.edit_features_for, icon: "ligature", stands: Stands::Right, with: None, replaces: &[], body: Body::Own(bodies::features) },
    PanelDef { id: "edit.styles", name: |w| &w.edit_styles, purpose: |w| &w.edit_styles_for, icon: "weights", stands: Stands::Right, with: None, replaces: &[PanelId::Measurements], body: Body::Own(bodies::styles) },
    PanelDef { id: "edit.usedIn", name: |w| &w.edit_used_in, purpose: |w| &w.edit_used_in_for, icon: "part", stands: Stands::Right, with: None, replaces: &[], body: Body::Old(&[PanelId::RelatedGlyphs]) },
    PanelDef { id: "edit.preview", name: |w| &w.edit_preview, purpose: |w| &w.edit_preview_for, icon: "eye", stands: Stands::Over(680.0, 200.0), with: None, replaces: &[PanelId::TextPreview], body: Body::Own(super::super::preview::show) },
    PanelDef { id: "edit.checks", name: |w| &w.edit_checks, purpose: |w| &w.edit_checks_for, icon: "warning", stands: Stands::Right, with: None, replaces: &[PanelId::FontAudit], body: Body::Own(bodies::checks) },
    PanelDef { id: "edit.marks", name: |w| &w.edit_marks, purpose: |w| &w.edit_marks_for, icon: "marks", stands: Stands::Right, with: None, replaces: &[], body: Body::Opens("marks") },
    PanelDef { id: "edit.history", name: |w| &w.edit_history, purpose: |w| &w.edit_history_for, icon: "panel-history", stands: Stands::Right, with: None, replaces: &[], body: Body::Own(bodies::history) },
    PanelDef { id: "edit.scripts", name: |w| &w.edit_scripts, purpose: |w| &w.edit_scripts_for, icon: "note-arrow", stands: Stands::More(Some("window.macroPanel")), with: None, replaces: &[], body: Body::Old(&[PanelId::CommandConsole]) },
    PanelDef { id: "edit.modules", name: |w| &w.edit_modules, purpose: |w| &w.edit_modules_for, icon: "setup", stands: Stands::More(None), with: None, replaces: &[], body: Body::Old(&[PanelId::Modules]) },
    PanelDef { id: "edit.bitmaps", name: |w| &w.edit_bitmaps, purpose: |w| &w.edit_bitmaps_for, icon: "tool-pixel", stands: Stands::More(Some("window.bitmapEditor")), with: None, replaces: &[], body: Body::Old(&[PanelId::BitmapEditor]) },
    PanelDef { id: "edit.tables", name: |w| &w.edit_tables, purpose: |w| &w.edit_tables_for, icon: "view-list", stands: Stands::More(Some("tableViewer.show")), with: None, replaces: &[], body: Body::Old(&[PanelId::TableViewer]) },
    PanelDef { id: "edit.instances", name: |w| &w.edit_instances, purpose: |w| &w.edit_instances_for, icon: "eye", stands: Stands::More(None), with: None, replaces: &[], body: Body::Old(&[PanelId::Preview]) },
    PanelDef { id: "edit.textPreview", name: |w| &w.edit_text_preview, purpose: |w| &w.edit_text_preview_for, icon: "eye", stands: Stands::More(None), with: None, replaces: &[], body: Body::Old(&[PanelId::TextPreview]) },
    PanelDef { id: "edit.hinting", name: |w| &w.edit_hinting, purpose: |w| &w.edit_hinting_for, icon: "tool-hint", stands: Stands::More(None), with: None, replaces: &[], body: Body::Old(&[PanelId::HintingWaterfall]) },
    PanelDef { id: "edit.audit", name: |w| &w.edit_audit, purpose: |w| &w.edit_audit_for, icon: "view-list", stands: Stands::More(None), with: None, replaces: &[], body: Body::Old(&[PanelId::FontAudit]) },
    PanelDef { id: "edit.fontInfo", name: |w| &w.edit_font_info, purpose: |w| &w.edit_font_info_for, icon: "settings", stands: Stands::More(None), with: None, replaces: &[], body: Body::Old(&[PanelId::FontInfo]) },
    PanelDef { id: "edit.kerning", name: |w| &w.edit_kerning, purpose: |w| &w.edit_kerning_for, icon: "kerning", stands: Stands::More(None), with: None, replaces: &[], body: Body::Old(&[PanelId::KerningWindow]) },
    PanelDef { id: "edit.pairLists", name: |w| &w.edit_pair_lists, purpose: |w| &w.edit_pair_lists_for, icon: "kerning", stands: Stands::Narrow, with: None, replaces: &[], body: Body::Old(&[PanelId::PairsAndPhrases]) },
    PanelDef { id: "edit.info", name: |w| &w.edit_info, purpose: |w| &w.edit_info_for, icon: "settings", stands: Stands::Narrow, with: None, replaces: &[], body: Body::Old(&[PanelId::InfoBox]) },
    PanelDef { id: "edit.names", name: |w| &w.edit_names, purpose: |w| &w.edit_names_for, icon: "language", stands: Stands::Narrow, with: None, replaces: &[], body: Body::Old(&[PanelId::SelectionInfo]) },
    PanelDef { id: "edit.layerKinds", name: |w| &w.edit_layer_kinds, purpose: |w| &w.edit_layer_kinds_for, icon: "letter-behind", stands: Stands::Narrow, with: None, replaces: &[], body: Body::Old(&[PanelId::Layers]) },
    PanelDef { id: "edit.sources", name: |w| &w.edit_sources, purpose: |w| &w.edit_sources_for, icon: "weights", stands: Stands::Narrow, with: None, replaces: &[], body: Body::Old(&[PanelId::GlyphSources]) },
    PanelDef { id: "edit.dimensions", name: |w| &w.edit_dimensions, purpose: |w| &w.edit_dimensions_for, icon: "tool-measure", stands: Stands::Narrow, with: None, replaces: &[], body: Body::Old(&[PanelId::Dimensions]) },
];

/// The panel `id`, when it is one of Edit's.
pub fn def(id: &str) -> Option<&'static PanelDef> {
    PANELS.iter().find(|def| def.id == id)
}

impl PanelDef {
    pub fn panel(&self) -> PanelId {
        PanelId::Own(self.id)
    }

    /// The old panels it shows.
    pub fn old(&self) -> &'static [PanelId] {
        match self.body {
            Body::Old(panels) => panels,
            _ => &[],
        }
    }

    pub fn permissions(&self) -> Permissions {
        match self.stands {
            // The rail stands in a column of its own, as wide as its buttons.
            Stands::Rail => Permissions::ALL.accepts_tabs(false).shares_column(false).collapses(false),
            _ => Permissions::ALL,
        }
    }
}

/// The panel of Edit that an old panel goes to: the one that takes its place, else the one that shows it.
pub fn goes_to(old: PanelId) -> Option<&'static PanelDef> {
    let replaces = PANELS.iter().find(|def| def.replaces.contains(&old));
    replaces.or_else(|| PANELS.iter().find(|def| def.old().contains(&old)))
}

/// The panel of `workspace` that shows `panel`: the panel of Edit that has it as its content, when that one stands there,
/// else itself.
pub fn standing(workspace: &Workspace<PanelId>, panel: PanelId) -> PanelId {
    let shows = |def: &&PanelDef| def.old().contains(&panel) && workspace.layout().contains(&def.panel());
    PANELS.iter().find(shows).map_or(panel, PanelDef::panel)
}

/// Whether a panel of Edit that shows the old panel `panel` is open.
pub fn shows_old(workspace: &Workspace<PanelId>, panel: PanelId) -> bool {
    let at = standing(workspace, panel);
    at != panel && workspace.layout().panel_state(&at) != PanelState::Hidden
}

/// The workspace Edit begins with: the tools and the letters at the start, the properties over the layers at the end.
pub fn default_workspace() -> Workspace<PanelId> {
    let rail = Column::new(vec![Group::new(vec![TOOLS], 0)]).with_steps(1);
    let left = Column::new(vec![Group::new(vec![LETTERS, PAIRS], 0)]).with_width(size::LEFT);
    let right = Column::new(vec![Group::new(vec![PROPERTIES], 0), Group::new(vec![LAYERS], 0)]).with_width(size::RIGHT);
    let canvas = Node::tabs(vec![PanelId::Document], 0);
    let rest = Node::split(Axis::X, SplitSize::FixedSecond(size::RIGHT), canvas, Node::dock(DockEdge::End, vec![right]));
    // The dock takes the room its columns ask for; the size here is a first guess.
    let start = Node::dock(DockEdge::Start, vec![rail, left]);
    Workspace::new(Layout::new(Some(Node::split(Axis::X, SplitSize::FixedFirst(size::LEFT + 40.0), start, rest)), Vec::new()))
}
