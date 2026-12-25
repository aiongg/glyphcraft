//! Typed text and numbers: craft's text field, laid into the place it is given.

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::focus::{self, FocusRequest};
use craft::ui::runtime::keys;
use craft::ui::style::TypeRole;
use craft::ui::text::TextField;
use craft_ext::ui::runtime::shown::{is_recent, passes};
use craft_ext::ui::text::ClickCaret;
use egui::{Context, Event, Id, ImeEvent, Key, PointerButton, Rect, Response, Ui, vec2};

use super::part;
use crate::places::tokens::part as panel_part;

/// Most characters a field of the window takes.
const LIMIT: usize = 4_000;

/// What typing in a field gave.
#[derive(Debug, Default)]
pub struct Typed {
    /// The text when it was committed: Enter, Tab or leaving the field, in a long text also Escape, and only when it differs.
    /// Not when a request typed it and something else than the request's own input ends the typing.
    pub entered: Option<String>,
    /// It has the keyboard, whether or not the window is in front.
    pub has_focus: bool,
    /// Tab (`true`) or Shift+Tab (`false`) ended the typing in this pass, whether or not the text differs.
    pub left_by_tab: Option<bool>,
    /// Up or Down moved the number of a [`typed_number`]. The new one is in [`Typed::entered`] and the field keeps the
    /// keyboard: what closes after Enter stays open.
    pub stepped: bool,
    /// Escape was pressed in it in this pass, and has put the text back, or emptied the field of a search. A long text keeps
    /// what is typed and does not say so.
    pub escaped: bool,
    /// The element it is in the tree that assistive technology and an agent read.
    pub element: Option<Id>,
}

/// Whether the field that gave `response` has the keyboard.
fn holds(ui: &Ui, response: &Response) -> bool {
    response.has_focus() || focus::has(ui.ctx(), response.id)
}

/// Where the pass of this window is kept in which a key ended the typing in a field.
fn ended(ctx: &Context) -> Id {
    Id::unique(("places.field.ended", ctx.viewport_id()))
}

/// Whether Escape was pressed in this pass.
fn escape(ui: &Ui) -> bool {
    !keys::escape_places(ui.ctx()).is_empty()
}

/// What an Escape does that found nothing to put back or to empty: the field lets go of the keyboard at the end of the
/// pass, so that this Escape does nothing else and the next one is the window's.
fn let_go(ui: &Ui, has_focus: bool) {
    if has_focus {
        focus::release_keyboard(ui.ctx());
    }
}

/// `typed`, noted when a key that ends the typing was pressed in its field.
fn noted(ui: &Ui, ends: bool, typed: Typed) -> Typed {
    if ends && typed.has_focus {
        end_typing(ui.ctx());
    }
    typed
}

/// Notes that Enter ended the typing in this pass, for a field of craft's own that [`typed`] did not show.
pub fn end_typing(ctx: &Context) {
    let (key, pass) = (ended(ctx), passes(ctx));
    ctx.data_mut(|d| d.insert_temp(key, pass));
}

/// Whether typing ended in this pass, in the window that runs: by Enter in a field of one line, which keeps the keyboard by
/// itself, or by an Escape that had nothing to put back. The window gives the keyboard back to the paper.
pub fn typing_ended(ctx: &Context) -> bool {
    let (key, pass) = (ended(ctx), passes(ctx));
    ctx.data(|d| d.get_temp::<u64>(key)) == Some(pass)
}

/// Where the pass is kept in which a menu left the keyboard on the button it hangs from.
fn left_by_menu(ctx: &Context) -> Id {
    Id::unique(("places.menu.left", ctx.viewport_id()))
}

/// What was picked in a menu that a button opens. After a pick with the pointer the window gives the keyboard to the
/// paper, so that the arrows and the keys of the tools go on there; one who goes by keys stays at the button.
pub fn picked<T>(picked: Option<T>, ui: &Ui) -> Option<T> {
    if picked.is_some() && ui.input(|i| i.pointer.any_released()) {
        let (key, pass) = (left_by_menu(ui.ctx()), passes(ui.ctx()));
        ui.ctx().data_mut(|d| d.insert_temp(key, pass));
    }
    picked
}

/// Whether [`picked`] had something from the pointer in this pass.
pub fn menu_left(ctx: &Context) -> bool {
    let (key, pass) = (left_by_menu(ctx), passes(ctx));
    ctx.data(|d| d.get_temp::<u64>(key)) == Some(pass)
}

/// How many passes after a pick with the pointer the keyboard still moves: the menu gives it back to its button, and the
/// window gives it to the paper.
const MENU_LEAVES: u64 = 3;

