//! 22.1.2 Masters: the masters at the left, at the right the numbers, heights and stems of the chosen ones.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align, Layout, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::{Heading, button, icon_button, pick, words};
use glyphcraft_kit::engine::model::{self, Master, axes};
use glyphcraft_kit::menu::{menu_button, menu_line, menu_row};
use glyphcraft_kit::{Cx, Look, Value, gap, json, size};
use glyphcraft_widgets::fields::{Line, Num};
use glyphcraft_widgets::finder::{Choice, Finder};
use glyphcraft_widgets::form::{LABEL, row, section_plus, warn};
use glyphcraft_widgets::side_list::{self, Did, Item};
use glyphcraft_widgets::{Answer, Asked, NameButton};

use crate::carry::Came;
use crate::dimensions::Dimensions;
use crate::other_glyphs::{self, Offer};
use crate::sheet::{Hand, Mark, Row, Sheet, as_number, batch, row_step, side_by_side, warnings};

/// The lines a letter stands on, by the name the font has for them, in the order the menu offers them.
const LINES: &[(&str, &str)] = &[
    ("ascender", "Ascender"),
    ("cap height", "Cap Height"),
    ("x-height", "x-Height"),
    ("baseline", "Baseline"),
    ("descender", "Descender"),
    ("slant height", "Slant Height"),
    ("midHeight", "Mid Height"),
    ("bodyHeight", "Body Height"),
];
const ANGLE: &str = "italic angle";

/// Which letters show a line.
const RULES: &[(&str, &str)] = &[
    ("", "All letters"),
    ("case == \"upper\"", "Uppercase"),
    ("case == \"lower\"", "Lowercase"),
    ("case == \"smallCaps\"", "Small capitals"),
    ("category == \"Number\"", "Figures"),
    ("category == \"Punctuation\"", "Punctuation"),
    ("category == \"Symbol\"", "Symbols"),
];

/// The three sets of numbers for the space between lines of text.
const SPACING: &[(&str, [&str; 3])] = &[
    ("Ascender", ["typoAscender", "hheaAscender", "winAscent"]),
    ("Descender", ["typoDescender", "hheaDescender", "winDescent"]),
    ("Line Gap", ["typoLineGap", "hheaLineGap", ""]),
];
pub const LOCATION: &str = "Axis Location";
pub const FIELD: f32 = 76.0;

/// The choice a command made, for the next frame: the masters it added.
type Next = Rc<RefCell<Option<Vec<String>>>>;

/// A master of another open font: how the search shows it, and the question about the glyphs only that font has.
type Other = (Choice, Offer);
type Others = Rc<RefCell<Vec<Other>>>;

pub struct Masters {
    sheet: Sheet,
    chosen: Vec<String>,
    next: Next,
    /// The search for the instance that becomes a master.
    instances: Finder,
    /// The search for the glyph that is the icon of a master.
    icon: NameButton,
    /// The masters of the other open fonts, asked for and then on show, each with what the command calls it.
    others: Others,
    other_masters: Vec<Other>,
    /// The masters there were when the glyphs of another font were asked about: a new one is chosen.
    before: Option<Vec<String>>,
    other: Finder,
    stems: Finder,
    proposed: Asked,
    /// The three sets are shown though the master has none of their numbers.
    spacing: bool,
    dimensions: Dimensions,
}

impl Masters {
    /// Shows the values of the master `id`.
    pub fn choose(&mut self, id: String) {
        self.chosen = vec![id];
        self.before = None;
    }

