//! The tools at the left: eleven buttons in one column, from the list. A letter key chooses a tool while no field has the
//! keyboard and no text is typed.

use craft::ui::contract::{BodyCx, Gap, ShowContainer as _, Tracked};
use craft::ui::layout_components::Stack;
use craft::ui::primitives::IconSpec;
use craft::ui::rails::{LastUsed, RailTool, ToolRail, ToolSlot};
use craft::ui::runtime::commands::{CommandRef, CommandScope, CommandState, CommandStates};
use egui::{Key, Modifiers, Ui};
use glyphcraft_kit::{icons, list};
use glyphcraft_state::{Front, Tool};

use crate::app::App;

/// The scope of the tools' commands: each window says for itself which of them have something to do.
pub const SCOPE: CommandScope = CommandScope::new("Tools");
/// The number of the row of tools in the list.
const ENTRY: &str = "19.1.4";

/// A tool as the list names it.
pub struct ListedTool {
    pub tool: Tool,
    pub key: Option<&'static str>,
}

pub struct Tools {
    /// The buttons, each with its variants. craft keeps a tool as its place in [`Tool::ALL`].
    slots: Tracked<Vec<ToolSlot<usize>>>,
    last_used: Tracked<LastUsed<usize>>,
    listed: Vec<ListedTool>,
}

impl Tools {
    pub fn new() -> Tools {
        let rows = list::entry(ENTRY).map(|entry| entry.rows.as_slice()).unwrap_or_default();
        let mut slots: Vec<ToolSlot<usize>> = Vec::new();
        let mut listed = Vec::new();
        // What stands under a heading comes later and has no button.
        for row in rows.iter().take_while(|row| row.heading.is_none()) {
            let Some(label) = row.label.as_deref() else { continue };
            let Some((at, tool)) = Tool::ALL.into_iter().enumerate().find(|(_, tool)| format!("{tool:?}") == label) else { continue };
            listed.push(ListedTool { tool, key: row.key.as_deref() });
            let mut button = RailTool::new(at, command(tool));
            button.icon = Some(IconSpec::svg(icons::of_tool(tool)));
            match slots.last_mut().filter(|_| row.level > 0) {
                Some(slot) => slot.tools.push(button),
                None => slots.push(ToolSlot::new(u32::try_from(slots.len()).unwrap_or(u32::MAX), vec![button])),
            }
        }
        Tools { slots: Tracked::new(slots), last_used: Tracked::new(LastUsed::default()), listed }
    }

    pub fn listed(&self) -> &[ListedTool] {
        &self.listed
    }
}

pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    let _ = Stack::new().gap(Gap::None).command_scope(SCOPE).show(ui, |ui, _| rail(ui, app));
}

impl App {
    /// Which tools have something to do in the window in front, for craft: it takes the states of an app's own commands
    /// from the app and not from the part that shows them. The tools of a window beside it are as those of the one in front.
    pub(crate) fn take_tools(&mut self) {
        let now = Tool::ALL.map(|tool| works(self, tool));
        if self.tools_work.as_ref() == Some(&now) {
            return;
        }
        let mut states = CommandStates::new();
        for (tool, works) in Tool::ALL.into_iter().zip(now) {
            states.set(command(tool), CommandState::new().enabled(works));
        }
        self.input = self.input.clone().states(&Tracked::new(states));
        self.tools_work = Some(now);
    }
}

fn rail(ui: &mut Ui, app: &mut App) {
    let now = Tool::ALL.iter().position(|tool| *tool == app.window.stand.tool).unwrap_or(0);
    let tools = &app.window.tools;
    let out = ToolRail::new("Tools", &tools.slots, &now, &tools.last_used).show_rail(ui, |_, _| {});
    if let Some(last_used) = out.last_used {
        app.window.tools.last_used = Tracked::new(last_used);
    }
    if let Some(tool) = out.select.and_then(|at| Tool::ALL.get(at)) {
        choose(app, *tool);
    }
    keys(ui, app);
}

/// Whether a tool has something to do: none in the Glyphs view, no drawing tool in a tab without a letter.
fn works(app: &App, tool: Tool) -> bool {
    let tab = app.desk_now().and_then(|desk| desk.front(app.window.stand.front));
    tab.is_some_and(|tab| !tool.draws() || tab.open_letter().is_some())
}

pub fn command(tool: Tool) -> CommandRef {
    CommandRef::new(format!("tool.{}", format!("{tool:?}").to_lowercase()))
}

/// Changes the tool. From the Text tool the letter at the cursor opens; to it the cursor stands before the open letter.
pub fn choose(app: &mut App, tool: Tool) {
    let before = std::mem::replace(&mut app.window.stand.tool, tool);
    let Front::Tab(id) = app.window.stand.front else { return };
    let Some(tab) = app.desk().tab_mut(id) else { return };
    match (before == Tool::Text, tool == Tool::Text) {
        (true, false) => tab.leave_text(),
        (false, true) => tab.enter_text(),
        _ => {}
    }
}

/// The letter keys of the tools: a second press goes to the variant behind the button.
fn keys(ui: &Ui, app: &mut App) {
    if !glyphcraft_kit::controls::fresh(ui)
        || app.window.stand.front == Front::Glyphs
        || app.window.stand.tool == Tool::Text
        || ui.ctx().egui_wants_keyboard_input()
    {
        return;
    }
    let now = app.window.stand.tool;
    let mut chosen = None;
    ui.input(|input| {
        for event in &input.events {
            let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = event else { continue };
            if !(modifiers.is_none() || *modifiers == Modifiers::SHIFT) {
                continue;
            }
            let shift = modifiers.shift;
            let on_key = |tool: &&ListedTool| {
                let Some(text) = tool.key else { return false };
                let (with_shift, letter) = text.strip_prefix('⇧').map_or((false, text), |letter| (true, letter));
                with_shift == shift && Key::from_name(letter) == Some(*key)
            };
            let all: Vec<Tool> = app.window.tools.listed().iter().filter(on_key).map(|listed| listed.tool).collect();
            chosen = all.iter().find(|tool| **tool != now).or_else(|| all.first()).copied().or(chosen);
        }
    });
    if let Some(tool) = chosen.filter(|tool| works(app, *tool)) {
        choose(app, tool);
    }
}
