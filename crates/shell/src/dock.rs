//! The panels, the column of icons and the page between them. The panels are craft's: they resize, move, group, become
//! icons and are pulled out by themselves; this module says which there are and where they stand at the start.

use craft::behavior::Axis;
use craft::behavior::dock::{Action, Column, DockEdge, Group, Layout, Node, Permissions, SplitSize, Workspace};
use craft::theme::Size as Density;
use craft::ui::contract::{Bind, BodyCx, PlainData, SizeLimits, Tracked};
use craft::ui::docking::{
    DockConfig, DockEvent, DockHeights, DockPanels, FlyoutHeight, GroupAt, GroupDrag, HidePanels, PanelDrag, PanelSpec, PanelSpecs,
};
use craft::ui::patterns::dock::DockArea;
use craft::ui::primitives::IconSpec;
use craft::ui::runtime::{drag, measure};
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_kit::look::{as_dense, on_page, set_apart};
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Cx, Look, Registry, Way, gap, icons, list, ours, scrub, size, t, theme, told};
use glyphcraft_widgets::blocks::on_message;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

use crate::apart::{self, Clips};
use crate::app::{App, Lit};
use crate::tabs::Tabs;
use crate::window::{Parts, Window};
use crate::working::Shown;
use crate::{bar, finishing, narrow, rows, surfaces, tabs};

/// A panel by its number in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, PlainData)]
pub struct PanelId(pub &'static str);

impl Serialize for PanelId {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(to)
    }
}

impl<'de> Deserialize<'de> for PanelId {
    /// A panel this version doesn't have keeps its name, so that it is there again in one that does.
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<PanelId, D::Error> {
        let id = String::deserialize(from)?;
        if id == PAGE.0 {
            return Ok(PAGE);
        }
        // Only what is read once at the start leaves a name behind.
        Ok(PanelId(list::surface(&id).map_or_else(|| &*Box::leak(id.clone().into_boxed_str()), |surface| surface.id)))
    }
}

/// The page: tabs, and the lines or the Glyphs view. It can't be closed or moved.
pub const PAGE: PanelId = PanelId("page");

const COLOR: PanelId = PanelId("20.1.1");
const CURVES: PanelId = PanelId("20.1.2");
const GLYPHS: PanelId = PanelId("20.1.3");
const HISTORY: PanelId = PanelId("20.1.4");
const KERNING: PanelId = PanelId("20.1.5");
const LAYERS: PanelId = PanelId("20.1.6");
const LINES: PanelId = PanelId("20.1.7");
pub const DIMENSIONS: PanelId = PanelId("20.1.11");
const TRANSFORM: PanelId = PanelId("20.1.9");
const USED_IN: PanelId = PanelId("20.1.12");
pub const GLYPH_INFO: PanelId = PanelId("20.1.10");
const PROPERTIES: PanelId = PanelId("20.2");

/// The icon column, from top to bottom, with the icon of each and how tall it opens beside it.
const ICONS: &[(PanelId, &str, f32)] = &[
    (TRANSFORM, "panel-transform", FLYOUT),
    (CURVES, "curvature", FLYOUT),
    (LINES, "view-lines", LIST),
    (KERNING, "kerning", TALLEST),
    (COLOR, "panel-swatches", LIST),
    (HISTORY, "panel-history", LIST),
    (DIMENSIONS, "panel-dimensions", LIST),
    (USED_IN, "link", LIST),
    (GLYPH_INFO, "panel-glyph-info", FLYOUT),
    (PROPERTIES, "panel-properties", TALLEST),
    (LAYERS, "panel-layers", LIST),
    (GLYPHS, "panel-glyphs", TALLEST),
];
/// Panels that open beside their icon only as tall as what they show.
const FITTED: &[PanelId] = &[TRANSFORM, CURVES, COLOR, GLYPH_INFO];
/// How many of them stand in the column at the start.
const IN_COLUMN: usize = 9;
/// How tall a panel opens beside its icon: one with fields, one with a list, and one with so much in it that it takes all
/// the room there is below its icon.
const FLYOUT: f32 = 360.0;
const LIST: f32 = 480.0;
const TALLEST: f32 = 4000.0;
/// The tallest a panel is when it is pulled out.
const PULLED_OUT: f32 = 560.0;
/// How tall the tabs Properties and Glyph Info stand at the start: what the longest view of Properties needs, and most of
/// Glyph Info. Layers takes the rest of the column.
fn properties_open() -> f32 {
    size::opening(300.0)
}
/// The edge and the shadow of a panel that lies over the page.
const COVER_EDGE: f32 = 2.0;
/// The room of the icon column.
pub fn column() -> f32 {
    size::row(36.0)
}

