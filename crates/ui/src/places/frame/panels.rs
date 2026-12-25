//! Today's panels in the window with places. That window has no dock: a panel shows in one of two ways.
//!
//! - A place lends it room inside itself: [`PlaceCx::old_panel`](crate::places::PlaceCx::old_panel), or shows its controls
//!   among its own ([`PlaceCx::fills`](crate::places::PlaceCx::fills)).
//! - A command opens it, from the menu bar, Search or a shortcut. It then stands over the window as a window of its own,
//!   until its cross, Escape, Close or the command closes it. Where the system has windows it is one of those and can leave
//!   the app's own (`dialogs::windows`).
//!
//! The commands open and close panels in `ViewState::workspace` whichever window shows; here that layout holds nothing
//! but the opened panels, and the dock's own waits in [`Floating::dock`]. View models and commands ask
//! [`ViewState::panel_shows`], which answers for both ways and for the dock.

use craft::behavior::dock::{PanelState, Workspace};
use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::layout_components::Stack;
use craft::ui::runtime::env::WordSet as _;
use craft::ui::runtime::focus::Initial;
use egui::{Align2, Key, Modifiers, Order, Rect, Ui, Vec2, pos2, vec2};

use super::{Places, menu_bar};
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, ViewState, names};
use crate::dialogs::windows;
use crate::places::Press;
use crate::places::edit::frame::panels::{shows_old, standing};
use crate::places::kit::Way;
use crate::places::tokens::size;
use crate::shell::dock::{self, PanelId, PanelWords};

/// The panels places lend room, and whether the window without a dock shows.
#[derive(Default)]
pub struct Lent {
    /// As the last pass had them: what the view models go by.
    shown: Vec<PanelId>,
    /// As the running pass has them so far.
    now: Vec<PanelId>,
    /// Panels stand in windows of their own, none behind another in a group: not so in Edit, which has a dock.
    pub(in crate::places) apart: bool,
    /// The slot beside whose Edit the rail with the tools shows.
    pub(in crate::places) rail: Option<egui::Id>,
    /// The panels are hidden, and the bars with them where the row at the bottom has the button that brings them back.
    pub(in crate::places) bare: bool,
    /// The panel that is open beside its icon in Edit's dock as the pass begins.
    pub(in crate::places) flyout: Option<PanelId>,
}

impl ViewState {
    /// Whether `panel` shows: open in the dock or over the window with places, or lent room by a place.
    pub fn panel_shows(&self, panel: PanelId) -> bool {
        self.lent.shown.contains(&panel) || opened(self, panel) || shows_old(&self.workspace, panel)
    }

    /// Whether `panel` shows and no other panel of its group covers it.
    pub fn panel_in_front(&self, panel: PanelId) -> bool {
        if self.lent.apart {
            self.panel_shows(panel)
        } else {
            self.workspace.layout().panel_state(&standing(&self.workspace, panel)) == PanelState::Front
        }
    }

    /// Whether `panel` is open beside its icon. One that was closed fades, so it is still drawn for some passes.
    pub fn panel_beside_icon(&self, panel: PanelId) -> bool {
        self.lent.flyout == Some(panel)
    }
}

fn opened(view: &ViewState, panel: PanelId) -> bool {
    view.workspace.layout().panel_state(&panel) != PanelState::Hidden
}

/// The opened panels of the window.
pub struct Floating {
    /// In the order they were opened.
    open: Vec<PanelId>,
    /// The one inside the main window that was opened or pressed last, which plain keys and Escape are for; `None` once
    /// something else was pressed. A panel in a window of its own gets its keys from the system.
    pub(in crate::places) front: Option<PanelId>,
    /// A panel shows in one of the two ways, so the view models follow the font.
    pub any: bool,
    /// The layout of the window with panels, while this one shows.
    pub dock: Workspace<PanelId>,
}

impl Default for Floating {
    fn default() -> Self {
        Floating { open: Vec::new(), front: None, any: false, dock: dock::default_workspace() }
    }
}

/// The window with places begins to show: the dock's layout waits, and no panel is open.
pub fn enter(places: &mut Places, view: &mut ViewState) {
    places.panels.dock = std::mem::replace(&mut view.workspace, dock::bare_workspace());
    view.lent = Lent { apart: true, ..Lent::default() };
}

/// The window with panels shows again, as it was left.
pub fn leave(places: &Places, view: &mut ViewState) {
    view.workspace.clone_from(&places.panels.dock);
    view.lent = Lent::default();
}

/// A place shows the controls of `panel` in this pass. Its view model fills from the next one on.
pub fn fill(app: &mut GlyphCraftApp, panel: PanelId) {
    let now = &mut app.view.lent.now;
    if !now.contains(&panel) {
        now.push(panel);
    }
}

/// Shows `panel` over the whole of `ui`, for a place that lends it room. It fills from the next pass on.
pub fn lend(ui: &mut Ui, app: &mut GlyphCraftApp, panel: PanelId) {
    fill(app, panel);
    // A pane that scrolls as a whole has no end to fill.
    let room = ui.available_size();
    let height = if room.y.is_finite() && room.y < 4.0 * ui.ctx().content_rect().height() { room.y } else { first_size(panel).y };
    let rect = Rect::from_min_size(ui.cursor().min, vec2(room.x, height));
    ui.allocate_rect(rect, egui::Sense::hover());
    crate::places::kit::part(ui, rect, ("panel", panel.id()), egui::Layout::top_down(egui::Align::Min), |ui| {
        let _ = Stack::new().fill().show(ui, |ui, _| dock::show_panel(ui, app, panel));
    });
}

/// Before the places of a pass.
pub fn begin(app: &mut GlyphCraftApp) {
    app.view.lent.now.clear();
}

