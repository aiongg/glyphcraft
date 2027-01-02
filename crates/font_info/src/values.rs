//! Entries whose value is more than a field: ticks (`fsType`), ten menus (`panose`), a table (`meta Table`), a place on the
//! axes (`Virtual Master`) or a mapping of an export. The row says the value in words; *Edit…* opens its fields beside it.

use std::collections::HashMap;
use std::rc::Rc;

use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
use craft::ui::popover::Popover;
use egui::{Pos2, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, check, icon_button, longer, pick, words};
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Label, Look, Value, all_own, fill, gap, json, ours, own, size, t, told, told_as};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::{Line, Num, SEVERAL};

use crate::character_list::CharacterList;
use crate::entries::CHARACTER_LIST;
use crate::masters::rounded;
use crate::palettes::{self, Palettes};
use crate::sheet::{Hand, Row, with};

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 320.0;
pub const EDIT: f32 = 72.0;
const EDIT_WORDS: &str = "Edit…";
const NUMBER: f32 = 76.0;
/// A name in a table with more columns.
const NARROW: f32 = 120.0;
/// The sizes a new row of `gasp Table` starts with: the first that isn't there yet.
const SIZES: [u32; 6] = [65535, 8, 16, 20, 50, 100];
const LABEL: f32 = 130.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bits,
    Panose,
    Records,
    Place,
    Mapping,
    /// The dialog of the whole font.
    Mappings,
}

fn kind_of(entry: Row<'_>, about: &Value) -> Option<Kind> {
    if entry.editor_kind() != "dialog" {
        return None;
    }
    Some(match entry.editor("dialog")?.as_str()? {
        "os2Bits" => Kind::Bits,
        "panose" => Kind::Panose,
        "records" | "ttfStems" | "ttfZones" => Kind::Records,
        "virtualMaster" => Kind::Place,
        "axisMappings" if about.get("scope").and_then(Value::as_str) == Some("font") => Kind::Mappings,
        "axisMappings" => Kind::Mapping,
        _ => return None,
    })
}

type Id = (String, u64);

/// The entries of one page: what the engine says of their values, and the one whose fields are open.
#[derive(Default)]
pub struct Values {
    told: HashMap<Id, Asked>,
    palettes: Palettes,
    pub list: CharacterList,
    open: Option<(Id, Pos2)>,
}

impl Values {
    pub fn close(&mut self) {
        self.open = None;
        self.list.close();
    }

    /// The value in words and its button; `false` for an entry that has no fields here.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, about: &Rc<Value>, entry: Row<'_>) -> bool {
        if entry.key() == palettes::ENTRY {
            self.palettes.show(ui, cx, hand, about);
            return true;
        }
        if entry.key() == CHARACTER_LIST && self.list.show(ui, cx, hand, about, entry) {
            return true;
        }
        let (Some(kind), Some(font)) = (kind_of(entry, about), cx.font()) else { return false };
        let id = (entry.key().to_owned(), entry.occurrence());
        let shown = entry.value();
        let editor = matches!(kind, Kind::Bits | Kind::Panose | Kind::Records).then(|| {
            let ask = json!({"name": entry.key(), "value": shown.cloned().unwrap_or(Value::Null)});
            self.told.entry(id.clone()).or_default().get(ui, cx, "font.customParameters.editor", &ask)
        });
        let editor = editor.flatten();
        let mut open = false;
        ui.horizontal(|ui| {
            let button_wide = EDIT + longer(ui, &[EDIT_WORDS.into()]);
            let width = (ui.available_width() - button_wide - gap::s()).max(1.0);
            let (place, response) = ui.allocate_exact_size(vec2(width, size::control()), Sense::hover());
            let text = if shown.is_none() { t(SEVERAL).to_owned() } else { in_words(kind, font, shown.unwrap_or(&Value::Null), editor.as_deref()) };
            let ink = Look::of(ui).text;
            words(ui, place, own(&text), ink);
            if ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(size::WORDS), ink).size().x > place.width() {
                response.on_hover_text(text);
            }
            open = button(ui, EDIT_WORDS);
        });
        if open && kind == Kind::Mappings {
            cx.open("23.4.1");
        } else if open {
            let at = ui.input(|input| input.pointer.latest_pos()).unwrap_or_else(|| ui.max_rect().center());
            self.open = Some((id.clone(), at));
        }
        let Some((_, at)) = self.open.as_ref().filter(|(of, _)| *of == id) else { return true };
        let mut stays = true;
        let _ = Popover::new(entry.title().shown().to_owned(), Bind::bound(&mut stays)).at_point(*at).id_salt(id).show(ui, |ui, _| {
            ui.set_width(WIDTH);
            ScrollArea::vertical().max_height(HEIGHT).show(ui, |ui| {
                ui.set_width(WIDTH);
                let change = match kind {
                    Kind::Place => place(ui, font, shown),
                    Kind::Mapping => mapping(ui, font, shown),
                    _ => editor.as_deref().and_then(|editor| fields(ui, editor)).map(Change::Read),
                };
                if let Some(change) = change {
                    store(cx, hand, about, entry, change);
                }
            });
        });
        if !stays {
            self.open = None;
        }
        true
    }
}

