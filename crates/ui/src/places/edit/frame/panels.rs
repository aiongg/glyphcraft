//! The panels of Edit: one entry of [`PANELS`] each, in the file of the panel (`edit::panels`) or, for one that shows an old
//! panel as it is, here. Its title stands in [`PanelWords`]; a kept workspace that names a panel which is gone still opens.
//!
//! A panel of the window with panels that a command opens in Edit goes to the entry that names it: as its content
//! ([`Body::Old`]) or as what it takes the place of ([`PanelDef::replaces`]). One that no entry names (Project, the
//! three that compare) opens as itself, in a window over the canvas.
//!
//! Nothing an old panel could do is lost: one whose replacement lacks a part of it is also the content of an entry in
//! Window › More, or of one that the menu of its replacement opens ([`Stands::Asked`]).

use craft::behavior::Axis;
use craft::behavior::dock::{Column, DockEdge, Group, Layout, Node, PanelState, Permissions, SplitSize, Workspace};
use craft::ui::runtime::env::Label;
use egui::Ui;

use super::super::{Edit, panels as files};
use crate::places::PlaceCx;
use crate::places::kit::panel::MenuRow;
use crate::places::tokens::{part, size};
use crate::shell::dock::{PanelId, PanelWords};

/// Why a panel's icon has a dot, if it has one.
pub type Dot = fn(&mut Edit, &Ui, &mut PlaceCx<'_>) -> Option<String>;

/// A panel of Edit.
#[derive(Clone, Copy)]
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
    /// Old panels it shows in a body of its own: it draws their view models, and their commands open and close it.
    pub reads: &'static [PanelId],
    pub body: Body,
    /// The rows behind the three dots at its tab, over Close Panel, and what a press on one does.
    pub menu: fn(&Edit, &Ui) -> Vec<MenuRow>,
    pub picked: fn(&mut Edit, &'static str, &mut PlaceCx<'_>),
    /// The tabs a panel has inside. They take the place of its own tab while no other panel shares its row
    /// ([`own_tabs`](super::own_tabs)); beside others it shows them in its body.
    pub tabs: Option<fn(&mut Edit, &mut Ui)>,
    /// Why its icon has a dot, as the few words after its title in the tooltip ("2 findings"); `None` for no dot. Asked in
    /// every pass while the panel stands in a column of icons, whether it is open or not.
    pub dot: Option<Dot>,
}

