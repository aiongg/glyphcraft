//! Sample Texts, Word Lists and Languages, built alike: the list at the left with its signs below it, what the shown one
//! holds at the right. A press on a row shows it, and Up and Down go to the rows beside it.
//!
//! What stands at the right is drawn first: a field gives what was typed there before a sign or another row acts.

use craft::ui::contract::{Gap, Props as _, ShowContainer as _};
use craft::ui::layout_components::Stack;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus;
use egui::{EventFilter, Id, Key, Layout, Modifiers, Rect, ScrollArea, Sense, Ui, Vec2, pos2, vec2};
use serde_json::json;

use super::model::Model;
use super::words::PrefsWords;
use super::{rows, shell};
use crate::app::Msg;
use crate::app::tongue::Tongue;
use crate::dialogs::languages::{self, LanguagesWords};
use crate::dialogs::sample_strings;
use crate::dialogs::settings::SettingsWords;
use crate::dialogs::word_lists::{self, WordListsWords};
use crate::places::kit::panel::{self, IconButton, Row, RowTurn};
use crate::places::kit::{self, Icon, Way};
use crate::places::tokens::{Look, part};

/// How wide the list is, and the most it takes of a narrow window.
const LIST_WIDE: f32 = 216.0;
const LIST_SHARE: f32 = 0.45;

/// The room of the list and that of its contents, with the lines around them.
fn halves(ui: &mut Ui) -> (Rect, Rect) {
    let room = ui.available_rect_before_wrap();
    ui.allocate_rect(room, Sense::hover());
    let look = Look::of(ui);
    let way = Way::of(room);
    let wide = (room.width() * LIST_SHARE).min(LIST_WIDE);
    let list = Rect::from_min_size(room.min, vec2(wide, room.height()));
    let rest = Rect::from_min_max(pos2(list.right(), room.top()), room.max);
    ui.painter().hline(room.x_range(), room.top() + 0.5, look.rule());
    ui.painter().vline(way.x(list.right()), room.y_range(), look.rule());
    (way.rect(list), way.rect(rest))
}

/// The list's room without its bottom row, and that row.
fn above_foot(list: Rect) -> (Rect, Rect) {
    let split = (list.bottom() - part::foot()).max(list.top());
    (Rect::from_min_max(list.min, pos2(list.right(), split)), Rect::from_min_max(pos2(list.left(), split), list.max))
}

/// The contents of what is shown, which scroll by themselves.
fn column(ui: &mut Ui, at: Rect, salt: &'static str, mut add: impl FnMut(&mut Ui)) {
    let inside = at.shrink2(vec2(part::DIALOG_SIDE, part::L));
    kit::part(ui, inside, salt, Layout::top_down(egui::Align::Min), |ui| {
        ScrollArea::vertical().id_salt(kit::scroll_id(ui, salt)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(part::M, part::M);
            let _ = Stack::new().id_salt(salt).fill_width().gap(Gap::Stack).show(ui, |ui, _| add(ui));
            rows::follow_focus(ui);
        });
    });
}

/// What one row of a list says.
#[derive(Default)]
struct Line {
    name: String,
    quiet: String,
    /// It differs from how it came.
    changed: bool,
}

/// What was picked in a list.
#[derive(Clone, Copy)]
enum Picked {
    /// The row at this place.
    Row(usize),
    /// The row below the others, which is none of them.
    Last,
}

/// What a list keeps from pass to pass.
#[derive(Clone, Copy, Default)]
struct Kept {
    /// The row that was last brought into view.
    shown: Option<usize>,
    offset: f32,
    /// The row Up or Down went to, which takes the keyboard once it shows.
    follow: Option<usize>,
}

/// The rows of a list.
struct Rows<'a> {
    salt: &'static str,
    count: usize,
    /// The selected one. It comes into view when another one is selected; after that one scrolls as one likes.
    shown: Option<usize>,
    /// The words of a row below the others.
    last: Option<&'a str>,
    /// What the list says while it has no row.
    empty: &'a str,
    /// The name of the sign of a changed row.
    changed: &'a str,
}