/// After the places of a pass: the opened panels, each in its window. One a place lends room shows there only.
pub fn show(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    if places.docks() {
        // They stand in the dock of Edit.
        places.panels.front = None;
        settle_lent(ui, places, app);
        return;
    }
    let floating = &mut places.panels;
    floating.open.retain(|p| opened(&app.view, *p));
    for panel in PanelId::ALL.iter().copied().filter(|p| *p != PanelId::Document) {
        if opened(&app.view, panel) && !floating.open.contains(&panel) {
            floating.open.push(panel);
            floating.front = Some(panel);
        }
    }
    let pressed = ui.ctx().input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
    // A menu or list opened from a panel stands over it and is still the panel's.
    if pressed.is_some_and(|p| ui.ctx().layer_id_at(p).is_none_or(|l| l.order == Order::Background)) {
        floating.front = None;
    }
    for (nth, panel) in floating.open.clone().into_iter().enumerate() {
        if windows::waits(ui, &window_name(panel)) || app.view.lent.now.contains(&panel) {
            continue;
        }
        let (rect, closed, apart) = window(ui, app, panel, nth);
        if closed {
            close(places, app, panel);
        } else if apart {
            places.panels.front = places.panels.front.filter(|front| *front != panel);
        } else if pressed.is_some_and(|p| rect.contains(p)) {
            places.panels.front = Some(panel);
        }
    }
    settle_lent(ui, places, app);
}

/// What the place of the window of `panel` is kept under.
fn window_name(panel: PanelId) -> String {
    format!("panel.{}", panel.id())
}

/// Takes over which panels the places of this pass lent room.
fn settle_lent(ui: &Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    let lent = &mut app.view.lent;
    let moved = lent.now != lent.shown;
    if moved {
        lent.shown.clone_from(&lent.now);
    }
    places.panels.any = !lent.shown.is_empty() || (!places.docks() && !places.panels.open.is_empty());
    if moved {
        app.view_changed();
        ui.ctx().request_repaint();
    }
}

fn close(places: &mut Places, app: &mut GlyphCraftApp, panel: PanelId) {
    dock::set_shown(&mut app.view.workspace, panel, false);
    app.view_changed();
    places.panels.open.retain(|p| *p != panel);
    places.panels.front = places.panels.open.last().copied();
}

/// A key nothing took, while a panel is in front: Escape closes the panel, and the other plain keys are not the place's
/// behind it. `true` when the key was the panel's.
pub fn key(places: &mut Places, app: &mut GlyphCraftApp, press: Press) -> bool {
    let Some(panel) = places.panels.front.filter(|p| opened(&app.view, *p) && !app.view.lent.shown.contains(p)) else { return false };
    if press.mods == Modifiers::NONE && press.key == Key::Escape {
        close(places, app, panel);
        return true;
    }
    !press.mods.command
}

/// How large a panel's body is at first: today's palettes narrow, its windows wide.
fn first_size(panel: PanelId) -> Vec2 {
    match panel {
        PanelId::FontInfo
        | PanelId::KerningWindow
        | PanelId::KerningPairsPreview
        | PanelId::KerningGroupsEditor
        | PanelId::GlyphInfo
        | PanelId::FontAudit
        | PanelId::TableViewer
        | PanelId::CompareFonts
        | PanelId::CompareFamily
        | PanelId::CompareInList
        | PanelId::Project
        | PanelId::SpaceCenter
        | PanelId::TextPreview
        | PanelId::BitmapEditor => vec2(820.0, 520.0),
        PanelId::CommandConsole | PanelId::ShapeOrder | PanelId::HintingWaterfall => vec2(600.0, 400.0),
        PanelId::Preview => vec2(680.0, 220.0),
        _ => vec2(280.0, 420.0),
    }
}

/// What a panel's title and margins add to its body, in points: only for where its window stands at first.
const AROUND: Vec2 = vec2(24.0, 48.0);

/// One opened panel in its window: where it stands, whether it was closed, and whether its window is one of the system's.
fn window(ui: &mut Ui, app: &mut GlyphCraftApp, panel: PanelId, nth: usize) -> (Rect, bool, bool) {
    let title = panel.title(&PanelWords::english());
    let screen = ui.ctx().content_rect();
    let body = first_size(panel).min(screen.size() - vec2(80.0, 160.0)).max(vec2(200.0, 120.0));
    let step = 26.0 * (nth % 6) as f32;
    let mut open = true;
    let mut dialog = Dialog::new(Tongue::of(ui).name(&names::words(title.as_str())).into_owned())
        .id_salt(("places.panel", panel.id()))
        .opened(Bind::bound(&mut open))
        .modeless()
        .resizable(true);
    dialog = dialog.default_body_size(body).initial_focus(Initial::Keep);
    // A palette stands at the side, off the letter it is about.
    let (at, corner) = if body.x < 400.0 {
        (pos2(screen.right() - 24.0 - step, screen.top() + menu_bar::height(app) + size::top() + size::options() + 16.0 + step), Align2::RIGHT_TOP)
    } else {
        (screen.center() + Vec2::splat(step), Align2::CENTER_CENTER)
    };
    let (at, corner) = (Way::of(screen).pos(at), Way::of(screen).anchor(corner));
    dialog = windows::panel(ui, &window_name(panel), dialog.first_place(at, corner), corner.anchor_size(at, body + AROUND));
    let mut apart = false;
    let shown = dialog.show(ui, |ui, cx| {
        apart |= windows::is_apart(ui);
        dock::show_panel(ui, app, panel);
        windows::own_keys(ui, cx);
    });
    (shown.output.response.rect, shown.output.closed.is_some(), apart)
}