/// Where a panel stands at first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stands {
    /// In the column of the tools.
    Rail,
    /// Beside Glyphs.
    Left,
    /// Beside Layers, never over Properties, which is used all the time.
    Right,
    /// In the column of icons between the canvas and Properties: an icon opens its panel over the canvas.
    Dock,
    /// Over the canvas. The command opens it, where one does more than show it.
    Window(Option<&'static str>),
    /// As [`Stands::Window`], in the menu under More.
    More(Option<&'static str>),
    /// Over the canvas and in the menu under More, as narrow as a docked panel.
    Narrow,
    /// As [`Stands::Window`], without a row in the menu: another panel opens it.
    Asked,
    /// Under the canvas. craft's dock has no bottom edge, so this is a part of the frame which one can only hide.
    Under,
}

/// What a panel shows.
#[derive(Clone, Copy)]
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
/// The list of pairs of the window with panels, for the kerning of text set from top to bottom, which Kerning has not.
pub const TABLE: &str = "edit.kerningTable";
pub const PROPERTIES: PanelId = PanelId::Own("edit.properties");
pub const LAYERS: PanelId = PanelId::Own("edit.layers");
pub const WEIGHTS: PanelId = PanelId::Own("edit.weights");

/// The panels of the column of icons from top to bottom. Each is a group of its own: an icon opens its group, with a tab for
/// every panel in it.
const DOCKED: [PanelId; 7] = [
    files::transform::DEF.panel(),
    files::text::DEF.panel(),
    files::preview::DEF.panel(),
    files::palettes::DEF.panel(),
    files::checks::DEF.panel(),
    files::history::DEF.panel(),
    files::batch::DEF.panel(),
];
/// How wide Preview opens.
const PREVIEW_WIDTH: f32 = 640.0;

/// The panels, in the order of the Window menu.
#[rustfmt::skip]
pub const PANELS: &[PanelDef] = &[
    PanelDef::new("edit.tools", |w| &w.edit_tools, |w| &w.edit_tools_for, "panes", Stands::Rail, Body::Own(super::rail::show)),
    files::glyphs::DEF,
    files::kerning::DEF,
    files::properties::DEF,
    files::layers::DEF,
    files::axes::DEF,
    files::transform::DEF,
    files::text::DEF,
    files::preview::DEF,
    files::palettes::DEF,
    files::checks::DEF,
    files::history::DEF,
    files::batch::DEF,
    files::compare::DEF,
    files::scripts::DEF,
    files::bitmaps::DEF,
    files::tables::DEF,
    PanelDef::new("edit.usedIn", |w| &w.edit_used_in, |w| &w.edit_used_in_for, "part", Stands::Narrow, Body::Old(&[PanelId::RelatedGlyphs])),
    PanelDef::new("edit.marks", |w| &w.edit_marks, |w| &w.edit_marks_for, "marks", Stands::Narrow, Body::Opens("marks")),
    PanelDef::new("edit.modules", |w| &w.edit_modules, |w| &w.edit_modules_for, "setup", Stands::More(None), Body::Old(&[PanelId::Modules])),
    PanelDef::new("edit.instances", |w| &w.edit_instances, |w| &w.edit_instances_for, "eye", Stands::More(None), Body::Old(&[PanelId::Preview])),
    PanelDef::new("edit.textPreview", |w| &w.edit_text_preview, |w| &w.edit_text_preview_for, "eye", Stands::More(None), Body::Old(&[PanelId::TextPreview])),
    PanelDef::new("edit.hinting", |w| &w.edit_hinting, |w| &w.edit_hinting_for, "tool-hint", Stands::More(None), Body::Old(&[PanelId::HintingWaterfall])),
    PanelDef::new("edit.audit", |w| &w.edit_audit, |w| &w.edit_audit_for, "view-list", Stands::More(None), Body::Old(&[PanelId::FontAudit])),
    PanelDef::new("edit.fontInfo", |w| &w.edit_font_info, |w| &w.edit_font_info_for, "settings", Stands::More(None), Body::Old(&[PanelId::FontInfo])),
    PanelDef::new(TABLE, |w| &w.edit_kerning_table, |w| &w.edit_kerning_table_for, "kerning", Stands::Asked, Body::Old(&[PanelId::KerningWindow])),
    PanelDef::new("edit.pairLists", |w| &w.edit_pair_lists, |w| &w.edit_pair_lists_for, "kerning", Stands::Narrow, Body::Old(&[PanelId::PairsAndPhrases])),
    PanelDef::new("edit.info", |w| &w.edit_info, |w| &w.edit_info_for, "settings", Stands::Narrow, Body::Old(&[PanelId::InfoBox])),
    PanelDef::new("edit.names", |w| &w.edit_names, |w| &w.edit_names_for, "language", Stands::Narrow, Body::Old(&[PanelId::SelectionInfo])),
    PanelDef::new("edit.layerKinds", |w| &w.edit_layer_kinds, |w| &w.edit_layer_kinds_for, "letter-behind", Stands::Narrow, Body::Old(&[PanelId::Layers])),
    PanelDef::new("edit.sources", |w| &w.edit_sources, |w| &w.edit_sources_for, "weights", Stands::Narrow, Body::Old(&[PanelId::GlyphSources])),
    PanelDef::new("edit.dimensions", |w| &w.edit_dimensions, |w| &w.edit_dimensions_for, "tool-measure", Stands::Narrow, Body::Old(&[PanelId::Dimensions])),
];

/// The panels of the column of icons.
pub fn docked() -> impl Iterator<Item = PanelId> {
    DOCKED.into_iter()
}

/// The panel `id`, when it is one of Edit's.
pub fn def(id: &str) -> Option<&'static PanelDef> {
    PANELS.iter().find(|def| def.id == id)
}

