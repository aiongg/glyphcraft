//! The value editor of each row ([`Editor`]): a check box, a number or text field, a field of several lines, a menu
//! of the parameter's values, check boxes for a list of them, a menu of the font's masters, a field per dictionary
//! entry or language, or a summary with an Edit button for a value that has a dialog of its own.
//!
//! An edit leaves as an [`Edit`]: the row turns it into a command. A typed parameter value goes through the check
//! the command runs (`glyphcraft_fontinfo::value::check`) first: a refused value stays in its field, its message shows
//! under the row, and nothing is sent. A refused text of several lines stays there when one leaves the field, too
//! ([`long_text`]).

use std::collections::HashMap;
use std::sync::Arc;

use craft::ui::buttons::Button;
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Entry, MemoKey, MemoProps, Props as _, Show as _, ShowContainer as _, Validity};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::pickers::Select;
use craft::ui::runtime::env::{Env, Label, Message};
use craft::ui::text::{NumberField, TextField};
use craft_ext::ui::text::HighlightText as _;
use egui::{Context, Id, Ui};
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::fontinfo::{Scope, catalog, names, value as fv};
use serde_json::{Map, Value as Json, json};

use super::FontInfoWords;
use crate::app::models::font_info::{DictEntry, Editor, RowDialog, RowModel, RowOf, RowSort};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::icons;
use crate::shell::font_info::{RowKey, Target};
use crate::shell::font_info_rows::{RowsAfter, target_after};

/// Lines the list field shows.
const LIST_LINES: usize = 4;

/// What the user did to a row's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// A new value, as JSON.
    Value(Json),
    /// The Edit button of a value with a dialog.
    Dialog(RowDialog),
    /// New text for one language of a localizable field.
    Language {
        language: String,
        text: String,
    },
    /// Another language picked for one of a localizable field's texts.
    ChangeLanguage {
        from: String,
        to: String,
    },
    AddLanguage(String),
    RemoveLanguage(String),
}

/// The label of `row`: a field's in the language of the window, a parameter's as the font has it.
pub(super) fn label(ui: &Ui, row: &RowModel) -> Label {
    if row.sort == RowSort::Field { Tongue::of(ui).name(&row.label).into_owned().into() } else { row.label.clone().into() }
}

/// The language the check of a value answers in. The kept result of a check goes with a switch of the language.
struct Speaks(Arc<Tongue>);

impl MemoProps for Speaks {
    fn key(&self, key: &mut MemoKey) {
        key.feed_hash(&self.0.generation());
    }
}