    pub fn new() -> Masters {
        Masters {
            sheet: Sheet::new("master"),
            chosen: Vec::new(),
            next: Next::default(),
            instances: Finder::default(),
            icon: NameButton::default(),
            others: Others::default(),
            other_masters: Vec::new(),
            before: None,
            other: Finder::default(),
            stems: Finder::default(),
            proposed: Asked::default(),
            spacing: false,
            dimensions: Dimensions::default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(font) = cx.font() else { return };
        if let Some(added) = self.next.borrow_mut().take() {
            self.chosen = added;
            self.sheet.focus("name");
        }
        match self.sheet.arrived.take() {
            Some(Came::Copies(new)) => self.chosen = new,
            Some(Came::Masters(offer)) => self.add_others(ui, cx, hand, font, offer),
            _ => {}
        }
        if let Some(before) = &self.before {
            let new: Vec<String> = font.masters.iter().map(|master| master.id.clone()).filter(|id| !before.contains(id)).collect();
            if !new.is_empty() {
                (self.chosen, self.before) = (new, None);
            }
        }
        self.chosen.retain(|id| font.master(id).is_ok());
        if self.chosen.is_empty() {
            self.chosen.extend(cx.master().map(str::to_owned));
        }
        let chosen = self.chosen.clone();
        let mut then = None;
        side_by_side(ui, |ui, left| {
            if left {
                then = self.list(ui, cx, hand);
            } else if let Some(answer) = self.sheet.answer(ui, cx, Some(json!(chosen))) {
                let of = answer.asked.get("targets").cloned().unwrap_or_default();
                ui.push_id(of.to_string(), |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.page(ui, cx, hand, &answer, &of));
                });
            }
        });
        // After the page: a field that is still open belongs to the masters it was opened for.
        if let Some(chosen) = then {
            self.chosen = chosen;
        }
    }

    /// Adds masters of another font; asks first when that font has more glyphs.
    fn add_others(&mut self, ui: &Ui, cx: &Cx<'_>, hand: &Hand, font: &model::Font, offer: Offer) {
        if offer.glyphs.is_empty() {
            add_master(cx, hand, &self.next, "font.master.addFromOtherFont", json!({"sources": offer.sources}));
        } else {
            self.before = Some(font.masters.iter().map(|master| master.id.clone()).collect());
            other_glyphs::ask(ui, cx, offer);
        }
    }

    /// The masters; gives the new choice.
    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) -> Option<Vec<String>> {
        let (doc, font) = (cx.doc()?, cx.font()?);
        let items: Vec<Item<'_>> = font.masters.iter().map(|master| Item { name: &master.name, off: false }).collect();
        let at: Vec<usize> = font.masters.iter().enumerate().filter(|(_, master)| self.chosen.contains(&master.id)).map(|(at, _)| at).collect();
        let thumb = |ui: &Ui, at: usize, place: egui::Rect| {
            if let Some(master) = font.masters.get(at) {
                cx.letters.paint_in(ui.painter(), doc, icon_of(font, master), &master.id, place, Look::of(ui).text);
            }
        };
        let mut add: Option<(&'static str, Value)> = None;
        let mut find = false;
        let did = side_list::show(ui, "masters", &items, &at, Some(&thumb), |ui| {
            menu_button(ui, "plus", "Add", true, |ui| {
                if menu_row(ui, "Duplicate Master", !self.chosen.is_empty()) {
                    add = Some(("font.master.duplicate", json!({"masters": self.chosen})));
                }
                if menu_row(ui, "Add Master", true) {
                    add = Some(("font.master.add", json!({})));
                }
                if menu_row(ui, "Instance as Master", font.instances.iter().any(is_static)) {
                    find = true;
                }
                menu_line(ui);
                if menu_row(ui, "Add Other Font…", true) {
                    other_masters(cx, hand, &self.others);
                }
            });
            if icon_button(ui, "minus", "Delete with its drawings and kerning", self.chosen.len() < font.masters.len()) {
                hand.run_and_tell(cx, "font.master.remove", json!({"masters": self.chosen}));
            }
        });
        if find {
            self.instances.open(ui);
        }
        if self.instances.is_open() {
            let choices: Vec<Choice> = font
                .instances
                .iter()
                .enumerate()
                .filter(|(_, instance)| is_static(instance))
                .map(|(at, instance)| Choice {
                    key: at.to_string(),
                    name: instance.name.clone(),
                    also: String::new(),
                    what: "A new master with the letters this instance has now. Nothing changes until you edit it.".to_owned(),
                })
                .collect();
            if let Some(at) = self.instances.show(ui, "Instance as Master", &choices).and_then(|at| at.parse::<usize>().ok()) {
                add = Some(("font.instance.toMaster", json!({"instance": at})));
            }
        }
        if !self.others.borrow().is_empty() && !self.other.is_open() {
            self.other_masters = self.others.take();
            self.other.open(ui);
        }
        if self.other.is_open() {
            let choices: Vec<Choice> = self.other_masters.iter().map(|(choice, _)| choice.clone()).collect();
            if let Some(key) = self.other.show(ui, "Add Other Font", &choices)
                && let Some((_, offer)) = self.other_masters.iter().find(|(choice, _)| choice.key == key)
            {
                self.add_others(ui, cx, hand, font, offer.clone());
            }
        }
        if let Some((command, params)) = add {
            add_master(cx, hand, &self.next, command, params);
        }
        match did? {
            Did::Chose(rows) => Some(rows.iter().filter_map(|at| Some(font.masters.get(*at)?.id.clone())).collect()),
            Did::Moved(from, to) => {
                // A chosen row takes the other chosen ones along.
                let along = if at.contains(&from) { at } else { vec![from] };
                let place = (0..to).filter(|row| !along.contains(row)).count();
                hand.run(cx, "font.master.reorder", json!({"masters": along, "toIndex": place}));
                None
            }
        }
    }

    fn page(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value) {
        let Some(font) = cx.font() else { return };
        let masters: Vec<&Master> = of.as_array().into_iter().flatten().filter_map(|id| font.master(id.as_str()?).ok()).collect();
        let Some(first) = masters.first().copied() else { return };
        let mut add = section_plus(ui, "General", "Add an entry", |ui| {
            if let Some(name) = Row::find(answer, "general", "name") {
                self.sheet.field(ui, cx, hand, answer, "Name", name, None);
            }
            icon_row(ui, cx, hand, of, &masters, &mut self.icon);
            let angle = Row::all(answer, "metrics").into_iter().find(|line| line.is("angle"));
            row(ui, "Italic Angle", |ui| {
                let now = angle.map_or(Some(0.0), |line| line.number("position"));
                if let Some(degrees) = Num::shared("Italic Angle", now).show(ui, FIELD) {
                    set_angle(cx, hand, of, angle.and_then(|line| line.number("index")), degrees);
                }
            });
        });
        if !font.axes.is_empty() {
            glyphcraft_kit::controls::section(ui, "Axis Coordinates", |ui| places(ui, cx, hand, answer, of, &masters));
        }
        self.metrics(ui, cx, hand, answer, of);
        self.line_spacing(ui, cx, hand, answer, of);
        self.stem_rows(ui, cx, hand, answer, of, first);
        self.dimensions.show(ui, cx, hand, &masters);
        let numbers = Row::all(answer, "numbers");
        if !numbers.is_empty() {
            glyphcraft_kit::controls::section(ui, "Number Values", |ui| {
                for number in &numbers {
                    row(ui, number.text("name"), |ui| {
                        if let Some(value) = Num::shared(number.text("name"), number.number("value")).show(ui, FIELD) {
                            hand.run(cx, "font.master.setNumber", json!({"masters": of, "number": number.number("index"), "value": value}));
                        }
                    });
                }
            });
        }
        let rare: Vec<Row<'_>> = Row::all(answer, "params").into_iter().filter(|entry| !has_a_place(entry.key())).collect();
        if !rare.is_empty() {
            add |= list_plus(ui, "Custom Parameters", rare.len(), "Add an entry", |ui| {
                self.sheet.entries(ui, cx, hand, answer, rare.iter().copied());
            });
        }
        if add {
            self.sheet.add_entry(ui);
        }
        self.sheet.finder(ui, cx, hand, &answer.asked, &[]);
    }

    fn metrics(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value) {
        let lines: Vec<Row<'_>> = Row::all(answer, "metrics").into_iter().filter(|line| !line.is("angle")).collect();
        let mut add: Option<Value> = None;
        plus_menu(
            ui,
            "Metrics",
            lines.len(),
            "Add a line",
            |ui| {
                for (kind, name) in LINES {
                    if menu_row(ui, name, true) {
                        add = Some(json!({"category": kind}));
                    }
                }
                menu_line(ui);
                if menu_row(ui, "Own Line", true) {
                    let free = (1..=lines.len().saturating_add(1))
                        .map(|n| format!("Line {n}"))
                        .find(|name| lines.iter().all(|line| line.text("name") != name));
                    add = Some(json!({"category": "", "name": free.unwrap_or_default()}));
                }
            },
            |ui| {
                heads(ui, &["Height", "Overshoot", "Letters"]);
                for line in &lines {
                    let at = line.number("index").unwrap_or(0.0) as usize;
                    let label = line.label();
                    ui.push_id(at, |ui| {
                        let own = line.text("kind").is_empty();
                        let name = if own { None } else { Some(0.0..LABEL) };
                        self.sheet.markable_as(ui, &[Mark::line(at)], label, name, |_, ui| {
                            cells(ui, |ui| {
                                if own {
                                    if let Some(name) = Line::new("Name", Some(line.text("name"))).show(ui, LABEL) {
                                        hand.run(cx, "font.metrics.set", json!({"metric": at, "name": name}));
                                    }
                                } else {
                                    let (place, _) = ui.allocate_exact_size(vec2(LABEL, size::CONTROL), Sense::hover());
                                    words(ui, place, label, Look::of(ui).quiet);
                                }
                                for (key, name) in [("position", "Height"), ("zone", "Overshoot")] {
                                    let still = key == "position" && line.text("kind") == "baseline";
                                    if let Some(value) = Num::shared(name, line.number(key)).enabled(!still).show(ui, FIELD) {
                                        hand.run(cx, "font.master.setMetric", json!({"masters": of, "metric": at, key: value}));
                                    }
                                }
                                if let Some(rule) = rule(ui, line.text("scope")) {
                                    hand.run(cx, "font.metrics.set", json!({"metric": at, "scope": rule}));
                                }
                                if icon_button(ui, "minus", "Remove this line from all masters", true) {
                                    hand.run(cx, "font.metrics.remove", json!({"metric": at}));
                                }
                            })
                        });
                    });
                }
            },
        );
        if let Some(line) = add {
            hand.run(cx, "font.metrics.add", line);
        }
    }

    fn line_spacing(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value) {
        let entries = Row::all(answer, "params");
        let entry = |key: &str| entries.iter().find(|entry| entry.key() == key);
        let any = SPACING.iter().any(|(_, keys)| keys.iter().any(|key| entry(key).is_some()));
        let shown = any || self.spacing;
        let mut open = false;
        let mut body = |ui: &mut Ui| {
            if shown {
                heads(ui, &["Typo", "Hhea", "Win"]);
                for (name, keys) in SPACING {
                    let marks: Vec<Mark> = keys.iter().filter_map(|key| entry(key)).map(|entry| Mark::of(*entry)).collect();
                    ui.push_id(name, |ui| {
                        self.sheet.markable_as(ui, &marks, name, Some(0.0..LABEL), |_, ui| {
                            cells(ui, |ui| {
                                let (place, _) = ui.allocate_exact_size(vec2(LABEL, size::CONTROL), Sense::hover());
                                words(ui, place, name, Look::of(ui).quiet);
                                for key in keys.iter().filter(|key| !key.is_empty()) {
                                    let now = entry(key);
                                    let field = match now {
                                        Some(entry) => Num::shared(key, entry.value().and_then(as_number)),
                                        None => Num::auto(key),
                                    };
                                    if let Some(number) = field.entered(ui, FIELD) {
                                        spacing(cx, hand, of, key, now.is_some(), number);
                                    }
                                }
                            })
                        });
                    });
                }
            }
            ui.horizontal(|ui| {
                if button(ui, "Sync Vertical Metrics…") {
                    cx.open("23.4.5");
                }
            });
        };
        if shown {
            glyphcraft_kit::controls::section(ui, "Vertical Metrics", body);
        } else {
            open = section_plus(ui, "Vertical Metrics", "Show the three sets of values", &mut body);
        }
        self.spacing |= open;
    }

    fn stem_rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, first: &Master) {
        let stems = Row::all(answer, "stems");
        let mut add = None;
        let mut propose = false;
        plus_menu(
            ui,
            "Stems",
            stems.len(),
            "Add a stem",
            |ui| {
                for name in ["Vertical", "Horizontal"] {
                    if menu_row(ui, name, true) {
                        add = Some(json!({"orientation": name.to_lowercase()}));
                    }
                }
                menu_line(ui);
                propose |= menu_row(ui, "Propose Stems", true);
            },
            |ui| {
                if !stems.is_empty() {
                    heads(ui, &["Width", "Direction"]);
                }
                for stem in &stems {
                    let at = stem.number("index").unwrap_or(0.0) as usize;
                    ui.push_id(at, |ui| {
                        self.sheet.markable_as(ui, &[Mark::stem(at)], stem.text("name"), None, |_, ui| {
                            cells(ui, |ui| {
                                if let Some(name) = Line::new("Name", Some(stem.text("name"))).show(ui, LABEL) {
                                    hand.run(cx, "font.stems.set", json!({"stem": at, "name": name}));
                                }
                                if let Some(width) = Num::shared("Width", stem.number("value")).show(ui, FIELD) {
                                    hand.run(cx, "font.master.setStem", json!({"masters": of, "stem": at, "value": width}));
                                }
                                let ways = ["Vertical".to_owned(), "Horizontal".to_owned()];
                                if let Some(way) = pick(ui, "Direction", usize::from(stem.is("horizontal")), &ways, 2.0 * FIELD + gap::S) {
                                    let way = if way == 1 { "horizontal" } else { "vertical" };
                                    hand.run(cx, "font.stems.set", json!({"stem": at, "orientation": way}));
                                }
                                if icon_button(ui, "minus", "Remove this stem from all masters", true) {
                                    hand.run(cx, "font.stems.remove", json!({"stem": at}));
                                }
                            })
                        });
                    });
                }
            },
        );
        if let Some(stem) = add {
            hand.run(cx, "font.stems.add", stem);
        }
        if propose {
            self.stems.open(ui);
        }
        if self.stems.is_open() {
            let report = self.proposed.get(ui, cx, "autohint.ps.reportStems", &json!({"master": first.id}));
            if let Some(key) = self.stems.show(ui, "Propose Stems", &proposals(report.as_deref())) {
                let Some((way, width)) = key.split_once(':') else { return };
                let Ok(width) = width.parse::<f64>() else { return };
                let name = if way == "vertical" { "Vertical" } else { "Horizontal" };
                let stem = json!({"name": format!("{name} {width}"), "orientation": way, "values": {first.id.clone(): width}});
                hand.run(cx, "font.stems.add", stem);
            }
        }
    }
}