impl Rows<'_> {
    /// Draws the rows one sees in `at`; `line` says what the one at a place holds.
    fn show(&self, ui: &mut Ui, at: Rect, line: impl Fn(usize) -> Line) -> Option<Picked> {
        let look = Look::of(ui);
        let one = part::row();
        let total = self.count + usize::from(self.last.is_some());
        let memo = Id::unique(("prefs.rows", self.salt));
        let mut kept: Kept = ui.ctx().data(|data| data.get_temp(memo)).unwrap_or_default();
        let mut scroll = ScrollArea::vertical().id_salt(kit::scroll_id(ui, (self.salt, "rows"))).auto_shrink([false, false]);
        if let Some(shown) = self.shown.filter(|shown| kept.shown != Some(*shown)) {
            let top = shown as f32 * one;
            let offset = if top < kept.offset { top } else { kept.offset.max(top + one - at.height()) };
            scroll = scroll.vertical_scroll_offset(offset.max(0.0));
            kept.shown = Some(shown);
        }
        let mut picked = None;
        // The row that has the keyboard: Up and Down step from it.
        let mut held = None;
        kit::part(ui, at, (self.salt, "list"), Layout::top_down(egui::Align::Min), |ui| {
            if total == 0 {
                panel::empty(ui, self.empty);
                return;
            }
            kit::bare_scroll(ui);
            let drawn = scroll.show_rows(ui, one, total, |ui, seen| {
                for nth in seen {
                    if nth >= self.count {
                        let Some(last) = self.last else { continue };
                        let (_, turn) = Row::new((self.salt, "last"), last).show(ui);
                        if matches!(turn, Some(RowTurn::Press(_) | RowTurn::Open)) {
                            picked = Some(Picked::Last);
                        }
                        continue;
                    }
                    let line = line(nth);
                    let on = self.shown == Some(nth);
                    let mut row = Row::new((self.salt, nth), &line.name).quiet(&line.quiet).on(on);
                    if line.changed {
                        row = row.sign(Icon::Changed, look.quiet, self.changed);
                    }
                    let (response, turn) = row.show(ui);
                    if matches!(turn, Some(RowTurn::Press(_) | RowTurn::Open)) {
                        response.request_focus();
                        picked = Some(Picked::Row(nth));
                    }
                    if on && kept.follow == Some(nth) {
                        response.request_focus();
                        kept.follow = None;
                    }
                    if response.has_focus() {
                        let arrows = EventFilter { vertical_arrows: true, ..EventFilter::default() };
                        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, arrows));
                        kit::keep_keys(ui.ctx(), response.id);
                        held = Some(nth);
                    }
                }
                rows::follow_focus(ui);
            });
            kept.offset = drawn.state.clamped_offset().y;
        });
        if let Some(now) = held {
            let (up, down) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown)));
            let next = if down {
                now.saturating_add(1).min(self.count.saturating_sub(1))
            } else if up {
                now.saturating_sub(1)
            } else {
                now
            };
            if next != now {
                picked = Some(Picked::Row(next));
                kept.follow = Some(next);
                ui.ctx().request_repaint();
            }
        }
        ui.ctx().data_mut(|data| data.insert_temp(memo, kept));
        picked
    }
}

/// A sign below a list.
#[derive(Clone, Copy)]
enum Sign {
    Add,
    Restore,
    Remove,
}

