//! 22.1.1 Font: names, version, axes, and what holds for the whole font.

use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::pickers::ComboBox;
use craft::ui::sections::Section;
use egui::{Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, check, icon_button, words};
use glyphcraft_kit::menu::{menu_button, menu_line, menu_row};
use glyphcraft_kit::message::sign;
use glyphcraft_kit::{Cx, Look, Value, gap, json, size};
use glyphcraft_widgets::fields::{Line, Num};
use glyphcraft_widgets::form::{row, section_plus};
use glyphcraft_widgets::grip::Grips;
use glyphcraft_widgets::side_list::order;
use glyphcraft_widgets::{Answer, Asked};

use crate::entries::{FAMILY_NAMES, NAMES};
use crate::masters::list_plus;
use crate::sheet::{Hand, Row, Sheet, batch, tell};

/// Entries that are settings of the font: they are there while they are on.
const SWITCHES: &[(&str, &str, &str)] = &[
    ("useCustomNaming", "Use Custom Naming", "Glyphs keep the names you give them. Without it the app gives every glyph its usual name."),
    ("disableAutomaticAlignment", "Disable Automatic Alignment", "Parts of accented letters stay where you put them, in the whole font."),
];

/// An axis the menu offers: its name, its tag, and the number every master and export gets on it.
type Usual = (&'static str, &'static str, f64);
const AXES: &[Usual] = &[
    ("Weight", "wght", 400.0),
    ("Width", "wdth", 100.0),
    ("Optical Size", "opsz", 12.0),
    ("Italic", "ital", 0.0),
    ("Slant", "slnt", 0.0),
    ("Grade", "GRAD", 0.0),
];
/// More axes, in the list of the name.
const MORE_AXES: &[&str] =
    &["Thick Stroke", "Thin Stroke", "Counter Width", "Uppercase Height", "Lowercase Height", "Ascender Height", "Descender Depth", "Figure Height"];

pub struct Font {
    sheet: Sheet,
    settings: Asked,
}

impl Font {
    pub fn new() -> Font {
        Font { sheet: Sheet::new("font"), settings: Asked::default() }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(answer) = self.sheet.answer(ui, cx, None) else { return };
        let settings = self.settings.get(ui, cx, "font.settings.get", &json!({}));
        let mut add = section_plus(ui, "General", "Add an entry", |ui| self.general(ui, cx, hand, &answer, settings.as_deref()));
        axes(ui, cx, hand);
        let entries = Row::all(&answer, "params");
        let on = |key: &str| settings.as_ref().and_then(|all| all.get(key)?.as_bool()).unwrap_or(false);
        if !entries.is_empty() {
            add |= list_plus(ui, "Custom Parameters", entries.len(), "Add an entry", |ui| {
                self.sheet.entries(ui, cx, hand, &answer, entries.iter().copied());
            });
        }
        if add {
            self.sheet.add_entry(ui);
        }
        let off: Vec<(&str, &str, &str)> = SWITCHES.iter().filter(|(key, ..)| !on(key)).copied().collect();
        if let Some(key) = self.sheet.finder(ui, cx, hand, &answer.asked, &off) {
            hand.run(cx, "font.settings.set", json!({key: true}));
        }
    }

