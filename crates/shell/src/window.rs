//! What one window remembers, and its frame from top to bottom.

use std::collections::HashMap;

use craft::behavior::dock::{Action, PanelState, Workspace};
use craft::menu::MenuBar;
use craft::ui::contract::{BodyCx, Tracked};
use craft::ui::runtime::env::WindowKey;
use craft::ui::shell::{AppShell, Slot, SlotSize};
use egui::Ui;
use glyphcraft_state::{Stand, Tool};
use glyphcraft_kit::list::{self, Kind};
use glyphcraft_kit::{Cx, Part, Registry};

use crate::app::App;
use crate::dock::{self, PanelId};
use crate::tabs::Tabs;
use crate::{bar, menus, rows, surfaces, title, tools};

/// The state of one window of a font.
pub struct Window {
    pub stand: Stand,
    /// Where the panels stand.
    pub workspace: Workspace<PanelId>,
    /// The name of the workspace, and those a person made.
    pub workspace_name: String,
    pub own_workspaces: Vec<(String, Workspace<PanelId>)>,
    /// All panels are hidden (Hide Panels).
    pub bare: bool,
    pub parts: Parts,
    /// The windows and dialogs that are open, the last one opened at the end.
    pub open: Vec<&'static str>,
    pub tools: tools::Tools,
    pub tabs: Tabs,
    pub menu: Tracked<MenuBar>,
    /// What the foot of the window says.
    pub say: String,
}

/// The parts a window shows, each made when it is first shown.
pub struct Parts {
    made: HashMap<&'static str, Box<dyn Part>>,
    pub canvas: Option<Box<dyn Part>>,
    pub glyphs: Option<Box<dyn Part>>,
}

impl Parts {
    /// Shows a part of the list: the one the app registered, else its headings and rows.
    pub fn show(&mut self, ui: &mut Ui, id: &'static str, registry: &Registry, cx: &Cx<'_>) {
        match self.of(id, registry) {
            Some(part) => part.show(ui, cx),
            None => surfaces::skeleton(ui, id),
        }
    }

    pub fn of(&mut self, id: &'static str, registry: &Registry) -> Option<&mut Box<dyn Part>> {
        if !self.made.contains_key(id) {
            let def = registry.parts.iter().find(|def| def.id == id)?;
            self.made.insert(id, (def.make)());
        }
        self.made.get_mut(id)
    }

    pub fn letter_bar(&mut self, registry: &Registry) -> Option<&mut Box<dyn Part>> {
        let make = registry.letter_bar?;
        Some(self.made.entry("letter").or_insert_with(make))
    }

    pub fn bar(&mut self, registry: &Registry, cx: &Cx<'_>) -> Option<&mut Box<dyn Part>> {
        let def = registry.bars.iter().find(|def| (def.applies)(cx))?;
        Some(self.made.entry(def.id).or_insert_with(def.make))
    }

    /// Forgets what a window or dialog had in it: it opens new the next time.
    pub fn forget(&mut self, id: &str) {
        self.made.remove(id);
    }
}

impl Window {
    pub fn new(registry: &Registry) -> Window {
        let mut stand = Stand::default();
        stand.on.extend(registry.on_at_start.iter().copied());
        Window {
            stand,
            workspace: dock::essentials(),
            workspace_name: dock::ESSENTIALS.to_owned(),
            own_workspaces: Vec::new(),
            bare: false,
            parts: Parts { made: HashMap::new(), canvas: registry.canvas.map(|make| make()), glyphs: registry.glyphs.map(|make| make()) },
            open: Vec::new(),
            tools: tools::Tools::new(),
            tabs: Tabs::default(),
            menu: Tracked::new(MenuBar::new(Vec::new())),
            say: String::new(),
        }
    }

    /// Opens a panel, a window or a dialog. A panel that is open already closes, as its row in the menu is ticked then.
    pub fn open(&mut self, id: &'static str) {
        match list::surface(id).map(|surface| surface.kind) {
            Some(Kind::Panel) => {
                let panel = PanelId(id);
                let shown = matches!(self.workspace.layout().panel_state(&panel), PanelState::Active | PanelState::Collapsed);
                let _ = self.workspace.set_visible(panel, !shown, None, false, dock::permissions);
                if !shown {
                    let _ = self.workspace.apply(Action::activate(panel), false, dock::permissions);
                }
            }
            Some(Kind::Window | Kind::Dialog) => {
                self.open.retain(|open| *open != id);
                self.open.push(id);
            }
            None => log::warn!("nothing in the list has the number {id}"),
        }
    }

    pub fn close(&mut self, id: &str) {
        self.open.retain(|open| *open != id);
        self.parts.forget(id);
    }

    pub fn choose_tool(&mut self, tool: Tool) {
        self.stand.tool = tool;
    }
}

/// The version of a slot that runs in every pass: what the bars show has no version of its own to compare.
fn every_pass(_: &App) -> Option<u64> {
    None
}

/// Shows the window for one frame.
pub fn show(ui: &mut Ui, app: &mut App) {
    menus::refresh(app);
    let shown = !app.window.bare;
    let below = app.window.stand.on.contains(rows::BAR_BELOW);
    AppShell::new(WindowKey::main())
        .title_bar(every_pass, title::show)
        .top(Slot::new("glyphcraft.font").visible(title::has_row()), every_pass, title::show_row)
        .top(Slot::new("glyphcraft.bar").visible(shown && !below), every_pass, bar::show)
        .bottom(Slot::new("glyphcraft.bar.below").visible(shown && below), every_pass, bar::show)
        .start(Slot::new("glyphcraft.tools").size(SlotSize::RailWidth).visible(shown), every_pass, tools::show)
        .body(|ui: &mut Ui, cx: &mut BodyCx<'_>, app: &mut App| {
            dock::show(ui, app);
            surfaces::show(ui, cx, app);
        })
        .show(ui, app);
}