/// What a person changed: the value itself, or what the fields say, for the engine to make a value of.
#[derive(Clone)]
enum Change {
    Value(Value),
    Read(Value),
}

fn store(cx: &Cx<'_>, hand: &Hand, about: &Rc<Value>, entry: Row<'_>, change: Change) {
    let (about, name) = (Rc::clone(about), entry.key().to_owned());
    let of = json!({"kind": "param", "key": entry.key(), "occurrence": entry.occurrence()});
    hand.work(cx, move |session| {
        let say = |e| glyphcraft_kit::plain(&e);
        let value = match change {
            Change::Value(value) => value,
            Change::Read(state) => {
                let answer = session.query("font.customParameters.encode", &with(&state, &[("name", json!(name))])).map_err(say)?;
                if let Some(why) = answer.get("error").and_then(Value::as_str) {
                    return Err(format!("{name}: {why}."));
                }
                answer.get("value").cloned().unwrap_or_default()
            }
        };
        let edit = json!({"kind": "value", "value": value});
        session.execute("font.info.editRow", &with(&about, &[("row", of), ("edit", edit)])).map(|_| ()).map_err(say)
    });
}

fn items<'a>(of: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
    of.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn text<'a>(of: &'a Value, key: &str) -> &'a str {
    of.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn ticked(entry: &Value) -> bool {
    entry.get("checked").and_then(Value::as_bool).unwrap_or(false)
}

/// A name of the app that begins with its number, such as `932 JIS/Japan`. The catalogs have the name alone.
fn numbered(label: &str) -> String {
    match label.split_once(' ').filter(|(number, _)| number.bytes().all(|digit| digit.is_ascii_digit())) {
        Some((number, name)) => format!("{number} {}", ours(name)),
        // The catalogs have some of these as messages.
        None => told(label),
    }
}

/// The value as it shows.
fn in_words(kind: Kind, font: &Font, value: &Value, editor: Option<&Value>) -> String {
    let all: Vec<String> = match (kind, editor) {
        (Kind::Bits, Some(editor)) => items(editor, "entries").filter(|entry| ticked(entry)).map(|entry| numbered(text(entry, "label"))).collect(),
        (Kind::Panose, Some(editor)) => {
            return items(editor, "digits").filter_map(|digit| Some(digit.get("value")?.to_string())).collect::<Vec<_>>().join(" ");
        }
        (Kind::Records, Some(editor)) if text(editor, "table") == "gasp" => {
            items(editor, "rows").map(|row| fill!("Up to {size}", size = cell(row, "size")).shown().to_owned()).collect()
        }
        (Kind::Records, Some(editor)) if matches!(text(editor, "table"), "stems" | "zones") => {
            items(editor, "rows").map(|row| cell(row, "name")).collect()
        }
        (Kind::Records, Some(editor)) => items(editor, "rows").map(|row| format!("{}: {}", cell(row, "tag"), cell(row, "data"))).collect(),
        (Kind::Place, _) => places(value).into_iter().map(|(axis, number)| format!("{axis} {number}")).collect(),
        (Kind::Mapping | Kind::Mappings, _) => {
            let tags = value.as_object().into_iter().flatten().map(|(tag, _)| tag);
            tags.map(|tag| font.axes.iter().find(|axis| axis.tag == *tag).map_or_else(|| tag.clone(), |axis| axis.name.clone())).collect()
        }
        (_, None) => return String::new(),
    };
    if all.is_empty() { t("None").to_owned() } else { all.join(", ") }
}

