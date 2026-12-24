//! Typed text and numbers: craft's text field, laid into the place it is given.

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::focus::{self, FocusRequest};
use craft::ui::runtime::keys;
use craft::ui::runtime::windows::WindowHost;
use craft::ui::text::TextField;
use craft_ext::ui::text::ClickCaret;
use egui::{Context, Event, Id, Key, Rect, Response, Ui, vec2};

use super::part;
use crate::places::tokens::size;

/// Most characters a field of the window takes.
const LIMIT: usize = 4_000;

/// What typing in a field gave.
#[derive(Debug, Default)]
pub struct Typed {
    /// The text when it was committed: Enter, Tab or leaving the field, and only when it differs.
    pub entered: Option<String>,
    /// It has the keyboard, whether or not the window is in front.
    pub has_focus: bool,
    /// Tab (`true`) or Shift+Tab (`false`) ended the typing in this pass, whether or not the text differs.
    pub left_by_tab: Option<bool>,
    /// Up or Down moved the number of a [`typed_number`]. The new one is in [`Typed::entered`] and the field keeps the
    /// keyboard: what closes after Enter stays open.
    pub stepped: bool,
}

/// Whether the field that gave `response` has the keyboard.
fn holds(ui: &Ui, response: &Response) -> bool {
    response.has_focus() || focus::has(ui.ctx(), response.id)
}

/// Where the pass is kept in which a key ended the typing in a field.
fn ended() -> Id {
    Id::unique("places.field.ended")
}

/// `typed`, noted when a key that ends the typing was pressed in its field.
fn noted(ui: &Ui, ends: bool, typed: Typed) -> Typed {
    if ends && typed.has_focus {
        let pass = ui.ctx().cumulative_pass_nr();
        ui.ctx().data_mut(|d| d.insert_temp(ended(), pass));
    }
    typed
}

/// Whether typing ended in this pass by Enter in a field of one line, or by Escape in an empty search field. The field
/// keeps the keyboard by itself; the window gives it back to the paper.
pub fn typing_ended(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(ended())) == Some(pass)
}

/// Where the pass is kept in which a menu left the keyboard on the button it hangs from.
fn left_by_menu() -> Id {
    Id::unique("places.menu.left")
}

/// What was picked in a menu that a button opens. After a pick with the pointer the window gives the keyboard to the
/// paper, so that the arrows and the keys of the tools go on there; one who goes by keys stays at the button.
pub fn picked<T>(picked: Option<T>, ui: &Ui) -> Option<T> {
    if picked.is_some() && ui.input(|i| i.pointer.any_released()) {
        let pass = ui.ctx().cumulative_pass_nr();
        ui.ctx().data_mut(|d| d.insert_temp(left_by_menu(), pass));
    }
    picked
}

/// Whether [`picked`] had something from the pointer in this pass.
pub fn menu_left(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(left_by_menu())) == Some(pass)
}

/// The room of a field in `rect`: never lower than the field, which is as high as a control in every size of the interface.
fn room(rect: Rect) -> Rect {
    Rect::from_center_size(rect.center(), vec2(rect.width(), rect.height().max(size::control())))
}

/// A field in `rect` that shows `text` and gives what was typed once it is entered. Escape puts the text back. `take`
/// asks the keyboard into it: pass it until [`Typed::has_focus`] says it is there.
pub fn typed(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &str, placeholder: &str, take: bool) -> Typed {
    show(ui, rect, id, (name, text, placeholder), take, None).0
}

/// How far Up and Down move the number in a field: plain, with Shift, with Cmd.
const STEPS: [f64; 3] = [1.0, 10.0, 100.0];
/// The largest number they reach.
const FAR: f64 = 1e9;

/// What is known of a [`typed_number`] while it has the keyboard.
#[derive(Clone)]
struct Open {
    /// What is typed and not entered yet.
    draft: Option<String>,
    pass: u64,
}

