//! The frame of Edit: craft's dock around the canvas (`docs/ui-canvas.md` › Panels).
//!
//! | Module | Holds |
//! |---|---|
//! | [`panels`] | the list of the panels, where each stands at first, and where the old ones go |
//! | [`rail`] | the panel with the tools |
//! | [`bodies`] | what the panels show whose file ([`super::panels`]) has no body of its own yet |
//!
//! There is one dock in the window: around the Edit of the first slot. An Edit beside another place has its two panes.
//!
//! The arrangement lives where every command that opens a panel looks for it, in `ViewState::workspace`: while Edit shows
//! in the first slot it holds Edit's, and [`Dock::waits`] the one of the other places. [`begin`] exchanges them.

pub mod bodies;
pub mod panels;
pub mod rail;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock};

use craft::behavior::CancelReason;
use craft::behavior::dock::{Action, PanelPlace, PanelState, Permissions, Workspace};
use craft::menu::{ItemKind, Row};
use craft::ui::contract::{Bind, BodyCx, MemoKey, MemoProps, Pad, PlainData, Revision, SizeLimits, Tracked};
use craft::ui::docking::{
    DockConfig, DockGripMarks, DockHeights, DockPanels, GroupAt, GroupDrag, HeaderPlace, HidePanels, PanelDrag, PanelKey, PanelSpec, PanelSpecs,
    request_actions,
};
use craft::ui::patterns::dock::DockArea;
use craft::ui::primitives::{Glyph, IconSpec, paint_icon};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::drag;
use craft::ui::runtime::env::{Direction, Env, Overrides, WordSet as _, with_env};
use craft::ui::runtime::focus;
use craft::ui::runtime::keys;
use craft::ui::runtime::windows::WindowHost;
use craft::ui::style::{DataColor, UiTokens};
use craft_ext::ui::runtime::pointer::end_lost_press;
use egui::{Align, Color32, Event, Key, Layout, Painter, Pos2, Rect, Ui, UiBuilder, Vec2, ViewportId, vec2};
use serde_json::{Value, json};

use self::panels::{Body, PANELS, PanelDef, Stands};
use super::Edit;
use crate::app::timing::time;
use crate::app::{GlyphCraftApp, ViewState, names};
use crate::dialogs::windows::modal_open;
use crate::places::frame::{Places, search, slot};
use crate::places::kit::Icon;
use crate::places::kit::panel::{IconButton, MenuRow, menu};
use crate::places::kit::way::{self, Way};
use crate::places::tokens::{Look, part, size};
use crate::places::used::{self, Part};
use crate::places::{Parts, Place, PlaceCx, kit};
use crate::shell::dock::{self, PanelId, PanelWords};
use crate::shell::kept_layout;

craft::ui::words! {
    /// The words of Edit's panels.
    pub struct EditPanelWords {
        /// `{place}` is the place it goes to.
        go_to: template "glyphcraftEditPanel.goTo" = "Open {place}";
        save_workspace: "glyphcraftEditPanel.saveWorkspace" = "Save Workspace…";
        reset_workspace: "glyphcraftEditPanel.resetWorkspace" = "Reset Workspace";
        panel_menu: "glyphcraftEditPanel.panelMenu" = "Panel Menu";
        close_panel: "glyphcraftEditPanel.closePanel" = "Close Panel";
        collapse: "glyphcraftEditPanel.collapse" = "Collapse to Icons";
        /// The name of an icon with a dot: `{panel}` is the panel's title, `{why}` what the dot says ("Checks: 2 findings").
        dotted: template "glyphcraftEditPanel.dotted" = "{panel}: {why}";
    }
}

/// The least width and height of a panel, and of the canvas.
const LEAST: egui::Vec2 = vec2(part::LEAST, 80.0);
const LEAST_CANVAS: egui::Vec2 = vec2(size::MIDDLE_MIN, 160.0);
/// The height of a panel under another one, and the least it gives way to.
const HEIGHT: f32 = 280.0;
const LEAST_HEIGHT: f32 = 96.0;
/// The parts of the height that Properties and Layers take of the column they share at first.
const SHARES: [(PanelId, f32); 2] = [(panels::PROPERTIES, 0.58), (panels::LAYERS, 0.42)];
/// The row with the arrow that craft's dock draws over a column.
const ARROW_ROW: f32 = 8.0;
/// How large a panel is that is pulled out of the dock.
const FLOATS: egui::Vec2 = vec2(part::WIDTH, 420.0);
/// What the dock keeps for the three dots in the row of the tabs. They stand at its end, over the room the dock leaves there to
/// drag all tabs together: one drags a panel by its tab and a column by the edge over it.
const HEAD_SHARE: f32 = 0.02;
/// The rows at the end of every menu of a panel.
const COLLAPSE: &str = "edit.panel.collapse";
const CLOSE: &str = "edit.panel.close";
/// The dot on the icon of a panel ([`PanelDef::dot`]).
const DOT: f32 = 6.0;
/// What [`dock::show_window`] leaves free of the room a panel opens in.
const MARGIN: egui::Vec2 = vec2(40.0, 40.0);

/// How large a panel is over the canvas at first.
fn floats(def: &PanelDef) -> egui::Vec2 {
    match (def.stands, def.body) {
        (Stands::Window(_) | Stands::More(_) | Stands::Asked, Body::Old(_)) => vec2(820.0, 520.0),
        _ => FLOATS,
    }
}

/// What is written with a kept arrangement. One of another version gives way to [`panels::default_workspace`]: before 2
/// there was no column of icons, before 3 an icon opened several panels, before 4 the icons stood at the edge of the window.
const VERSION: u64 = 4;

