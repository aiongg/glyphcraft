//! 22.1.3 Exports: the styles and variable fonts in a list at the start; beside it the page of the chosen ones. The
//! page of a style is in `style_page.rs`, that of a variable font in `variable_page.rs`.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Align2, FontId, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{icon_button, longer, pick, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::fontinfo::warnings::family_of;
use glyphcraft_kit::engine::model::ids::StyleId;
use glyphcraft_kit::engine::model::{Font, Instance, axes};
use glyphcraft_kit::menu::{menu_button, menu_row};
use glyphcraft_kit::{Cx, Label, Look, Value, Way, fill, gap, icons, json, own, size, t};
use glyphcraft_widgets::blocks::{HeadedGroup, HeadedList, HeadedRow, drawn_word};
use glyphcraft_widgets::fields::{Cursor, Line};
use glyphcraft_widgets::form::{row, tall_row};
use glyphcraft_widgets::side_list::Did;
use glyphcraft_widgets::{Answer, Asked};

use crate::carry::Came;
use crate::colors::Colors;
use crate::filters::{self, FILTER, PRE_FILTER};
use crate::masters::LOCATION;
use crate::page::{self, Word};
use crate::regional::{self, LANGUAGE, RENAME, Regional};
use crate::sheet::{Hand, Row, Sheet, as_number, batch, row_step};
use crate::style_letters::StyleLetters;
use crate::variable_page::Source;

/// The width of the list and the room around the page beside it.
const LIST: f32 = 200.0;
const AROUND: f32 = 20.0;

/// The weight of a Regular.
const REGULAR: f64 = 400.0;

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
/// The entries the page has places of its own for: which fonts a style goes into, and the masters a variable font
/// leaves out, by the names the source files have for them.
const OWN_PLACES: [&str; 3] = ["Export as Static Font", "Include in Variable Font", "Disable Masters"];
pub const KEEP: &str = "Keep Glyphs";
pub const REMOVE: &str = "Remove Glyphs";
/// Where the other languages of the style name are.
pub const STYLE_NAMES: &str = "styleNames";

/// The choice a command made, for the next frame: what it added.
type Next = Rc<RefCell<Option<Vec<StyleId>>>>;

pub struct Exports {
    pub sheet: Sheet,
    chosen: Vec<StyleId>,
    /// Chosen instead of entries: a variable font the export makes by itself, by its place in the settings.
    implied: Option<usize>,
    next: Next,
    /// Where the styles lie against the masters.
    pub placed: Asked,
    /// What the variable fonts are made of.
    pub settings: Asked,
    pub letters: StyleLetters,
    /// The name that is typed in the large box, while it is.
    pub typed: Option<(String, String)>,
    /// **Rename** was picked: the large box opens for typing.
    renaming: bool,
    narrow: Narrow,
    colors: Colors,
    regional: Regional,
}

/// A row of the menu of a style.
#[derive(Clone, Copy)]
enum Want {
    Duplicate,
    Rename,
    Delete,
}

/// What **New Instance** does: a copy of the chosen instance, which gets a free name, else a plain instance with a free one:
/// Regular at weight 400 where the masters reach it, else at the place of the first master and named after it.
fn new_style(font: &Font, chosen: &[usize]) -> (&'static str, Value) {
    let style = chosen.iter().find(|at| font.instances.get(**at).is_some_and(is_static));
    if let Some(at) = style {
        return ("font.instance.duplicate", json!({"instances": [at]}));
    }
    let taken = |name: &str| font.instances.iter().any(|instance| instance.name == name);
    let weight = font.axes.iter().position(|axis| axis.tag == "wght");
    let regular = weight.and_then(|at| {
        let (low, high) = axes::drawn_span(font, at)?;
        Some(axes::mapping(font, at).to_design(REGULAR)).filter(|design| (low..=high).contains(design))
    });
    let master = font.masters.first().map(|master| master.name.trim()).filter(|name| !name.is_empty());
    let plain = if weight.is_none() || regular.is_some() { "Regular" } else { master.unwrap_or("Regular") };
    let numbered = (2..=font.instances.len().saturating_add(2)).map(|n| format!("{plain} {n}"));
    let name = std::iter::once(plain.to_owned()).chain(numbered).find(|name| !taken(name)).unwrap_or_default();
    ("font.instance.add", regular.map_or_else(|| json!({"styleName": name}), |at| json!({"styleName": name, "axes": {"wght": at}})))
}