/// Whether an entry has a place of its own on the page.
fn has_a_place(key: &str) -> bool {
    key == LOCATION || SPACING.iter().any(|(_, keys)| keys.contains(&key))
}

fn is_static(instance: &model::Instance) -> bool {
    instance.kind.as_deref() != Some("variable")
}

/// The glyph that stands for a master: the one its icon names, else its n.
pub fn icon_of<'a>(font: &model::Font, master: &'a Master) -> &'a str {
    master.icon.as_deref().filter(|icon| font.glyph(icon).is_some()).unwrap_or("n")
}

fn icon_row(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, of: &Value, masters: &[&Master], finder: &mut NameButton) {
    let (Some(doc), Some(font), Some(first)) = (cx.doc(), cx.font(), masters.first()) else { return };
    let icon = icon_of(font, first);
    let same = masters.iter().all(|master| icon_of(font, master) == icon);
    row(ui, "Icon", |ui| {
        let typed = Line::new("Glyph", if same { Some(icon) } else { None }).show(ui, 140.0);
        if let Some(glyph) = finder.show(ui, cx, true).or(typed) {
            let glyph = glyph.trim();
            let glyph = if glyph.is_empty() { "n" } else { glyph };
            hand.run(cx, "font.master.set", json!({"masters": of, "icon": glyph}));
        }
        let (place, _) = ui.allocate_exact_size(vec2(size::CONTROL, size::CONTROL), Sense::hover());
        cx.letters.paint_in(ui.painter(), doc, icon, &first.id, place, Look::of(ui).text);
    });
}