/// The state of Edit's dock that is no arrangement of panels, and the arrangement while it is not in use.
pub struct Dock {
    /// Edit's arrangement while another place shows, the other places' while Edit shows.
    waits: Workspace<PanelId>,
    /// Edit's arrangement is the one in use.
    on: bool,
    /// An arrangement that was taken, for the next pass.
    next: Option<Workspace<PanelId>>,
    /// The arrangement as the dock shows it. A clone is a new revision, which has the dock read every panel again, so it
    /// is made only when the one in use changed.
    shown: Option<(Revision, Arc<Workspace<PanelId>>)>,
    specs: Option<Tracked<Specs>>,
    /// The row of weights shows under the canvas.
    pub weights: bool,
    /// The panel that is open beside its collapsed column.
    flyout: Option<PanelId>,
    /// The upper right corner of the room of each panel in the last pass: its three dots stand over it.
    ends: HashMap<PanelId, Pos2>,
    /// A floating panel to bring to the front in the next pass.
    raise: Option<PanelId>,
    /// The tool that was on in the last pass, by its button.
    tool: &'static str,
    /// The panel a tool brought to the front, and the one it stands before.
    brought: Option<(PanelId, PanelId)>,
    /// Panels the person put behind another while their tool was on: no tool brings them to the front again.
    left: Vec<PanelId>,
    /// What nothing took in the windows of floating panels.
    pub keys: Vec<Handed>,
    /// A panel, a window or an edge is being dragged: nothing about the font changes until the button comes up.
    pub moving: bool,
    /// Dots besides those of [`PanelDef::dot`], each with its panel and its words.
    #[cfg(test)]
    pub dotted: Vec<(&'static str, String)>,
}

/// A key or a text that nothing took in the window of a floating panel.
pub struct Handed {
    pub event: Event,
    /// Whether Delete goes on from there: the panel used last stands in the window, or the canvas is what was used last and the
    /// person did not go with keys to the control that has the keyboard there.
    pub reaches: bool,
    /// As in [`Press::control`](crate::places::Press::control).
    pub control: bool,
}

impl Default for Dock {
    fn default() -> Self {
        Dock {
            waits: panels::default_workspace(),
            on: false,
            next: None,
            shown: None,
            specs: None,
            weights: true,
            flyout: None,
            ends: HashMap::new(),
            raise: None,
            tool: "",
            brought: None,
            left: Vec::new(),
            keys: Vec::new(),
            moving: false,
            #[cfg(test)]
            dotted: Vec::new(),
        }
    }
}

impl Dock {
    /// The panel that is open beside its icon.
    #[cfg(test)]
    pub fn beside_its_icon(&self) -> Option<PanelId> {
        self.flyout
    }

    /// Edit's arrangement, as of the last pass.
    fn workspace(&self) -> &Workspace<PanelId> {
        match (&self.next, &self.shown) {
            (Some(next), _) => next,
            (None, Some((_, shown))) if self.on => shown,
            _ => &self.waits,
        }
    }

    /// What is kept of the dock; `None` when it is as it came.
    pub fn stored(&self) -> Option<Value> {
        let workspace = self.workspace();
        if self.weights && self.left.is_empty() && *workspace == panels::default_workspace() {
            return None;
        }
        let left: Vec<&str> = self.left.iter().map(|panel| panel.id()).collect();
        Some(json!({ "version": VERSION, "workspace": serde_json::to_value(workspace).ok()?, "weights": self.weights, "left": left }))
    }

    /// Takes what [`Dock::stored`] gave: a panel this version lacks is left out, one the kept arrangement does not know
    /// takes its first place, and what cannot be read gives the arrangement one begins with.
    pub fn take(&mut self, stored: Option<&Value>) {
        let default = panels::default_workspace();
        let stored = stored.filter(|value| value.get("version").and_then(Value::as_u64) == Some(VERSION));
        let kept = stored.and_then(|value| value.get("workspace"));
        let next = kept.and_then(|kept| kept_layout::fit(kept, &default).inspect_err(|error| log::warn!("the kept panels of Edit: {error}")).ok());
        self.next = Some(next.unwrap_or(default));
        self.weights = stored.and_then(|value| value.get("weights")).and_then(Value::as_bool).unwrap_or(true);
        let left = stored.and_then(|value| value.get("left")).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        self.left = left.iter().filter_map(Value::as_str).filter_map(|id| panels::def(id).map(PanelDef::panel)).collect();
        self.left.truncate(PANELS.len());
        (self.flyout, self.raise, self.brought) = (None, None, None);
        // The panel of the tool that is on comes to the front in this arrangement too.
        self.tool = "";
    }

    /// Whether any panel shows beside the canvas.
    pub fn any(&self) -> bool {
        self.workspace().layout().panels().len() > 1
    }

    /// Whether `panel` is open, for the menu's check marks. One of a column of icons is while it shows beside them.
    pub(in crate::places) fn is_open(&self, panel: PanelId) -> bool {
        let layout = self.workspace().layout();
        self.on
            && if panel == panels::WEIGHTS {
                self.weights
            } else if layout.opens_in_flyout(&panel) {
                self.flyout == Some(panel)
            } else {
                layout.contains(&panel)
            }
    }

    /// The tool that is on changed: its panel comes in front of the one it shares tabs with, and goes back with it.
    fn follow(&mut self, workspace: &mut Workspace<PanelId>, tool: &'static str) {
        if self.tool == tool {
            return;
        }
        self.tool = tool;
        if let Some((panel, before)) = self.brought.take()
            && in_front_of(workspace, before) == Some(panel)
        {
            activate(workspace, before);
        }
        for def in PANELS.iter().filter(|def| def.with == Some(tool)) {
            let panel = def.panel();
            if self.left.contains(&panel) {
                continue;
            }
            if let Some(front) = in_front_of(workspace, panel).filter(|front| *front != panel) {
                activate(workspace, panel);
                self.brought = Some((panel, front));
            }
        }
    }

