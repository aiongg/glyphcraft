//! What one window remembers, and its frame from top to bottom.

use std::collections::HashMap;
use std::sync::Arc;

use craft::behavior::dock::{PanelState, Workspace};
use craft::menu::MenuBar;
use craft::ui::contract::{BodyCx, Tracked};
use craft::ui::runtime::env::WindowKey;
use craft::ui::shell::{AppShell, Slot, SlotSize};
use egui::Ui;
use glyphcraft_kit::cx::Then;
use glyphcraft_kit::list::{self, Kind};
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Cx, Registry};
use glyphcraft_state::{Camera, Stand, TabId};

use crate::apart::Clips;
use crate::app::App;
use crate::commanded::Offers;
use crate::dock::{self, PanelId};
use crate::faults::Held;
use crate::tabs::Tabs;
use crate::undo::Steps;
use crate::windows::SETTINGS;
use crate::workspaces::{self, BarPlace, Workspaces};
use crate::{asking, bar, closing, menus, saving, services, start, surfaces, title, tools};

/// The place and zoom of each tab, as one window has them.
pub type Cameras = Vec<(TabId, Option<Camera>)>;

/// The state of one window of a font.
pub struct Window {
    pub id: u64,
    /// The font it shows; `None` for the start screen.
    pub font: Option<u64>,
    /// The window of the system it is drawn in.
    pub viewport: Option<egui::ViewportId>,
    /// Where it stands, and where it was put or moved to.
    pub outer: Option<egui::Rect>,
    /// What it draws in, on the screen; `None` where the system doesn't tell.
    pub inner: Option<egui::Rect>,
    /// The tabs of a window that was pulled out of the row (`pulled`).
    pub own: Option<Vec<TabId>>,
    /// The tab in front when the tabs were sorted last.
    pub last_front: glyphcraft_state::Front,
    pub place: Option<egui::Rect>,
    /// A new window opens a step beside this one.
    pub after: Option<egui::Rect>,
    pub cascade: f32,
    /// It was maximized before it went full screen, on Windows.
    pub was_maximized: bool,
    /// It comes to the front when it is drawn next.
    pub raise: bool,
    /// The places in the tabs while another window is in hand.
    pub cameras: Cameras,
    pub stand: Stand,
    /// Where the panels stand.
    pub workspace: Arc<Workspace<PanelId>>,
    /// The first panel of each column that became icons because the window is narrow (`narrow`).
    pub folded: Vec<PanelId>,
    /// The panel of the icon column that is open.
    pub flyout: Option<PanelId>,
    /// A panel that was just opened, whose own window comes to the front.
    pub raised: Option<PanelId>,
    /// The specs of the panels, which the dock reads again when they change.
    pub specs: Tracked<dock::Specs>,
    /// The workspace it shows (`workspaces`).
    pub workspace_id: String,
    /// The panels and the place of the control bar as the workspace remembers them.
    pub noted: Option<(Arc<Workspace<PanelId>>, BarPlace)>,
    /// All panels are hidden (Hide Panels).
    pub bare: bool,
    pub parts: Parts,
    /// The windows and dialogs that are open, the last one opened at the end.
    pub open: Vec<&'static str>,
    /// The window that asked each open question, which hangs in it.
    askers: HashMap<&'static str, &'static str>,
    /// How often Settings was asked for while a dialog lay over it: each time it opens anew, over that dialog.
    pub settings_anew: u32,
    /// The window of the system each open one was last drawn in.
    pub viewports: HashMap<&'static str, egui::ViewportId>,
    /// The one of them that is in front of this window: Close closes it.
    pub part_in_front: Option<&'static str>,
    /// The one of them that is being drawn: what it asks for is carried out right after.
    pub at_work: Option<&'static str>,
    /// A list in a panel has the keys, such as the pairs of Kerning: Cut, Copy and Paste are for it.
    pub list_has_keys: bool,
    /// The windows of the system in which a field has the keys that isn't craft's ([`crate::apart::plain_field`]).
    pub fields: Vec<egui::ViewportId>,
    /// What is typed in its fields (`finishing`).
    pub(crate) typing: crate::finishing::Typing,
    /// The window of the system each panel was last drawn in: one that was pulled out has its own.
    pub places: Vec<(PanelId, egui::ViewportId)>,
    pub tools: tools::Tools,
    pub tabs: Tabs,
    /// The menus in English, by which their rows are found.
    pub menu: Tracked<MenuBar>,
    /// The same as they are drawn, in the language of the window.
    pub menu_shown: Tracked<MenuBar>,
    pub offers: Offers,
    /// What Undo and Redo come to.
    pub steps: Steps,
    /// What the foot of the window says.
    pub say: String,
    /// The button beside it.
    pub help: Option<Help>,
    /// What was cut, copied or pasted and waits for the next frame.
    pub clips: Clips,
}