/// Draws the editor of `row`; `masters` are the font's masters as (id, name). Returns what the user did.
pub fn editor(ui: &mut Ui, row: &RowModel, masters: &[(String, String)], language_list: &[Entry<String>]) -> Option<Edit> {
    let words = Env::of(ui).words::<FontInfoWords>();
    let label = label(ui, row);
    let name = row.key.as_str();
    let param = row.sort == RowSort::Param;
    let mixed = row.mixed;
    match &row.editor {
        Editor::Bool(on) => {
            // The row's label says what is on: the box stands in a row, where it shows a text of its own.
            let out = Checkbox::new(Bind::given(*on && !mixed)).label(words.on.clone()).show(ui);
            out.events.committed().map(|on| Edit::Value(json!(on)))
        }
        Editor::Number(value) => {
            let shown = if mixed { None } else { *value };
            let check = param.then_some(name);
            let bind = Bind::given(shown).check_with((check, Speaks(Tongue::of(ui))), |(check, t), v: &Option<f64>| {
                v.map_or(Validity::Ok, |n| validity(t, *check, &number_json(n)))
            });
            let out = NumberField::new(label, bind).show(ui);
            let Some(Some(n)) = out.edit.events.committed() else { return None };
            let typed = number_json(*n);
            (!param || refusal(name, &typed).is_none()).then_some(Edit::Value(typed))
        }
        Editor::Text(text) => {
            text_field(ui, label, if mixed { "" } else { text }, param.then_some(name), mixed, &words.multiple).map(|t| Edit::Value(Json::String(t)))
        }
        Editor::Lines(text) => {
            let shown = if mixed { "" } else { text };
            let edit = long_text(ui, row, shown, |ui, bind| {
                TextField::new(label, bind).lines(LIST_LINES).escape_keeps().show(ui).events.committed().cloned()
            });
            edit.map(|edit| match edit {
                Edit::Value(Json::String(typed)) if param => {
                    Edit::Value(names::whole_lines(name, &typed).map_or_else(|| Json::String(typed.clone()), |items| json!(items)))
                }
                edit => edit,
            })
        }
        Editor::Choice { choices, value } => {
            let entries: Vec<Entry<String>> = choices.iter().map(|c| Entry::new(c.clone(), c.clone())).collect();
            let out = Select::new(label, Bind::given(value.clone()), &entries).placeholder(words.choose.clone()).show(ui);
            out.events.committed().map(|picked| Edit::Value(choice_json(picked)))
        }
        Editor::Choices { choices, on } => {
            let mut edit = None;
            Stack::new().show(ui, |ui, _| {
                for choice in choices {
                    let checked = on.iter().any(|o| o.eq_ignore_ascii_case(choice));
                    let out = Checkbox::new(Bind::given(checked)).label(choice.clone()).id_salt((name, choice.as_str())).show(ui);
                    if let Some(now) = out.events.committed() {
                        let list: Vec<&String> =
                            choices.iter().filter(|c| if *c == choice { *now } else { on.iter().any(|o| o.eq_ignore_ascii_case(c)) }).collect();
                        edit = Some(Edit::Value(json!(list)));
                    }
                }
            });
            edit
        }
        Editor::Master(id) => {
            let entries: Vec<Entry<String>> = masters.iter().map(|(id, name)| Entry::new(id.clone(), name.clone())).collect();
            let out = Select::new(label, Bind::given(id.clone()), &entries).placeholder(words.choose.clone()).show(ui);
            out.events.committed().map(|picked| Edit::Value(Json::String(picked.clone())))
        }
        Editor::Dict(entries) => dict(ui, name, entries, mixed, &words),
        Editor::Localized(entries) => localized(ui, name, entries, mixed, &words),
        Editor::Languages(entries) => languages(ui, name, entries, language_list, mixed, &words),
        Editor::Dialog { summary, dialog } => {
            let mut edit = None;
            Row::new().show(ui, |ui, _| {
                Text::new(if mixed { words.multiple.clone() } else { summary.clone().into() }).shade(Shade::Muted).show(ui);
                if Button::new(words.edit.clone()).tooltip(words.edit_tip.clone()).id_salt((name, "dialog")).show(ui).clicked() {
                    edit = Some(Edit::Dialog(*dialog));
                }
            });
            edit
        }
        Editor::Summary(text) => {
            Text::new(text.clone()).shade(Shade::Muted).show(ui);
            None
        }
        Editor::Code { text, problem } => {
            let shown = if mixed { "" } else { text };
            let edit = long_text(ui, row, shown, |ui, bind| {
                let field = TextField::new(label, bind).mono().lines(CODE_LINES).limit(None).escape_keeps();
                let out = field.id_salt((name, row.occurrence, "code")).show(ui);
                let env = Env::of(ui);
                out.highlight_text(ui, |t| super::code_editor::code_runs(t, &env.tokens));
                out.events.committed().cloned()
            });
            if let Some((line, message)) = problem.as_ref().filter(|_| !mixed) {
                code_problem(ui, *line, message, &words);
            }
            edit
        }
    }
}

/// The long texts the font did not take, by the row each was typed in.
#[derive(Clone, Default)]
struct Refused(HashMap<RefusedAt, String>);

fn turns<R>(ctx: &Context, act: impl FnOnce(&mut HashMap<u64, u32>) -> R) -> R {
    ctx.data_mut(|data| act(data.get_temp_mut_or_default::<HashMap<u64, u32>>(Id::unique("fontInfo.turns"))))
}

/// The fields of the rows of the document `doc` get other ids: another row can stand where one types.
pub(crate) fn turn_fields(ctx: &Context, doc: u64) {
    turns(ctx, |turns| {
        let turn = turns.entry(doc).or_default();
        *turn = turn.wrapping_add(1);
    });
}

/// How often the fields of the row's document got other ids.
pub(super) fn turn(ctx: &Context, row: &RowModel) -> u32 {
    turns(ctx, |turns| turns.get(&row.of.doc).copied().unwrap_or_default())
}

/// The row a refused text was typed in. The same row of another master, or of another font, has one of its own.
#[derive(Clone, PartialEq, Eq, Hash)]
struct RefusedAt {
    doc: u64,
    /// What names the masters or styles ([`RowOf::targets`]). A row that is of no open font keeps its text by where it stands.
    of: u64,
    row: RowKey,
}

fn refused<R>(ctx: &Context, act: impl FnOnce(&mut HashMap<RefusedAt, String>) -> R) -> R {
    ctx.data_mut(|data| act(&mut data.get_temp_mut_or_default::<Refused>(Id::unique("fontInfo.refused")).0))
}