    /// The person pressed the tab of `picked`. Whoever puts the panel of the tool behind another wants it there.
    fn picked(&mut self, picked: PanelId) {
        if let Some((panel, _)) = self.brought.take_if(|(_, before)| *before == picked) {
            self.left.push(panel);
        }
        let own = PANELS.iter().any(|def| def.panel() == picked && def.with == Some(self.tool));
        if own {
            self.left.retain(|panel| *panel != picked);
        }
    }
}

/// The panel in front of the tabs `panel` is among, when they are open.
fn in_front_of(workspace: &Workspace<PanelId>, panel: PanelId) -> Option<PanelId> {
    let layout = workspace.layout();
    if layout.opens_in_flyout(&panel) {
        return None;
    }
    let group = layout.group(&layout.place(&panel)?)?;
    group.active_panel().copied().filter(|_| !group.minimized)
}

/// The tabs the panel `id` has inside, when they stand in the row of the dock: no other panel shares it.
pub(super) fn own_tabs(id: &str, app: &GlyphCraftApp) -> Option<fn(&mut Edit, &mut Ui)> {
    let def = panels::def(id)?;
    let layout = app.view.workspace.layout();
    let group = layout.place(&def.panel()).and_then(|place| layout.group(&place));
    def.tabs.filter(|_| group.is_none_or(|group| group.panels.len() < 2))
}

fn activate(workspace: &mut Workspace<PanelId>, panel: PanelId) {
    // A refused move leaves the arrangement as it was.
    let _ = workspace.apply(Action::activate(panel), false, |p| p.permissions());
}

/// Opens `panel` in Edit's arrangement: where it was, else where it stands at first.
fn open(workspace: &mut Workspace<PanelId>, panel: PanelId, area: Rect) {
    let layout = workspace.layout();
    let known = layout.contains(&panel) || workspace.hidden().iter().any(|(p, _)| *p == panel);
    let stands = panels::def(panel.id()).map_or(Stands::More(None), |def| def.stands);
    let beside = |panels: &[PanelId]| panels.iter().copied().find(|p| layout.contains(p));
    let anchor = match stands {
        _ if known => None,
        Stands::Left => beside(&[panels::LETTERS, panels::PAIRS]),
        Stands::Right => beside(&[panels::LAYERS, panels::PROPERTIES]),
        Stands::Dock => panels::docked().chain([panels::LAYERS, panels::PROPERTIES]).find(|p| layout.contains(p)),
        Stands::Rail | Stands::Under => None,
        Stands::Window(_) | Stands::More(_) | Stands::Narrow | Stands::Asked => {
            // It takes the room it is given, less a margin.
            let room = area.is_positive() && area.is_finite();
            let size = panels::def(panel.id()).map_or(FLOATS, floats) + MARGIN;
            let area = if room { Rect::from_center_size(area.center(), size.min(area.size())) } else { area };
            dock::show_window(workspace, panel, true, area);
            return;
        }
    };
    let _ = workspace.set_visible(panel, true, anchor, false, |p| p.permissions());
}

/// Shows or hides `panel`, which is one of Edit's; without `show`, the other of what it is. From another place Edit opens
/// with it.
pub fn show_panel(places: &mut Places, app: &mut GlyphCraftApp, panel: PanelId, show: Option<bool>) -> Result<(), String> {
    if places.doc.is_none() {
        return Err("open a font first".into());
    }
    let there = places.docks();
    if !there {
        if show == Some(false) {
            return Ok(());
        }
        // Opening Batch Edit is asking for its view, also when the panel stood there as one left Edit.
        let at = if panel == super::panels::batch::DEF.panel() { json!({ "batch": true }) } else { Value::Null };
        places.go(app, false, super::DEF.id, &at);
    }
    // Edit may have come to show since the last pass: the panel opens in its arrangement, not in that of the place before.
    if !places.dock.on {
        begin(places, app);
    }
    let hidden = std::mem::take(&mut places.window.bare);
    let dock = &mut places.dock;
    if panel == panels::WEIGHTS {
        dock.weights = show.unwrap_or(!there || hidden || !dock.weights);
        return Ok(());
    }
    let area = app.view.canvas.rect;
    let workspace = &mut app.view.workspace;
    let folded = workspace.layout().opens_in_flyout(&panel);
    let shows = if folded { dock.flyout == Some(panel) } else { workspace.layout().panel_state(&panel) == PanelState::Front };
    if show.unwrap_or(!there || hidden || !shows) {
        open(workspace, panel, area);
        dock.flyout = workspace.layout().opens_in_flyout(&panel).then_some(panel).or(dock.flyout);
        dock.raise = Some(panel);
    } else if folded {
        // Its icon stays in the column.
        dock.flyout = dock.flyout.filter(|open| *open != panel);
    } else {
        dock::set_shown(workspace, panel, false);
    }
    if let Some(ctx) = &app.window {
        used::opens(ctx);
    }
    app.view_changed();
    Ok(())
}

/// The menu of the kept workspaces, and the one in it that deletes them.
const WORKSPACE: &[&str] = &["Window", "Workspace"];
const DELETE_WORKSPACE: &[&str] = &["Window", "Workspace", "Delete Workspace"];

/// The rows of the kept workspaces: a press on one arranges the window as it was kept.
fn workspace_rows(places: &Places) -> Vec<Row> {
    let words = EditPanelWords::english();
    let kept = |path: &[&str], what: &str| -> Vec<Row> {
        let names = places.setups.named.iter().map(|setup| &setup.name);
        names.map(|name| Row::new(path, CommandRef::with_params("places.arrange", json!({ what: name })), name.as_str())).collect()
    };
    let mut rows = kept(WORKSPACE, "name");
    if !rows.is_empty() {
        rows.push(Row::separator(WORKSPACE));
    }
    rows.push(Row::new(WORKSPACE, CommandRef::new("places.arrange"), words.save_workspace.as_str()));
    rows.push(Row::new(WORKSPACE, CommandRef::new("view.resetWindow"), words.reset_workspace.as_str()));
    rows.extend(kept(DELETE_WORKSPACE, "remove"));
    rows
}

/// The rows of the Window menu: the workspaces, and a check row for each panel but those another one opens, the special ones
/// in a menu of their own.
pub fn menu_rows(places: &Places) -> Vec<Row> {
    let words = PanelWords::english();
    let row = |def: &PanelDef| {
        let (path, command): (&[&str], _) = match def.stands {
            Stands::Window(command) => (&["Window"], command),
            Stands::More(command) => (&["Window", "More"], command),
            Stands::Narrow => (&["Window", "More"], None),
            _ => (&["Window"], None),
        };
        let toggle = || CommandRef::with_params("window.togglePanel", json!({ "panel": def.id }));
        let command = command.map_or_else(toggle, CommandRef::new);
        let mut row = Row::new(path, command, (def.name)(&words).as_str()).kind(ItemKind::Check(places.dock.is_open(def.panel())));
        row.tooltip = Some((def.purpose)(&words).as_str().to_string());
        row
    };
    workspace_rows(places).into_iter().chain(PANELS.iter().filter(|def| def.stands != Stands::Asked).map(row)).collect()
}

/// The commands with a row in the Window menu whose panel goes to one of [`menu_rows`].
pub const REPLACED_ROWS: &[&str] = &[
    "window.previewPanel",
    "window.textPreview",
    "window.kerning",
    "window.kerningPairsPreview",
    "dialog.kerningGroupsEditor",
    "window.spaceCenter",
    "audit.showPanel",
    "window.shapeOrder",
    "window.bitmapEditor",
    "tableViewer.show",
    "window.macroPanel",
];

/// Whether the rail shows beside the Edit that `cx` is lent to; else the options bar has the buttons of the tools.
pub fn rail_shows(cx: &mut PlaceCx<'_>) -> bool {
    let slot = cx.slot;
    cx.old_window().view.lent.rail == Some(slot)
}

/// Before the places of a pass: the arrangement in use is the one of the place that shows, and it holds panels of Edit in
/// the place of the old ones a command opened.
pub fn begin(places: &mut Places, app: &mut GlyphCraftApp) {
    let docks = places.docks();
    let tool = if docks { places.with(app, false, |made, _| made.held_tool()).unwrap_or_default() } else { "" };
    let (bare, slot) = (places.window.bare, places.first.id);
    let strips = places.strips();
    let dock = &mut places.dock;
    let view: &mut ViewState = &mut app.view;
    let mut changed = dock.on != docks;
    if changed {
        std::mem::swap(&mut dock.waits, &mut view.workspace);
        dock.on = docks;
        dock.shown = None;
        view.lent.apart = !docks;
    }
    if let Some(next) = dock.next.take() {
        let edit = if docks { &mut view.workspace } else { &mut dock.waits };
        edit.replace(next);
        dock.shown = None;
        changed = true;
    }
    view.lent.rail = None;
    view.lent.bare = strips;
    view.lent.flyout = None;
    if docks {
        changed |= redirect(dock, &mut view.workspace);
        view.lent.flyout = dock.flyout;
        dock.follow(&mut view.workspace, tool);
        let revision = view.workspace.revision();
        if dock.shown.as_ref().is_none_or(|(of, _)| *of != revision) {
            dock.shown = Some((revision, Arc::new(view.workspace.clone())));
        }
        let rail = view.workspace.layout().contains(&panels::TOOLS) && !bare;
        view.lent.rail = rail.then_some(slot);
    } else {
        dock.moving = false;
    }
    if changed {
        places.old_models_due = true;
        app.view_changed();
    }
}

/// Puts Edit's panels in the place of the old ones that were opened. Returns whether there were any.
fn redirect(dock: &mut Dock, workspace: &mut Workspace<PanelId>) -> bool {
    let old: Vec<(PanelId, &'static PanelDef)> =
        workspace.layout().panels().into_iter().filter_map(|panel| Some((*panel, panels::goes_to(*panel)?))).collect();
    for (panel, def) in &old {
        let place = workspace.layout().floating.iter().find(|window| window.contains(panel)).map(|window| window.rect);
        let _ = workspace.set_visible(*panel, false, None, false, |p| p.permissions());
        // It has no place of its own to come back to.
        workspace.forget_hidden(|hidden| hidden == panel);
        open(workspace, def.panel(), place.map_or(Rect::NOTHING, |rect| rect.expand(20.0)));
        dock.flyout = Some(def.panel()).filter(|panel| workspace.layout().opens_in_flyout(panel)).or(dock.flyout);
        dock.raise = Some(def.panel());
    }
    !old.is_empty()
}

/// What the dock reads of each panel.
#[derive(PlainData)]
struct Specs {
    #[plain_data(assume = "the window's panel words are made once per language and only read")]
    words: Arc<PanelWords>,
    /// How high the dock is, in whole points.
    high: f32,
    /// The panels whose icon has a dot ([`dots`]).
    dots: Dots,
}

/// Each panel whose icon has a dot, with the name of the icon; `None` while the panel is open beside it: the name is the title
/// of the open panel too.
type Dots = Vec<(&'static str, Option<String>)>;

/// The panel's icon with its dot, at the upper right.
impl Glyph for PanelDef {
    fn paint(&self, painter: &Painter, tokens: &UiTokens, rect: Rect, color: Color32, _: bool) {
        let icon = IconSpec::svg(crate::icons::boxed_id(self.icon)).data_color(DataColor::new(color));
        paint_icon(painter, tokens, Direction::Ltr, rect, &icon);
        let dot = Rect::from_min_size(rect.right_top() - vec2(DOT, 0.0), Vec2::splat(DOT));
        painter.circle_filled(dot.center(), DOT / 2.0, Look::of_painter(painter).warn);
    }
}

impl MemoProps for PanelDef {
    fn key(&self, key: &mut MemoKey) {
        key.feed_hash(self.id);
    }
}

/// The title of `panel`. The English one is in the words of the window; those stand for nothing in another language.
fn title(panel: PanelId, words: &PanelWords) -> String {
    static ENGLISH: LazyLock<PanelWords> = LazyLock::new(PanelWords::english);
    let (shown, english) = (panel.title(words), panel.title(&ENGLISH));
    if shown.as_str() == english.as_str() { names::words(english.as_str()).into_owned() } else { shown.as_str().to_string() }
}

/// Asks every panel that stands as an icon in `layout` whether it has a dot.
fn dots(ui: &Ui, layout: &craft::behavior::dock::Layout<PanelId>, words: &PanelWords, places: &mut Places, app: &mut GlyphCraftApp) -> Dots {
    let asked = PANELS.iter().filter(|def| def.dot.is_some() && layout.opens_in_flyout(&def.panel()));
    let ask =
        |made: &mut dyn Place, cx: &mut PlaceCx<'_>| -> Vec<_> { asked.filter_map(|def| Some((def.id, made.panel_dot(def.id, ui, cx)?))).collect() };
    let found = places.with(app, false, ask).unwrap_or_default();
    #[cfg(test)]
    let found = [found, places.dock.dotted.clone()].concat();
    if found.is_empty() {
        return Vec::new();
    }
    let (open, own) = (places.dock.flyout, Env::of(ui).words::<EditPanelWords>());
    let name = |id, why: &str| own.dotted.fill(&[("panel", title(PanelId::Own(id), words).as_str()), ("why", why)]);
    found.into_iter().map(|(id, why)| (id, (open != Some(PanelId::Own(id))).then(|| name(id, &why)))).collect()
}

impl Specs {
    /// The height `panel` asks for without its tabs: Properties and Layers share a column in the parts of [`SHARES`].
    fn height(&self, panel: PanelId) -> f32 {
        let share = SHARES.into_iter().find(|(id, _)| *id == panel).map(|(_, share)| share);
        // The row with the arrow stands over every column.
        share.map_or(HEIGHT, |share| ((self.high - ARROW_ROW) * share - part::tabs()).round().clamp(LEAST_HEIGHT, SizeLimits::BOUND))
    }
}

impl PanelSpecs<PanelId> for Specs {
    fn spec(&self, panel: &PanelId) -> PanelSpec {
        let dot = self.dots.iter().find(|(id, _)| *id == panel.id());
        let name = dot.and_then(|(_, name)| name.clone());
        let spec = PanelSpec::new(name.unwrap_or_else(|| title(*panel, &self.words)));
        if *panel == PanelId::Document {
            return spec.canvas().limits(SizeLimits::at_least(LEAST_CANVAS));
        }
        let Some(def) = panels::def(panel.id()) else { return spec.limits(SizeLimits::at_least(LEAST)) };
        let spec = spec.icon(if dot.is_some() { IconSpec::glyph(def) } else { IconSpec::svg(crate::icons::boxed_id(def.icon)) });
        if def.stands == Stands::Rail {
            return spec.grid(rail::grid()).compact_window();
        }
        let high = self.height(*panel);
        let spec = spec.limits(SizeLimits::at_least(LEAST)).float_size(floats(def));
        let spec = spec.heights(DockHeights::new(high).compact(LEAST_HEIGHT).fill(high));
        // Old panels take the room around their controls from the dock, Edit's own keep it themselves.
        if matches!(def.body, Body::Old(_)) { spec } else { spec.body_pad(Pad::None) }
    }

    fn permissions(&self, panel: &PanelId) -> Permissions {
        panel.permissions()
    }
}

/// What the dock asks of the window for each panel.
struct Panels<'a> {
    places: &'a mut Places,
    app: &'a mut GlyphCraftApp,
    parts: Parts,
    clean: bool,
    /// For each window of a floating panel what a control there left.
    passed: HashMap<ViewportId, Left>,
}

/// What nothing took in the window of a floating panel.
struct Left {
    /// One of its panels.
    panel: PanelId,
    events: Vec<Event>,
    /// A control there had the keyboard, and whether the person went to it with keys.
    control: bool,
    walked: bool,
}

impl Panels<'_> {
    fn draw(&mut self, panel: &PanelId, ui: &mut Ui) {
        let room = ui.available_rect_before_wrap();
        if !room.is_positive() {
            return;
        }
        // A press in its window, wherever that stands, gives the keys to this Edit, as one on its canvas does.
        let with_tabs = room.with_min_y(room.top() - part::tabs());
        if used::pressed(ui, with_tabs) {
            self.places.on_second = false;
        }
        let here = Part { slot: self.places.first.id, place: self.places.first.place, name: panel.id() };
        // A panel beside its icon that was closed fades out for some passes more. No key is for it any more.
        let fades = self.app.view.workspace.layout().opens_in_flyout(panel) && self.places.dock.flyout != Some(*panel);
        let here = Some(here).filter(|_| !fades);
        let Some(def) = panels::def(panel.id()) else {
            in_use(ui, with_tabs, here, |ui| dock::show_panel(ui, self.app, *panel));
            return;
        };
        // The dock measures a panel in the pass that shows it. The panel fills its room whatever is in it, and egui sets
        // what is centered at the top while it measures, so its controls would stand at two places in one pass.
        if ui.is_sizing_pass() {
            ui.allocate_rect(room, egui::Sense::hover());
            return;
        }
        self.places.dock.ends.insert(*panel, Way::of(room).pos(room.right_top()));
        if let Body::Old(old) = def.body {
            // They stand under each other, each in its part of the height.
            let high = room.height() / old.len().max(1) as f32;
            for (nth, old) in old.iter().enumerate() {
                let rect = Rect::from_min_size(room.min + vec2(0.0, high * nth as f32), vec2(room.width(), high));
                in_use(ui, with_tabs, here, |ui| {
                    kit::part(ui, rect, ("edit.old", old.id()), Layout::top_down(Align::Min), |ui| dock::show_panel(ui, self.app, *old));
                });
            }
            ui.allocate_rect(room, egui::Sense::hover());
            return;
        }
        ui.painter().rect_filled(room, 0.0, Look::of(ui).pane);
        self.places.with(self.app, false, |made, cx| {
            // In a field that was drawn before this panel.
            let elsewhere = used::entered(ui.ctx());
            in_use(ui, with_tabs, here, |ui| {
                kit::part(ui, room, (cx.slot, def.id), Layout::top_down(Align::Min), |ui| time(def.id, || made.panel(def.id, ui, cx)));
            });
            if def.panel() == panels::PROPERTIES && !elsewhere && used::entered(ui.ctx()) {
                // One goes on with what is selected on the canvas.
                cx.uses_middle(ui.ctx());
                if ui.ctx().viewport_id() != ViewportId::ROOT {
                    // The keys of a window in which nothing has the keyboard come to the main one.
                    focus::release_keyboard(ui.ctx());
                }
            }
        });
        ui.allocate_rect(room, egui::Sense::hover());
    }
}

/// Draws a panel with `add`, as the part `here` of the window, or as none of its parts.
fn in_use(ui: &mut Ui, rect: Rect, here: Option<Part>, add: impl FnOnce(&mut Ui)) {
    match here {
        Some(here) => used::part(ui, rect, here, add),
        None => add(ui),
    }
}

/// What nothing took in the running window of a floating panel while a tab, a button or a row there has the keyboard. craft
/// hands on what comes with the keyboard on nothing, and this goes the same way, as from a docked panel: only a field, a list
/// that keeps its keys and an open menu have them for themselves.
fn left_by_control(ctx: &egui::Context) -> Vec<Event> {
    let Some(focused) = ctx.memory(|m| m.focused()) else { return Vec::new() };
    if WindowHost::of(ctx).typing() || kit::keeps_keys(ctx, focused) || used::menu_open(ctx) {
        return Vec::new();
    }
    let mut left = keys::unclaimed_events(ctx);
    // Enter and Space press a button.
    if ctx.read_response(focused).is_some_and(|response| response.clicked()) {
        let presses = |event: &Event| match event {
            Event::Key { key, .. } => matches!(key, Key::Enter | Key::Space),
            Event::Text(text) => text == " ",
            _ => false,
        };
        left.retain(|event| !presses(event));
    }
    left
}

impl DockPanels<PanelId> for Panels<'_> {
    fn body(&mut self, panel: &PanelId, ui: &mut Ui, _: &mut BodyCx<'_>) {
        end_lost_press(ui.ctx());
        self.draw(panel, ui);
        let window = ui.ctx().viewport_id();
        if window != ViewportId::ROOT && !ui.is_sizing_pass() {
            // The panels of a window are drawn one after the other: what is left after the last one is what nothing took.
            let (walked, events) = (used::walked_there(ui.ctx()), left_by_control(ui.ctx()));
            self.passed.insert(window, Left { panel: *panel, events, control: true, walked });
        }
    }