    fn general(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, settings: Option<&Value>) {
        let field = |key: &str| Row::find(answer, "general", key);
        if let Some(family) = field("familyName") {
            self.sheet.field(ui, cx, hand, answer, "Family Name", family, Some(FAMILY_NAMES));
        }
        for name in NAMES.iter().filter_map(|key| field(key)) {
            self.sheet.field(ui, cx, hand, answer, name.label(), name, None);
        }
        let number = |key: &str| field(key).and_then(Row::value).and_then(Value::as_f64).unwrap_or(0.0);
        let set = |key: &str, value: Value| hand.run(cx, "font.info.set", json!({"scope": "font", "values": {key: value}}));
        let fixed = field("versionString").and_then(Row::value).and_then(Value::as_str).is_some_and(|text| !text.is_empty() && !text.contains('%'));
        row(ui, "Version", |ui| {
            if let Some(major) = Num::new("Version, before the point", number("versionMajor")).show(ui, 52.0) {
                set("versionMajor", json!(major.round() as i64));
            }
            let (place, _) = ui.allocate_exact_size(vec2(4.0, size::CONTROL), Sense::hover());
            words(ui, place, ".", Look::of(ui).text);
            if let Some(minor) = Num::new("Version, after the point", number("versionMinor")).digits(3).show(ui, 52.0) {
                set("versionMinor", json!(minor.round() as i64));
            }
            for (icon, tip, delta) in [("chevron-up", "Raise by one", 1), ("chevron-down", "Lower by one", -1)] {
                if icon_button(ui, icon, tip, delta > 0 || number("versionMinor") > 0.0) {
                    hand.run(cx, "font.info.stepVersion", json!({"delta": delta}));
                }
            }
            if fixed {
                sign(ui, "Apps show the Version String below. It doesn’t follow this number.");
            }
        });
        row(ui, "Creation Date", |ui| {
            let stored = field("date").and_then(Row::value).and_then(Value::as_str).unwrap_or_default();
            if let Some(text) = Line::new("Creation Date", Some(&short_date(stored))).gray("No date").show(ui, 160.0) {
                match long_date(&text) {
                    Some(date) => hand.run(cx, "font.info.updateDate", json!({"date": date})),
                    None => set("date", json!("")),
                }
            }
            if button(ui, "Now") {
                hand.run(cx, "font.info.updateDate", json!({}));
            }
        });
        row(ui, "Units per Em", |ui| {
            if let Some(units) = Num::new("Units per Em", number("unitsPerEm")).show(ui, 80.0) {
                set("unitsPerEm", json!(units.round() as i64));
            }
            if button(ui, "Scale…") {
                cx.open("23.4.4");
            }
        });
        tell(ui, field("unitsPerEm").into_iter().flat_map(Row::sentences));
        row(ui, "Grid", |ui| {
            let grid = settings.and_then(|all| all.get("gridSpacing")).and_then(Value::as_f64);
            if let Some(grid) = Num::new("Grid", grid.unwrap_or(1.0)).enabled(grid.is_some()).show(ui, 80.0) {
                hand.run(cx, "font.settings.set", json!({"gridSpacing": grid}));
            }
            if grid == Some(0.0) {
                let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
                words(ui, place, "No rounding", Look::of(ui).quiet);
            }
        });
        row(ui, "Arrow Key Steps", |ui| {
            let (held, wide) = if cfg!(target_os = "macos") { (["⇧", "⌘"], size::ICON) } else { (["Shift", "Ctrl"], 32.0) };
            let keys = [("keyboardIncrementShift", 10.0), ("keyboardIncrementCmd", 100.0)];
            for (held, (key, usual)) in held.into_iter().zip(keys) {
                let (place, _) = ui.allocate_exact_size(vec2(wide, size::CONTROL), Sense::hover());
                words(ui, place, held, Look::of(ui).quiet);
                let step = settings.and_then(|all| all.get(key)).and_then(Value::as_f64);
                if let Some(step) = Num::new(&format!("Arrow key step with {held}"), step.unwrap_or(usual)).enabled(step.is_some()).show(ui, 60.0) {
                    hand.run(cx, "font.settings.set", json!({key: step}));
                }
            }
        });
        for name in Row::all(answer, "general").into_iter().filter(|row| is_rare(row.key())) {
            self.sheet.field(ui, cx, hand, answer, name.label(), name, None);
        }
        for (key, name, what) in SWITCHES {
            if settings.and_then(|all| all.get(key)?.as_bool()).unwrap_or(false) {
                switch(ui, cx, hand, key, name, what);
            }
        }
    }
}

/// Whether a field stands after the usual rows: it is none of those with a place of their own.
fn is_rare(key: &str) -> bool {
    const OWN: &[&str] = &["familyName", FAMILY_NAMES, "unitsPerEm", "versionMajor", "versionMinor", "date"];
    !OWN.contains(&key) && !NAMES.contains(&key)
}

/// A setting that is on.
fn switch(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, key: &str, name: &str, what: &str) {
    ui.push_id(key, |ui| {
        row(ui, "", |ui| {
            let width = (ui.available_width() - size::CONTROL - gap::S).max(1.0);
            let (place, response) = ui.allocate_exact_size(vec2(width, size::CONTROL), Sense::hover());
            words(ui, place, name, Look::of(ui).text);
            response.on_hover_text(what);
            if icon_button(ui, "minus", "Remove", true) {
                hand.run(cx, "font.settings.set", json!({key: false}));
            }
        });
    });
}