/// The workspaces of the app, by what they are called in the files.
pub const ESSENTIALS: &str = "essentials";
pub const SPACING: &str = "spacing-and-kerning";
/// Each with its name and its arrangement.
pub const BUILT_IN: &[(&str, &str, fn() -> Workspace<PanelId>)] =
    &[(ESSENTIALS, "Essentials", essentials), (SPACING, "Spacing and Kerning", spacing)];

pub fn permissions(panel: &PanelId) -> Permissions {
    if *panel == PAGE { Permissions::PROTECTED } else { Permissions::ALL }
}

/// The workspace the app starts with: Glyphs at the left; at the right the icons, then the tabs Properties and Glyph
/// Info over Layers.
pub fn essentials() -> Workspace<PanelId> {
    arranged(&[GLYPHS], &[PROPERTIES, LAYERS], None)
}

/// The same for a workspace a person saved before there was Glyph Info: it stays closed there.
pub fn for_saved() -> Workspace<PanelId> {
    let mut usual = essentials();
    if let Err(e) = usual.set_visible(GLYPH_INFO, false, None, false, permissions) {
        log::warn!("Glyph Info can't be closed in the usual workspace: {e:?}");
    }
    usual
}

fn spacing() -> Workspace<PanelId> {
    arranged(&[GLYPHS], &[KERNING, PROPERTIES], Some(KERNING))
}

fn arranged(left: &[PanelId], right: &[PanelId], without: Option<PanelId>) -> Workspace<PanelId> {
    // Glyph Info is a tab behind Properties, wherever that stands open.
    let tabbed = right.contains(&PROPERTIES);
    // Every panel can become an icon, also those that stand open at the start.
    let group = |panel: &PanelId| {
        let tabs = if tabbed && *panel == PROPERTIES { vec![PROPERTIES, GLYPH_INFO] } else { vec![*panel] };
        let mut group = Group::new(tabs, 0);
        group.height = (*panel == PROPERTIES && right.contains(&LAYERS)).then(properties_open);
        group
    };
    let left = Column::new(left.iter().map(group).collect()).with_width(size::left());
    let open = Column::new(right.iter().map(group).collect()).with_width(size::right());
    let open_already = |panel: &PanelId| right.contains(panel) || (tabbed && *panel == GLYPH_INFO);
    let icons = ICONS.iter().take(IN_COLUMN).filter(|(panel, ..)| Some(*panel) != without && !open_already(panel));
    let icons = icons.map(|(panel, ..)| group(panel));
    let icons = Column::new(icons.collect()).with_width(size::right()).with_iconic(true);
    // Columns are named from the edge of the window inwards.
    let end = Node::dock(DockEdge::End, vec![open, icons]);
    let rest = Node::split(Axis::X, SplitSize::FixedSecond(size::right() + column()), Node::tabs(vec![PAGE], 0), end);
    let start = Node::dock(DockEdge::Start, vec![left]);
    Workspace::new(Layout::new(Some(Node::split(Axis::X, SplitSize::FixedFirst(size::left()), start, rest)), Vec::new()))
}