    /// The three dots with the menu of the panel in front.
    fn group_header(&mut self, group: &[PanelId], active: usize, ui: &mut Ui, _: &mut BodyCx<'_>) {
        // They take no room of the row, and as in `body` they must not stand at two places in one pass.
        if ui.is_sizing_pass() {
            return;
        }
        let Some(panel) = group.get(active).copied() else { return };
        let (line, side) = (ui.max_rect(), part::tabs());
        // `ui` is the row before anything stands in it, without a height of its own.
        let beside = if way::from_right() { line.left_top() + vec2(-side, side) } else { line.right_top() + vec2(side, side) };
        let end = self.places.dock.ends.get(&panel).copied().unwrap_or(beside);
        let rect = Rect::from_min_size(end - vec2(if way::from_right() { 0.0 } else { side }, side), vec2(side, side));
        let mut dots = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("edit.panel.dots"));
        dots.set_clip_rect(rect);
        self.places.with(self.app, false, |made, cx| made.panel_head(panel.id(), &mut dots, cx));
    }

    fn header_place(&self, _: &[PanelId], _: usize) -> HeaderPlace {
        HeaderPlace::end_capped(HEAD_SHARE)
    }

    fn group_view(&mut self, group: &[PanelId], _: usize, ui: &mut Ui, at: GroupAt, _: &mut BodyCx<'_>) -> Option<f32> {
        // As in `body`: both views fill the room they are given.
        if let GroupAt::Show(rect) = at
            && ui.is_sizing_pass()
        {
            return (group.contains(&panels::TOOLS) || group.contains(&PanelId::Document)).then(|| rect.height());
        }
        if group.contains(&panels::TOOLS) {
            return Some(match at {
                GroupAt::Measure(width) => rail::height(ui, width),
                GroupAt::Show(rect) => {
                    self.places.with(self.app, false, |made, cx| {
                        // The tools are those of the canvas.
                        let here = Part { slot: cx.slot, place: cx.place, name: used::MIDDLE };
                        used::part(ui, rect, here, |ui| {
                            kit::part(ui, rect, (cx.slot, "rail"), Layout::top_down(Align::Min), |ui| made.panel(panels::TOOLS.id(), ui, cx));
                        });
                    });
                    rect.height()
                }
            });
        }
        if !group.contains(&PanelId::Document) {
            return None;
        }
        // The canvas is protected, so it never stands in a flyout, which is what measures.
        let GroupAt::Show(rect) = at else { return Some(0.0) };
        let weights = self.places.dock.weights;
        slot::centre(ui, rect, self.places, self.app, false, self.parts, self.clean, weights);
        Some(rect.height())
    }
}