fn place_of(ui: &Ui, row: &RowModel) -> RefusedAt {
    let of = if row.of.doc == 0 { ui.scope_id().value() } else { row.of.targets };
    RefusedAt { doc: row.of.doc, of, row: row.key() }
}

/// `text` was typed in `row`, a row of an open font, and refused.
#[cfg(test)]
pub(crate) fn refuse(ctx: &Context, row: &RowModel, text: &str) {
    let place = RefusedAt { doc: row.of.doc, of: row.of.targets, row: row.key() };
    refused(ctx, |all| all.insert(place, text.to_string()));
}

/// The text that was refused in `row`, a row of an open font.
#[cfg(test)]
pub(crate) fn refused_in(ctx: &Context, row: &RowModel) -> Option<String> {
    let place = RefusedAt { doc: row.of.doc, of: row.of.targets, row: row.key() };
    refused(ctx, |all| all.get(&place).cloned())
}

/// The refused texts of the font that changed go along with their rows; that of a row that is gone goes with it. `shown` are the
/// targets of the tabs. A text of several masters or styles that are selected together no more is not found among them, and stays
/// where it is.
pub(crate) fn carry_refused(ctx: &Context, change: &FontChange, shown: impl IntoIterator<Item = Target>) {
    let mine: Vec<(RefusedAt, String)> = refused(ctx, |all| all.extract_if(|at, _| at.doc == change.document).collect());
    if mine.is_empty() {
        return;
    }
    let font = &*change.before;
    let each = |scope: Scope, count: usize| (0..count).map(move |at| Target { scope, indices: vec![at] });
    let targets = std::iter::once(Target::font()).chain(each(Scope::Master, font.masters.len())).chain(each(Scope::Instance, font.instances.len()));
    let targets: HashMap<u64, Target> = targets.chain(shown).map(|target| (RowOf::targets(font, &target), target)).collect();
    let moved = mine.into_iter().filter_map(|(at, text)| {
        let Some(target) = targets.get(&at.of) else { return Some((at, text)) };
        let row = RowsAfter::of(change, target).row(&at.row)?;
        // While a master or style of it is gone, the text waits for Undo under the name it had.
        let of = target_after(change, target).map_or(at.of, |target| RowOf::targets(&change.after, &target));
        Some((RefusedAt { of, row, ..at }, text))
    });
    let moved: Vec<_> = moved.collect();
    refused(ctx, |all| all.extend(moved));
}

/// Drops the refused texts of every document but those `stays` lets through.
pub fn retain_refused(ctx: &Context, stays: impl Fn(u64) -> bool) {
    refused(ctx, |all| all.retain(|at, _| stays(at.doc)));
}

/// `row` is taken out of the font, and the text that was refused in it too.
pub fn drop_refused(ui: &Ui, row: &RowModel) {
    let place = place_of(ui, row);
    refused(ui.ctx(), |all| all.remove(&place));
}

/// A field of several lines, drawn by `field`, for the text of `row`, which is `stored`. What one types there can be long,
/// so a text the check refuses is not dropped when one leaves the field: it stands in it, with the reason under it, until
/// it is put right, or typed back to what is stored, also when the stored value becomes another one meanwhile.
fn long_text(ui: &mut Ui, row: &RowModel, stored: &str, field: impl FnOnce(&mut Ui, Bind<'_, String>) -> Option<String>) -> Option<Edit> {
    let check = (row.sort == RowSort::Param).then_some(row.key.as_str());
    let place = place_of(ui, row);
    let kept = refused(ui.ctx(), |all| all.get(&place).cloned());
    // An error is shown as a refusal is, and what is typed is still handed over.
    let bind =
        Bind::given(kept.clone().unwrap_or_else(|| stored.to_string())).check_with((check, Speaks(Tongue::of(ui))), |(check, t), text: &String| {
            match validity(t, *check, &Json::String(text.clone())) {
                Validity::Refuse(why) => Validity::Error(why),
                fine => fine,
            }
        });
    let typed = field(ui, bind);
    let why = |text: &str| check.and_then(|name| refusal(name, &Json::String(text.to_string())));
    let back = typed.as_deref() == Some(stored) && !row.mixed;
    if let Some(why) = typed.as_deref().or(kept.as_deref()).filter(|_| !back).and_then(why) {
        Text::new(plain_text::refusal(&Tongue::of(ui), &why, None)).tone(craft::theme::variant::Tone::Bad).show(ui);
        if let Some(typed) = typed {
            refused(ui.ctx(), |all| all.insert(place, typed));
        }
        return None;
    }
    let typed = typed?;
    refused(ui.ctx(), |all| all.remove(&place));
    (!back).then_some(Edit::Value(Json::String(typed)))
}

/// Lines the feature code of an Add or Replace parameter shows.
const CODE_LINES: usize = 6;

/// The error icon and the message of the instance compile's first problem in a parameter's feature code.
fn code_problem(ui: &mut Ui, line: u64, message: &str, words: &FontInfoWords) {
    let env = Env::of(ui);
    let bad = egui::Color32::from(craft::theme::Srgba::from(env.tokens.color.status.bad.text));
    let t = Tongue::of(ui);
    let message = if line > 0 { plain_text::reason(&t, message, None) } else { plain_text::refusal(&t, message, None) };
    Row::new().show(ui, |ui, _| {
        let side = ui.text_style_height(&egui::TextStyle::Body);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 0.4 * side, bad);
        let label = words.code_problem.as_str().to_string();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label.clone()));
        let text = if line > 0 { words.code_line.fill(&[("line", line.to_string().as_str()), ("problem", &message)]) } else { message.clone() };
        Text::new(text).tone(craft::theme::variant::Tone::Bad).show(ui);
    });
}

