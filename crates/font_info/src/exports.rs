//! 22.1.3 Exports: the instances and variable fonts at the left, at the right the names, classes, coordinates, glyphs and filters
//! of the chosen ones.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::{ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, check, icon_button, pick, section, words};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::fontinfo::warnings::family_of;
use glyphcraft_kit::engine::model::ids::StyleId;
use glyphcraft_kit::engine::model::{Font, Instance, axes};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::menu::{menu_button, menu_line, menu_row};
use glyphcraft_kit::{Cx, Look, Value, gap, json, size};
use glyphcraft_widgets::fields::{Combo, Cursor, Line, Num, SEVERAL};
use glyphcraft_widgets::form::{LABEL, row, section_plus, tall_row, warn};
use glyphcraft_widgets::side_list::{self, Did, Item};
use glyphcraft_widgets::{Answer, Asked};

use crate::carry::Came;
use crate::colors::Colors;
use crate::filters::{self, FILTER, PRE_FILTER};
use crate::masters::{FIELD, LOCATION, cells, heads, icon_of, list_plus, rounded};
use crate::regional::{self, LANGUAGE, RENAME, Regional};
use crate::sheet::{Hand, Row, Sheet, as_number, batch, row_step, side_by_side, tell};

pub const WEIGHTS: &[(u16, &str)] = &[
    (1, "Hairline"),
    (100, "Thin"),
    (200, "ExtraLight"),
    (300, "Light"),
    (400, "Regular"),
    (500, "Medium"),
    (600, "SemiBold"),
    (700, "Bold"),
    (800, "ExtraBold"),
    (900, "Black"),
    (1000, "ExtraBlack"),
];
/// The width classes from 1, and the percent of the normal width each stands for.
pub const WIDTHS: &[(&str, f64)] = &[
    ("Ultra Condensed", 50.0),
    ("Extra Condensed", 62.5),
    ("Condensed", 75.0),
    ("SemiCondensed", 87.5),
    ("Medium (normal)", 100.0),
    ("Semi Expanded", 112.5),
    ("Expanded", 125.0),
    ("Extra Expanded", 150.0),
    ("Ultra Expanded", 200.0),
];
/// The entries that say which fonts a style goes into, by the names the source files have for them.
const INTO: [&str; 2] = ["Export as Static Font", "Include in Variable Font"];
pub const KEEP: &str = "Keep Glyphs";
pub const REMOVE: &str = "Remove Glyphs";
/// Where the other languages of the style name are.
const STYLE_NAMES: &str = "styleNames";
/// The most small letters that are calculated for the list.
const MOST_LETTERS: usize = 400;

/// The choice a command made, for the next frame: what it added.
type Next = Rc<RefCell<Option<Vec<StyleId>>>>;

pub struct Exports {
    sheet: Sheet,
    chosen: Vec<StyleId>,
    next: Next,
    placed: Asked,
    /// Which fonts each style goes into.
    into: Asked,
    small: Small,
    narrow: Narrow,
    colors: Colors,
    regional: Regional,
}

/// The name of a chosen export that another one of the same family has.
fn same_name<'a>(font: &'a Font, chosen: &[usize]) -> Option<&'a str> {
    let named = |instance: &'a Instance| (instance.name.as_str(), family_of(font, instance), is_static(instance));
    chosen.iter().filter_map(|at| Some((*at, font.instances.get(*at).filter(|instance| instance.exports)?))).find_map(|(at, instance)| {
        let others = font.instances.iter().enumerate().filter(|(other, instance)| *other != at && instance.exports);
        others.map(|(_, other)| named(other)).any(|other| other == named(instance)).then_some(instance.name.as_str())
    })
}

pub fn is_static(instance: &Instance) -> bool {
    instance.kind.as_deref() != Some("variable")
}