/// How the dock behaves: as DesignCraft's. A floating panel has a window of the system where there are any; in the
/// browser, in full screen on some systems and on Wayland it stays inside the main window.
fn config() -> DockConfig {
    DockConfig::default()
        .group_order_items(true)
        .panel_menu_always(false)
        // A panel that is opened with the pointer leaves the keys of the tools to the canvas.
        .flyout_pointer_keeps_focus(true)
        .native_windows(cfg!(not(target_arch = "wasm32")))
}

/// Whether `action` only moves or sizes something, so that no panel opens, closes or comes to the front.
fn only_moves(action: &Action<PanelId>) -> bool {
    matches!(
        action,
        Action::MoveFloating { .. }
            | Action::ResizeSplit { .. }
            | Action::ResizeStack { .. }
            | Action::ResizeColumn { .. }
            | Action::SetColumnSteps { .. }
    )
}

/// Every panel but those in floating windows over `room`; `None` where no window is.
fn clear_of(layout: &craft::behavior::dock::Layout<PanelId>, room: Rect) -> Option<Tracked<BTreeSet<PanelKey>>> {
    let over: Vec<_> = layout.floating.iter().filter(|window| window.rect.intersects(room)).collect();
    let beside = |panel: &&PanelId| !over.iter().any(|window| window.contains(*panel));
    (!over.is_empty()).then(|| Tracked::new(layout.panels().into_iter().filter(beside).map(PanelKey::of).collect()))
}