/// [`typed`] for a number: Up and Down move it by 1, with Shift by 10 and with Cmd by 100, and enter it at once
/// ([`Typed::stepped`]). What follows the number, a percent or degree sign, stays. In a field that holds something else,
/// such as a letter to follow, they do nothing.
pub fn typed_number(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &str, placeholder: &str, take: bool) -> Typed {
    let key = id.with("places.field.number");
    let pass = ui.ctx().cumulative_pass_nr();
    let open = ui.data(|d| d.get_temp::<Open>(key)).filter(|open| pass.saturating_sub(open.pass) <= 1);
    let draft = open.as_ref().and_then(|open| open.draft.clone());
    let now = draft.as_deref().unwrap_or(text);
    let by = if open.is_some() && moved(now, 0.0).is_some() { take_steps(ui) } else { 0.0 };
    let next = if by == 0.0 { None } else { moved(now, by) };
    // The new number takes the place of what is typed. A field in which nothing was typed shows it once it is `text`.
    let over = next.clone().filter(|_| draft.is_some());
    let (mut typed, proposed) = show(ui, rect, id, (name, text, placeholder), take, Some(over.as_deref()));
    let draft = if typed.has_focus && !proposed.ended { proposed.text.or(over).or(draft) } else { None };
    ui.data_mut(|d| {
        if typed.has_focus {
            d.insert_temp(key, Open { draft, pass });
        } else {
            d.remove::<Open>(key);
        }
    });
    if let Some(next) = next {
        (typed.entered, typed.stepped) = (Some(next.trim_start_matches('+').to_string()), true);
    }
    // Every place reads a plain minus.
    typed.entered = typed.entered.map(|text| text.replace('\u{2212}', "-"));
    typed
}

/// Takes the presses of Up and Down out of this pass. Returns how far they move a number. With Alt they are not the field's.
fn take_steps(ui: &Ui) -> f64 {
    let [plain, shift, command] = STEPS;
    ui.input_mut(|i| {
        let mut by = 0.0;
        i.events.retain(|event| {
            let Event::Key { key: key @ (Key::ArrowUp | Key::ArrowDown), pressed: true, modifiers, .. } = event else { return true };
            if modifiers.alt {
                return true;
            }
            let far = if modifiers.command {
                command
            } else if modifiers.shift {
                shift
            } else {
                plain
            };
            by += if *key == Key::ArrowUp { far } else { -far };
            false
        });
        by
    })
}

/// `text` with its number moved by `by`, written as the number was: with its sign and what follows it. `None` when it is
/// not one number.
fn moved(text: &str, by: f64) -> Option<String> {
    let text = text.trim().replace(['\u{2212}', '–'], "-");
    let end = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | ','))).unwrap_or(text.len());
    let (number, rest) = text.split_at_checked(end)?;
    if !rest.chars().all(|c| c.is_whitespace() || matches!(c, '%' | '°')) {
        return None;
    }
    let value = number.replace(',', ".").parse::<f64>().ok()?;
    let to = ((value + by) * 1000.0).round() / 1000.0;
    if !to.is_finite() || to.abs() > FAR {
        return None;
    }
    let sign = if number.starts_with('+') && to > 0.0 { "+" } else { "" };
    // Adding 0 makes a plain zero of a negative one.
    Some(format!("{sign}{}{rest}", to + 0.0).replace('-', "\u{2212}"))
}

/// What is typed in a field and not entered.
struct Proposed {
    /// It changed to this in the pass.
    text: Option<String>,
    /// It was entered or given up in the pass.
    ended: bool,
}