/// A one-line text field; with a parameter `check`, the value goes through the command's check first.
fn text_field(ui: &mut Ui, label: Label, shown: &str, check: Option<&str>, mixed: bool, multiple: &Label) -> Option<String> {
    let bind = Bind::given(shown.to_string())
        .check_with((check, Speaks(Tongue::of(ui))), |(check, t), text: &String| validity(t, *check, &Json::String(text.clone())));
    let mut field = TextField::new(label, bind);
    if mixed {
        field = field.placeholder(multiple.clone());
    }
    let typed = field.show(ui).events.committed()?.clone();
    check.is_none_or(|n| refusal(n, &Json::String(typed.clone())).is_none()).then_some(typed)
}

/// What the command's check says about `value` for the parameter `name`; always fine without a name.
fn validity<T>(t: &Speaks, name: Option<&str>, value: &Json) -> Validity<T> {
    match name.and_then(|n| refusal(n, value)) {
        Some(message) => Validity::Refuse(Message::new(plain_text::refusal(&t.0, &message, None))),
        None => Validity::Ok,
    }
}

/// Why `font.customParameters.set` would refuse `value` for the parameter `name`, if it would.
pub fn refusal(name: &str, value: &Json) -> Option<String> {
    let checked = fv::from_json(name, value).map_err(|e| e.to_string()).and_then(|v| match catalog::lookup(name) {
        Some(spec) => fv::check(spec, &v).map(|_| ()).map_err(|e| e.to_string()),
        None => Ok(()),
    });
    checked.err()
}

/// A number as the property list holds it: an integer when it is whole.
pub fn number_json(n: f64) -> Json {
    if n.fract() == 0.0 && n.abs() < 9.0e15 { json!(n as i64) } else { json!(n) }
}

/// A picked choice: a whole number stays a number.
pub fn choice_json(choice: &str) -> Json {
    choice.trim().parse::<i64>().map_or_else(|_| Json::String(choice.to_string()), |n| json!(n))
}

/// One field per entry whose value is a text or a number; the new dictionary when one changed. A field's text goes
/// through the command's check of the whole dictionary first, so a refused entry shows its message under its field.
fn dict(ui: &mut Ui, name: &str, entries: &[DictEntry], mixed: bool, words: &FontInfoWords) -> Option<Edit> {
    if mixed {
        Text::new(words.multiple.clone()).shade(Shade::Muted).show(ui);
        return None;
    }
    let mut changed = None;
    Stack::new().show(ui, |ui, _| {
        for (at, entry) in entries.iter().enumerate() {
            match &entry.text {
                Some(text) => {
                    let bind = Bind::given(text.clone())
                        .check_with((name, entries, at, Speaks(Tongue::of(ui))), |(name, entries, at, t), text: &String| {
                            validity(t, Some(*name), &dict_value(entries, *at, text))
                        });
                    let out = TextField::new(entry.key.clone(), bind).id_salt((name, "entry", at)).show(ui);
                    if let Some(typed) = out.events.committed() {
                        changed = Some(dict_value(entries, at, typed));
                    }
                }
                None => {
                    Text::new(format!("{}: {}", entry.key, entry.json)).shade(Shade::Muted).show(ui);
                }
            }
        }
    });
    let value = changed?;
    refusal(name, &value).is_none().then_some(Edit::Value(value))
}

