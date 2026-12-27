//! The filters an export runs: in order, each with its values, a switch, and the glyphs it is limited to.

use craft::ui::choice::Switch;
use craft::ui::contract::{Bind, Props as _, Show as _};
use egui::{Sense, Ui, vec2};
use glyphcraft_kit::controls::{check, icon_button, pick, words};
use glyphcraft_kit::menu::menu_row;
use glyphcraft_kit::{Cx, Look, gap, json, size};
use glyphcraft_pathops::filters::{self as known, Args, FilterString, Input, ParamKind, Value as Given};
use glyphcraft_widgets::Answer;
use glyphcraft_widgets::fields::{Line, Num};
use glyphcraft_widgets::form::row;
use glyphcraft_widgets::grip::Grips;

use crate::exports::Narrow;
use crate::masters::{cells, plus_menu};
use crate::sheet::{Hand, Row, Sheet, tell};

pub const FILTER: &str = "Filter";
/// A filter that runs before components become outlines.
pub const PRE_FILTER: &str = "PreFilter";

/// The filters that are commands of their own: the name an export has for them, the label, and what a new one says.
const COMMANDS: &[(&str, &str, &str)] = &[
    ("RemoveOverlap", "Remove Overlap", "RemoveOverlap;"),
    ("AddExtremes", "Add Extremes", "AddExtremes;"),
    ("Transformations", "Transformations", "Transformations;OffsetX:0;OffsetY:0;"),
];

/// What a filter is called in the menus.
fn label(name: &str) -> String {
    let command = COMMANDS.iter().find(|(known, ..)| known.eq_ignore_ascii_case(name)).map(|(_, label, _)| *label);
    known::find(name).map(known::Filter::label).or(command).unwrap_or(name).to_owned()
}

pub fn show(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, sheet: &Sheet, answer: &Answer, of: &glyphcraft_kit::Value, narrow: &mut Narrow) {
    let entries: Vec<Row<'_>> = Row::all(answer, "params").into_iter().filter(|entry| [FILTER, PRE_FILTER].contains(&entry.key())).collect();
    let single = of.as_array().is_some_and(|of| of.len() == 1);
    let mut add: Option<String> = None;
    let mut moved = None;
    plus_menu(
        ui,
        "Filters",
        entries.len(),
        "Add a filter",
        |ui| {
            for (_, label, start) in COMMANDS {
                if menu_row(ui, label, true) {
                    add = Some((*start).to_owned());
                }
            }
            for filter in known::registry().iter().filter(|filter| filter.has_string_form()) {
                if menu_row(ui, filter.label(), true) {
                    add = Some(FilterString::write(*filter, &Args::defaults(filter.params()), &[], &[]));
                }
            }
        },
        |ui| {
            let mut grips = Grips::default();
            for (at, entry) in entries.iter().enumerate() {
                ui.push_id(at, |ui| {
                    let edit = |edit| sheet.edit(cx, hand, &answer.asked, *entry, &edit);
                    let text = entry.value().and_then(glyphcraft_kit::Value::as_str);
                    let read = text.map(FilterString::parse);
                    cells(ui, |ui| {
                        if single && entries.len() > 1 {
                            grips.row(ui, "filter");
                        }
                        let on = entry.is("enabled");
                        let switch = Switch::new(Bind::given(on)).id_salt("on").tooltip(if on { "Switch off" } else { "Switch on" }).show(ui);
                        if let Some(on) = switch.events.committed() {
                            edit(json!({"kind": "enabled", "value": *on}));
                        }
                        let mut name = match &read {
                            Some(Ok(read)) => label(&read.name),
                            _ => "Filter".to_owned(),
                        };
                        if entry.key() == PRE_FILTER {
                            name.push_str(" (before components become outlines)");
                        }
                        let room = (ui.available_width() - 2.0 * (size::CONTROL + gap::S)).max(1.0);
                        let (place, _) = ui.allocate_exact_size(vec2(room, size::CONTROL), Sense::hover());
                        words(ui, place, &name, if on { Look::of(ui).text } else { Look::of(ui).quiet });
                        if icon_button(ui, "minus", "Remove this filter", true) {
                            edit(json!({"kind": "remove"}));
                        }
                    });
                    let written = match read {
                        Some(Ok(read)) => values(ui, &read, narrow, &format!("filter {of} {at}")),
                        _ => whole(ui, text),
                    };
                    if let Some(text) = written {
                        edit(json!({"kind": "value", "value": text}));
                    }
                    tell(ui, entry.sentences());
                    ui.add_space(gap::S);
                });
            }
            moved = grips.end(ui);
        },
    );
    if let Some(filter) = add {
        hand.run(cx, "font.customParameters.add", json!({"scope": "instance", "targets": of, "name": FILTER, "value": filter}));
    }
    if let (Some((from, to)), Some(target)) = (moved, of.get(0)) {
        move_filter(cx, hand, target.clone(), from, to);
    }
}