/// The field of [`typed`]. With `steps` Up and Down are not its own; a text in it takes the place of what is typed.
fn show(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    (name, text, placeholder): (&str, &str, &str),
    take: bool,
    steps: Option<Option<&str>>,
) -> (Typed, Proposed) {
    part(ui, room(rect), id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let mut field = TextField::new(name.to_string(), Bind::given(text.to_string()))
            .placeholder(placeholder.to_string())
            .select_on_focus()
            .limit(LIMIT)
            .id_salt(id)
            .sizing(Sizing::FillWidth);
        if take {
            field = field.request_focus(FocusRequest::Take);
            ui.ctx().request_repaint();
        }
        if steps.is_some() {
            field = field.up_down_reports();
        }
        if let Some(over) = steps.flatten() {
            field = field.select_all(true).replace_selection(over);
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let out = field.show(ui);
        let committed = out.events.committed();
        let proposed = Proposed { text: out.events.value().cloned(), ended: committed.is_some() || out.escaped };
        let entered = committed.filter(|t| *t != text).cloned();
        let typed = Typed { entered, has_focus: holds(ui, &out.response), left_by_tab: out.left_by_tab, stepped: false };
        (noted(ui, enter, typed), proposed)
    })
}

/// Passes a search field that was asked for has until it holds the keyboard.
const COMES: u64 = 3;

/// What was typed for a search field before it had the keyboard. A press gives it the keyboard at the end of its pass,
/// so what a quick hand types in the same pass is kept here and put in once the field holds it.
#[derive(Clone, Default)]
struct Early {
    /// The pass the field was shown in last.
    pass: u64,
    /// It had the keyboard then.
    held: bool,
    /// The pass in which it was asked for, while the keyboard is on its way to it.
    asked: Option<u64>,
    /// Cmd+A was pressed.
    all: bool,
    /// What takes the place of the selection.
    text: Option<String>,
}

impl Early {
    /// Takes the typing out of `events`, from the place `from` on. Other plain keys go too: they were not meant for the
    /// letters under the field.
    fn gather(&mut self, events: &mut Vec<Event>, from: usize) {
        let mut at = 0;
        events.retain(|event| {
            at += 1;
            if at <= from {
                return true;
            }
            match event {
                Event::Text(text) => self.text.get_or_insert_default().push_str(text),
                Event::Key { key: Key::A, pressed: true, modifiers, .. } if modifiers.command => (self.all, self.text) = (true, None),
                Event::Key { pressed: true, modifiers, .. } if modifiers.command || modifiers.ctrl || modifiers.alt => return true,
                Event::Key { key: Key::Backspace, pressed: true, .. } => match &mut self.text {
                    Some(text) => {
                        text.pop();
                    }
                    None if self.all => self.text = Some(String::new()),
                    None => {}
                },
                Event::Key { pressed: true, .. } => {}
                _ => return true,
            }
            false
        });
    }
}

/// Where the events are kept that came after a key that asks for a search field.
fn after() -> Id {
    Id::unique("places.field.after")
}

/// Keeps `events`, which came in one pass after a key that asks for a search field, for that field.
pub fn typed_after(ctx: &Context, events: Vec<Event>) {
    if !events.is_empty() {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(after(), (pass, events)));
    }
}