/// Whether a field that has the keyboard keeps it. One that asks for it (`take`) as a menu closes has it for a pass and loses
/// it again: until the menu is gone it goes on asking, as if it did not have it.
fn keeps(ctx: &Context, has_focus: bool, take: bool) -> bool {
    let (key, pass) = (left_by_menu(ctx), passes(ctx));
    let leaves = || ctx.data(|d| d.get_temp::<u64>(key)).is_some_and(|left| pass.saturating_sub(left) < MENU_LEAVES);
    has_focus && !(take && leaves())
}

/// A field that had the keyboard in its last pass.
#[derive(Clone, Copy)]
struct Held {
    pass: u64,
    /// The system gave the keyboard to its window at some time since the field has it: it may have been in another app since.
    front: bool,
}

/// Whether the system says that the window of `ui` has the keyboard, and whether it says so of another window of the app.
fn fronts(ui: &Ui) -> (bool, bool) {
    let own = ui.ctx().viewport_id();
    ui.input(|i| {
        let mut fronts = (false, false);
        for (window, info) in &i.raw.viewports {
            if info.focused == Some(true) {
                if *window == own { fronts.0 = true } else { fronts.1 = true }
            }
        }
        fronts
    })
}

/// Where the pass is kept in which [`enter_typed`] was called.
fn asked() -> Id {
    Id::unique("places.field.asked")
}

/// Has the field that has the keyboard, in whatever window, enter what is typed in its next pass and let go of the keyboard. For
/// a command of the person's that comes past the window, from the menu bar of the Mac: the framework does it for a shortcut. A
/// command fired beside this call reaches the app at the end of that pass, after what was typed.
pub fn enter_typed(ctx: &Context) {
    let pass = passes(ctx);
    ctx.data_mut(|d| d.insert_temp(asked(), pass));
    ctx.request_repaint();
}

/// What the requests of the control channel do in a pass, while automation roots confine them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Requests {
    /// Input of theirs is on its way: what changes in a field is their text.
    pub typing: bool,
    /// What this pass begins still runs as theirs, also when the person acts right after it.
    pub acting: bool,
}

fn requests_id() -> Id {
    Id::unique("places.field.requests")
}

/// Says what the requests do in the pass that comes, in every window.
pub fn requests(ctx: &Context, requests: Requests) {
    ctx.data_mut(|d| d.insert_temp(requests_id(), requests));
}

/// A text in a field that a request typed and nobody entered.
#[derive(Clone)]
struct Foreign {
    text: String,
    /// The pass in which the field was first seen without the keyboard.
    left: Option<u64>,
}

/// Most passes from the one in which a field lost the keyboard to the one in which it enters its text.
const ENTERS: u64 = 2;

/// Whose the text in a field is that is not entered yet. A request's text is entered as the request's or not at all: the
/// person's click may end the typing, and in another window than the field's.
struct Author {
    key: Id,
    requests: Requests,
    foreign: Option<Foreign>,
    /// What the person typed or pasted in this pass, looked at only over a request's text.
    typed: String,
}

impl Author {
    /// Before the field `own` shows.
    fn of(ui: &Ui, own: Id) -> Author {
        let key = own.with("places.field.author");
        let (requests, foreign) = ui.data(|d| (d.get_temp::<Requests>(requests_id()).unwrap_or_default(), d.get_temp::<Foreign>(key)));
        let mut typed = String::new();
        if foreign.is_some() && !requests.typing {
            ui.input(|i| {
                for event in &i.events {
                    if let Event::Text(text) | Event::Paste(text) | Event::Ime(ImeEvent::Commit(text)) = event {
                        typed.push_str(text);
                    }
                }
            });
        }
        Author { key, requests, foreign, typed }
    }

    /// After it showed. `given` is the text it gave in this pass, `ended` that this was entered or given up. Answers whether what
    /// was entered counts.
    fn counts(self, ui: &Ui, given: Option<&str>, ended: bool, has_focus: bool, guarded: bool) -> bool {
        let Author { key, requests, foreign, typed } = self;
        let marked = foreign.is_some();
        let foreign = match (given, foreign) {
            (Some(text), _) if requests.typing => Some(Foreign { text: text.to_string(), left: None }),
            // The text is given once more as it is entered.
            (Some(text), Some(old)) if text != old.text => (guarded && text != typed).then(|| Foreign { text: text.to_string(), left: old.left }),
            (_, old) => old,
        };
        let Some(mut foreign) = foreign else {
            if marked {
                ui.data_mut(|d| d.remove::<Foreign>(key));
            }
            return true;
        };
        let pass = passes(ui.ctx());
        foreign.left = if has_focus { None } else { foreign.left.or(Some(pass)) };
        let over = ended || foreign.left.is_some_and(|left| pass.saturating_sub(left) > ENTERS);
        ui.data_mut(|d| {
            if over {
                d.remove::<Foreign>(key);
            } else {
                d.insert_temp(key, foreign);
            }
        });
        requests.acting
    }
}