/// The dictionary of `entries` with the entry at `at` holding `typed`: a number when the entry holds one and the
/// text reads as one.
fn dict_value(entries: &[DictEntry], at: usize, typed: &str) -> Json {
    let mut out = Map::new();
    for (i, entry) in entries.iter().enumerate() {
        let value = match (i == at, entry.number) {
            (true, true) => typed.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map_or_else(|| Json::String(typed.to_string()), number_json),
            (true, false) => Json::String(typed.to_string()),
            (false, _) => serde_json::from_str(&entry.json).unwrap_or(Json::Null),
        };
        out.insert(entry.key.clone(), value);
    }
    Json::Object(out)
}

/// One field per language of a localized parameter; the new list of `{language, value}` entries when one changed.
/// A field's text goes through the command's check of the whole list first.
fn localized(ui: &mut Ui, name: &str, entries: &[(String, String)], mixed: bool, words: &FontInfoWords) -> Option<Edit> {
    if mixed {
        Text::new(words.multiple.clone()).shade(Shade::Muted).show(ui);
        return None;
    }
    let mut changed = None;
    Stack::new().show(ui, |ui, _| {
        for (at, (language, text)) in entries.iter().enumerate() {
            let bind = Bind::given(text.clone()).check_with((name, entries, at, Speaks(Tongue::of(ui))), |(name, entries, at, t), text: &String| {
                validity(t, Some(*name), &localized_value(entries, *at, text))
            });
            let out = TextField::new(language.clone(), bind).id_salt((name, "language", at)).show(ui);
            if let Some(typed) = out.events.committed() {
                changed = Some(localized_value(entries, at, typed));
            }
        }
    });
    let value = changed?;
    refusal(name, &value).is_none().then_some(Edit::Value(value))
}

/// The `{language, value}` list of `entries` with the entry at `at` holding `typed`.
fn localized_value(entries: &[(String, String)], at: usize, typed: &str) -> Json {
    let items = entries
        .iter()
        .enumerate()
        .map(|(i, (language, text))| json!({"language": language, "value": if i == at { typed } else { text.as_str() }}))
        .collect();
    Json::Array(items)
}

/// One line per language of a localizable field: the language menu, the text and the plus button that adds the next
/// free language. While Alt is held each line shows the minus button that removes its language instead.
fn languages(ui: &mut Ui, name: &str, entries: &[(String, String)], all: &[Entry<String>], mixed: bool, words: &FontInfoWords) -> Option<Edit> {
    let mut edit = None;
    let alt = ui.input(|i| i.modifiers.alt);
    let next_free = all.iter().filter_map(|e| e.value()).find(|l| !entries.iter().any(|(e, _)| e == *l)).cloned();
    Stack::new().show(ui, |ui, _| {
        for (at, (language, text)) in entries.iter().enumerate() {
            Row::new().id_salt((name, "language", at)).show(ui, |ui, _| {
                let out = Select::new(words.language.clone(), Bind::given(language.clone()), all).searchable().show(ui);
                if let Some(to) = out.events.committed()
                    && to != language
                {
                    edit = Some(Edit::ChangeLanguage { from: language.clone(), to: to.clone() });
                }
                let mut field = TextField::new(language.clone(), Bind::given(if mixed { String::new() } else { text.clone() }));
                if mixed {
                    field = field.placeholder(words.multiple.clone());
                }
                if let Some(typed) = field.show(ui).events.committed() {
                    edit = Some(Edit::Language { language: language.clone(), text: typed.clone() });
                }
                if alt {
                    let minus = icons::button("minus").label(words.remove_language.clone()).tooltip(words.remove_language.clone());
                    if minus.id_salt((name, "remove", at)).show(ui).clicked() {
                        edit = Some(Edit::RemoveLanguage(language.clone()));
                    }
                } else if let Some(added) = add_language(ui, (name, at), next_free.as_deref(), words) {
                    edit = Some(added);
                }
            });
        }
        if entries.is_empty()
            && let Some(added) = add_language(ui, (name, 0), next_free.as_deref(), words)
        {
            edit = Some(added);
        }
    });
    edit
}

/// The plus button that adds the language `free`, disabled when the field has every language.
fn add_language(ui: &mut Ui, salt: (&str, usize), free: Option<&str>, words: &FontInfoWords) -> Option<Edit> {
    let plus = icons::button("plus").label(words.add_language.clone()).tooltip(words.add_language.clone());
    let clicked = plus.enabled(free.is_some()).id_salt((salt, "add")).show(ui).clicked();
    free.filter(|_| clicked).map(|free| Edit::AddLanguage(free.to_string()))
}