/// A button beside what the foot says. It counts only while the foot says `words`.
pub struct Help {
    pub words: String,
    pub label: String,
    pub then: Then,
}

/// What a half of the control bar is called when it had a fault.
const BAR: &str = "The control bar";

/// The parts a window shows, each made when it is first shown.
pub struct Parts {
    made: HashMap<&'static str, Held>,
    pub canvas: Option<Held>,
    pub glyphs: Option<Held>,
}

impl Parts {
    /// Shows a part of the list: the one the app registered, else its headings and rows.
    pub fn show(&mut self, ui: &mut Ui, id: &'static str, registry: &Registry, cx: &Cx<'_>) {
        match self.of(id, registry) {
            Some(part) => timed(id, || part.show(ui, cx)),
            None => surfaces::skeleton(ui, id),
        }
    }

    pub fn of(&mut self, id: &'static str, registry: &Registry) -> Option<&mut Held> {
        if !self.made.contains_key(id) {
            let def = registry.parts.iter().find(|def| def.id == id)?;
            self.made.insert(id, Held::new(id, list::surface(id).map_or(id, |surface| surface.name), def.make));
        }
        self.made.get_mut(id)
    }

    pub fn letter_bar(&mut self, registry: &Registry) -> Option<&mut Held> {
        let make = registry.letter_bar?;
        Some(self.made.entry("letter").or_insert_with(|| Held::new("letter", BAR, make)))
    }

    pub fn sidebar(&mut self, registry: &Registry) -> Option<&mut Held> {
        let make = registry.sidebar?;
        Some(self.made.entry("sidebar").or_insert_with(|| Held::new("sidebar", "Glyphs", make)))
    }

    pub fn bar(&mut self, registry: &Registry, cx: &Cx<'_>) -> Option<&mut Held> {
        let def = registry.bars.iter().find(|def| (def.applies)(cx))?;
        Some(self.made.entry(def.id).or_insert_with(|| Held::new(def.id, BAR, def.make)))
    }

    /// The part `id` if it was shown already.
    pub fn made(&mut self, id: &str) -> Option<&mut Held> {
        self.made.get_mut(id)
    }

    /// A part that is shown, by its number, or `page`, `glyphs`, `sidebar`, `letter`, or the name of a right half of the bar.
    pub fn held(&self, id: &str) -> Option<&Held> {
        self.all().find(|held| held.id == id)
    }

    fn all(&self) -> impl Iterator<Item = &Held> {
        self.made.values().chain(&self.canvas).chain(&self.glyphs)
    }

    /// The first part made that asks before it closes.
    pub fn first_that_asks(&self) -> Option<&'static str> {
        self.made.values().find(|held| held.asks_to_close().is_some()).map(|held| held.id)
    }

    /// What was typed into the parts and is not in the font yet.
    pub fn held_texts(&self) -> Vec<String> {
        self.all().flat_map(Held::held_texts).collect()
    }

    /// The parts that had a fault since the last call: number, name and what went wrong.
    pub fn new_faults(&self) -> Vec<(&'static str, &'static str, String)> {
        self.all().filter_map(|held| held.new_fault().map(|(name, message)| (held.id, name, message))).collect()
    }

    /// Forgets what a window or dialog had in it: it opens new the next time.
    pub fn forget(&mut self, id: &str) {
        self.made.remove(id);
    }
}