/// The fields of what the engine describes; gives what they say after a change.
fn fields(ui: &mut Ui, editor: &Value) -> Option<Value> {
    match text(editor, "kind") {
        "bits" => {
            let kept = editor.get("kept").cloned().unwrap_or_default();
            let on: Vec<&Value> = items(editor, "entries").filter(|entry| ticked(entry)).filter_map(|entry| entry.get("value")).collect();
            let mut changed = None;
            for entry in items(editor, "entries") {
                if let Some(now) = check(ui, own(numbered(text(entry, "label"))), ticked(entry)) {
                    changed = Some(json!({"checked": on, "kept": kept, "toggle": {"value": entry.get("value"), "checked": now}}));
                }
            }
            changed
        }
        "panose" => {
            let mut digits: Vec<u64> = items(editor, "digits").map(|digit| digit.get("value").and_then(Value::as_u64).unwrap_or(0)).collect();
            let mut changed = false;
            for (at, digit) in items(editor, "digits").enumerate() {
                let choices: Vec<String> = items(digit, "choices").map(|choice| numbered(text(choice, "label"))).collect();
                // Some are called `Digit 3`.
                let label = told_as(text(digit, "label"));
                let now = digits.get(at).copied().unwrap_or(0) as usize;
                line(ui, at, &label, |ui| {
                    if let (Some(chosen), Some(digit)) = (pick(ui, &label, now, &all_own(&choices), 260.0), digits.get_mut(at)) {
                        (*digit, changed) = (chosen as u64, true);
                    }
                });
            }
            changed.then(|| json!({"digits": digits}))
        }
        _ => table(ui, editor),
    }
}