/// Where the font is kept that the window shows.
fn font() -> Id {
    Id::unique("places.field.font")
}

/// Notes that the window shows the font `doc` from now on. A field of [`typed`] or [`typed_number`] is another one over
/// another font: what is typed in it and the keyboard don't go over to that one.
pub fn shows(ctx: &Context, doc: Option<u64>) {
    ctx.data_mut(|d| d.insert_temp(font(), doc));
}

fn shown(ctx: &Context) -> Option<u64> {
    ctx.data(|d| d.get_temp::<Option<u64>>(font())).flatten()
}

/// The field `id` over the font that shows.
fn over_font(ctx: &Context, id: Id) -> Id {
    id.with(shown(ctx))
}

/// Where the pass is kept in which a field had the keyboard whose text is entered at the end of the typing, with its font.
fn typing() -> Id {
    Id::unique("places.field.typing")
}

/// The font over which the keyboard is in a field, in whatever window, whose text is entered at the end of the typing. None
/// for a field that changes its text with every key: nothing in it waits to be entered.
pub fn types(ctx: &Context) -> Option<u64> {
    let (pass, font) = ctx.data(|d| d.get_temp::<(u64, Option<u64>)>(typing()))?;
    font.filter(|_| is_recent(ctx, pass))
}

/// The typing that [`types`] tells of is over, whether or not its field showed once more.
pub fn typing_over(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<(u64, Option<u64>)>(typing()));
    ctx.data_mut(|d| d.remove::<u64>(asked()));
}

/// Ends the typing in the field in `at` where the framework does not: at a right click beside it, once the person goes on in
/// another window of the app, and for [`enter_typed`]. The thing chosen in such a way shows its own value in the same field, and
/// what was typed would be entered there. `key` is where [`Held`] of the field is kept; call it before the field, which then
/// enters its text in this pass. The framework holds a release back to the frame after its press, in every window and for every
/// button, so no row is chosen yet. Going to another app ends nothing. Gives [`Held::front`] as it is from now on, `None` when
/// the typing ends.
fn leave(ui: &Ui, key: Id, at: Rect) -> Option<bool> {
    let pass = passes(ui.ctx());
    let Some(held) = ui.data(|d| d.get_temp::<Held>(key)).filter(|held| pass.saturating_sub(held.pass) <= 1) else { return Some(fronts(ui).0) };
    let beside = ui.input(|i| i.pointer.button_pressed(PointerButton::Secondary) && i.pointer.interact_pos().is_some_and(|to| !at.contains(to)));
    let (front, other) = fronts(ui);
    let asked = ui.data_mut(|d| d.remove_temp::<u64>(asked())).is_some_and(|at| pass.saturating_sub(at) <= 1);
    if asked || beside || (held.front && !front && other) {
        focus::release_keyboard(ui.ctx());
        return None;
    }
    Some(held.front || front)
}

/// Where it is kept which field of the window asked for the keyboard last, and in which pass.
fn taker(ctx: &Context) -> Id {
    Id::unique(("places.field.taker", ctx.viewport_id()))
}

/// `field`, which asks for the keyboard.
fn taking<'a>(field: TextField<'a>, ctx: &Context, id: Id) -> TextField<'a> {
    let (key, pass) = (taker(ctx), passes(ctx));
    ctx.data_mut(|d| d.insert_temp(key, (id, pass)));
    ctx.request_repaint();
    field.request_focus(FocusRequest::Take)
}

/// Whether a field other than `id` asked for the keyboard in the pass `since` or later. Tab moves the keyboard to the next
/// control before a row of numbers says where the typing goes on ([`after_tab`]): what opened there for typing gives way.
pub fn taken_since(ctx: &Context, id: Id, since: u64) -> bool {
    let key = taker(ctx);
    ctx.data(|d| d.get_temp::<(Id, u64)>(key)).is_some_and(|(by, pass)| by != id && pass >= since)
}