/// Every panel that can be moved.
pub fn all() -> impl Iterator<Item = PanelId> {
    ICONS.iter().map(|(panel, ..)| *panel)
}

/// What the dock reads of each panel.
#[derive(Default, PartialEq, PlainData)]
pub struct Specs {
    /// The panels that stand as icons now.
    icons: Vec<PanelId>,
    /// The panels that stand in no column: pulled out, or closed.
    apart: Vec<PanelId>,
    /// The language of their names.
    language: String,
}

/// The narrowest a docked column gets. One with Layers stops at its usual width: with less, the names of the layers of an
/// open glyph are cut off.
fn narrowest() -> f32 {
    size::left()
}

/// Gives the columns, the tabs over Layers and the panels pulled out that still have the usual size of either density the
/// one of the window's density. What a person sized stays.
pub(crate) fn follow_density(workspace: &mut Workspace<PanelId>) {
    let of = |density: Density, size: fn() -> f32| as_dense(density, size);
    let usual = |now: f32, size: fn() -> f32| {
        [Density::Compact, Density::Comfortable].iter().any(|density| (of(*density, size) - now).abs() < 0.5).then(size)
    };
    let mut sized = Vec::new();
    for column in narrow::columns(workspace.layout().root.as_ref()) {
        let width = column.width.and_then(|width| usual(width, size::left).or_else(|| usual(width, size::right)));
        if let (Some(width), Some(panel)) = (width, narrow::panels(column).next()) {
            sized.push(Action::resize_column(*panel, width));
        }
        for group in &column.groups {
            let height = group.height.and_then(|height| usual(height, properties_open));
            if let (Some(height), Some(panel)) = (height, group.panels.first()) {
                sized.push(Action::resize_group(*panel, Some(height)));
            }
        }
    }
    let usual_width = |now: f32| usual(now, size::left).or_else(|| usual(now, size::right));
    for window in &workspace.layout().floating {
        let Some(panel) = narrow::panels(&window.column).next() else { continue };
        if let Some(width) = usual_width(window.rect.width()) {
            sized.push(Action::move_floating(*panel, Rect::from_min_size(window.rect.min, vec2(width, window.rect.height()))));
        }
        // A window of the system has a place and a size of its own.
        if let Some(mut place) = window.native.clone()
            && let Some(width) = usual_width(place.normal.size[0])
        {
            place.normal.size[0] = width;
            sized.push(Action::set_native(*panel, Some(place)));
        }
    }
    if let Err(e) = workspace.apply_all(sized, false, permissions) {
        log::warn!("the panels keep the size they had: {e:?}");
    }
}

impl Specs {
    fn of(workspace: &Workspace<PanelId>) -> Specs {
        let columns = narrow::columns(workspace.layout().root.as_ref());
        let docked: Vec<PanelId> = columns.into_iter().flat_map(narrow::panels).copied().collect();
        Specs {
            icons: all().filter(|panel| workspace.layout().opens_in_flyout(panel)).collect(),
            apart: all().filter(|panel| !docked.contains(panel)).collect(),
            language: glyphcraft_kit::tongue::with(|tongue| tongue.code().to_owned()),
        }
    }
}