/// The bottom row of a list: add at one end, bring back and remove at the other. Each is what it is called and whether it
/// can be pressed. Gives the sign that acts in this pass: a click while something else has the keyboard, as a field one
/// types in, acts in the next ([`sample_strings::when_free`]).
fn foot(ui: &mut Ui, at: Rect, salt: &'static str, signs: [(&str, bool); 3]) -> Option<Sign> {
    let [add, restore, remove] = signs;
    let look = Look::of(ui);
    ui.painter().hline(at.x_range(), at.top() + 0.5, look.rule());
    let way = Way::of(at);
    let side = part::slot();
    let place = |left: f32| way.rect(Rect::from_min_size(pos2(left, at.center().y - side / 2.0), Vec2::splat(side)));
    let trash = at.right() - part::M - side;
    let mut pressed = None;
    kit::part(ui, at, (salt, "foot"), Layout::top_down(egui::Align::Min), |ui| {
        let add = IconButton::new(Icon::Plus, add.0).off(!add.1).show(ui, place(at.left() + part::M));
        if add.clicked() {
            pressed = Some((Sign::Add, add.has_focus()));
        }
        let restore = IconButton::new(Icon::Reset, restore.0).off(!restore.1).show(ui, place(trash - part::XS - side));
        if restore.clicked() {
            pressed = Some((Sign::Restore, restore.has_focus()));
        }
        let remove = IconButton::new(Icon::Trash, remove.0).off(!remove.1).show(ui, place(trash));
        if remove.clicked() {
            pressed = Some((Sign::Remove, remove.has_focus()));
        }
    });
    // A sign pressed with the keyboard has it itself.
    let busy = pressed.is_some_and(|(_, by_keys)| !by_keys) && focus::has_any(ui.ctx());
    sample_strings::when_free(ui, salt, busy, pressed.map(|(sign, _)| sign))
}

pub fn sample_texts(ui: &mut Ui, model: &Model, sent: &mut Vec<Msg>) {
    let (words, own, t) = (Env::of(ui).words::<SettingsWords>(), Env::of(ui).words::<PrefsWords>(), Tongue::of(ui));
    let (list, contents) = halves(ui);
    let selected = model.group.min(model.groups.len().saturating_sub(1));
    // While one types, the page stays with the group typed in, also when the list moves it.
    let mut shown = selected;
    column(ui, contents, "prefs.samples.contents", |ui| {
        let captions = Some([own.group_name.clone(), own.per_line.clone()]);
        if let Some(at) = sample_strings::strings_field(ui, &model.groups, selected, words.strings.clone(), 8, captions, sent) {
            shown = at;
        }
    });
    let (above, below) = above_foot(list);
    let some = !model.groups.is_empty();
    let rows = Rows {
        salt: "prefs.samples",
        count: model.groups.len(),
        shown: some.then_some(shown),
        last: None,
        empty: words.no_groups.as_str(),
        changed: own.changed.as_str(),
    };
    let picked = rows.show(ui, above, |at| {
        let line = |g: &crate::shell::settings::Group| Line { name: g.name.clone(), quiet: t.count(g.strings.len()), changed: false };
        model.groups.get(at).map(line).unwrap_or_default()
    });
    if let Some(Picked::Row(at)) = picked
        && at != shown
    {
        sent.push(shell("app.settings", json!({ "group": at })));
    }
    let signs = [(words.add_group.as_str(), true), (words.defaults.as_str(), true), (words.remove_group.as_str(), some)];
    match foot(ui, below, "prefs.samples", signs) {
        Some(Sign::Add) => sent.push(shell("settings.addSampleStringGroup", json!({}))),
        Some(Sign::Restore) => {
            sample_strings::forget_held(ui.ctx());
            sent.push(shell("settings.resetSampleStrings", json!({})));
        }
        Some(Sign::Remove) if some => {
            sample_strings::forget_held(ui.ctx());
            sent.push(shell("settings.removeSampleStringGroup", json!({ "group": shown })));
        }
        _ => {}
    }
}

pub fn word_lists(ui: &mut Ui, model: &Model, sent: &mut Vec<Msg>) {
    let (words, own, t) = (Env::of(ui).words::<WordListsWords>(), Env::of(ui).words::<PrefsWords>(), Tongue::of(ui));
    let (list, contents) = halves(ui);
    let lists = &model.word_lists;
    column(ui, contents, "prefs.words.contents", |ui| word_lists::contents(ui, lists, sent));
    let (above, below) = above_foot(list);
    let shown = lists.lists.get(lists.shown);
    let rows = Rows {
        salt: "prefs.words",
        count: lists.lists.len(),
        shown: shown.map(|_| lists.shown),
        last: None,
        empty: "",
        changed: own.changed.as_str(),
    };
    let picked = rows.show(ui, above, |at| {
        let Some(list) = lists.lists.get(at) else { return Line::default() };
        let quiet = if list.removed { words.removed.as_str().to_string() } else { t.count(list.words.len()) };
        Line { name: word_lists::title(&t, list), quiet, changed: list.changed && !list.removed }
    });
    if let Some(Picked::Row(at)) = picked
        && at != lists.shown
        && let Some(list) = lists.lists.get(at)
    {
        sent.push(word_lists::show_list(&list.id));
    }
    let Some(shown) = shown else { return };
    let signs = [(words.add.as_str(), true), (words.restore.as_str(), shown.changed || shown.removed), (words.remove.as_str(), !shown.removed)];
    match foot(ui, below, "prefs.words", signs) {
        Some(Sign::Add) => sent.push(Msg::run("settings.addWordList", json!({}))),
        Some(Sign::Restore) => sent.push(Msg::run("settings.resetWordLists", json!({ "list": shown.id }))),
        Some(Sign::Remove) => sent.push(Msg::run("settings.removeWordList", json!({ "list": shown.id }))),
        None => {}
    }
}