/// Shows the canvas with its panels in `rect`, and carries out what the person did to them.
pub fn show(ui: &mut Ui, rect: Rect, places: &mut Places, app: &mut GlyphCraftApp, parts: Parts, clean: bool) {
    let words = Env::of(ui).words::<PanelWords>();
    let Some(given) = places.dock.shown.as_ref().map(|(_, shown)| Arc::clone(shown)) else { return };
    let high = rect.height().round();
    let dots = if places.window.bare || clean { Vec::new() } else { dots(ui, given.layout(), &words, places, app) };
    let held = places.dock.specs.take().filter(|specs| Arc::ptr_eq(&specs.words, &words) && specs.high == high && specs.dots == dots);
    let specs = held.unwrap_or_else(|| Tracked::new(Specs { words: Arc::clone(&words), high, dots }));
    if places.dock.moving && modal_open(ui.ctx()) {
        // The dialog takes the pointer: the panel stays where it was.
        drag::cancel(ui.ctx(), CancelReason::Dismissed);
    }
    // Floating panels lie over everything in the main window, the search too: those in its room wait until it closes.
    let clear = (places.search.open && WindowHost::of(ui.ctx()).opens_windows()).then(|| clear_of(given.layout(), search::room(ui.ctx()))).flatten();
    let hide = if places.window.bare || clean { HidePanels::All } else { clear.as_ref().map_or(HidePanels::None, HidePanels::Except) };
    let mut flyout = places.dock.flyout.filter(|panel| given.layout().opens_in_flyout(panel));
    let raise = places.dock.raise.take().filter(|panel| given.layout().floating.iter().any(|window| window.contains(panel)));
    let before = flyout;
    let workspace = Arc::clone(&given);
    let mut panels = Panels { places: &mut *places, app: &mut *app, parts, clean, passed: HashMap::new() };
    let out = kit::part(ui, rect, "edit.dock", Layout::top_down(Align::Min), |ui| {
        let mut area = DockArea::new(words.dock.clone(), Bind::given(given), &specs, &mut panels, config());
        area = area.hide(hide).flyout(Bind::bound(&mut flyout));
        if let Some(panel) = raise {
            area = area.raise(panel);
        }
        // Every icon is a group with a grip over it: the grips drag, but a mark at each would be more than the icons.
        let bare = |scope: &mut Overrides| {
            scope.values.set(DockGripMarks::Hidden);
        };
        with_env(ui, bare, |ui| area.show(ui))
    });
    let passed = std::mem::take(&mut panels.passed);
    let dock = &mut places.dock;
    dock.specs = Some(specs);
    dock.flyout = flyout;
    if let Some(picked) = out.picked {
        dock.picked(picked);
    }
    let ctx = ui.ctx();
    // One who opens it with a key goes on in the panel.
    if flyout != before && ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
        used::opens(ctx);
    }
    let layout = workspace.layout();
    let window_of = |panel: &PanelId| layout.floating.iter().find(|window| window.contains(panel));
    let given = out.window_events.into_iter().map(|keys| Left { panel: keys.panel, events: keys.events, control: false, walked: false });
    let mut came: Vec<Left> = given.collect();
    for left in passed.into_values() {
        // craft hands on all of a window or nothing.
        let given = window_of(&left.panel).is_some_and(|window| came.iter().any(|other| window.contains(&other.panel)));
        if !given && !left.events.is_empty() {
            came.push(left);
        }
    }
    if !came.is_empty() {
        let name = used::name(ctx);
        let last = name.and_then(|name| layout.panels().into_iter().find(|panel| panel.id() == name));
        for Left { panel, events, control, walked } in came {
            let window = window_of(&panel);
            // While the middle is what was used last, Delete is its own from each of these windows, but for a control one went to
            // with keys: as beside the canvas, that one is meant.
            let reaches = if name.is_none() { !walked } else { window.zip(last).is_some_and(|(window, last)| window.contains(last)) };
            dock.keys.extend(events.into_iter().map(|event| Handed { event, reaches, control }));
        }
    }
    let actions: Vec<Action<PanelId>> = out.actions.into_iter().chain(out.requested).collect();
    let dragged = drag::dragging::<PanelDrag>(ctx).is_some() || drag::dragging::<GroupDrag<PanelId>>(ctx).is_some();
    let sized = !actions.is_empty() && actions.iter().all(only_moves);
    if sized {
        used::passes(ctx);
    }
    dock.moving = ctx.input(|i| i.pointer.primary_down()) && (dock.moving || dragged || sized);
    if let Some(error) = out.error {
        log::warn!("the panels of Edit cannot be shown: {error:?}");
        dock.take(None);
        ctx.request_repaint();
        return;
    }
    if actions.is_empty() {
        return;
    }
    if let Err(error) = app.view.workspace.apply_all(actions, false, |p| p.permissions()) {
        app.status = error.to_string();
    }
    let revision = app.view.workspace.revision();
    dock.shown = Some((revision, Arc::new(app.view.workspace.clone())));
    if !sized {
        app.view_changed();
    }
    ctx.request_repaint();
}