impl Exports {
    pub fn new() -> Exports {
        Exports {
            sheet: Sheet::new("instance"),
            chosen: Vec::new(),
            next: Next::default(),
            placed: Asked::default(),
            into: Asked::default(),
            small: Small::default(),
            narrow: Narrow::default(),
            colors: Colors::default(),
            regional: Regional::default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(font) = cx.font() else { return };
        if let Some(added) = self.next.borrow_mut().take() {
            self.chosen = added;
            self.sheet.focus("name");
        }
        if let Some(Came::Exports(pasted)) = self.sheet.arrived.take() {
            self.chosen = pasted;
        }
        self.chosen.retain(|id| font.instances.iter().any(|instance| instance.style_id == *id));
        if self.chosen.is_empty() {
            self.chosen.extend(font.instances.first().map(|instance| instance.style_id));
        }
        let at: Vec<usize> =
            font.instances.iter().enumerate().filter(|(_, instance)| self.chosen.contains(&instance.style_id)).map(|(at, _)| at).collect();
        let mut then = None;
        side_by_side(ui, |ui, left| {
            if left {
                then = self.list(ui, cx, hand, font, &at);
            } else if at.is_empty() {
                let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
                words(ui, place, "Without an instance, the first master is exported.", Look::of(ui).quiet);
            } else if let Some(answer) = self.sheet.answer(ui, cx, Some(json!(at))) {
                let of = answer.asked.get("targets").cloned().unwrap_or_default();
                ui.push_id(of.to_string(), |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.page(ui, cx, hand, &answer, &of, font));
                });
            }
        });
        // After the page: a field that is still open belongs to the exports it was opened for.
        if let Some(chosen) = then {
            self.chosen = chosen.iter().filter_map(|at| Some(font.instances.get(*at)?.style_id)).collect();
        }
    }

    /// The exports; gives the new choice.
    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, font: &Font, chosen: &[usize]) -> Option<Vec<usize>> {
        let shapes = self.small.get(ui, cx, font);
        let items: Vec<Item<'_>> = font.instances.iter().map(|instance| Item { name: &instance.name, off: !instance.exports }).collect();
        let thumb = |ui: &Ui, at: usize, place: egui::Rect| {
            let look = Look::of(ui);
            let off = font.instances.get(at).is_some_and(|instance| !instance.exports);
            if let Some((path, advance)) = shapes.borrow().get(at).and_then(Option::as_ref) {
                let scale = place.height() / (f32::from(font.units_per_em.max(1)) * 1.5);
                let start = pos2(place.center().x - *advance as f32 * scale / 2.0, place.top() + place.height() * 0.74);
                fill(&ui.painter().with_clip_rect(ui.clip_rect().intersect(place)), path, start, scale, if off { look.quiet } else { look.text });
            } else if font.instances.get(at).is_some_and(|instance| !is_static(instance)) {
                words(ui, place, "VF", look.quiet);
            }
        };
        let mut add: Option<(&'static str, Value)> = None;
        let did = side_list::show(ui, "exports", &items, chosen, Some(&thumb), |ui| {
            menu_button(ui, "plus", "Add", true, |ui| {
                if menu_row(ui, "Add Instance", true) {
                    add = Some(("font.instance.add", json!({})));
                }
                let free = without_instance(font);
                if menu_row(ui, "Add Instance for Each Master", !free.is_empty()) {
                    add = Some(("font.instance.addForEachMaster", json!({"masters": free})));
                }
                if menu_row(ui, "Add Instances…", !font.axes.is_empty()) {
                    cx.open("23.4.2");
                }
                menu_line(ui);
                if menu_row(ui, "Add Variable Font", !font.axes.is_empty()) {
                    let names: Vec<&str> =
                        font.instances.iter().filter(|instance| !is_static(instance)).map(|instance| instance.name.as_str()).collect();
                    let numbered = (2..=names.len().saturating_add(2)).map(|n| format!("Regular {n}"));
                    let name = std::iter::once("Regular".to_owned()).chain(numbered).find(|name| !names.contains(&name.as_str()));
                    add = Some(("font.instance.addVariableFontSetting", json!({"name": name.unwrap_or_default()})));
                }
            });
            if icon_button(ui, "minus", "Delete", !chosen.is_empty()) {
                hand.run(cx, "font.instance.remove", json!({"instances": chosen}));
            }
        });
        if let Some((command, params)) = add {
            self.add(cx, hand, command, params);
        }
        match did? {
            Did::Chose(rows) => Some(rows),
            Did::Moved(from, to) => {
                let to = if to > from { to.saturating_sub(1) } else { to };
                hand.run(cx, "font.instance.reorder", json!({"instance": from, "toIndex": to}));
                None
            }
        }
    }

    /// Runs a command that adds exports, and chooses what it added.
    fn add(&self, cx: &Cx<'_>, hand: &Hand, command: &'static str, params: Value) {
        let next = Rc::clone(&self.next);
        hand.work(cx, move |session| {
            let ids = |session: &Session| -> Vec<StyleId> {
                session.font().map(|font| font.instances.iter().map(|instance| instance.style_id).collect()).unwrap_or_default()
            };
            let before = ids(session);
            session.execute(command, &params).map_err(|e| glyphcraft_kit::plain(&e))?;
            *next.borrow_mut() = Some(ids(session).into_iter().filter(|id| !before.contains(id)).collect());
            Ok(())
        });
    }

    fn page(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, font: &Font) {
        let chosen: Vec<&Instance> = places_of(of).into_iter().filter_map(|at| font.instances.get(at)).collect();
        // The section may be folded.
        let mut speaks = regional::speaks(&chosen);
        let mut add = section_plus(ui, "General", "Add an entry", |ui| {
            self.general(ui, cx, hand, answer, of, font);
            speaks = self.regional.show(ui, cx, hand, of, font, &chosen);
        });
        let places = Row::all(answer, "axes");
        if !places.is_empty() {
            section(ui, "Axis Coordinates", |ui| {
                coordinates(ui, cx, hand, &places, of, font, &chosen);
                let placed = self.placed.get(ui, cx, "font.instance.placement", &json!({"instances": of}));
                let all = placed.as_ref().and_then(|placed| placed.get("instances")?.as_array()).map(Vec::as_slice).unwrap_or_default();
                let outside = all.iter().filter(|place| place.get("outside").and_then(Value::as_array).is_some_and(|axes| !axes.is_empty()));
                let index = |place: &Value| place.get("index")?.as_u64().and_then(|at| usize::try_from(at).ok());
                for style in outside.filter_map(|place| font.instances.get(index(place)?)).take(3) {
                    warn(ui, &format!("{} lies outside the masters. Its shapes are calculated beyond them.", style.name));
                }
            });
        }
        let entries = Row::all(answer, "params");
        let kept = entries.iter().find(|entry| entry.key() == KEEP).or_else(|| entries.iter().find(|entry| entry.key() == REMOVE)).copied();
        section(ui, "Glyphs", |ui| self.glyphs(ui, cx, hand, of, kept));
        filters::show(ui, cx, hand, &self.sheet, answer, of, &mut self.narrow);
        let color = self.colors.show(ui, cx, hand, of, font, &chosen);
        let has_a_place = |entry: &Row<'_>| match entry.key() {
            FILTER | PRE_FILTER | LOCATION => true,
            key if INTO.contains(&key) => true,
            RENAME => speaks,
            REMOVE if speaks && entry.value().is_some_and(|value| names_of(value).iter().all(|name| regional::is_left_out(name))) => true,
            key if color.contains(&key) => true,
            _ => kept.is_some_and(|kept| std::ptr::eq(kept.0, entry.0)),
        };
        let rare: Vec<&Row<'_>> = entries.iter().filter(|entry| !has_a_place(entry)).collect();
        if !rare.is_empty() {
            add |= list_plus(ui, "Custom Parameters", rare.len(), "Add an entry", |ui| {
                self.sheet.entries(ui, cx, hand, answer, rare.iter().map(|entry| **entry));
            });
        }
        if add {
            self.sheet.add_entry(ui);
        }
        let language = (LANGUAGE, "Language", "The forms of one language become the normal ones.");
        let offered: &[(&str, &str, &str)] = if speaks || !regional::any(font) { &[] } else { &[language] };
        if self.sheet.finder(ui, cx, hand, &answer.asked, offered).is_some() {
            self.regional.ask(of);
        }
    }

    fn general(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, font: &Font) {
        let field = |key: &str| Row::find(answer, "general", key);
        let on = |key: &str| field(key).and_then(Row::value).and_then(Value::as_bool).unwrap_or(false);
        let set = |key: &str, value: Value| hand.run(cx, "font.instance.set", json!({"instances": of, key: value}));
        row(ui, "", |ui| {
            if let Some(active) = check(ui, "Active", on("exports")) {
                set("active", json!(active));
            }
        });
        if !font.axes.is_empty() && places_of(of).iter().filter_map(|at| font.instances.get(*at)).all(is_static) {
            let listed = self.into.get(ui, cx, "font.instance.list", &json!({}));
            let all = listed.as_ref().and_then(|listed| listed.get("instances")?.as_array()).map(Vec::as_slice).unwrap_or_default();
            let goes =
                |key: &str| places_of(of).iter().filter_map(|at| all.get(*at)).all(|one| one.get(key).and_then(Value::as_bool).unwrap_or(true));
            row(ui, "Goes Into", |ui| {
                for (key, label) in [("inStatic", "Static Fonts"), ("inVariable", "Variable Font")] {
                    if let Some(on) = check(ui, label, goes(key)) {
                        set(key, json!(on));
                    }
                }
            });
        }
        if let Some(name) = field("name") {
            self.sheet.field(ui, cx, hand, answer, name.label(), name, Some(STYLE_NAMES));
            if let Some(twice) = same_name(font, &places_of(of)) {
                warn(ui, &format!("Another export is called {twice}, too. Give one of them another name."));
            }
        }
        if let Some(weight) = field("weightClass") {
            row(ui, "Weight Class", |ui| {
                let now = if weight.is("mixed") { None } else { Some(weight.value().and_then(class_of).map_or_else(String::new, weight_words)) };
                let usual: Vec<String> = WEIGHTS.iter().map(|(class, _)| weight_words(u64::from(*class))).collect();
                let Some(typed) = Combo::new("Weight Class", now.as_deref(), &usual).gray("400: Regular").show(ui, 160.0) else { return };
                match weight_of(&typed) {
                    Some(class) => set("weightClass", json!(class)),
                    None => hand.say("The Weight Class is a number from 1 to 1000, or a name such as Bold."),
                }
            });
            tell(ui, weight.sentences());
        }
        if let Some(width) = field("widthClass") {
            row(ui, "Width Class", |ui| {
                let mut names: Vec<String> = WIDTHS.iter().zip(1..).map(|((name, _), class)| format!("{class}: {name}")).collect();
                let normal = if width.is("mixed") { None } else { Some(5) };
                let class = width.value().and_then(class_of).and_then(|class| usize::try_from(class).ok()).or(normal);
                let at = class.and_then(|class| class.checked_sub(1)).filter(|at| *at < WIDTHS.len()).unwrap_or_else(|| {
                    names.push(SEVERAL.to_owned());
                    WIDTHS.len()
                });
                if let Some(at) = pick(ui, "Width Class", at, &names, 160.0).filter(|at| *at < WIDTHS.len()) {
                    set("widthClass", json!(at.saturating_add(1)));
                }
            });
        }
        if let Some(link) = field("linkStyle") {
            row(ui, "Style Linking", |ui| {
                for (key, label) in [("isBold", "Bold"), ("isItalic", "Italic")] {
                    if let Some(now) = check(ui, label, on(key)) {
                        set(key, json!(now));
                    }
                }
                let (place, _) = ui.allocate_exact_size(vec2(14.0, size::CONTROL), Sense::hover());
                words(ui, place, "of", Look::of(ui).quiet);
                let styles: Vec<String> = font.instances.iter().filter(|other| is_static(other)).map(|other| other.name.clone()).collect();
                let now = if link.is("mixed") { None } else { Some(link.value().and_then(Value::as_str).unwrap_or_default()) };
                if let Some(style) = Combo::new("Linked style", now, &styles).gray("Regular").show(ui, 150.0) {
                    set("linkStyle", json!(style.trim()));
                }
            });
            tell(ui, link.sentences());
            row(ui, "", |ui| {
                if button(ui, "Link by Style Names") {
                    hand.run(cx, "font.instance.syncStyleLinking", json!({}));
                }
            });
        }
        const OWN: &[&str] = &["name", STYLE_NAMES, "weightClass", "widthClass", "exports", "isBold", "isItalic", "linkStyle"];
        for name in Row::all(answer, "general").into_iter().filter(|name| !OWN.contains(&name.key())) {
            self.sheet.field(ui, cx, hand, answer, name.label(), name, None);
        }
    }

    /// Which glyphs the export has: all, or those one of the two entries names.
    fn glyphs(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, of: &Value, kept: Option<Row<'_>>) {
        let which = kept.map_or(0, |kept| if kept.key() == KEEP { 1 } else { 2 });
        let names = match kept {
            Some(kept) => kept.value().map(names_of),
            None => Some(Vec::new()),
        };
        // What an export for one language leaves out is said by its language.
        let names = names.map(|names| names.into_iter().filter(|name| !regional::is_left_out(name)).collect::<Vec<_>>());
        let which = if which == 2 && names.as_ref().is_some_and(Vec::is_empty) { 0 } else { which };
        let Some((which, names)) = self.narrow.show(ui, &format!("glyphs {of}"), "Glyphs", which, names) else { return };
        let of = places_of(of);
        hand.work(cx, move |session| {
            let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
            let mut steps = Vec::new();
            for (at, export) in of.iter().filter_map(|at| Some((json!(at), font.instances.get(*at)?))) {
                let there = [KEEP, REMOVE].into_iter().filter(|key| export.params.0.iter().any(|param| param.name == *key));
                steps.extend(there.map(|key| row_step("instance", &at, key, json!({"kind": "remove"}))));
                let names = if which == 1 { names.clone() } else { names.iter().cloned().chain(regional::left_out(&export.params)).collect() };
                if !names.is_empty() {
                    steps.push(add_step(&at, if which == 1 { KEEP } else { REMOVE }, json!(names)));
                }
            }
            batch(session, "Glyphs of the Export", steps)
        });
    }
}