/// The name of a chosen export that another one of the same family has.
pub fn same_name<'a>(font: &'a Font, chosen: &[usize]) -> Option<&'a str> {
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
    /// Whether a field holds something that is not in the font yet.
    pub fn is_typing(&self) -> bool {
        self.typed.is_some()
    }

    pub fn new() -> Exports {
        Exports {
            sheet: Sheet::new("instance"),
            chosen: Vec::new(),
            implied: None,
            next: Next::default(),
            placed: Asked::default(),
            settings: Asked::default(),
            letters: StyleLetters::default(),
            typed: None,
            renaming: false,
            narrow: Narrow::default(),
            colors: Colors::default(),
            regional: Regional::default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(font) = cx.font() else { return };
        let added = self.next.borrow_mut().take().filter(|added| !added.is_empty());
        if let Some(added) = added {
            self.chosen = added;
            // An entry that came from editing the export's own variable font keeps the keys where they are.
            if self.implied.take().is_none() {
                self.renaming = self.chosen.len() == 1;
            }
        }
        if let Some(Came::Exports(pasted)) = self.sheet.arrived.take() {
            self.chosen = pasted;
            self.implied = None;
        }
        if font.instances.is_empty() || font.instances.iter().any(|instance| !is_static(instance)) {
            self.implied = None;
        }
        self.chosen.retain(|id| font.instances.iter().any(|instance| instance.style_id == *id));
        if self.implied.is_some() {
            self.chosen.clear();
        } else if self.chosen.is_empty() {
            self.chosen.extend(font.instances.first().map(|instance| instance.style_id));
        }
        let at: Vec<usize> =
            font.instances.iter().enumerate().filter(|(_, instance)| self.chosen.contains(&instance.style_id)).map(|(at, _)| at).collect();
        let (all, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let way = Way::of(all);
        let edge = all.left() + LIST;
        ui.painter().vline(way.x(edge), all.y_range(), Look::of(ui).rule());
        let left = Rect::from_min_max(all.min + vec2(0.0, gap::m()), pos2(edge - gap::s(), all.bottom() - gap::s()));
        let right = Rect::from_min_max(pos2(edge + AROUND, all.top()), all.max);
        let mut side = ui.new_child(UiBuilder::new().id_salt("list").max_rect(way.rect(left)));
        let then = self.list(&mut side, cx, hand, font, &at);
        let mut side = ui.new_child(UiBuilder::new().id_salt("page").max_rect(way.rect(right)));
        if let Some(setting) = self.implied {
            side.push_id(("implied", setting), |ui| {
                scrolled(ui, |ui| self.variable_page(ui, cx, hand, Source::Implied(setting), font));
            });
        } else if at.is_empty() {
            none(&mut side, cx, font);
            // Copied exports can be pasted into a font that has none yet.
            let about = Rc::new(json!({"scope": "instance", "targets": []}));
            self.sheet.clipboard(&side, cx, hand, &about);
        } else if let Some(answer) = self.sheet.answer(&side, cx, Some(json!(at))) {
            let of = answer.asked.get("targets").cloned().unwrap_or_default();
            side.push_id(of.to_string(), |ui| scrolled(ui, |ui| self.page(ui, cx, hand, &answer, &of, font)));
        }
        // After the page: a field that is still open belongs to the exports it was opened for.
        if let Some((chosen, implied)) = then {
            self.implied = implied;
            self.chosen = chosen.iter().filter_map(|at| Some(font.instances.get(*at)?.style_id)).collect();
        }
    }

    /// The exports; gives the new choice: entries, or a variable font the export makes by itself.
    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, font: &Font, chosen: &[usize]) -> Option<(Vec<usize>, Option<usize>)> {
        let shapes = self.letters.get(ui, cx, font);
        // The styles, then the variable fonts: the place in `font.instances` of each row.
        let mut order: Vec<usize> = (0..font.instances.len()).filter(|at| font.instances.get(*at).is_some_and(is_static)).collect();
        let styles = order.len();
        order.extend((0..font.instances.len()).filter(|at| font.instances.get(*at).is_some_and(|one| !is_static(one))));
        let settings = self.settings.get(ui, cx, "font.instance.variableFontSettings", &json!({}));
        // The variable fonts an export makes for a font that has no entry for them; they are shown as long as that is so.
        let own = order.len() == styles && !font.instances.is_empty() && font.masters.len() > 1 && !font.axes.is_empty();
        let implied: Vec<String> = own
            .then(|| settings.as_deref()?.get("settings")?.as_array())
            .flatten()
            .into_iter()
            .flatten()
            .filter(|setting| setting.get("instance").is_some_and(Value::is_null))
            .filter_map(|setting| Some(setting.get("stem")?.as_str()?.to_owned()))
            .collect();
        let names: Vec<String> = order
            .iter()
            .filter_map(|&at| {
                let instance = font.instances.get(at)?;
                let stem = (!is_static(instance)).then(|| setting_of(settings.as_deref(), at)?.get("stem")?.as_str()).flatten();
                Some(stem.unwrap_or(&instance.name).to_owned())
            })
            .collect();
        let row = |(at, name): (&usize, &String)| (font.instances.get(*at).is_some_and(|one| is_off(font, one)), name.clone());
        let pale = implied.iter().map(|stem| (true, stem.clone()));
        let rows: Vec<(bool, String)> = order.iter().zip(&names).map(row).chain(pale).collect();
        let group = |heading, rows: &'_ [(bool, String)]| (heading, rows.to_vec());
        let parts = [group("Instances", rows.get(..styles).unwrap_or_default()), group("Variable", rows.get(styles..).unwrap_or_default())];
        let groups: Vec<HeadedGroup<'_>> = parts
            .iter()
            .filter(|(_, rows)| !rows.is_empty())
            .map(|(heading, rows)| HeadedGroup { heading, rows: rows.iter().map(|(off, name)| HeadedRow { name, off: *off }).collect() })
            .collect();
        let mut picked: Vec<usize> = order.iter().enumerate().filter(|(_, at)| chosen.contains(at)).map(|(row, _)| row).collect();
        picked.extend(self.implied.map(|setting| order.len().saturating_add(setting)));
        let picture = |ui: &Ui, row: usize, place: Rect, off: bool| {
            let look = Look::of(ui);
            let ink = if off { look.quiet } else { look.text };
            if row >= styles {
                icons::paint(ui.painter(), place.center(), "axis", size::ICON, ink);
                return;
            }
            let Some(&at) = order.get(row) else { return };
            if let Some((path, advance)) = shapes.borrow().letter(at).filter(|(path, _)| !path.elements().is_empty()) {
                let letter = [(path, advance)];
                let wide = glyphcraft_widgets::blocks::drawn_word_width(place.height() * 0.8, font.units_per_em, &letter);
                let room = Rect::from_center_size(place.center(), vec2(wide.min(place.width()), place.height() * 0.8));
                drawn_word(ui.painter(), room, font.units_per_em, &letter, ink);
            } else {
                pale_letter(ui.painter(), place, look.pale);
            }
        };
        let height = (ui.available_height() - size::control() - gap::s()).max(size::control());
        let wanted = Cell::new(None);
        let menu = |ui: &mut Ui, row: usize| {
            for (label, want) in [("Duplicate", Want::Duplicate), ("Rename", Want::Rename), ("Delete", Want::Delete)] {
                // A variable font made by the export itself is no entry.
                if menu_row(ui, label, row < order.len()) {
                    wanted.set(Some((row, want)));
                }
            }
        };
        let did = HeadedList { groups: &groups, chosen: &picked, picture: &picture, menu: &menu }.show(ui, height);
        if let Some((row, want)) = wanted.get()
            && let Some(at) = order.get(row).copied()
        {
            // All that is chosen, when the row is part of it.
            let these = if chosen.contains(&at) { chosen.to_vec() } else { vec![at] };
            match want {
                Want::Duplicate => self.add(cx, hand, "font.instance.duplicate", json!({"instances": these})),
                Want::Delete => hand.run(cx, "font.instance.remove", json!({"instances": these})),
                Want::Rename => {
                    self.renaming = true;
                    return Some((vec![at], None));
                }
            }
        }
        ui.add_space(gap::xs());
        let mut add: Option<(&'static str, Value)> = None;
        ui.horizontal(|ui| {
            menu_button(ui, "plus", "Add", true, |ui| {
                if menu_row(ui, "New Instance", true) {
                    add = Some(new_style(font, &chosen));
                }
                let free = without_instance(font);
                if menu_row(ui, "One for Each Master", !free.is_empty()) {
                    add = Some(("font.instance.addForEachMaster", json!({"masters": free})));
                }
                if menu_row(ui, "Several Instances…", !font.axes.is_empty()) {
                    cx.open("23.4.2");
                }
                if menu_row(ui, "Add Name Particles…", !font.axes.is_empty()) {
                    cx.open("23.4.9");
                }
                if menu_row(ui, "Variable Font", !font.axes.is_empty()) {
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
            Did::Chose(rows) => {
                let entries: Vec<usize> = rows.iter().filter_map(|row| order.get(*row).copied()).collect();
                let own = || rows.iter().find_map(|row| row.checked_sub(order.len()));
                let own = if entries.is_empty() { own() } else { None };
                Some((entries, own))
            }
            Did::Moved(from, to) => {
                let end = if from < styles { styles } else { order.len() };
                let from = order.get(from).copied()?;
                // Behind the last row of its group is behind the entry that stands there.
                let to = if to < end { order.get(to).copied()? } else { order.get(end.saturating_sub(1))?.saturating_add(1) };
                let to = if to > from { to.saturating_sub(1) } else { to };
                hand.run(cx, "font.instance.reorder", json!({"instance": from, "toIndex": to}));
                None
            }
        }
    }

    /// Runs a command that adds exports, and chooses what it added.
    pub fn add(&self, cx: &Cx<'_>, hand: &Hand, command: &'static str, params: Value) {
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

    /// Chooses a style from the page of another one.
    pub fn choose(&self, font: &Font, at: usize) {
        *self.next.borrow_mut() = font.instances.get(at).map(|instance| vec![instance.style_id]);
    }

    fn page(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, font: &Font) {
        let chosen: Vec<&Instance> = places_of(of).into_iter().filter_map(|at| font.instances.get(at)).collect();
        let speaks = regional::speaks(&chosen);
        if chosen.iter().all(|one| !is_static(one)) {
            self.variable_page(ui, cx, hand, Source::Entry { answer, of }, font);
        } else {
            self.style_page(ui, cx, hand, answer, of, font, &chosen);
        }
        let speaks = self.regional.show(ui, cx, hand, of, font, &chosen) || speaks;
        let entries = Row::all(answer, "params");
        let kept = entries.iter().find(|entry| entry.key() == KEEP).or_else(|| entries.iter().find(|entry| entry.key() == REMOVE)).copied();
        // Every entry of the kind that is shown: a file can hold two, and both count.
        let listed = kept.map(|kept| {
            entries.iter().filter(|entry| entry.key() == kept.key()).filter_map(|entry| entry.value()).flat_map(names_of).collect::<Vec<_>>()
        });
        let named = listed.as_ref().is_some_and(|names| names.iter().any(|name| !regional::is_left_out(name)));
        let kept_key = kept.map(|kept| kept.key().to_owned());
        self.glyphs(ui, cx, hand, of, font, kept_key.as_deref(), listed);
        filters::show(ui, cx, hand, &self.sheet, answer, of, &mut self.narrow);
        let color = self.colors.show(ui, cx, hand, of, font, &chosen);
        let has_a_place = |entry: &Row<'_>| match entry.key() {
            FILTER | PRE_FILTER | LOCATION => true,
            key if OWN_PLACES.contains(&key) => true,
            RENAME => speaks,
            REMOVE if speaks && entry.value().is_some_and(|value| names_of(value).iter().all(|name| regional::is_left_out(name))) => true,
            key if color.contains(&key) => true,
            // A list that names no glyph is an entry to fill in.
            key => named && kept_key.as_deref() == Some(key),
        };
        let rare: Vec<&Row<'_>> = entries.iter().filter(|entry| !has_a_place(entry)).collect();
        let mut add = false;
        part(ui, "Parameters", |ui| add = icon_button(ui, "plus", "Add an entry", true));
        // The names that have no place above.
        const PLACED: &[&str] = &["name", STYLE_NAMES, "weightClass", "widthClass", "exports", "isBold", "isItalic", "linkStyle"];
        let variable = chosen.iter().all(|one| !is_static(one));
        if variable && let Some(name) = Row::find(answer, "general", "name") {
            self.sheet.field(ui, cx, hand, answer, "Name", name, Some(STYLE_NAMES));
        }
        for name in Row::all(answer, "general").into_iter().filter(|name| !PLACED.contains(&name.key())) {
            self.sheet.field(ui, cx, hand, answer, name.label(), name, None);
        }
        self.sheet.entries(ui, cx, hand, answer, rare.iter().map(|entry| **entry));
        if add {
            self.sheet.add_entry(ui);
        }
        let language = (LANGUAGE, "Language", "The forms of one language become the normal ones.");
        let offered: &[(&str, &'static str, &'static str)] = if speaks || !regional::any(font) { &[] } else { &[language] };
        if self.sheet.finder(ui, cx, hand, &answer.asked, offered).is_some() {
            self.regional.ask(of);
        }
    }

    /// The large box with a name, which is drawn by `draw` and typed into after a click. Gives what was entered.
    pub fn name_box(&mut self, ui: &mut Ui, of: &Value, name: &'static str, text: &str, width: f32, draw: &dyn Fn(&Ui, Rect)) -> Option<String> {
        const HIGH: f32 = 52.0;
        let (place, response) = ui.allocate_exact_size(vec2(width, HIGH), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {text}", t(name))));
        let look = Look::of(ui);
        ui.painter().rect(place, size::RADIUS_MENU, look.paper, look.rule(), egui::StrokeKind::Inside);
        if response.has_focus() {
            ui.painter().rect_stroke(place, size::RADIUS_MENU, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
        }
        let inside = place.shrink2(vec2(gap::m(), gap::xs()));
        // A field that was open for other entries is dropped.
        let of = of.to_string();
        let Some((_, mut typed)) = self.typed.take().filter(|(for_these, _)| *for_these == of) else {
            if text.is_empty() {
                glyphcraft_kit::controls::words(ui, inside, name, look.quiet);
            } else {
                draw(ui, inside);
            }
            let response = response.on_hover_text(t(name));
            // The page still shows the entries before for a moment, and a field opened then would be dropped with them.
            if response.clicked() || !self.sheet.is_late() && std::mem::take(&mut self.renaming) {
                self.typed = Some((of, text.to_owned()));
            }
            return None;
        };
        let field = Rect::from_center_size(inside.center(), vec2(inside.width(), size::control()));
        match glyphcraft_kit::controls::field_in_place(ui, field, name, &mut typed) {
            None if glyphcraft_kit::controls::field_escape(ui) => None,
            None => {
                self.typed = Some((of, typed));
                None
            }
            Some(glyphcraft_kit::controls::Typed::Left) => None,
            Some(_) => (typed.trim() != text).then(|| typed.trim().to_owned()),
        }
    }

    /// Which glyphs the export has: all, or those one of the two entries names.
    #[expect(clippy::too_many_arguments, reason = "the answer and the entries of the list")]
    fn glyphs(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, of: &Value, font: &Font, kept: Option<&str>, listed: Option<Vec<String>>) {
        let which = kept.map_or(0, |key| if key == KEEP { 1 } else { 2 });
        let names = Some(listed.unwrap_or_default());
        // What an export for one language leaves out is said by its language.
        let names = names.map(|names| names.into_iter().filter(|name| !regional::is_left_out(name)).collect::<Vec<_>>());
        let which = if which == 2 && names.as_ref().is_some_and(Vec::is_empty) { 0 } else { which };
        rule(ui);
        let Some((which, names)) = self.narrow.headed(ui, &format!("glyphs {of}"), which, names, font.glyphs.len()) else { return };
        let of = places_of(of);
        hand.work(cx, move |session| {
            let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
            let mut steps = Vec::new();
            for (at, export) in of.iter().filter_map(|at| Some((json!(at), font.instances.get(*at)?))) {
                // Once for each entry: a step removes the first one.
                let there = export.params.0.iter().filter_map(|param| [KEEP, REMOVE].into_iter().find(|key| param.name == *key));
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

/// The page beside the list, with room around it.
fn scrolled(ui: &mut Ui, page: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.add_space(AROUND);
        ui.set_width((ui.available_width() - AROUND).max(1.0));
        page(ui);
        ui.add_space(AROUND);
    });
}

/// Without any entry: what an export makes then, one font from the first master.
fn none(ui: &mut Ui, cx: &Cx<'_>, font: &Font) {
    let (Some(doc), Some(master)) = (cx.doc(), font.masters.first()) else { return };
    ui.add_space(AROUND);
    let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let word = Word::set(font, &master.id, &font.family_name);
    let em = f32::from(font.units_per_em.max(1));
    let scale = (44.0 / em).min(place.width() / word.width.max(1.0) as f32);
    if Word::complete(cx, doc, &master.id, &font.family_name) {
        let left = at_start(place, word.width as f32 * scale).left();
        word.paint(ui.painter(), cx, doc, &master.id, pos2(left, place.top() + 46.0), scale, Look::of(ui).text);
    } else {
        words_in(ui, place, own(&font.family_name), FontId::proportional(28.0), Look::of(ui).text, Align2::LEFT_CENTER);
    }
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    let words = fill!("1 file from the master {name}", name = font.master_name(master));
    words_in(ui, line, words, FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::LEFT_CENTER);
}

/// `place` moved so that what is drawn from its left, `wide` points wide, stands at the start of it: a word in the letters of the
/// font runs to the right in every language.
pub fn at_start(place: Rect, wide: f32) -> Rect {
    let word = Rect::from_min_size(place.min, vec2(wide.min(place.width()), place.height()));
    place.translate(vec2(Way::of(place).rect(word).left() - place.left(), 0.0))
}

/// The n of the app, pale, for a style whose font has no drawing to show.
pub fn pale_letter(painter: &egui::Painter, place: Rect, ink: egui::Color32) {
    painter.text(place.center(), Align2::CENTER_CENTER, "n", FontId::proportional(place.height() * 0.7), ink);
}

/// The line between two parts of a page.
pub fn rule(ui: &mut Ui) {
    let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0 * gap::m()), Sense::hover());
    ui.painter().hline(place.x_range(), place.center().y, Look::of(ui).rule());
}

/// A part of a page: a line, its heading with `add` at the end.
pub fn part(ui: &mut Ui, title: &'static str, add: impl FnOnce(&mut Ui)) {
    rule(ui);
    page::heading(ui, title, add);
}

/// Whether an entry goes into no font.
pub fn is_off(font: &Font, instance: &Instance) -> bool {
    if !is_static(instance) {
        return !instance.exports;
    }
    !instance.makes_static_font() && (font.axes.is_empty() || !instance.is_named_in_variable_fonts())
}

/// What `font.instance.variableFontSettings` says of the entry at `at`.
pub fn setting_of(settings: Option<&Value>, at: usize) -> Option<&Value> {
    let all = settings?.get("settings")?.as_array()?;
    all.iter().find(|one| one.get("instance").and_then(Value::as_u64) == u64::try_from(at).ok())
}

/// Says into which fonts styles go; `None` leaves a style as it is. A style that goes into neither kind is switched off,
/// which other apps read, too.
pub fn set_into(cx: &Cx<'_>, hand: &Hand, of: Vec<usize>, in_static: Option<bool>, in_variable: Option<bool>) {
    hand.work(cx, move |session| {
        let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
        let mut steps = Vec::new();
        for (at, one) in of.iter().filter_map(|at| Some((*at, font.instances.get(*at)?))).filter(|(_, one)| is_static(one)) {
            let fixed = in_static.unwrap_or_else(|| one.makes_static_font());
            let variable = !font.axes.is_empty() && in_variable.unwrap_or_else(|| one.is_named_in_variable_fonts());
            let on = fixed || variable;
            let params = json!({"instances": [at], "active": on, "inStatic": fixed || !on, "inVariable": variable || !on || font.axes.is_empty()});
            steps.push(("font.instance.set", params));
        }
        batch(session, "Edit Font Info", steps)
    });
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
pub fn class_of(value: &Value) -> Option<u64> {
    as_number(value).filter(|class| (1.0..=1000.0).contains(class)).map(|class| class.round() as u64)
}

/// `400 Regular` as it shows, or the number alone where it has no name.
pub fn weight_words(class: u64) -> String {
    WEIGHTS.iter().find(|(known, _)| u64::from(*known) == class).map_or_else(|| class.to_string(), |(class, name)| format!("{class} {}", t(name)))
}

/// The class of a number, of a name in English or in the language of the window, or of both as the menu writes them.
pub fn weight_of(typed: &str) -> Option<u16> {
    let plain = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
    let typed = typed.trim();
    let start = typed.split([':', ' ']).next().unwrap_or_default();
    let number = start.parse::<u16>().ok().filter(|class| (1..=1000).contains(class));
    let wanted = plain(typed);
    number.or_else(|| WEIGHTS.iter().find(|(_, name)| plain(name) == wanted || plain(t(name)) == wanted).map(|(class, _)| *class))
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

/// The number users see for an instance: its own, or the one that follows from the internal number.
pub fn external(font: &Font, axis: usize, instance: &Instance) -> f64 {
    if instance.params.get(LOCATION).is_some() {
        axes::instance_user_value(font, axis, instance)
    } else {
        axes::mapping(font, axis).to_user(instance.location.design(&font.axes, axis))
    }
}

/// What the axis gives at a style's place, where the number the style states for users is another. Without an `Axis
/// Mappings` parameter the axis follows from what masters and styles state, so this style is left out of it where the others
/// reach around its place.
pub fn external_off(font: &Font, axis: usize, at: usize) -> Option<(f64, f64)> {
    let instance = font.instances.get(at)?;
    instance.params.get(LOCATION)?;
    let place = instance.location.design(&font.axes, axis);
    let mut places = font.masters.iter().map(|m| m.location.design(&font.axes, axis));
    places.next()?;
    let others = font.instances.iter().enumerate().filter(|(i, one)| *i != at && is_static(one));
    let (mut below, mut above) = (false, false);
    for one in others.map(|(_, one)| one.location.design(&font.axes, axis)) {
        below |= one <= place;
        above |= one >= place;
    }
    let mapped = if below && above {
        let mut rest = font.clone();
        std::sync::Arc::make_mut(&mut rest.instances).remove(at);
        axes::mapping(&rest, axis).to_user(place)
    } else {
        axes::mapping(font, axis).to_user(place)
    };
    let stated = external(font, axis, instance);
    ((stated - mapped).abs() >= 1.0).then_some((stated, mapped))
}

/// Where on `axis` the number `user` stands, by what the masters and the other instances state.
pub fn place_of(font: &Font, axis: usize, at: usize, user: f64) -> f64 {
    let mut rest = font.clone();
    if at < rest.instances.len() {
        std::sync::Arc::make_mut(&mut rest.instances).remove(at);
    }
    axes::mapping(&rest, axis).to_design(user)
}

/// Gives instances a number for users on an axis; those of the other axes are written down with it. An emptied field takes them
/// away again.
pub fn set_external(cx: &Cx<'_>, hand: &Hand, of: &Value, axis: usize, number: Option<f64>) {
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
    pub fn show(&mut self, ui: &mut Ui, id: &str, label: &'static str, now: usize, names: Option<Vec<String>>) -> Option<(usize, Vec<String>)> {
        self.choice(ui, id, label, now, names, None)
    }

    /// [`Narrow::show`] as a part of a page of its own, headed Glyphs; `total` is how many the font has.
    pub fn headed(&mut self, ui: &mut Ui, id: &str, now: usize, names: Option<Vec<String>>, total: usize) -> Option<(usize, Vec<String>)> {
        self.choice(ui, id, "Glyphs", now, names, Some(total))
    }

    fn choice(
        &mut self,
        ui: &mut Ui,
        id: &str,
        label: &'static str,
        now: usize,
        names: Option<Vec<String>>,
        total: Option<usize>,
    ) -> Option<(usize, Vec<String>)> {
        const CHOICES: [&str; 3] = ["All", "Only These", "All But These"];
        let shown = self.wanted.get(id).copied().unwrap_or(now);
        let mut choices: [Label<'_>; 3] = CHOICES.map(Into::into);
        if let (Some(total), Some(all)) = (total, choices.first_mut()) {
            *all = fill!("All {count}", count = total);
        }
        let mut did = None;
        let mut picked = |ui: &mut Ui| {
            let width = 160.0 + longer(ui, &choices);
            let Some(which) = pick(ui, label, shown, &choices, width).filter(|which| *which != shown) else { return };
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
        };
        match total {
            Some(_) => page::heading(ui, label, picked),
            None => row(ui, label, &mut picked),
        }
        if shown > 0 {
            let text = names.as_ref().map(|names| names.join(" "));
            let cursor = self.cursor.as_ref().filter(|(of, cursor)| of == id && !cursor.granted()).map(|(_, cursor)| cursor.clone());
            let line = Line::new("Glyph names", text.as_deref()).gray("Names of glyphs, with spaces between them").lines(2).cursor(cursor);
            let entered = tall_row(ui, "", line.height(), |ui| {
                let width = ui.available_width() - 2.0 * (size::control() + gap::s());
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