impl PanelSpecs<PanelId> for Specs {
    fn spec(&self, panel: &PanelId) -> PanelSpec {
        if *panel == PAGE {
            return PanelSpec::new(t("Page")).canvas();
        }
        // craft measures a panel of the icon column before it shows it; `host_body` lets egui see its controls only once.
        let spec = PanelSpec::new(t(list::surface(panel.0).map_or(panel.0, |surface| surface.name))).host_body();
        let spec = if FITTED.contains(panel) { spec.flyout_height(FlyoutHeight::Content) } else { spec };
        match ICONS.iter().find(|(id, ..)| id == panel) {
            // craft can't measure what a part draws: without a size a panel that is pulled out has no room for it.
            Some((_, icon, height)) => {
                let spec = spec.icon(IconSpec::svg(icons::id(icon))).float_size(vec2(size::right(), size::opening(height.min(PULLED_OUT))));
                // Panels that stand open under each other share the column. With a height each they would not.
                let beside_icon = self.icons.contains(panel) && !FITTED.contains(panel);
                // A window of its own is as wide as a column, in the points of the text size, so that it grows with it.
                let least = if self.apart.contains(panel) || *panel == LAYERS { size::right() } else { narrowest() };
                let spec = spec.limits(SizeLimits::at_least(vec2(least, 0.0)));
                if beside_icon { spec.heights(DockHeights::new(size::opening(*height))) } else { spec }
            }
            None => spec.limits(SizeLimits::at_least(vec2(if *panel == LAYERS { size::right() } else { narrowest() }, 0.0))),
        }
    }

    fn permissions(&self, panel: &PanelId) -> Permissions {
        permissions(panel)
    }
}

struct Panels<'a, 'b> {
    parts: &'a mut Parts,
    places: &'a mut Vec<(PanelId, egui::ViewportId)>,
    fields: &'a mut Vec<egui::ViewportId>,
    typing: &'a mut finishing::Typing,
    /// The fields let their texts go, as something waits for that.
    lets_go: bool,
    clips: &'a mut Clips,
    /// The window the panels belong to: one in another window was pulled out.
    home: Option<egui::ViewportId>,
    tabs: &'a mut Tabs,
    say: &'a mut String,
    /// The label of the button beside it, and whether it was pressed.
    help: Option<&'a str>,
    helped: bool,
    /// The work that is under way, and whether it was stopped.
    under_way: Option<&'a Shown>,
    stopped: bool,
    registry: &'a Registry,
    cx: &'a Cx<'b>,
    lit: Lit,
    /// The control bar floats over the foot of the page.
    floating: bool,
    /// The panel that is open beside its icon, and where it lies.
    flyout: Option<PanelId>,
    cover: Option<Rect>,
}

impl DockPanels<PanelId> for Panels<'_, '_> {
    fn body(&mut self, panel: &PanelId, ui: &mut Ui, _: &mut BodyCx<'_>) {
        self.places.push((*panel, ui.ctx().viewport_id()));
        let pulled_out = self.home != Some(ui.ctx().viewport_id());
        if self.flyout == Some(*panel) && !pulled_out && !measure::active(ui.ctx()) {
            glyphcraft_kit::controls::panel_over(ui);
            // With its tab above and its edge.
            let own = ui.max_rect().expand(COVER_EDGE);
            self.cover = Some(Rect::from_min_max(own.min - vec2(0.0, size::tabs()), own.max));
        }
        if !pulled_out || measure::active(ui.ctx()) {
            return timed("panels", || self.content(panel, ui));
        }
        glyphcraft_kit::apart(|| {
            crate::fit::on_screen(ui.ctx());
            apart::hand_over(ui, self.clips);
            finishing::let_go(ui.ctx(), self.lets_go);
            finishing::keep_close_key(ui);
            timed("panels", || self.content(panel, ui));
            apart::keep(ui, self.clips);
            apart::note_field(ui, self.fields);
            finishing::note(ui.ctx(), Some((panel.0, ui.max_rect())), self.typing);
        });
    }

    /// The page is drawn once, beside the panels: craft can run the panels several times in one pass, and what is typed or
    /// clicked in the page would count each time.
    fn group_view_apart(&self, panels: &[PanelId], _: usize) -> bool {
        panels.contains(&PAGE)
    }

    fn group_view(&mut self, panels: &[PanelId], _: usize, ui: &mut Ui, at: GroupAt, _: &mut BodyCx<'_>) -> Option<f32> {
        let GroupAt::Show(rect) = at else { return None };
        if !panels.contains(&PAGE) {
            return None;
        }
        self.page(ui, rect);
        Some(rect.height())
    }
}