/// The places of the exports an answer is about.
pub fn places_of(of: &Value) -> Vec<usize> {
    of.as_array().into_iter().flatten().filter_map(|at| usize::try_from(at.as_u64()?).ok()).collect()
}

/// The step that gives an export another entry.
pub fn add_step(at: &Value, name: &str, value: Value) -> (&'static str, Value) {
    ("font.customParameters.add", json!({"scope": "instance", "targets": [at], "name": name, "value": value}))
}

/// The masters without a static instance at their place.
fn without_instance(font: &Font) -> Vec<usize> {
    let place = |at: &dyn Fn(usize) -> f64| (0..font.axes.len()).map(at).collect::<Vec<f64>>();
    let taken: Vec<Vec<f64>> = font.instances.iter().filter(|i| is_static(i)).map(|i| place(&|at| i.location.design(&font.axes, at))).collect();
    let free = |(at, master): (usize, &glyphcraft_kit::engine::model::Master)| {
        (!taken.contains(&place(&|axis| master.location.design(&font.axes, axis)))).then_some(at)
    };
    font.masters.iter().enumerate().filter_map(free).collect()
}

/// A class as a whole number, which the engine may write with a point.
fn class_of(value: &Value) -> Option<u64> {
    as_number(value).filter(|class| (1.0..=1000.0).contains(class)).map(|class| class.round() as u64)
}