/// How much text a field takes and how it stands in it.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// With more than one line Enter breaks the line, and the text wraps at the width and scrolls in the room of the field.
    pub lines: usize,
    /// The most characters it takes.
    pub limit: usize,
    /// All characters are equally wide, as in code.
    pub mono: bool,
    /// Its words are as large as those of a panel, not as those of the window.
    pub panel: bool,
    /// A number with a plus or a percent sign says how the one before changes. Up and Down leave it as it is: they enter
    /// what they make, and it would change again with each press.
    pub relative: bool,
    /// What is entered here decides what a request may do. A text a request began stays the request's while the person edits
    /// it, until nothing of it is left. In other fields it is the person's from their first change on.
    pub guarded: bool,
}

impl Default for Shape {
    fn default() -> Shape {
        Shape { lines: 1, limit: LIMIT, mono: false, panel: false, relative: false, guarded: false }
    }
}

impl Shape {
    /// A field of one line in a panel.
    pub const PANEL: Shape = Shape { lines: 1, limit: LIMIT, mono: false, panel: true, relative: false, guarded: false };

    fn long(self) -> bool {
        self.lines > 1
    }

    /// `field` in this shape. A long text is not selected as the keyboard comes: the next key would replace all of it. Escape
    /// leaves it as typed, since it can be the work of an hour.
    fn of(self, field: TextField<'_>) -> TextField<'_> {
        let field = field.limit(self.limit);
        let field = if self.panel { field.role(TypeRole::Label) } else { field };
        let field = if self.mono { field.mono() } else { field };
        if self.long() { field.lines(self.lines).sizing(Sizing::Fill).escape_keeps() } else { field.select_on_focus().sizing(Sizing::FillWidth) }
    }
}

/// The room of a field in `rect`: never lower than a field of a panel. The field is shown at it and not in the flow, since in
/// a popover craft gives one in the flow only the width of its text.
fn room(rect: Rect) -> Rect {
    Rect::from_center_size(rect.center(), vec2(rect.width(), rect.height().max(panel_part::field())))
}

/// A field in `rect` that shows `text` and gives what was typed once it is entered. Escape puts the text back, and
/// leaves the field when nothing is typed. `take` asks the keyboard into it: pass it until [`Typed::has_focus`] says it is
/// there.
pub fn typed(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &str, placeholder: &str, take: bool) -> Typed {
    typed_in(ui, rect, id, (name, text, placeholder), take, Shape::default())
}

/// [`typed`] in a field of another shape. One of several lines is entered by leaving it, by Escape too, and fills `rect`.
pub fn typed_in(ui: &mut Ui, rect: Rect, id: Id, words: (&str, &str, &str), take: bool, shape: Shape) -> Typed {
    show(ui, rect, id, words, take, None, shape).0
}

/// The number of `row` to go on typing at when Tab ended the typing in `from` ([`Typed::left_by_tab`]): the next one, or the
/// one before. After the last comes the first: the numbers of a letter are few, and nothing typed goes to a control beside
/// them. `None` when `from` is not in the row.
pub fn after_tab<T: Copy + PartialEq>(row: &[T], from: T, forward: bool) -> Option<T> {
    let at = row.iter().position(|what| *what == from)?;
    let on = if forward { 1 } else { row.len().saturating_sub(1) };
    row.iter().cycle().nth(at + on).copied()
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
    typed_number_in(ui, rect, id, (name, text, placeholder), take, Shape::default())
}

/// [`typed_number`] in a field of another shape.
pub fn typed_number_in(ui: &mut Ui, rect: Rect, id: Id, (name, text, placeholder): (&str, &str, &str), take: bool, shape: Shape) -> Typed {
    let key = over_font(ui.ctx(), id).with("places.field.number");
    let pass = passes(ui.ctx());
    let open = ui.data(|d| d.get_temp::<Open>(key)).filter(|open| pass.saturating_sub(open.pass) <= 1);
    let draft = open.as_ref().and_then(|open| open.draft.clone());
    let now = draft.as_deref().unwrap_or(text);
    let change = shape.relative && (now.trim_start().starts_with('+') || now.contains('%'));
    let by = if open.is_some() && !change && moved(now, 0.0).is_some() { take_steps(ui) } else { 0.0 };
    let next = if by == 0.0 { None } else { moved(now, by) };
    // The new number takes the place of what is typed. A field in which nothing was typed shows it once it is `text`.
    let over = next.clone().filter(|_| draft.is_some());
    let (mut typed, proposed) = show(ui, rect, id, (name, text, placeholder), take, Some(over.as_deref()), shape);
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
    shape: Shape,
) -> (Typed, Proposed) {
    let at = room(rect);
    // The one who asks for the keyboard is told by the id it knows.
    let own = over_font(ui.ctx(), id);
    part(ui, at, own, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let field = TextField::new(name.to_string(), Bind::given(text.to_string()));
        let mut field = shape.of(field.placeholder(placeholder.to_string()).id_salt(own));
        if take {
            field = taking(field, ui.ctx(), id);
        }
        if steps.is_some() {
            field = field.up_down_reports();
        }
        if let Some(over) = steps.flatten() {
            field = field.select_all(true).replace_selection(over);
        }
        let enter = !shape.long() && ui.input(|i| i.key_pressed(Key::Enter));
        let held = own.with("places.field.held");
        let front = leave(ui, held, at);
        let author = Author::of(ui, own);
        let out = field.show_at(ui, at);
        let committed = out.events.committed();
        let proposed = Proposed { text: out.events.value().cloned(), ended: committed.is_some() || out.escaped };
        let has_focus = holds(ui, &out.response);
        let counts = author.counts(ui, proposed.text.as_deref(), proposed.ended, has_focus, shape.guarded);
        let entered = committed.filter(|t| *t != text && counts).cloned();
        let pass = passes(ui.ctx());
        if has_focus {
            let over = shown(ui.ctx());
            ui.data_mut(|d| d.insert_temp(typing(), (pass, over)));
        }
        ui.data_mut(|d| match front.filter(|_| has_focus) {
            Some(front) => {
                d.insert_temp(held, Held { pass, front });
            }
            None => {
                d.remove::<Held>(held);
            }
        });
        let leaves = escape(ui) && !out.escaped;
        if leaves {
            let_go(ui, has_focus);
        }
        let typed = Typed {
            entered,
            has_focus: keeps(ui.ctx(), has_focus, take),
            left_by_tab: out.left_by_tab,
            stepped: false,
            escaped: out.escaped,
            element: Some(out.response.id),
        };
        (noted(ui, enter || leaves, typed), proposed)
    })
}