impl Panels<'_, '_> {
    fn content(&mut self, panel: &PanelId, outer: &mut Ui) {
        let room = outer.max_rect();
        outer.painter().rect_filled(room, 0.0, Look::of(outer).pane);
        let ui = &mut outer.new_child(egui::UiBuilder::new().max_rect(room.shrink(gap::s())).id_salt(panel.0));
        if *panel == GLYPHS
            && self.cx.tab().is_none()
            && let Some(sidebar) = self.parts.sidebar(self.registry)
        {
            timed("sidebar of Glyphs", || sidebar.show(ui, self.cx));
            return;
        }
        self.parts.show(ui, panel.0, self.registry, self.cx);
        if FITTED.contains(panel) {
            self.reserve(panel, outer, ui);
        }
    }

    /// Takes as much height of `outer` as the panel, shown in `shown`, needs for all it has: the dock makes the panel that high.
    /// The room is always `SPARE` higher than that. So a panel that leaves some of it free has shown all, and only one that
    /// fills it is drawn a second time to be measured.
    fn reserve(&mut self, panel: &PanelId, outer: &mut Ui, shown: &Ui) {
        const SPARE: f32 = 2.0;
        let key = egui::Id::unique(("the height of", panel.0)).with(shown.ctx().viewport_id());
        let (took, room) = (shown.min_rect().height(), shown.max_rect().height());
        let held = shown.input(|input| input.pointer.any_down());
        let before = shown.data(|data| data.get_temp::<f32>(key)).filter(|_| held);
        let needs = if took < room - SPARE / 2.0 { took } else { before.unwrap_or_else(|| self.measure(panel, outer, shown.max_rect())) };
        shown.data_mut(|data| data.insert_temp(key, needs));
        outer.set_min_height(needs + SPARE + 2.0 * gap::s());
    }

    fn measure(&mut self, panel: &PanelId, outer: &mut Ui, place: Rect) -> f32 {
        let place = Rect::from_min_size(place.min, vec2(place.width(), size::opening(PULLED_OUT)));
        timed("measuring a panel", || {
            measure::run(&outer.ctx().clone(), || {
                let mut inner = outer.new_child(egui::UiBuilder::new().max_rect(place).sizing_pass().invisible().id_salt((panel.0, "needs")));
                inner.set_width(place.width());
                self.parts.show(&mut inner, panel.0, self.registry, self.cx);
                inner.min_rect().height()
            })
        })
    }

    fn page(&mut self, ui: &mut Ui, rect: Rect) {
        let (row, rest) = rect.split_top_bottom_at_y(rect.top() + size::tabs());
        for work in &self.registry.beside {
            work(ui, self.cx);
        }
        let lines = self.cx.tab().is_some();
        let light = if lines { self.lit.letter } else { self.lit.glyphs };
        timed("tabs", || tabs::show(ui, row, self.tabs, self.cx));
        let part = if lines { &mut self.parts.canvas } else { &mut self.parts.glyphs };
        set_apart(ui.ctx(), self.lit.page.map(|page| page.drawn.background));
        let bar = if self.floating { bar::floating_high() } else { 0.0 };
        glyphcraft_kit::cx::set_floor(ui, bar);
        // The Glyphs view keeps the room free: its last row would lie under the bar.
        let full = rest;
        let rest = if lines { rest } else { rest.with_max_y(rest.bottom() - bar) };
        if !lines && self.floating {
            ui.painter().rect_filled(full.with_min_y(rest.bottom()), 0.0, Look::of(ui).pane);
        }
        theme::page(ui, rest, light, lines, |ui| {
            ui.painter().rect_filled(rest, 0.0, Look::of(ui).paper);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rest).id_salt(if lines { "canvas" } else { "glyphs" }));
            match part {
                Some(part) if lines => on_page(&mut ui, self.lit.page, |ui| {
                    ui.painter().rect_filled(rest, 0.0, Look::of(ui).paper);
                    timed("page", || part.show(ui, self.cx));
                }),
                Some(part) => timed("Glyphs view", || part.show(&mut ui, self.cx)),
                None => surfaces::skeleton(&mut ui, if lines { "18.2" } else { "18.1" }),
            }
        });
        if self.floating {
            bar::floating(ui, full, lines, self.parts, self.registry, self.cx);
        }
        let mut foot = full.with_max_y(full.bottom() - bar);
        if let Some(shown) = self.under_way {
            let (pressed, top) = under_way(ui, foot, shown);
            self.stopped |= pressed;
            // What was said before stands above it.
            foot.max.y = top + size::foot() + gap::m() - gap::s();
        }
        self.helped |= said(ui, foot, self.say, self.help);
    }
}