fn cell(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn table(ui: &mut Ui, editor: &Value) -> Option<Value> {
    let mut rows: Vec<Value> = items(editor, "rows").cloned().collect();
    let flags = items(editor, "columns").any(|column| text(column, "kind") == "flag");
    let (mut changed, mut gone) = (false, None);
    for (at, row) in rows.iter_mut().enumerate() {
        ui.push_id(at, |ui| {
            let mut draw = |ui: &mut Ui| {
                for column in items(editor, "columns") {
                    let (key, label) = (text(column, "key"), ours(text(column, "label")));
                    let now = cell(row, key);
                    let new = match text(column, "kind") {
                        "flag" => check(ui, &label, now == "true").map(|on| json!(on)),
                        "menu" => {
                            let choices: Vec<String> = items(column, "choices").filter_map(|choice| Some(choice.as_str()?.to_owned())).collect();
                            let at = choices.iter().position(|choice| *choice == now).unwrap_or(0);
                            pick(ui, &label, at, &all_own(&choices), 90.0).and_then(|at| choices.get(at).map(|choice| json!(choice)))
                        }
                        "number" => {
                            let wide = 64.0 + longer(ui, std::slice::from_ref(&label));
                            let (place, _) = ui.allocate_exact_size(vec2(wide, size::control()), Sense::hover());
                            words(ui, place, &label, Look::of(ui).quiet);
                            Num::new(&label, now.parse().unwrap_or(0.0)).show(ui, NUMBER).map(|number| json!(number.round() as i64))
                        }
                        _ => {
                            let narrow = column.get("narrow").and_then(Value::as_bool) == Some(true);
                            let width = if narrow { NARROW } else { (ui.available_width() - size::control() - gap::s()).max(80.0) };
                            Line::new(&label, Some(&now)).gray(&label).show(ui, width).map(|text| json!(text))
                        }
                    };
                    if let (Some(new), Some(row)) = (new, row.as_object_mut()) {
                        row.insert(key.to_owned(), new);
                        changed = true;
                    }
                }
                if icon_button(ui, "minus", "Remove", true) {
                    gone = Some(at);
                }
            };
            if flags {
                ui.horizontal_wrapped(&mut draw)
            } else {
                ui.horizontal(&mut draw)
            };
        });
    }
    if let Some(at) = gone.filter(|at| *at < rows.len()) {
        rows.remove(at);
        changed = true;
    }
    if icon_button(ui, "plus", "Add", true) {
        let mut blank = editor.get("blank").cloned().unwrap_or_default();
        if let Some(row) = blank.as_object_mut().filter(|_| text(editor, "table") == "gasp") {
            let free = SIZES.iter().map(u32::to_string).find(|size| !rows.iter().any(|row| cell(row, "size") == *size));
            row.insert("size".to_owned(), json!(free.unwrap_or_default()));
        }
        rows.push(blank);
        changed = true;
    }
    changed.then(|| json!({"rows": rows}))
}

/// The number on each axis a `Virtual Master` names.
fn places(value: &Value) -> Vec<(&str, f64)> {
    let all = value.as_array().map(Vec::as_slice).unwrap_or_default();
    all.iter().filter_map(|place| Some((place.get("Axis")?.as_str()?, place.get("Location").and_then(crate::sheet::as_number)?))).collect()
}

fn place(ui: &mut Ui, font: &Font, shown: Option<&Value>) -> Option<Change> {
    let now = shown.map(places).unwrap_or_default();
    let mut changed = None;
    for axis in font.axes.iter() {
        let number = now.iter().find(|(name, _)| *name == axis.name).map(|(_, number)| *number);
        line(ui, axis.id, own(&axis.name), |ui| {
            if let Some(new) = Num::maybe(own(&axis.name), number).entered(ui, NUMBER) {
                let others = font.axes.iter().filter_map(|other| {
                    let number = if other.id == axis.id { new } else { now.iter().find(|(name, _)| *name == other.name).map(|(_, number)| *number) };
                    Some(json!({"Axis": other.name, "Location": number?}))
                });
                changed = Some(Change::Value(others.collect()));
            }
        });
    }
    changed
}

/// Pairs of numbers for each axis: what users see, and the number inside the font.
fn mapping(ui: &mut Ui, font: &Font, shown: Option<&Value>) -> Option<Change> {
    let mut all = shown.and_then(Value::as_object).cloned().unwrap_or_default();
    let mut changed = false;
    let column = NUMBER + longer(ui, &["Internal".into(), "External".into()]);
    for (at, axis) in font.axes.iter().enumerate() {
        ui.push_id(axis.id, |ui| {
            let mut pairs: Vec<(f64, f64)> = all
                .get(&axis.tag)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(seen, inside)| Some((seen.parse().ok()?, crate::sheet::as_number(inside)?)))
                .collect();
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut gone, mut touched) = (None, false);
            line(ui, "head", own(&axis.name), |ui| {
                for name in ["Internal", "External"] {
                    let (place, _) = ui.allocate_exact_size(vec2(column, size::control()), Sense::hover());
                    words(ui, place, name, Look::of(ui).quiet);
                }
                if icon_button(ui, "plus", "Add a point", true) {
                    if let Some((seen, inside)) = pairs.last().copied() {
                        pairs.push((seen + 100.0, inside + 100.0));
                    } else {
                        // The two ends as the font has them.
                        let ends = font.masters.iter().map(|master| master.location.design(&font.axes, at));
                        let (low, high) = ends.fold((f64::MAX, f64::MIN), |(low, high), end| (low.min(end), high.max(end)));
                        let seen = axes::mapping(font, at);
                        let mut both = vec![low, high];
                        both.dedup();
                        pairs.extend(both.into_iter().filter(|end| end.is_finite()).map(|end| (rounded(seen.to_user(end)), end)));
                    }
                    touched = true;
                }
            });
            for (row, (seen, inside)) in pairs.iter_mut().enumerate() {
                line(ui, row, "", |ui| {
                    for (name, number) in [("Internal", inside), ("External", seen)] {
                        if let Some(new) = Num::new(name, *number).show(ui, column) {
                            (*number, touched) = (new, true);
                        }
                    }
                    if icon_button(ui, "minus", "Remove", true) {
                        gone = Some(row);
                    }
                });
            }
            if let Some(row) = gone.filter(|row| *row < pairs.len()) {
                pairs.remove(row);
                touched = true;
            }
            if touched {
                changed = true;
                if pairs.is_empty() {
                    all.remove(&axis.tag);
                } else {
                    all.insert(axis.tag.clone(), Value::Object(pairs.iter().map(|(seen, inside)| (seen.to_string(), json!(inside))).collect()));
                }
            }
        });
    }
    changed.then(|| Change::Value(Value::Object(all)))
}

fn line<'l>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, name: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui)) {
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::s();
            let (place, _) = ui.allocate_exact_size(vec2(LABEL, size::control()), Sense::hover());
            words(ui, place, name, Look::of(ui).quiet);
            add(ui);
        });
    });
}