/// Whether a panel that stands in Edit's dock reads the view models of the window with panels.
pub fn wants_old_models(dock: &Dock) -> bool {
    let layout = dock.workspace().layout();
    let old = |panel: &PanelId| match panel {
        PanelId::Document => false,
        PanelId::Own(id) => panels::def(id).is_some_and(|def| !def.old().is_empty()),
        _ => true,
    };
    let shows = |panel: &PanelId| layout.panel_state(panel) == PanelState::Front || dock.flyout == Some(*panel);
    dock.on && layout.panels().into_iter().any(|panel| old(panel) && shows(panel))
}

impl Edit {
    /// Why the icon of the panel `id` has a dot.
    pub(super) fn dot_of(&mut self, id: &str, ui: &Ui, cx: &mut PlaceCx<'_>) -> Option<String> {
        // As in `show_panel`: this comes before the canvas in a pass.
        self.begin(cx);
        panels::def(id)?.dot?(self, ui, cx)
    }

    /// Shows the panel `id` in `ui`.
    pub(super) fn show_panel(&mut self, id: &str, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        // A panel can come before the canvas in a pass; it reads the texts of the font that is open now.
        self.begin(cx);
        self.canvas.lay(cx);
        let Some(def) = panels::def(id) else { return };
        if let Some(tabs) = own_tabs(id, cx.old_window()) {
            // Over the tab the dock draws for the panel, which is still dragged by them, and up to the three dots. The dock
            // draws its row before the body, so they stand in front.
            let (room, side) = (ui.max_rect(), part::tabs());
            let row = Way::of(room).rect(Rect::from_min_max(room.min - vec2(0.0, side), room.right_top() - vec2(side, 0.0)));
            let mut row_ui = ui.new_child(UiBuilder::new().max_rect(row).id_salt("edit.panel.tabs"));
            row_ui.set_clip_rect(row);
            tabs(self, &mut row_ui);
        }
        match def.body {
            Body::Own(show) => show(self, ui, cx),
            Body::Opens(place) => bodies::opens(ui, place, cx),
            Body::Old(_) => {}
        }
    }