/// `400: Regular`, or the number alone where it has no name.
fn weight_words(class: u64) -> String {
    WEIGHTS.iter().find(|(known, _)| u64::from(*known) == class).map_or_else(|| class.to_string(), |(class, name)| format!("{class}: {name}"))
}

/// The class of a number, of a name, or of both as the menu writes them.
fn weight_of(typed: &str) -> Option<u16> {
    let plain = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
    let start = typed.split(':').next().unwrap_or_default().trim();
    let number = start.parse::<u16>().ok().filter(|class| (1..=1000).contains(class));
    number.or_else(|| WEIGHTS.iter().find(|(_, name)| plain(name) == plain(start)).map(|(class, _)| *class))
}

fn names_of(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        Value::String(text) => split_names(text),
        _ => Vec::new(),
    }
}

fn split_names(text: &str) -> Vec<String> {
    text.split([' ', ',', '\n', '\t']).filter(|name| !name.is_empty()).map(str::to_owned).collect()
}

/// Internal and External of the chosen instances on each axis.
fn coordinates(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, places: &[Row<'_>], of: &Value, font: &Font, chosen: &[&Instance]) {
    heads(ui, &["Internal", "External"]);
    for (at, axis) in places.iter().enumerate() {
        let Some(tag) = font.axes.get(at).map(|axis| axis.tag.as_str()) else { continue };
        ui.push_id(tag, |ui| {
            cells(ui, |ui| {
                let (place, _) = ui.allocate_exact_size(vec2(LABEL, size::CONTROL), Sense::hover());
                words(ui, place, axis.text("name"), Look::of(ui).quiet);
                if let Some(value) = Num::shared("Internal", axis.number("value")).show(ui, FIELD) {
                    hand.run(cx, "font.instance.setAxisLocation", json!({"instances": of, "location": {tag: value}}));
                }
                let mut seen = chosen.iter().filter(|instance| is_static(instance)).map(|instance| rounded(external(font, at, instance)));
                let first = seen.next();
                let same = seen.all(|value| Some(value) == first);
                let stated = chosen.iter().any(|instance| instance.params.get(LOCATION).is_some());
                if let Some(number) = Num::shared("External", first.filter(|_| same)).follows(!stated).entered(ui, FIELD) {
                    set_external(cx, hand, of, at, number);
                }
            });
        });
    }
}

/// The number users see for an instance: its own, or the one that follows from the internal number.
pub fn external(font: &Font, axis: usize, instance: &Instance) -> f64 {
    if instance.params.get(LOCATION).is_some() {
        axes::instance_user_value(font, axis, instance)
    } else {
        axes::mapping(font, axis).to_user(instance.location.design(&font.axes, axis))
    }
}

/// Gives instances a number for users on an axis; those of the other axes are written down with it. An emptied field takes them
/// away again.
fn set_external(cx: &Cx<'_>, hand: &Hand, of: &Value, axis: usize, number: Option<f64>) {
    let of = places_of(of);
    hand.work(cx, move |session| {
        let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
        let mut steps = Vec::new();
        for (at, instance) in of.iter().filter_map(|at| Some((*at, font.instances.get(*at)?))).filter(|(_, instance)| is_static(instance)) {
            if let Some(number) = number {
                let value = |place: usize| if place == axis { number } else { external(font, place, instance) };
                let entries = font.axes.iter().enumerate().map(|(place, axis)| json!({"Axis": axis.name, "Location": value(place)}));
                steps.push(row_step("instance", &json!(at), LOCATION, json!({"kind": "value", "value": Value::Array(entries.collect())})));
            } else if instance.params.get(LOCATION).is_some() {
                steps.push(row_step("instance", &json!(at), LOCATION, json!({"kind": "remove"})));
            }
        }
        batch(session, "Edit Font Info", steps)
    });
}

/// The choice of all glyphs, only some, or all but some. Until glyphs are named, a choice of some is kept here and not in the
/// font, where it would leave the export empty.
#[derive(Default)]
pub struct Narrow {
    wanted: HashMap<String, usize>,
    /// The names of a new choice are typed at once.
    cursor: Option<(String, Cursor)>,
}

impl Narrow {
    /// `now` is 0 for all glyphs, 1 for only those of `names`, 2 for all but those; `names` is `None` when they differ. Gives
    /// what the font should have.
    pub fn show(&mut self, ui: &mut Ui, id: &str, label: &str, now: usize, names: Option<Vec<String>>) -> Option<(usize, Vec<String>)> {
        const CHOICES: [&str; 3] = ["All", "Only These", "All But These"];
        let shown = self.wanted.get(id).copied().unwrap_or(now);
        let choices = CHOICES.map(str::to_owned);
        let mut did = None;
        row(ui, label, |ui| {
            let Some(which) = pick(ui, label, shown, &choices, 160.0).filter(|which| *which != shown) else { return };
            match &names {
                _ if which == 0 => {
                    self.wanted.remove(id);
                    did = (now != 0).then(|| (0, Vec::new()));
                }
                Some(names) if !names.is_empty() => did = Some((which, names.clone())),
                _ => {
                    self.wanted.insert(id.to_owned(), which);
                    self.cursor = Some((id.to_owned(), Cursor::default()));
                }
            }
        });
        if shown > 0 {
            let text = names.as_ref().map(|names| names.join(" "));
            let cursor = self.cursor.as_ref().filter(|(of, cursor)| of == id && !cursor.granted()).map(|(_, cursor)| cursor.clone());
            let line = Line::new("Glyph names", text.as_deref()).gray("Names of glyphs, with spaces between them").lines(2).cursor(cursor);
            let entered = tall_row(ui, "", line.height(), |ui| {
                let width = ui.available_width() - 2.0 * (size::CONTROL + gap::S);
                line.show(ui, width)
            });
            if let Some(names) = entered.map(|text| split_names(&text)) {
                if names.is_empty() {
                    self.wanted.insert(id.to_owned(), shown);
                    did = (now != 0).then(|| (0, Vec::new()));
                } else {
                    self.wanted.remove(id);
                    did = Some((shown, names));
                }
            }
        }
        did
    }
}

/// The outline and advance of the small letter of each export; a variable font has none.
type Shapes = Rc<RefCell<Vec<Option<(BezPath, f64)>>>>;

/// The small letters of the list. They are calculated again after each change of the font.
#[derive(Default)]
struct Small {
    of: Option<(u64, u64)>,
    shapes: Shapes,
}

impl Small {
    fn get(&mut self, ui: &Ui, cx: &Cx<'_>, font: &Font) -> Shapes {
        let now = cx.doc().map(|doc| (doc.id, doc.revision));
        if self.of != now {
            self.of = now;
            let (shapes, ctx) = (Rc::clone(&self.shapes), ui.ctx().clone());
            let glyph = font.masters.first().map(|master| icon_of(font, master).to_owned()).unwrap_or_default();
            let ways: Vec<bool> = font.instances.iter().take(MOST_LETTERS).map(is_static).collect();
            cx.work(move |session, _, _| {
                let shape = |(at, is_static): (usize, &bool)| {
                    let answer = is_static.then(|| session.query("font.instance.preview", &json!({"instance": at, "glyphs": [glyph]})).ok())??;
                    let glyph = answer.get("glyphs")?.as_array()?.first()?;
                    Some((BezPath::from_svg(glyph.get("outline")?.as_str()?).ok()?, glyph.get("advance")?.as_f64()?))
                };
                *shapes.borrow_mut() = ways.iter().enumerate().map(shape).collect();
                ctx.request_repaint();
                None
            });
        }
        Rc::clone(&self.shapes)
    }
}