/// `2026-12-27 10:00:00 +0000`, as the font has it, without what nobody reads.
fn short_date(stored: &str) -> String {
    let mut parts = stored.split_whitespace();
    let (Some(day), Some(time)) = (parts.next(), parts.next()) else { return stored.to_owned() };
    match (time.get(..5), parts.next()) {
        (Some(minutes), None | Some("+0000")) => format!("{day} {minutes} UTC"),
        _ => stored.to_owned(),
    }
}

/// What [`short_date`] shows, as the engine takes it; `None` for an empty field.
fn long_date(shown: &str) -> Option<String> {
    let text = shown.trim().trim_end_matches("UTC").trim();
    let mut parts = text.split_whitespace();
    let day = parts.next()?;
    Some(match (parts.next(), parts.next()) {
        (None, _) => format!("{day}T00:00:00Z"),
        (Some(time), None) if time.len() == 5 => format!("{day}T{time}:00Z"),
        _ => text.to_owned(),
    })
}

fn axes(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
    let Some(font) = cx.font() else { return };
    let taken = |tag: &str| font.axes.iter().any(|axis| axis.tag == tag);
    let mut add: Option<Option<Usual>> = None;
    let mut names: Vec<Entry<String>> = AXES.iter().map(|(name, ..)| Entry::new((*name).to_owned(), *name)).collect();
    names.extend(MORE_AXES.iter().map(|name| Entry::new((*name).to_owned(), *name)));
    let _ = Section::new("Axes")
        .id_salt("axes")
        .controls(|ui, _| {
            menu_button(ui, "plus", "Add an axis", true, |ui| {
                for axis in AXES {
                    if menu_row(ui, axis.0, !taken(axis.1)) {
                        add = Some(Some(*axis));
                    }
                }
                menu_line(ui);
                if menu_row(ui, "Own Axis", true) {
                    add = Some(None);
                }
            });
        })
        .show(ui, |ui, _| {
            let mut grips = Grips::default();
            for (at, axis) in font.axes.iter().enumerate() {
                let set = |key: &str, value: Value| hand.run(cx, "font.axes.set", json!({"axis": at, key: value}));
                ui.push_id(axis.id, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap::S;
                        grips.row(ui, "axis");
                        ui.allocate_ui(vec2(220.0, size::CONTROL), |ui| {
                            ui.set_width(220.0);
                            let combo =
                                ComboBox::new("Name of the axis", Bind::given(axis.name.clone()), &names).sizing(Sizing::FillWidth).id_salt("name");
                            if let Some(name) = combo.show(ui).edit.events.committed() {
                                set("name", json!(name));
                            }
                        });
                        if let Some(tag) = Line::new("Tag", Some(&axis.tag)).most(4).mono().show(ui, 64.0) {
                            set("tag", json!(tag));
                        }
                        if let Some(hidden) = check(ui, "Hidden", axis.hidden) {
                            set("hidden", json!(hidden));
                        }
                        if icon_button(ui, "minus", "Remove the axis", true) {
                            hand.run(cx, "font.axes.remove", json!({"axis": at}));
                        }
                    });
                });
            }
            if let Some((from, to)) = grips.end(ui) {
                hand.run(cx, "font.axes.reorder", json!({"order": order(font.axes.len(), from, to)}));
            }
            if !font.axes.is_empty() && button(ui, "Axis Mappings…") {
                cx.open("23.4.1");
            }
        });
    if let Some(axis) = add {
        add_axis(cx, hand, axis);
    }
}

/// Adds an axis and gives every master and export the usual number on it, as one step of Undo.
fn add_axis(cx: &Cx<'_>, hand: &Hand, axis: Option<Usual>) {
    hand.work(cx, move |session| {
        let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
        let Some((name, tag, usual)) = axis else {
            let names: Vec<&str> = font.axes.iter().map(|axis| axis.name.as_str()).collect();
            let free = (1..=names.len().saturating_add(1)).map(|n| format!("Axis {n}")).find(|name| !names.contains(&name.as_str()));
            return batch(session, "Add Axis", vec![("font.axes.add", json!({"name": free.unwrap_or_default()}))]);
        };
        let mut steps = vec![("font.axes.add", json!({"name": name, "tag": tag}))];
        for (command, what, count) in
            [("font.master.setAxisLocation", "masters", font.masters.len()), ("font.instance.setAxisLocation", "instances", font.instances.len())]
        {
            if usual != 0.0 && count > 0 {
                let all: Vec<usize> = (0..count).collect();
                steps.push((command, json!({what: all, "location": {tag: usual}})));
            }
        }
        batch(session, "Add Axis", steps)
    });
}