    /// The three dots of the panel `id`, which fill `ui`: its own rows, then Collapse to Icons where it stands in a column
    /// that is open, and Close Panel.
    pub(super) fn show_panel_head(&mut self, id: &'static str, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<EditPanelWords>();
        let def = panels::def(id);
        let mut rows = def.map(|def| (def.menu)(self, ui)).unwrap_or_default();
        if !rows.is_empty() {
            rows.push(MenuRow::Line);
        }
        let layout = cx.old_window().view.workspace.layout();
        let column = def.map(PanelDef::panel).and_then(|panel| layout.place(&panel)).filter(|place| matches!(place, PanelPlace::Dock { .. }));
        if column.and_then(|place| layout.column(&place)).is_some_and(|column| !column.iconic) {
            rows.push(MenuRow::new(COLLAPSE, words.collapse.as_str()));
        }
        rows.push(MenuRow::new(CLOSE, words.close_panel.as_str()));
        let name = words.panel_menu.as_str();
        let picked = ui
            .push_id(("edit.panel.head", id), |ui| {
                let room = ui.max_rect();
                let dots = IconButton::new(Icon::Dots, name).show(ui, room);
                menu(ui, &dots, name, &rows)
            })
            .inner;
        match (picked, def) {
            (Some(COLLAPSE), Some(def)) => {
                // The dock that runs hands it on with what else the person did to it.
                let _ = request_actions(ui.ctx(), vec![Action::set_iconic(def.panel(), true)]);
            }
            (Some(CLOSE), _) => cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": id }))),
            (Some(row), Some(def)) => (def.picked)(self, row, cx),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