pub fn languages(ui: &mut Ui, model: &Model, sent: &mut Vec<Msg>) {
    let (words, own, t) = (Env::of(ui).words::<LanguagesWords>(), Env::of(ui).words::<PrefsWords>(), Tongue::of(ui));
    let (list, contents) = halves(ui);
    let all = &model.languages;
    // The search field comes before the contents: it says which language shows.
    let inside = Rect::from_min_max(pos2(list.left() + part::L, list.top() + part::M), pos2(list.right() - part::L, list.bottom()));
    let (searched, below_search) = kit::part(ui, inside, "prefs.languages.search", Layout::top_down(egui::Align::Min), |ui| {
        ui.set_clip_rect(ui.clip_rect().expand(part::XS));
        let searched = languages::search(ui, all, true);
        (searched, ui.min_rect().bottom() + part::M)
    });
    let look = Look::of(ui);
    ui.painter().hline(list.x_range(), below_search - 0.5, look.rule());
    column(ui, contents, "prefs.languages.contents", |ui| languages::contents(ui, all, searched.shown, true, sent));

    let (above, below) = above_foot(Rect::from_min_max(pos2(list.left(), below_search.min(list.bottom())), list.max));
    let language = |nth: usize| searched.places.get(nth).and_then(|at| all.languages.get(*at));
    let shown = searched.shown.and_then(|at| searched.places.iter().position(|place| *place == at));
    let more = searched.more_row(&words, &t);
    let rows = Rows {
        salt: "prefs.languages",
        count: searched.places.len(),
        shown,
        last: more.as_deref(),
        empty: words.nothing.as_str(),
        changed: own.changed.as_str(),
    };
    let picked = rows.show(ui, above, |nth| {
        let line = |l: &glyphcraft_engine::language_list::Entry| Line {
            name: languages::title(&t, l),
            quiet: String::new(),
            changed: l.built_in && l.changed,
        };
        language(nth).map(line).unwrap_or_default()
    });
    match picked {
        Some(Picked::Row(nth)) if shown != Some(nth) => {
            if let Some(language) = language(nth) {
                sent.push(languages::show_language(&language.id));
            }
        }
        Some(Picked::Last) => searched.toggle(ui.ctx()),
        _ => {}
    }
    let current = searched.shown.and_then(|at| all.languages.get(at));
    let added = current.filter(|l| !l.built_in);
    let changed = current.filter(|l| l.changed);
    let signs = [(words.add.as_str(), true), (words.restore.as_str(), changed.is_some()), (words.remove.as_str(), added.is_some())];
    match foot(ui, below, "prefs.languages", signs) {
        Some(Sign::Add) => sent.push(Msg::run("settings.addLanguage", json!({}))),
        Some(Sign::Restore) => {
            if let Some(changed) = changed {
                sent.push(Msg::run("settings.resetLanguages", json!({ "language": changed.id })));
            }
        }
        Some(Sign::Remove) => {
            if let Some(added) = added {
                // The one before it shows next, or else the one after it.
                let beside = shown.and_then(|at| language(at.checked_sub(1).unwrap_or(at.saturating_add(1))));
                sent.push(Msg::run("settings.removeLanguage", json!({ "language": added.id })));
                sent.extend(beside.map(|beside| languages::show_language(&beside.id)));
            }
        }
        None => {}
    }
}