/// 23.8.5: what runs beside the window, over the foot of the page: how far it is, its name, and × to stop it. Gives whether ×
/// was pressed, and where it begins.
pub(crate) fn under_way(ui: &mut Ui, rect: Rect, shown: &Shown) -> (bool, f32) {
    let look = Look::of(ui);
    let name = told(&shown.name);
    let galley = ui.painter().layout_no_wrap(name.clone(), egui::FontId::proportional(size::WORDS), look.pane);
    let (ring, button) = (size::ICON, size::control() - gap::xs());
    // The name stays in its place when the × goes.
    let inner = vec2(ring + gap::s() + galley.size().x + gap::s() + button, galley.size().y.max(button));
    let foot = rect.bottom() - size::foot() - gap::m();
    let own = Rect::from_center_size(pos2(rect.center().x, foot - inner.y / 2.0), inner + vec2(gap::m() + gap::xs(), 2.0 * gap::xs()));
    let area = egui::Area::new(egui::Id::unique("under way")).order(egui::Order::Tooltip).fixed_pos(own.min).constrain(false).fade_in(false);
    let pressed = area.show(ui.ctx(), |ui| {
        ui.set_min_size(own.size());
        ui.interact(own, egui::Id::unique("under way words"), egui::Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name.as_str()));
        ui.painter().rect_filled(own, size::RADIUS, look.text);
        let (way, left) = (Way::of(own), own.left() + gap::m());
        on_message(ui, way.pos(pos2(left + ring / 2.0, own.center().y)), shown.share, look.pane);
        let words = Rect::from_min_size(pos2(left + ring + gap::s(), own.center().y - galley.size().y / 2.0), galley.size());
        ui.painter().galley(way.rect(words).min, galley, look.pane);
        if !shown.stops {
            return false;
        }
        let place = way.rect(Rect::from_center_size(pos2(own.right() - gap::xs() - button / 2.0, own.center().y), egui::Vec2::splat(button)));
        let response = ui.interact(place, egui::Id::unique("under way stop"), egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Stop")));
        if response.hovered() {
            ui.painter().rect_filled(place, size::RADIUS, look.pane.gamma_multiply(0.2));
        }
        icons::paint(ui.painter(), place.center(), "close", size::ICON, look.pane);
        let pressed = response.clicked();
        // Above, where it covers nothing but the page.
        let mut hint = egui::Tooltip::for_enabled(&response);
        hint.popup = hint.popup.align(egui::RectAlign::TOP);
        hint.show(|ui| ui.label(t("Stop")));
        pressed
    });
    (pressed.inner, own.top())
}

