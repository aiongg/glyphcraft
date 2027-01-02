//! 22.1.7 Parameters: the rare entries of the whole font, a row each with a box, its name, its value and −. Entries of one
//! line or one small letter stand together in a row, which shows them with the letters of the font.

use egui::{Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{check_box, icon_control, longer, words};
use glyphcraft_kit::engine::model::axes;
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::message::sign_at;
use glyphcraft_kit::{Cx, Label, Look, Value, Way, gap, json, ours, own, size, t, way};
use glyphcraft_widgets::blocks::FindHere;
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::finder::Choice;
use glyphcraft_widgets::{Answer, Asked};

use crate::entries;
use crate::exports::is_static;
use crate::page::{self, Word};
use crate::sheet::{Hand, Row, Sheet, as_number, batch, tell, with};

/// The column of the names.
const NAME: f32 = 170.0;
const ROW: f32 = 36.0;
const NUMBER: f32 = 64.0;
const SMALL_NUMBER: f32 = 48.0;

/// Entries that are settings of the font: they are there while they are on.
const SWITCHES: &[(&str, &str, &str)] = &[
    ("useCustomNaming", "Use Custom Naming", "Glyphs keep the names you give them. Without it the app gives every glyph its usual name."),
    ("disableAutomaticAlignment", "Disable Automatic Alignment", "Parts of accented letters stay where you put them, in the whole font."),
];

/// Entries shown in one row: its name, and for each entry the word at its field and what it begins with, in parts of the em.
type Group = (&'static str, &'static [(&'static str, &'static str, f64)]);
const GROUPS: &[Group] = &[
    ("Underline", &[("underlinePosition", "Position", -0.1), ("underlineThickness", "Thickness", 0.05)]),
    ("Strikeout", &[("strikeoutPosition", "Position", 0.3), ("strikeoutSize", "Thickness", 0.05)]),
    (
        "Superscript",
        &[
            ("superscriptXSize", "X Size", 0.65),
            ("superscriptYSize", "Y Size", 0.6),
            ("superscriptXOffset", "X", 0.0),
            ("superscriptYOffset", "Y", 0.35),
        ],
    ),
    (
        "Subscript",
        &[("subscriptXSize", "X Size", 0.65), ("subscriptYSize", "Y Size", 0.6), ("subscriptXOffset", "X", 0.0), ("subscriptYOffset", "Y", 0.075)],
    ),
];

fn group_says(name: &str) -> &'static str {
    match name {
        "Underline" => "The line under underlined text: where it lies and how thick it is.",
        "Strikeout" => "The line through struck-out text: where it lies and how thick it is.",
        "Superscript" => "Size and place of raised letters that a program makes from the usual ones.",
        "Subscript" => "Size and place of lowered letters that a program makes from the usual ones.",
        _ => "",
    }
}

fn group_of(key: &str) -> Option<&'static Group> {
    GROUPS.iter().find(|(_, members)| members.iter().any(|(member, ..)| *member == key))
}

pub struct Parameters {
    sheet: Sheet,
    settings: Asked,
    described: Asked,
    find: FindHere,
    /// The entry just added, and how many of its name there were: the list scrolls to it once it is there.
    added: Option<(String, usize)>,
}