/// Two numbers for each axis: yours, and what users see.
fn places(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, masters: &[&Master]) {
    let Some(font) = cx.font() else { return };
    heads(ui, &["Internal", "External"]);
    for (at, axis) in Row::all(answer, "axes").into_iter().enumerate() {
        let Some(tag) = font.axes.get(at).map(|axis| axis.tag.as_str()) else { continue };
        ui.push_id(tag, |ui| {
            cells(ui, |ui| {
                let (place, _) = ui.allocate_exact_size(vec2(LABEL, size::CONTROL), Sense::hover());
                words(ui, place, axis.text("name"), Look::of(ui).quiet);
                if let Some(value) = Num::shared("Internal", axis.number("value")).show(ui, FIELD) {
                    hand.run(cx, "font.master.setAxisLocation", json!({"masters": of, "location": {tag: value}}));
                }
                let seen = |master: &&Master| {
                    if axes::uses_axis_locations(font) { axes::master_user_value(font, at, master) } else { follows(font, at, master) }
                };
                let first = masters.first().map(seen);
                let same = masters.iter().map(seen).all(|value| Some(value) == first);
                let field = Num::shared("External", first.filter(|_| same).map(rounded)).follows(!axes::uses_axis_locations(font));
                if let Some(number) = field.entered(ui, FIELD) {
                    set_seen(cx, hand, of, at, number);
                }
            });
        });
    }
    let twin = |master: &Master| {
        let place = |master: &Master| (0..font.axes.len()).map(|at| master.location.design(&font.axes, at)).collect::<Vec<f64>>();
        let mine = place(master);
        font.masters.iter().find(|other| other.id != master.id && place(other) == mine)
    };
    if let Some((master, other)) = masters.iter().find_map(|master| Some((master, twin(master)?))) {
        warn(ui, &format!("{} and {} stand at the same place. Give one of them another number.", master.name, other.name));
    }
}