/// 23.8.3: what the app says about the last step, over the foot of the page, for a few seconds: longer for more words, and
/// as long as the pointer is on it or another window has the keys. Only its button takes a click. `true` when it was pressed.
pub(crate) fn said(ui: &mut Ui, rect: Rect, say: &mut String, help: Option<&str>) -> bool {
    let key = egui::Id::unique("said since").with(ui.ctx().viewport_id());
    if say.is_empty() {
        ui.data_mut(|data| data.remove::<(u64, f64)>(key));
        return false;
    }
    let look = Look::of(ui);
    let font = egui::FontId::proportional(size::WORDS);
    let (words, help) = (told(say), help.map(ours));
    let galley = ui.painter().layout(words.clone(), font.clone(), look.pane, (rect.width() * 0.6).max(120.0));
    let label = help.as_ref().map(|label| ui.painter().layout_no_wrap(label.shown().to_owned(), font, look.pane));
    let end = label.as_ref().map_or(0.0, |label| label.size().x + gap::m() + 2.0 * gap::s());
    let inner = vec2(galley.size().x + end, galley.size().y.max(if help.is_some() { size::control() - gap::xs() } else { 0.0 }));
    let foot = rect.bottom() - size::foot() - gap::m();
    let own = Rect::from_center_size(pos2(rect.center().x, foot - inner.y / 2.0), inner).expand2(vec2(gap::m(), gap::s()));
    // Over the panels that are folded out and over dialogs: they would cover the words.
    let area = egui::Area::new(egui::Id::unique("said over")).order(egui::Order::Tooltip).fixed_pos(own.min).constrain(false).fade_in(false);
    let pressed = area.show(ui.ctx(), |ui| {
        ui.set_min_size(own.size());
        ui.interact(own, egui::Id::unique("said"), egui::Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.as_str()));
        ui.painter().rect_filled(own, size::RADIUS, look.text);
        let way = Way::of(own);
        let place = Rect::from_min_size(pos2(own.left() + gap::m(), own.center().y - galley.size().y / 2.0), galley.size());
        ui.painter().galley(way.rect(place).min, galley, look.pane);
        let mut pressed = false;
        if let (Some(label), Some(name)) = (label, &help) {
            let place = way.rect(Rect::from_min_max(
                pos2(own.right() - gap::s() - label.size().x - 2.0 * gap::s(), own.top() + gap::xs()),
                own.max - vec2(gap::s(), gap::xs()),
            ));
            let response = ui.interact(place, egui::Id::unique("said help"), egui::Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.shown()));
            let strength = if response.hovered() { 0.9 } else { 0.45 };
            ui.painter().rect_stroke(place, size::RADIUS, egui::Stroke::new(1.0, look.pane.gamma_multiply(strength)), egui::StrokeKind::Inside);
            ui.painter().galley(place.center() - label.size() / 2.0, label, look.pane);
            pressed = response.clicked();
        }
        pressed
    });
    let pressed = pressed.inner;
    let (now, held) = ui.input(|input| (input.time, !input.focused || input.pointer.hover_pos().is_some_and(|at| own.contains(at))));
    let words = egui::Id::unique(say.as_str()).value();
    let since = ui.data(|data| data.get_temp::<(u64, f64)>(key)).filter(|(of, _)| *of == words && !held).map_or(now, |(_, since)| since);
    ui.data_mut(|data| data.insert_temp(key, (words, since)));
    let lasts = (3.0 + say.chars().count() as f64 * 0.05).min(12.0) + if help.is_some() { 4.0 } else { 0.0 };
    if pressed || now - since >= lasts {
        say.clear();
    } else {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((lasts - (now - since)).max(0.05)));
    }
    pressed
}