impl Parameters {
    pub fn new() -> Parameters {
        Parameters {
            sheet: Sheet::new("font").without_focus(),
            settings: Asked::default(),
            described: Asked::default(),
            find: FindHere::default(),
            added: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(answer) = self.sheet.answer(ui, cx, None) else { return };
        let settings = self.settings.get(ui, cx, "font.settings.get", &json!({}));
        let on = |key: &str| settings.as_ref().and_then(|all| all.get(key)?.as_bool()).unwrap_or(false);
        let mut plus = None;
        page::heading(ui, "Parameters", |ui| {
            let button = icon_control(ui, "plus", "Add a parameter", true);
            if button.clicked() {
                plus = Some(button.response.rect);
            }
        });
        if let Some(button) = plus {
            self.find.open(button);
        }
        let entries = Row::all(&answer, "params");
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut drawn: Vec<&str> = Vec::new();
        // The default master is chosen on the page of a variable font, while the font has one.
        let varies = cx.font().is_some_and(|font| font.instances.iter().any(|one| !is_static(one)));
        let elsewhere = |entry: &Row<'_>| varies && entry.key() == axes::ORIGIN;
        let wide = name_width(ui, entries.iter().copied().map(Row::label));
        for &entry in entries.iter().filter(|entry| !elsewhere(entry)) {
            let added = self.added.as_ref().is_some_and(|(key, before)| entry.key() == key && entry.occurrence() == *before as u64);
            let top = ui.cursor().top();
            match group_of(entry.key()).filter(|_| entry.occurrence() == 0) {
                Some(&(name, members)) => {
                    if !drawn.contains(&name) {
                        drawn.push(name);
                        self.group(ui, cx, hand, &answer, name, members, &entries);
                    }
                }
                None => {
                    entry_line(&mut self.sheet, ui, cx, hand, &answer, entry, wide);
                    if entry.key() == entries::CHARACTER_LIST && entry.occurrence() == 0 && entry.is("enabled") {
                        self.sheet.hint_values(ui, cx, hand, wide);
                    }
                }
            }
            if added {
                let rows = Rect::from_min_max(pos2(ui.min_rect().left(), top), pos2(ui.min_rect().right(), ui.cursor().top()));
                ui.scroll_to_rect(rows, Some(egui::Align::Center));
                self.added = None;
            }
        }
        let names: Vec<Label<'_>> = SWITCHES.iter().map(|(_, name, _)| Label::from(*name)).collect();
        let column = NAME + longer(ui, &names);
        for &(key, name, what) in SWITCHES.iter().filter(|(key, ..)| on(key)) {
            ui.push_id(key, |ui| {
                line(ui, size::control(), |ui| {
                    let mut off = check_box(ui, name, true) == Some(false);
                    let (place, response) = ui.allocate_exact_size(vec2(column, size::control()), Sense::hover());
                    words(ui, place, name, Look::of(ui).text);
                    response.on_hover_text(t(what));
                    ui.add_space((ui.available_width() - size::control()).max(0.0));
                    off |= remove(ui);
                    if off {
                        hand.run(cx, "font.settings.set", json!({key: false}));
                    }
                });
            });
        }
        self.sheet.clipboard(ui, cx, hand, &answer.asked);
        self.search(ui, cx, hand, &answer, &entries, &on);
    }

    #[expect(clippy::too_many_arguments, reason = "the answer and the group")]
    fn group(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        hand: &Hand,
        answer: &Answer,
        name: &'static str,
        members: &[(&str, &'static str, f64)],
        entries: &[Row<'_>],
    ) {
        let rows: Vec<(&'static str, Row<'_>)> = members
            .iter()
            .filter_map(|(key, word, _)| entries.iter().find(|row| row.key() == *key && row.occurrence() == 0).map(|row| (*word, *row)))
            .collect();
        let on = rows.iter().all(|(_, row)| row.is("enabled"));
        let mut all: Vec<(Row<'_>, Value)> = Vec::new();
        ui.push_id(name, |ui| {
            line(ui, size::control(), |ui| {
                if let Some(now) = check_box(ui, glyphcraft_kit::fill!("Use {name}", name = Label::from(name)), on) {
                    all = rows.iter().map(|(_, row)| (*row, json!({"kind": "enabled", "value": now}))).collect();
                }
                let (place, _) = ui.allocate_exact_size(vec2(NAME, size::control()), Sense::hover());
                words(ui, place, name, if on { Look::of(ui).text } else { Look::of(ui).quiet });
                for (word, row) in &rows {
                    // Four numbers need their words; two are a position and a thickness, which the letters show.
                    if rows.len() > 2 {
                        let font = egui::FontId::proportional(size::WORDS);
                        let wide = ui.painter().layout_no_wrap(t(word).to_owned(), font, Look::of(ui).text).size().x.ceil();
                        let (place, _) = ui.allocate_exact_size(vec2(wide, size::control()), Sense::hover());
                        words(ui, place, *word, Look::of(ui).text);
                    }
                    let field = own(format!("{} {}", t(name), t(word)));
                    if let Some(number) = Num::new(&field, row.value().and_then(as_number).unwrap_or(0.0))
                        .tip(&field)
                        .show(ui, if rows.len() > 2 { SMALL_NUMBER } else { NUMBER })
                    {
                        all.push((*row, json!({"kind": "value", "value": number})));
                    }
                }
                if ui.available_width() > 90.0 {
                    let (place, _) = ui.allocate_exact_size(vec2(80.0, size::control()), Sense::hover());
                    picture(ui, cx, name, &|key| entries.iter().find(|row| row.key() == key).and_then(|row| row.value().and_then(as_number)), place);
                }
                ui.add_space((ui.available_width() - size::control()).max(0.0));
                if remove(ui) {
                    all = rows.iter().map(|(_, row)| (*row, json!({"kind": "remove"}))).collect();
                }
            });
            tell(ui, rows.iter().flat_map(|(_, row)| row.sentences()));
        });
        if all.is_empty() {
            return;
        }
        let steps: Vec<(&'static str, Value)> = all
            .into_iter()
            .map(|(row, edit)| {
                let of = json!({"kind": "param", "key": row.key(), "occurrence": row.occurrence()});
                ("font.info.editRow", with(&answer.asked, &[("row", of), ("edit", edit)]))
            })
            .collect();
        let label = format!("Change {name}");
        hand.work(cx, move |session| batch(session, &label, steps));
    }

    /// The search under the + of the heading.
    fn search(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, entries: &[Row<'_>], on: &dyn Fn(&str) -> bool) {
        let described = self.described.get(ui, cx, "font.customParameters.describe", &json!({"scope": "font"}));
        let mut choices: Vec<Choice> = Vec::new();
        for &(name, members) in GROUPS {
            if members.iter().any(|(key, ..)| !entries.iter().any(|row| row.key() == *key)) {
                let also: Vec<&str> = members.iter().map(|(key, ..)| *key).collect();
                choices.push(Choice {
                    key: format!("group:{name}"),
                    name: t(name).to_owned(),
                    also: format!("{name} {}", also.join(" ")),
                    what: t(group_says(name)).to_owned(),
                });
            }
        }
        choices.extend(SWITCHES.iter().filter(|(key, ..)| !on(key)).map(|(key, name, what)| Choice {
            key: format!("switch:{key}"),
            name: t(name).to_owned(),
            also: (*name).to_owned(),
            what: t(what).to_owned(),
        }));
        choices.extend(
            entries::entries(described.as_deref())
                .into_iter()
                .filter(|choice| choice.key.split_once(':').is_none_or(|(_, key)| group_of(key).is_none())),
        );
        let picture = |ui: &Ui, key: &str, place: Rect| {
            if let Some(("group", name)) = key.split_once(':') {
                picture(ui, cx, name, &|_| None, place);
            }
        };
        let Some(taken) = self.find.show(ui, "Add a parameter", &choices, &picture) else { return };
        let Some((kind, key)) = taken.split_once(':') else { return };
        match kind {
            "switch" => hand.run(cx, "font.settings.set", json!({key: true})),
            "group" => {
                let upm = cx.font().map_or(1000.0, |font| f64::from(font.units_per_em));
                let Some(&(name, members)) = GROUPS.iter().find(|(name, _)| *name == key) else { return };
                let steps: Vec<(&'static str, Value)> = members
                    .iter()
                    .filter(|(key, ..)| !entries.iter().any(|row| row.key() == *key))
                    .map(|(key, _, part)| {
                        ("font.customParameters.add", with(&answer.asked, &[("name", json!(key)), ("value", json!((part * upm).round() as i64))]))
                    })
                    .collect();
                self.added = members.first().map(|(key, ..)| ((*key).to_owned(), 0));
                let label = format!("Add {name}");
                hand.work(cx, move |session| batch(session, &label, steps));
            }
            _ => {
                let mut more = vec![("name", json!(key))];
                more.extend(entries::first_value(key).map(|value| ("value", value)));
                self.added = Some((key.to_owned(), entries.iter().filter(|row| row.key() == key).count()));
                self.sheet.focus(key);
                hand.run(cx, "font.customParameters.add", with(&answer.asked, &more));
            }
        }
    }
}

/// A row with a line under it.
pub fn line(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    let bottom = bare_line(ui, height, add);
    ui.painter().hline(ui.max_rect().x_range(), bottom, Look::of(ui).rule());
}

/// A row of the same height without the line; gives where it ends.
pub fn bare_line(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) -> f32 {
    ui.add_space((size::row(ROW) - height) / 2.0);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), way::from_start(egui::Align::Min), |ui| {
        ui.set_min_height(height);
        ui.spacing_mut().item_spacing.x = gap::s();
        add(ui);
    });
    let bottom = ui.min_rect().bottom() + (size::row(ROW) - height) / 2.0;
    ui.add_space((size::row(ROW) - height) / 2.0);
    bottom
}

fn remove(ui: &mut Ui) -> bool {
    glyphcraft_kit::controls::icon_button(ui, "minus", "Remove", true)
}

/// The number on each axis of a `Virtual Master`, a field each.
fn virtual_master(ui: &mut Ui, cx: &Cx<'_>, entry: Row<'_>, edits: &mut Vec<Value>) -> bool {
    if entry.editor("dialog").and_then(Value::as_str) != Some("virtualMaster") {
        return false;
    }
    let Some(font) = cx.font() else { return false };
    let now: Vec<(&str, f64)> = entry
        .value()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|place| Some((place.get("Axis")?.as_str()?, place.get("Location").and_then(as_number)?)))
        .collect();
    let number_of = |name: &str| now.iter().find(|(other, _)| *other == name).map(|(_, number)| *number);
    ui.horizontal_wrapped(|ui| {
        for axis in font.axes.iter() {
            ui.label(egui::RichText::new(&axis.name).size(size::WORDS).color(Look::of(ui).text));
            if let Some(new) = Num::maybe(own(&axis.name), number_of(&axis.name)).entered(ui, NUMBER) {
                let places = font.axes.iter().filter_map(|other| {
                    let number = if other.id == axis.id { new } else { number_of(&other.name) };
                    Some(json!({"Axis": other.name, "Location": number?}))
                });
                edits.push(json!({"kind": "value", "value": places.collect::<Vec<Value>>()}));
            }
        }
    });
    true
}

/// A line under or through a word, or a small figure beside a capital, with the letters of the font and the numbers of the
/// entries; `number` gives one, and without it the usual one counts.
fn picture(ui: &Ui, cx: &Cx<'_>, group: &str, number: &dyn Fn(&str) -> Option<f64>, place: Rect) {
    let Some(doc) = cx.doc() else { return };
    let Some(master) = page::main_master(&doc.font).map(|master| master.id.as_str()) else { return };
    let Some(&(_, members)) = GROUPS.iter().find(|(name, _)| *name == group) else { return };
    let upm = f64::from(doc.font.units_per_em.max(1));
    let of = |at: usize| members.get(at).map_or(0.0, |(key, _, part)| number(key).unwrap_or(part * upm));
    let em = 18.0;
    let scale = em / upm as f32;
    let ink = Look::of(ui).text;
    let base = pos2(place.left(), place.center().y + em * 0.28);
    let painter = ui.painter().with_clip_rect(ui.painter().clip_rect().intersect(place.expand2(vec2(0.0, gap::s()))));
    if matches!(group, "Underline" | "Strikeout") {
        let word = Word::set(&doc.font, master, "Hamburg");
        word.paint(&painter, cx, doc, master, base, scale, ink);
        let (position, thickness) = (of(0) as f32 * scale, (of(1) as f32 * scale).abs().max(0.5));
        let line = Rect::from_min_size(pos2(base.x, base.y - position), vec2(word.width as f32 * scale, thickness));
        painter.rect_filled(line, 0.0, ink);
    } else {
        let capital = Word::set(&doc.font, master, "H");
        capital.paint(&painter, cx, doc, master, base, scale, ink);
        let Some(two) = doc.font.encoded_glyph(u32::from('2')) else { return };
        let Some(path) = cx.letters.outline(doc, &two.name, master) else { return };
        let down = if group == "Subscript" { -1.0 } else { 1.0 };
        let at = pos2(base.x + (capital.width as f32 + of(2) as f32) * scale, base.y - down * of(3) as f32 * scale);
        fill(&painter, &path, at, scale * (of(1) / upm) as f32, ink);
    }
}

/// The column of the names, which are texts of the app in English: as wide as the longest of them, while more than half stays for the values.
pub fn name_width<'a>(ui: &Ui, names: impl Iterator<Item = &'a str>) -> f32 {
    let font = egui::FontId::proportional(size::WORDS);
    let wide = names.map(|name| ui.painter().layout_no_wrap(ours(name).shown().to_owned(), font.clone(), Look::of(ui).text).size().x.ceil());
    let longest = wide.fold(0.0_f32, f32::max) + size::control();
    longest.clamp(NAME, (ui.available_width() * 0.48).max(NAME))
}

/// An entry in a row of its own: a box, its name, its value and −. The page Masters shows the entries of a master so.
pub fn entry_line(sheet: &mut Sheet, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, entry: Row<'_>, name: f32) {
    let on = entry.is("enabled");
    let label = entry.title();
    let mut edits: Vec<Value> = Vec::new();
    ui.push_id((entry.key(), entry.occurrence()), |ui| {
        line(ui, size::control(), |ui| {
            if let Some(now) = check_box(ui, glyphcraft_kit::fill!("Use {label}", label), on) {
                edits.push(json!({"kind": "enabled", "value": now}));
            }
            let (place, response) = ui.allocate_exact_size(vec2(name, size::control()), Sense::hover());
            let known = !entry.is("unknown");
            let mut named = place;
            if !known {
                let way = Way::of(place);
                let (before, sign) = place.split_left_right_at_x(place.right() - size::control());
                let sign = way.rect(sign);
                named = way.rect(before);
                let under = ui.interact(sign, ui.scope_id().with("unknown"), Sense::hover());
                sign_at(ui, sign, under, "This entry is unknown. It is kept in the file and changes nothing in the export.");
            }
            words(ui, named, &label, if on && known { Look::of(ui).text } else { Look::of(ui).quiet });
            response.on_hover_text(label.shown());
            let width = (ui.available_width() - size::control() - gap::s()).max(1.0);
            ui.allocate_ui_with_layout(vec2(width, size::control()), way::layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = gap::xs();
                if !virtual_master(ui, cx, entry, &mut edits) {
                    edits.extend(sheet.value_of(ui, cx, hand, answer, entry));
                }
            });
            if entry.is("removable") && remove(ui) {
                edits.push(json!({"kind": "remove"}));
            }
        });
        tell(ui, entry.sentences());
    });
    for edit in edits {
        sheet.edit(cx, hand, &answer.asked, entry, &edit);
    }
}