impl Window {
    /// A window with the workspace used last.
    pub fn new(id: u64, font: Option<u64>, registry: &Registry, workspaces: &Workspaces) -> Window {
        let mut stand = Stand::default();
        stand.on.extend(registry.on_at_start.iter().copied());
        let mut window = Window {
            id,
            font,
            viewport: None,
            outer: None,
            inner: None,
            own: None,
            last_front: glyphcraft_state::Front::default(),
            place: None,
            after: None,
            cascade: 24.0,
            was_maximized: false,
            raise: false,
            cameras: Vec::new(),
            stand,
            workspace: Arc::new(dock::essentials()),
            folded: Vec::new(),
            flyout: None,
            raised: None,
            specs: Tracked::new(dock::Specs::default()),
            workspace_id: dock::ESSENTIALS.to_owned(),
            noted: None,
            bare: false,
            parts: Parts {
                made: HashMap::new(),
                canvas: registry.canvas.map(|make| Held::new("page", "The page", make)),
                glyphs: registry.glyphs.map(|make| Held::new("glyphs", "The Glyphs view", make)),
            },
            open: Vec::new(),
            askers: HashMap::new(),
            settings_anew: 0,
            viewports: HashMap::new(),
            part_in_front: None,
            at_work: None,
            list_has_keys: false,
            fields: Vec::new(),
            typing: crate::finishing::Typing::default(),
            places: Vec::new(),
            tools: tools::Tools::new(),
            tabs: Tabs::default(),
            menu: Tracked::new(MenuBar::new(Vec::new())),
            menu_shown: Tracked::new(MenuBar::new(Vec::new())),
            offers: Offers::default(),
            steps: Steps::default(),
            say: String::new(),
            help: None,
            clips: Clips::new(),
        };
        window.show_workspace(workspaces, workspaces.current());
        window
    }

    /// Opens a panel, a window or a dialog. A panel that is open already closes, as its row in the menu is ticked then.
    pub fn open(&mut self, id: &'static str) {
        match list::surface(id).map(|surface| surface.kind) {
            Some(Kind::Panel) => {
                let panel = PanelId(id);
                if self.workspace.layout().opens_in_flyout(&panel) {
                    let shown = self.flyout == Some(panel);
                    self.flyout = Some(panel).filter(|_| !shown);
                    if !shown {
                        self.put_cursor(panel);
                    }
                    return;
                }
                let shown = self.shows(panel);
                let _ = Arc::make_mut(&mut self.workspace).set_visible(panel, !shown, None, false, dock::permissions);
                self.raised = Some(panel).filter(|_| !shown);
                if !shown {
                    self.put_cursor(panel);
                }
            }
            Some(kind @ (Kind::Window | Kind::Dialog | Kind::Question)) => {
                self.askers.remove(id);
                if kind == Kind::Question
                    && let Some(asker) = self.at_work.and_then(|part| self.window_of(part))
                {
                    self.askers.insert(id, asker);
                }
                // craft lets a window lie over the dialogs that opened before it, and over no later one.
                if id == SETTINGS && self.open.iter().skip_while(|open| **open != id).any(|open| self.waits_on(open)) {
                    self.settings_anew = self.settings_anew.wrapping_add(1);
                }
                self.open.retain(|open| *open != id);
                self.open.push(id);
            }
            None => log::warn!("nothing in the list has the number {id}"),
        }
    }