pub fn show(ui: &mut Ui, app: &mut App) {
    // craft also draws the dock unseen to measure it, in a width that isn't the window's: the columns stay as they are then.
    let measuring = measure::active(ui.ctx());
    if !measuring {
        app.window.fit(ui.available_width());
    }
    let specs = Specs::of(&app.window.workspace);
    if *app.window.specs != specs && !measuring {
        let was = app.window.specs.icons.clone();
        app.window.make_room(&was, ui.available_height());
        app.window.specs = Tracked::new(specs);
    }
    let raised = app.window.raised.take();
    let mut auto_collapse = app.workspaces.auto_collapse;
    let (mut helped, mut broken, mut stopped) = (false, false, false);
    let under_way = app.under_way(app.window.font);
    let opens = under_way.is_none();
    let under_way = under_way.or_else(|| app.opening_shown(app.window.id));
    let lets_go = app.finishing.is_some();
    // craft gives a released tab to whichever dock is drawn first, and every font window has the same panels: while one
    // is dragged, the docks of the other windows take no change.
    let dragging = drag::active::<PanelDrag>(ui.ctx()).is_some() || drag::active::<GroupDrag<PanelId>>(ui.ctx()).is_some();
    // A tab is dragged in the window that was pressed last.
    let elsewhere = dragging && app.windows.front != app.window.id;
    app.draw(|part| {
        let floating = !part.window.bare && part.window.stand.on.contains(rows::BAR_BOTTOM);
        let Window { workspace, flyout, specs, parts, tabs, say, help, bare, places, fields, typing, clips, viewport, .. } = part.window;
        let help = help.as_ref().filter(|help| help.words == *say).map(|help| help.label.as_str());
        places.clear();
        let mut panels = Panels {
            parts,
            places,
            fields,
            typing,
            lets_go,
            clips,
            home: *viewport,
            tabs,
            say,
            help,
            helped: false,
            under_way: under_way.as_ref(),
            stopped: false,
            registry: part.registry,
            cx: &part.cx,
            lit: part.lit,
            floating,
            flyout: *flyout,
            cover: None,
        };
        let config = DockConfig::default().native_windows(cfg!(not(target_arch = "wasm32")));
        let hide = if *bare { HidePanels::All } else { HidePanels::None };
        // craft closes a panel opened from its icon on Esc; an Esc in a drag on a number is for the drag alone.
        scrub::hear_escape(ui.ctx());
        let opened = *flyout;
        let mut area = if elsewhere {
            DockArea::read_only("Panels", workspace, specs, &mut panels, config)
        } else {
            DockArea::new("Panels", Bind::bound(workspace), specs, &mut panels, config)
        };
        area = area.flyout(Bind::bound(flyout)).hide(hide);
        if auto_collapse {
            area = area.auto_collapse();
        }
        if let Some(panel) = raised {
            area = area.raise(panel);
        }
        let out = area.show(ui);
        // A click on a button of the dock that opened, closed or moved something: the keys are the page's again.
        if ui.input(|input| input.pointer.any_click()) && (*flyout != opened || !out.requested.is_empty() || !out.events.is_empty()) {
            glyphcraft_kit::controls::hand_back(ui.ctx());
        }
        if flyout.is_none() && scrub::goes_on(ui.ctx()) {
            *flyout = opened;
        }
        if !out.requested.is_empty()
            && let Err(e) = Arc::make_mut(workspace).apply_all(out.requested, false, permissions)
        {
            log::warn!("the dock refused a change: {e:?}");
        }
        helped = panels.helped;
        stopped = panels.stopped;
        if !measuring {
            let Panels { typing, places, .. } = &mut panels;
            typing.keep_panels(ui.ctx(), |panel, at| places.iter().any(|(id, place)| id.0 == panel && *place == at));
        }
        if !measuring && glyphcraft_kit::cx::set_cover(ui, panels.cover) {
            ui.ctx().request_repaint();
        }
        // The other events tell what the dock did itself.
        for _ in out.events.iter().filter(|event| **event == DockEvent::ToggleAutoCollapse) {
            auto_collapse = !auto_collapse;
        }
        if let Some(why) = out.error {
            log::warn!("the panels can't be shown as they were left: {:?}", why.error);
            broken = true;
        }
    });
    app.workspaces.auto_collapse = auto_collapse;
    if stopped && opens {
        app.stop_opening(app.window.id);
    } else if stopped {
        app.stop_work();
    }
    if broken {
        app.mend_workspace();
    }
    if helped && let Some(help) = app.window.help.take() {
        app.with_cx(help.then);
    }
}