fn no_rows(_: &Edit, _: &Ui) -> Vec<MenuRow> {
    Vec::new()
}

fn nothing(_: &mut Edit, _: &'static str, _: &mut PlaceCx<'_>) {}

impl PanelDef {
    pub const fn new(
        id: &'static str,
        name: fn(&PanelWords) -> &Label,
        purpose: fn(&PanelWords) -> &Label,
        icon: &'static str,
        stands: Stands,
        body: Body,
    ) -> PanelDef {
        PanelDef {
            id,
            name,
            purpose,
            icon,
            stands,
            with: None,
            replaces: &[],
            reads: &[],
            body,
            menu: no_rows,
            picked: nothing,
            tabs: None,
            dot: None,
        }
    }

    /// The button of the tool that brings it in front ([`PanelDef::with`]).
    pub const fn with(self, tool: &'static str) -> PanelDef {
        PanelDef { with: Some(tool), ..self }
    }

    pub const fn replaces(self, old: &'static [PanelId]) -> PanelDef {
        PanelDef { replaces: old, ..self }
    }

    pub const fn reads(self, old: &'static [PanelId]) -> PanelDef {
        PanelDef { reads: old, ..self }
    }

    pub const fn menu(self, menu: fn(&Edit, &Ui) -> Vec<MenuRow>, picked: fn(&mut Edit, &'static str, &mut PlaceCx<'_>)) -> PanelDef {
        PanelDef { menu, picked, ..self }
    }

    pub const fn tabs(self, tabs: fn(&mut Edit, &mut Ui)) -> PanelDef {
        PanelDef { tabs: Some(tabs), ..self }
    }

    pub const fn dot(self, dot: fn(&mut Edit, &Ui, &mut PlaceCx<'_>) -> Option<String>) -> PanelDef {
        PanelDef { dot: Some(dot), ..self }
    }

    pub const fn panel(&self) -> PanelId {
        PanelId::Own(self.id)
    }

    /// The old panels it shows, as they are or in a body of its own.
    pub fn old(&self) -> &'static [PanelId] {
        match self.body {
            Body::Old(panels) => panels,
            _ => self.reads,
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

/// The workspace Edit begins with: the tools, then Glyphs and Kerning at the start; at the end a column of icons, then
/// Properties over Layers.
pub fn default_workspace() -> Workspace<PanelId> {
    let rail = Column::new(vec![Group::new(vec![TOOLS], 0)]).with_steps(1);
    let left = Column::new(vec![Group::new(vec![LETTERS, PAIRS], 0)]).with_width(size::LEFT);
    let group = |panel: PanelId| {
        let mut group = Group::new(vec![panel], 0);
        group.flyout_width = (panel == files::preview::DEF.panel()).then_some(PREVIEW_WIDTH);
        group
    };
    let icons = Column::new(docked().map(group).collect()).with_width(size::RIGHT).with_iconic(true);
    let right = Column::new(vec![Group::new(vec![PROPERTIES], 0), Group::new(vec![LAYERS], 0)]).with_width(size::RIGHT);
    let canvas = Node::tabs(vec![PanelId::Document], 0);
    // Columns are named from the edge of the window inwards: the icons stand at the canvas, and their panels open over it.
    let end = Node::dock(DockEdge::End, vec![right, icons]);
    // The dock takes the room its columns ask for; the sizes here are a first guess.
    let rest = Node::split(Axis::X, SplitSize::FixedSecond(size::RIGHT + part::ICONS), canvas, end);
    let start = Node::dock(DockEdge::Start, vec![rail, left]);
    Workspace::new(Layout::new(Some(Node::split(Axis::X, SplitSize::FixedFirst(size::LEFT + 40.0), start, rest)), Vec::new()))
}