/// [`typed`] for what follows the typing: it changes `text` with every key, and [`Typed::entered`] has the text whenever it
/// changed. Escape puts back what stood there when the typing began, except in a text of several lines, which stays as typed.
pub fn typed_live(ui: &mut Ui, rect: Rect, id: Id, (name, placeholder): (&str, &str), text: &mut String, take: bool, shape: Shape) -> Typed {
    let at = room(rect);
    part(ui, at, id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let before = text.clone();
        let mut click = shape.long().then(|| ClickCaret::begin(ui.ctx(), id, &before));
        let field = TextField::new(name.to_string(), Bind::bound(&mut *text));
        let mut field = shape.of(field.placeholder(placeholder.to_string()).id_salt(id));
        if let Some(at) = click.as_mut().and_then(|click| click.caret()) {
            field = field.caret(Bind::bound(at));
        }
        if take {
            field = taking(field, ui.ctx(), id);
        }
        let enter = !shape.long() && ui.input(|i| i.key_pressed(Key::Enter));
        let out = field.show_at(ui, at);
        if let Some(click) = click {
            click.end(ui, &out.response);
        }
        let has_focus = holds(ui, &out.response);
        let leaves = escape(ui) && !out.escaped;
        if leaves {
            let_go(ui, has_focus);
        }
        let entered = (before != *text).then(|| text.clone());
        noted(
            ui,
            enter || leaves,
            Typed {
                entered,
                has_focus: keeps(ui.ctx(), has_focus, take),
                left_by_tab: out.left_by_tab,
                stepped: false,
                escaped: out.escaped,
                element: Some(out.response.id),
            },
        )
    })
}

/// A search in `rect` that changes `text` as one types; `take` as in [`typed`]. Escape empties it, and leaves it when it
/// is empty.
pub fn find(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &mut String, take: bool) -> Typed {
    let at = room(rect);
    part(ui, at, id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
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
            field = taking(field, ui.ctx(), id);
        }
        let leaves = before.is_empty() && escape(ui);
        let ends = leaves || ui.input(|i| i.key_pressed(Key::Enter));
        let out = field.show_at(ui, at);
        click.end(ui, &out.response);
        let entered = (before != *text).then(|| text.clone());
        let has_focus = holds(ui, &out.response);
        if leaves {
            let_go(ui, has_focus);
        }
        noted(
            ui,
            ends,
            Typed {
                entered,
                has_focus: keeps(ui.ctx(), has_focus, take),
                left_by_tab: out.left_by_tab,
                stepped: false,
                escaped: out.escaped,
                element: Some(out.response.id),
            },
        )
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