/// What users see of a master without a number of its own for them.
fn follows(font: &model::Font, axis: usize, master: &Master) -> f64 {
    axes::mapping(font, axis).to_user(master.location.design(&font.axes, axis))
}

/// A number without the digits nobody typed.
pub fn rounded(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Gives masters a number for users on an axis. The numbers of the other masters and axes are written down too, because the
/// font uses them only when every master has them. An emptied field takes them all away again.
fn set_seen(cx: &Cx<'_>, hand: &Hand, of: &Value, axis: usize, number: Option<f64>) {
    let of: Vec<String> = of.as_array().into_iter().flatten().filter_map(|id| Some(id.as_str()?.to_owned())).collect();
    hand.work(cx, move |session| {
        let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
        let stated = axes::uses_axis_locations(font);
        let locations: Vec<(String, Value)> = font
            .masters
            .iter()
            .map(|master| {
                let value = |at: usize| match number {
                    Some(number) if at == axis && of.contains(&master.id) => number,
                    _ if stated => axes::master_user_value(font, at, master),
                    _ => follows(font, at, master),
                };
                let entries = font.axes.iter().enumerate().map(|(at, axis)| json!({"Axis": axis.name, "Location": value(at)}));
                (master.id.clone(), Value::Array(entries.collect()))
            })
            .collect();
        let step = |(id, location): &(String, Value)| {
            let edit = if number.is_some() { json!({"kind": "value", "value": location}) } else { json!({"kind": "remove"}) };
            (number.is_some() || stated).then(|| row_step("master", &json!(id), LOCATION, edit))
        };
        batch(session, "Edit Font Info", locations.iter().filter_map(step).collect())
    });
}

/// Sets the angle; a font without that line gets it in the same step.
fn set_angle(cx: &Cx<'_>, hand: &Hand, of: &Value, line: Option<f64>, degrees: f64) {
    let of = of.clone();
    hand.work(cx, move |session| {
        let step = session.one_step("Italic Angle", |session| {
            let line = match line {
                Some(line) => json!(line as usize),
                None => session.execute("font.metrics.add", &json!({"category": ANGLE}))?.get("index").cloned().unwrap_or_default(),
            };
            session.execute("font.master.setMetric", &json!({"masters": of, "metric": line, "position": degrees}))
        });
        step.map(|_| ()).map_err(|e| glyphcraft_kit::plain(&e))
    });
}

/// One number of the three sets; an emptied one goes, and the app works it out.
fn spacing(cx: &Cx<'_>, hand: &Hand, of: &Value, key: &str, there: bool, number: Option<f64>) {
    let edit = number.map_or_else(|| json!({"kind": "remove"}), |number| json!({"kind": "value", "value": number}));
    if there || number.is_some() {
        hand.run(cx, "font.info.editRow", json!({"scope": "master", "targets": of, "row": {"kind": "param", "key": key}, "edit": edit}));
    }
}

/// Runs a command that adds masters, and chooses what it added.
/// Asks for the masters of the other open fonts.
fn other_masters(cx: &Cx<'_>, hand: &Hand, others: &Others) {
    let (others, own) = (Rc::clone(others), cx.doc().map(|doc| doc.id));
    hand.work(cx, move |session| {
        let mut found = Vec::new();
        for (at, doc) in session.documents().iter().enumerate().filter(|(_, doc)| Some(doc.id) != own) {
            let title = doc.shown_name();
            let own = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
            let glyphs = doc.font.glyphs.iter().filter(|glyph| own.glyph(&glyph.name).is_none()).map(|glyph| glyph.name.clone());
            let glyphs = Arc::new(glyphs.collect::<Vec<_>>());
            for master in doc.font.masters.iter() {
                let choice = Choice {
                    key: format!("{at} {}", master.id),
                    name: format!("{title}  {}", doc.font.master_name(master)),
                    also: String::new(),
                    what: "It comes with its name, numbers, drawings, heights and kerning. If that font has more glyphs, you can choose which of them come along.".to_owned(),
                };
                found.push((choice, Offer { sources: vec![json!({"font": at, "master": master.id})], glyphs: Arc::clone(&glyphs) }));
            }
        }
        if found.is_empty() {
            return Err("Open the other font first. Its masters are listed here then.".to_owned());
        }
        *others.borrow_mut() = found;
        Ok(())
    });
}

fn add_master(cx: &Cx<'_>, hand: &Hand, next: &Next, command: &'static str, params: Value) {
    let next = Rc::clone(next);
    hand.work_and_tell(cx, move |session| {
        let ids = |session: &glyphcraft_kit::engine::Session| -> Vec<String> {
            session.font().map(|font| font.masters.iter().map(|master| master.id.clone()).collect()).unwrap_or_default()
        };
        let before = ids(session);
        let answer = session.execute(command, &params).map_err(|e| glyphcraft_kit::plain(&e))?;
        *next.borrow_mut() = Some(ids(session).into_iter().filter(|id| !before.contains(id)).collect());
        Ok(warnings(&answer))
    });
}

/// The most frequent widths of the letters of a master.
fn proposals(report: Option<&Value>) -> Vec<Choice> {
    const MOST: usize = 12;
    let mut choices = Vec::new();
    for (way, name) in [("vertical", "Vertical"), ("horizontal", "Horizontal")] {
        let widths = report.and_then(|report| report.get(way)).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for stem in widths.iter().take(MOST) {
            let (Some(width), Some(count)) = (stem.get("width").and_then(Value::as_f64), stem.get("count").and_then(Value::as_u64)) else { continue };
            let glyphs: Vec<&str> = stem.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(24).collect();
            choices.push(Choice {
                key: format!("{way}:{width}"),
                name: format!("{name} {width}  ({count})"),
                also: String::new(),
                what: format!("{count} stems of this width, in {}.", glyphs.join(", ")),
            });
        }
    }
    choices
}

/// The menu of the letters that show a line; a rule the menu lacks stands in it as it is.
fn rule(ui: &mut Ui, now: &str) -> Option<&'static str> {
    let mut names: Vec<String> = RULES.iter().map(|(_, name)| (*name).to_owned()).collect();
    let at = RULES.iter().position(|(rule, _)| *rule == now).unwrap_or_else(|| {
        names.push(now.to_owned());
        RULES.len()
    });
    pick(ui, "Letters", at, &names, 130.0).and_then(|at| RULES.get(at)).map(|(rule, _)| *rule)
}

/// The small names over the columns of numbers.
pub fn heads(ui: &mut Ui, names: &[&str]) {
    cells(ui, |ui| {
        ui.allocate_exact_size(vec2(LABEL, size::SMALL), Sense::hover());
        for name in names {
            let (place, _) = ui.allocate_exact_size(vec2(FIELD, size::CONTROL), Sense::hover());
            words(ui, place, name, Look::of(ui).quiet);
        }
    });
}

pub fn cells(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::CONTROL), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::S;
        add(ui);
    });
}

/// A section whose **+** is a menu.
pub fn plus_menu(ui: &mut Ui, heading: &str, count: usize, tip: &str, mut rows: impl FnMut(&mut Ui), add: impl FnMut(&mut Ui)) {
    let _ = Heading::new(heading).count(count).controls(&mut |ui| menu_button(ui, "plus", tip, true, &mut rows)).show(ui, add);
}

/// A section of `count` things with a **+**; `true` when it was pressed.
pub fn list_plus(ui: &mut Ui, heading: &str, count: usize, tip: &str, add: impl FnMut(&mut Ui)) -> bool {
    Heading::new(heading).count(count).buttons(&[("plus", tip, true)]).show(ui, add).is_some()
}
