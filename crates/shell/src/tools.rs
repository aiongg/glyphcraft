//! The tools at the left: eleven buttons in one column, from the list. A letter key chooses a tool while no field has the
//! keyboard and no text is typed.

use craft::ui::buttons::ActiveLook;
use craft::ui::contract::{BodyCx, Gap, ShowContainer as _, Tracked};
use craft::ui::layout_components::Stack;
use craft::ui::primitives::IconSpec;
use craft::ui::rails::{LastUsed, RailTool, ToolRail, ToolSlot, ToolTips};
use craft::ui::runtime::commands::{CommandRef, CommandScope, CommandState, CommandStates};
use egui::{Event, ImeEvent, Key, Modifiers, Ui};
use glyphcraft_kit::{icons, list, ours, t};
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
    chooser: Chooser,
}

/// The key that chose the Text tool, until it comes up. The system says what a press types beside the press itself, and says it
/// again while the key is held: none of that is meant for the page.
#[derive(Default)]
struct Chooser {
    key: Option<Key>,
    /// The last key pressed was this one: the text that comes now is its text.
    last: bool,
}

impl Chooser {
    /// The press `events[at]` of `key` chose the tool. What was typed before it was meant for another tool.
    fn chose(&mut self, key: Key, at: usize, events: &mut Vec<Event>) {
        let mut later = events.split_off(at.saturating_add(1).min(events.len()));
        events.retain(|event| !types(event));
        *self = Chooser { key: Some(key), last: true };
        self.take_out(&mut later);
        events.append(&mut later);
    }

    /// Takes out of `events` what this key types.
    fn take_out(&mut self, events: &mut Vec<Event>) {
        if self.key.is_none() {
            return;
        }
        events.retain(|event| {
            match event {
                Event::Key { key, pressed: true, repeat, .. } => {
                    self.last = Some(*key) == self.key;
                    // Pressed again: now it is a letter.
                    if self.last && !repeat {
                        self.key = None;
                    }
                }
                Event::Key { key, pressed: false, .. } if Some(*key) == self.key => self.key = None,
                Event::WindowFocused(false) => self.key = None,
                _ => {}
            }
            !(self.key.is_some() && self.last && types(event))
        });
    }
}

fn types(event: &Event) -> bool {
    matches!(event, Event::Text(_) | Event::Ime(ImeEvent::Commit(_)))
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
        Tools { slots: Tracked::new(slots), last_used: Tracked::new(LastUsed::default()), listed, chooser: Chooser::default() }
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
    let tips = Keys(&tools.listed);
    let rail = ToolRail::new(t("Tools"), &tools.slots, &now, &tools.last_used).active_look(ActiveLook::Solid).tips(&tips);
    let out = rail.show_rail(ui, |_, _| {});
    if let Some(last_used) = out.last_used {
        app.window.tools.last_used = Tracked::new(last_used);
    }
    if let Some(tool) = out.select.and_then(|at| Tool::ALL.get(at)) {
        choose(app, *tool);
    }
    keys(ui, app);
}

/// The hints of the tools that have a key: the name, then the key.
struct Keys<'a>(&'a [ListedTool]);

impl Keys<'_> {
    fn said(&self, at: usize) -> Option<String> {
        let tool = *Tool::ALL.get(at)?;
        let key = self.0.iter().find(|listed| listed.tool == tool)?.key?;
        Some(format!("{}  {}", ours(format!("{tool:?}")), glyphcraft_kit::menu::key_here(key)))
    }
}

impl ToolTips<usize> for Keys<'_> {
    fn has(&self, tool: &usize) -> bool {
        self.said(*tool).is_some()
    }

    fn show(&self, tool: &usize, ui: &mut Ui) {
        if let Some(said) = self.said(*tool) {
            ui.label(said);
        }
    }
}

/// Whether a tool has something to do: none in the Glyphs view, no drawing tool in a tab without a letter.
fn works(app: &App, tool: Tool) -> bool {
    let tab = app.desk_now().and_then(|desk| desk.front(app.window.stand.front));
    tab.is_some_and(|tab| !tool.draws() || tab.open_letter().is_some())
}

pub fn command(tool: Tool) -> CommandRef {
    CommandRef::new(format!("tool.{}", format!("{tool:?}").to_lowercase()))
}

/// Changes the tool. From the Text tool the letter at the cursor opens; to it the cursor stands behind the open letter.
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
    if !glyphcraft_kit::controls::fresh(ui) {
        return;
    }
    ui.input_mut(|input| app.window.tools.chooser.take_out(&mut input.events));
    if app.window.stand.front == Front::Glyphs || app.window.stand.tool == Tool::Text || ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let now = app.window.stand.tool;
    let mut chosen = None;
    ui.input(|input| {
        for (at, event) in input.events.iter().enumerate() {
            let Event::Key { key, pressed: true, repeat: false, modifiers, .. } = event else { continue };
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
            let tool = all.iter().find(|tool| **tool != now).or_else(|| all.first()).copied().filter(|tool| works(app, *tool));
            chosen = tool.map(|tool| (tool, *key, at)).or(chosen);
            // The keys after it are letters, also in the same frame.
            if tool == Some(Tool::Text) {
                break;
            }
        }
    });
    if let Some((tool, key, at)) = chosen {
        if tool == Tool::Text {
            ui.input_mut(|input| app.window.tools.chooser.chose(key, at, &mut input.events));
        }
        choose(app, tool);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, repeat: bool) -> [Event; 2] {
        let text = Event::Text(key.name().to_lowercase());
        [Event::Key { key, physical_key: None, pressed: true, repeat, modifiers: Modifiers::NONE }, text]
    }

    fn typed(events: &[Event]) -> String {
        events.iter().filter_map(|event| if let Event::Text(text) = event { Some(text.as_str()) } else { None }).collect()
    }

    /// The key that chooses the Text tool types nothing, however long it is held; the letters after it stay.
    #[test]
    fn the_key_of_the_text_tool_types_nothing() {
        let up = Event::Key { key: Key::T, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
        let mut chooser = Chooser::default();
        let mut first = [press(Key::V, false), press(Key::T, false), press(Key::H, false)].concat();
        chooser.chose(Key::T, 2, &mut first);
        assert_eq!(typed(&first), "h");
        let mut held = [press(Key::T, true), press(Key::T, true)].concat();
        chooser.take_out(&mut held);
        assert_eq!(typed(&held), "");
        let mut after = vec![up];
        after.extend([press(Key::T, false), press(Key::T, true)].concat());
        chooser.take_out(&mut after);
        assert_eq!(typed(&after), "tt");
    }
}
