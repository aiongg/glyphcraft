//! The tools at the left: eleven buttons in six groups, from the list. A letter key chooses a tool while no field has the
//! keyboard and no text is typed.

use craft::ui::contract::{BodyCx, Props as _, Tracked};
use craft::ui::primitives::IconSpec;
use craft::ui::rails::{LastUsed, RailTool, ToolRail, ToolSlot};
use craft::ui::runtime::commands::{CommandRef, CommandState, CommandStates};
use egui::{Key, Modifiers, Sense, Ui, vec2};
use glyphcraft_kit::{Look, gap, icons, list};
use glyphcraft_state::{Front, Tool};

use crate::app::App;

/// The number of the row of tools in the list.
const ENTRY: &str = "19.1.4";
/// The room of the line between two groups.
const LINE: f32 = 5.0;

/// A tool as the list names it.
pub struct ListedTool {
    pub tool: Tool,
    pub key: Option<&'static str>,
}

pub struct Tools {
    /// The groups, a line between them. craft keeps a tool as its place in [`Tool::ALL`].
    groups: Vec<Tracked<Vec<ToolSlot<usize>>>>,
    last_used: Tracked<LastUsed<usize>>,
    listed: Vec<ListedTool>,
    /// Which of [`Tool::ALL`] have something to do, and the same for craft.
    working: Option<[bool; Tool::ALL.len()]>,
    states: Tracked<CommandStates>,
}

impl Tools {
    pub fn new() -> Tools {
        let rows = list::entry(ENTRY).map(|entry| entry.rows.as_slice()).unwrap_or_default();
        let mut groups: Vec<Vec<ToolSlot<usize>>> = vec![Vec::new()];
        let mut count = 0;
        let mut listed = Vec::new();
        // What stands under a heading comes later and has no button.
        for row in rows.iter().take_while(|row| row.heading.is_none()) {
            if row.line {
                groups.push(Vec::new());
            }
            let Some(slots) = groups.last_mut() else { continue };
            let Some(label) = row.label.as_deref() else { continue };
            let Some((at, tool)) = Tool::ALL.into_iter().enumerate().find(|(_, tool)| format!("{tool:?}") == label) else { continue };
            listed.push(ListedTool { tool, key: row.key.as_deref() });
            let mut button = RailTool::new(at, command(tool));
            button.icon = Some(IconSpec::svg(icons::of_tool(tool)));
            match slots.last_mut().filter(|_| row.level > 0) {
                Some(slot) => slot.tools.push(button),
                None => {
                    slots.push(ToolSlot::new(count, vec![button]));
                    count += 1;
                }
            }
        }
        Tools {
            groups: groups.into_iter().map(Tracked::new).collect(),
            last_used: Tracked::new(LastUsed::default()),
            listed,
            working: None,
            states: Tracked::new(CommandStates::new()),
        }
    }

    pub fn listed(&self) -> &[ListedTool] {
        &self.listed
    }
}

pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    let look = Look::of(ui);
    let now = Tool::ALL.iter().position(|tool| *tool == app.window.stand.tool).unwrap_or(0);
    let (mut chosen, mut last_used) = (None, None);
    ui.spacing_mut().item_spacing.y = 0.0;
    for (at, slots) in app.window.tools.groups.iter().enumerate() {
        if at > 0 {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::hover());
            ui.painter().hline(rect.shrink2(vec2(gap::S, 0.0)).x_range(), rect.center().y, look.rule());
        }
        let rail = || ToolRail::new("Tools", slots, &now, &app.window.tools.last_used).id_salt(("tools", at));
        let size = rail().measure_rail(ui, ui.available_width(), |_, _| {});
        let out = ui.allocate_ui(vec2(ui.available_width(), size.y), |ui| rail().show_rail(ui, |_, _| {})).inner;
        chosen = out.select.or(chosen);
        last_used = out.last_used.or(last_used);
    }
    if let Some(last_used) = last_used {
        app.window.tools.last_used = Tracked::new(last_used);
    }
    if let Some(tool) = chosen.and_then(|at| Tool::ALL.get(at)) {
        choose(app, *tool);
    }
    keys(ui, app);
}

/// Whether a tool has something to do: none in the Glyphs view, no drawing tool in a tab without a letter.
fn works(app: &App, tool: Tool) -> bool {
    let tab = app.desk_now().and_then(|desk| desk.front(app.window.stand.front));
    tab.is_some_and(|tab| !tool.draws() || tab.open_letter().is_some())
}

/// The states of the tools for craft, made again when what one sees changes.
pub fn states(app: &mut App) -> &Tracked<CommandStates> {
    let now = Tool::ALL.map(|tool| works(app, tool));
    let tools = &mut app.window.tools;
    if tools.working != Some(now) {
        let mut states = CommandStates::new();
        for (tool, works) in Tool::ALL.into_iter().zip(now) {
            states.set(command(tool), CommandState::new().enabled(works));
        }
        (tools.working, tools.states) = (Some(now), Tracked::new(states));
    }
    &tools.states
}

fn command(tool: Tool) -> CommandRef {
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