    /// The window, such as Kerning Groups, in which an open question hangs; `None` for the font's own.
    pub fn asker(&self, id: &str) -> Option<&'static str> {
        self.askers.get(id).copied().filter(|asker| self.open.contains(asker))
    }

    /// Whether the open `part` is a dialog that keeps clicks and keys from every other window of the app.
    fn waits_on(&self, part: &str) -> bool {
        list::surface(part).is_some_and(|surface| surface.kind == Kind::Dialog) && !self.parts.held(part).is_some_and(Held::stands_aside)
    }

    /// Whether such a dialog is open in this window.
    pub fn dialog_waits(&self) -> bool {
        self.open.iter().any(|open| self.waits_on(open))
    }

    /// Whether `part` was opened while such a dialog was open.
    pub fn over_dialog(&self, part: &str) -> bool {
        self.open.iter().any(|open| *open == part) && self.open.iter().take_while(|open| **open != part).any(|open| self.waits_on(open))
    }

    /// The window `part` is or hangs in, when that isn't the font's.
    pub fn window_of(&self, part: &'static str) -> Option<&'static str> {
        let is_window = |id: &&'static str| list::surface(id).is_some_and(|surface| surface.kind == Kind::Window);
        self.asker(part).or(Some(part)).filter(is_window)
    }

    /// Puts the cursor into Glyph Info when it is drawn next; the other panels leave the keyboard where it is.
    pub fn put_cursor(&mut self, panel: PanelId) {
        if panel == dock::GLYPH_INFO {
            self.stand.cursor_in = Some(panel.0);
        }
    }

    /// Closes the panels that stand in the window `at` of their own. `false` when there are none.
    pub fn close_pulled_out(&mut self, at: egui::ViewportId) -> bool {
        if self.viewport.is_none_or(|own| own == at) {
            return false;
        }
        let there: Vec<PanelId> = self.places.iter().filter(|(_, place)| *place == at).map(|(panel, _)| *panel).collect();
        for panel in &there {
            let _ = Arc::make_mut(&mut self.workspace).set_visible(*panel, false, None, false, dock::permissions);
        }
        !there.is_empty()
    }

    /// Whether a panel is open: in front in its place, or as the one the icon column shows.
    pub fn shows(&self, panel: PanelId) -> bool {
        let layout = self.workspace.layout();
        if layout.opens_in_flyout(&panel) { self.flyout == Some(panel) } else { layout.panel_state(&panel) == PanelState::Front }
    }

    pub fn close(&mut self, id: &str) {
        self.open.retain(|open| *open != id);
        self.askers.remove(id);
        self.part_in_front = self.part_in_front.filter(|part| *part != id);
        self.parts.forget(id);
    }
}

/// The version of a slot that runs in every pass: what the bars show has no version of its own to compare.
fn every_pass(_: &App) -> Option<u64> {
    None
}

/// Shows the window for one frame.
pub fn show(ui: &mut Ui, app: &mut App) {
    timed("menus", || menus::refresh(app));
    let font = app.window.font.is_some();
    let shown = font && !app.window.bare;
    let place = app.window.bar_place();
    let watched = app.watch().is_some();
    let (above, below) = (shown && place == BarPlace::Above, shown && place == BarPlace::Below);
    timed("the shell with all in it", || {
        AppShell::new(WindowKey::new(format!("font-{}", app.window.id)))
            .title_bar(every_pass, |ui, cx, app| timed("title", || title::show(ui, cx, app)))
            .top(Slot::new("glyphcraft.bar").size(SlotSize::OptionsBar).visible(above), every_pass, |ui, cx, app| {
                timed("control bar", || bar::show(ui, cx, app))
            })
            .bottom(Slot::new("glyphcraft.watching").size(SlotSize::Content).visible(watched), every_pass, |ui, _, app| {
                if let Some(watch) = app.watch() {
                    watch.caption(ui);
                }
            })
            .bottom(Slot::new("glyphcraft.bar.below").size(SlotSize::OptionsBar).visible(below), every_pass, |ui, cx, app| {
                timed("control bar", || bar::show(ui, cx, app))
            })
            .start(Slot::new("glyphcraft.tools").size(SlotSize::RailWidth).visible(shown), every_pass, |ui, cx, app| {
                timed("tools", || tools::show(ui, cx, app))
            })
            .body(|ui: &mut Ui, cx: &mut BodyCx<'_>, app: &mut App| {
                if app.window.font.is_some() {
                    timed("docks and page", || dock::show(ui, app))
                } else {
                    start::show(ui, app)
                }
                timed("windows and dialogs", || {
                    surfaces::show(ui, cx, app);
                    asking::show(ui, app);
                    asking::show_notice(ui, app);
                    saving::show(ui, app);
                    closing::show(ui, app);
                    services::show(ui, app);
                    workspaces::show(ui, app);
                });
                glyphcraft_kit::controls::free_keys(ui);
            })
            .show(ui, app);
    });
}