/// What was typed for the field `id` in `rect` before it had the keyboard, once it has it.
fn early(ui: &Ui, rect: Rect, id: Id, take: bool) -> Option<Early> {
    let (key, pass) = (id.with("places.field.early"), ui.ctx().cumulative_pass_nr());
    let last = ui.data(|d| d.get_temp::<Early>(key)).filter(|last| pass.saturating_sub(last.pass) <= COMES).unwrap_or_default();
    let mut now = Early { pass, held: false, ..last.clone() };
    let mut ready = None;
    if last.held {
        now = Early { pass, ..Early::default() };
    } else if last.asked.is_some() && WindowHost::of(ui.ctx()).typing() {
        now = Early { pass, ..Early::default() };
        ready = Some(last);
    } else {
        let layer = ui.layer_id();
        let on_top = |at| ui.ctx().layer_id_at(at).is_none_or(|top| top == layer);
        let pressed = ui.input(|i| {
            i.events.iter().position(
                |event| matches!(event, Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } if rect.contains(*pos)),
            )
        });
        let pressed = pressed.filter(|_| ui.input(|i| i.pointer.interact_pos()).is_none_or(on_top));
        if now.asked.is_some_and(|then| pass.saturating_sub(then) > COMES) {
            now = Early { pass, ..Early::default() };
        }
        if take
            && let Some((then, mut events)) = ui.data_mut(|d| d.remove_temp::<(u64, Vec<Event>)>(after()))
            && pass.saturating_sub(then) <= COMES
        {
            now.gather(&mut events, 0);
        }
        // Everything typed is the field's while the keyboard is on its way, and what follows the press before that.
        let from = if take || now.asked.is_some() { Some(0) } else { pressed.map(|at| at + 1) };
        if let Some(from) = from {
            now.asked = now.asked.filter(|_| !take).or(Some(pass));
            ui.input_mut(|i| now.gather(&mut i.events, from));
            ui.ctx().request_repaint();
        }
    }
    ui.data_mut(|d| d.insert_temp(key, now));
    ready
}

/// Notes whether the field `id` had the keyboard when its pass was over.
fn note_held(ui: &Ui, id: Id, held: bool) {
    ui.data_mut(|d| d.get_temp_mut_or_default::<Early>(id.with("places.field.early")).held = held);
}

/// A field in `rect` that changes `text` as one types; `take` as in [`typed`]. Escape empties it, and leaves it when it
/// is empty. What is typed in the pass of the press on it, or of the key that asks for it, is not lost.
pub fn find(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &mut String, take: bool) -> Typed {
    let early = early(ui, room(rect), id, take);
    part(ui, room(rect), id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let before = text.clone();
        let mut click = ClickCaret::begin(ui.ctx(), id, &before);
        let mut field = TextField::search(name.to_string(), Bind::bound(&mut *text))
            .placeholder(name.to_string())
            .limit(LIMIT)
            .id_salt(id)
            .sizing(Sizing::FillWidth);
        if let Some(at) = click.caret() {
            field = field.caret(Bind::bound(at));
        }
        if take {
            field = field.request_focus(FocusRequest::Take);
            ui.ctx().request_repaint();
        }
        if let Some(early) = early {
            field = field.select_all(early.all);
            if let Some(over) = &early.text {
                field = field.replace_selection(over.as_str());
            }
        }
        let leaves = before.is_empty() && !keys::escape_places(ui.ctx()).is_empty();
        let ends = leaves || ui.input(|i| i.key_pressed(Key::Enter));
        let out = field.show(ui);
        click.end(ui.ctx(), &out.response);
        let entered = (before != *text).then(|| text.clone());
        let has_focus = holds(ui, &out.response);
        note_held(ui, id, has_focus && WindowHost::of(ui.ctx()).typing());
        noted(ui, ends, Typed { entered, has_focus, left_by_tab: out.left_by_tab, stepped: false })
    })
}

#[cfg(test)]
mod tests {
    use super::moved;

    #[test]
    fn a_step_keeps_the_sign_and_what_follows_the_number() {
        for (text, by, to) in [
            ("12", 1.0, "13"),
            ("\u{2212}5", 10.0, "5"),
            ("0", -1.0, "\u{2212}1"),
            ("\u{2212}1", 1.0, "0"),
            ("+15", 1.0, "+16"),
            ("+1", -1.0, "0"),
            ("12.5", 1.0, "13.5"),
            ("0,1", 1.0, "1.1"),
            ("120%", -10.0, "110%"),
            (" 45 ° ", 1.0, "46 °"),
        ] {
            assert_eq!(moved(text, by).as_deref(), Some(to), "{text} by {by}");
        }
        for none in ["", "–", "= n", "n", "12+3", "12 n", "1.2.3", "999999999999", "e5"] {
            assert_eq!(moved(none, 1.0), None, "{none}");
        }
    }
}