/// The fields of a filter the app knows; gives the filter as the font keeps it.
fn values(ui: &mut Ui, read: &FilterString, narrow: &mut Narrow, id: &str) -> Option<String> {
    let mut written = None;
    let filter = known::find(&read.name);
    if let Some((filter, args)) = filter.and_then(|filter| Some((filter, filter.read_items(&read.items).ok()?))) {
        let mut changed: Option<(&str, Input<'_>)> = None;
        for param in filter.params() {
            ui.push_id(param.key, |ui| {
                // A check box carries the name itself.
                let name = if matches!(param.kind, ParamKind::Bool) { "" } else { param.label };
                row(ui, name, |ui| match param.kind {
                    ParamKind::Number { min, max } => {
                        changed = Num::new(param.label, args.number(param.key))
                            .show(ui, 80.0)
                            .map(|v| (param.key, Input::Number(v.clamp(min, max))))
                            .or(changed);
                    }
                    ParamKind::Integer { min, max } => {
                        let whole = |v: f64| Input::Number(v.round().clamp(min as f64, max as f64));
                        changed = Num::new(param.label, args.number(param.key)).show(ui, 80.0).map(|v| (param.key, whole(v))).or(changed);
                    }
                    ParamKind::Bool => {
                        changed = check(ui, param.label, args.flag(param.key)).map(|on| (param.key, Input::Bool(on))).or(changed);
                    }
                    ParamKind::Choice(choices) => {
                        let now = choices.iter().position(|word| *word == args.word(param.key)).unwrap_or(0);
                        let names: Vec<String> = choices.iter().map(|word| (*word).to_owned()).collect();
                        let picked = pick(ui, param.label, now, &names, 160.0).and_then(|at| choices.get(at));
                        changed = picked.map(|word| (param.key, Input::Text(word))).or(changed);
                    }
                });
            });
        }
        if let Some((key, input)) = changed {
            let given = args.iter().filter_map(|(at, value)| {
                let kept = match value {
                    Given::Number(v) => Input::Number(v),
                    Given::Bool(on) => Input::Bool(on),
                    Given::Word(word) => Input::Text(word),
                    Given::SameAs(_) => return None,
                };
                Some((at, if at == key { input } else { kept }))
            });
            written = Args::new(filter.params(), given).ok().map(|args| FilterString::write(filter, &args, &read.include, &read.exclude));
        }
    } else if !read.items.is_empty() {
        let items: Vec<String> = read.items.iter().map(ToString::to_string).collect();
        let entered = row(ui, "Values", |ui| {
            let width = ui.available_width() - 2.0 * (size::CONTROL + gap::S);
            Line::new("Values", Some(&items.join("; "))).mono().show(ui, width)
        });
        written = entered.map(|text| {
            let bare = FilterString { items: Vec::new(), ..read.clone() }.to_string();
            // The name comes first, then the values, then the glyphs.
            let (name, glyphs) = bare.split_once(';').unwrap_or((&bare, ""));
            format!("{name};{};{glyphs}", text.trim().trim_end_matches(';'))
        });
    }
    let (which, names) = match (read.include.is_empty(), read.exclude.is_empty()) {
        (false, _) => (1, read.include.clone()),
        (_, false) => (2, read.exclude.clone()),
        _ => (0, Vec::new()),
    };
    let limited = narrow.show(ui, id, "Glyphs", which, Some(names)).map(|(which, names)| {
        let (include, exclude) = if which == 1 { (names, Vec::new()) } else { (Vec::new(), names) };
        FilterString { include, exclude, ..read.clone() }.to_string()
    });
    written.or(limited)
}

/// The text of a filter that can't be read, or that differs between the exports.
fn whole(ui: &mut Ui, text: Option<&str>) -> Option<String> {
    row(ui, "Values", |ui| {
        let width = ui.available_width() - 2.0 * (size::CONTROL + gap::S);
        Line::new("Values", text).mono().show(ui, width)
    })
}

/// Moves a filter to stand before another one. The places are counted among the filters, and the command counts all entries.
fn move_filter(cx: &Cx<'_>, hand: &Hand, target: glyphcraft_kit::Value, from: usize, to: usize) {
    hand.work(cx, move |session| {
        let all =
            session.query("font.customParameters.list", &json!({"scope": "instance", "target": target})).map_err(|e| glyphcraft_kit::plain(&e))?;
        let entries = all.get("parameters").and_then(glyphcraft_kit::Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let is_filter = |entry: &&glyphcraft_kit::Value| {
            entry.get("name").and_then(glyphcraft_kit::Value::as_str).is_some_and(|name| [FILTER, PRE_FILTER].contains(&name))
        };
        let rows: Vec<u64> = entries.iter().filter(is_filter).filter_map(|entry| entry.get("row")?.as_u64()).collect();
        let last = to >= rows.len();
        let (Some(row), Some(place)) = (rows.get(from).copied(), rows.get(if last { rows.len().saturating_sub(1) } else { to }).copied()) else {
            return Ok(());
        };
        let place = if place > row && !last { place.saturating_sub(1) } else { place };
        let moved = json!({"scope": "instance", "target": target, "row": row, "toIndex": place});
        session.execute("font.customParameters.move", &moved).map(|_| ()).map_err(|e| glyphcraft_kit::plain(&e))
    });
}
