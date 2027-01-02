//! 22.1.2 Masters: the masters at the left; at the right the chosen ones, each number beside what it measures.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, Align2, FontId, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{Heading, button, icon_button, words};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::shown_metrics::italic_angle;
use glyphcraft_kit::engine::model::{self, Master, axes};
use glyphcraft_kit::menu::{menu_button, menu_line, menu_row, submenu};
use glyphcraft_kit::{Cx, Look, Now, Value, gap, json, own, size, t, unsorted};
use glyphcraft_widgets::blocks::{MapCell, Spacing, master_map};
use glyphcraft_widgets::fields::{Num, SEVERAL};
use glyphcraft_widgets::finder::{Choice, Finder};
use glyphcraft_widgets::form::{LABEL, row, warn};
use glyphcraft_widgets::side_list::{self, Did, Item};
use glyphcraft_widgets::{Answer, Asked};

use crate::carry::Came;
use crate::master_parts::{self, part};
use crate::other_glyphs::{self, Offer};
use crate::page::{self, Naming, Word, field_row};
use crate::sheet::{Hand, Mark, Row, Sheet, batch, main_text, row_step, tell, warnings};
use crate::square_part;

const ANGLE: &str = "italic angle";
/// The tag of the axis from upright to italic.
const ITALIC: &str = "ital";
pub const LOCATION: &str = "Axis Location";
pub const FIELD: f32 = 76.0;

/// The list at the left, the room around the page at its right, and the width under which the page is one column.
const LIST: f32 = 200.0;
const AROUND: f32 = 20.0;
pub const ONE_COLUMN: f32 = 480.0;
/// The icon and the name of a master.
const HEAD: f32 = 52.0;
const ICON_BOX: f32 = 58.0;
/// The em of the name in the letters of the master, and of the letter in the icon box.
const LARGE: f32 = 24.0;

/// The choice a command made, for the next frame: the masters it added.
type Next = Rc<RefCell<Option<Vec<String>>>>;

/// A master of another open font: how the search shows it, and the question about the glyphs only that font has.
type Other = (Choice, Offer);
type Others = Rc<RefCell<Vec<Other>>>;

pub struct Masters {
    pub(crate) to_metrics: bool,
    /// A line of the picture of the heights that is dragged.
    pub(crate) line_drag: Option<crate::master_parts::LineDrag>,
    pub sheet: Sheet,
    chosen: Vec<String>,
    next: Next,
    /// The search for the glyph that is the icon of a master.
    icon: Finder,
    /// The name is being typed.
    naming: Naming,
    /// The masters of the other open fonts, asked for and then on show, each with what the command calls it.
    others: Others,
    other_masters: Vec<Other>,
    /// The masters there were when the glyphs of another font were asked about: a new one is chosen.
    before: Option<Vec<String>>,
    other: Finder,
    pub stems: Finder,
    pub proposed: Asked,
    /// The line spacing of the first chosen master as a build has it, and the rows it was worked out from.
    pub spacing: Option<(Rc<Value>, String, Option<Spacing>)>,
}

impl Masters {
    /// Scrolls to the vertical metrics when the page is next drawn.
    pub fn show_metrics(&mut self) {
        self.to_metrics = true;
    }

    /// Shows the values of the master `id`.
    pub fn choose(&mut self, id: String) {
        self.chosen = vec![id];
        self.before = None;
    }

    pub fn new() -> Masters {
        Masters {
            to_metrics: false,
            line_drag: None,
            sheet: Sheet::new("master").without_focus(),
            chosen: Vec::new(),
            next: Next::default(),
            icon: Finder::default(),
            naming: Naming::default(),
            others: Others::default(),
            other_masters: Vec::new(),
            before: None,
            other: Finder::default(),
            stems: Finder::default(),
            proposed: Asked::default(),
            spacing: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(font) = cx.font() else { return };
        if let Some(added) = self.next.borrow_mut().take() {
            self.chosen = added;
            self.naming.open();
            self.sheet.focus("name");
        }
        match self.sheet.arrived.take() {
            Some(Came::Copies(new)) => self.chosen = new,
            Some(Came::Masters(offer)) => self.add_others(cx, hand, font, offer),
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

        // The list and the page reach to the edges of the window's content.
        let room = ui.available_rect_before_wrap();
        let all = Rect::from_min_max(room.min - vec2(gap::m(), gap::m()), room.max + vec2(gap::m(), 0.0));
        ui.allocate_rect(room, Sense::hover());
        ui.set_clip_rect(ui.clip_rect().union(all));
        let edge = all.left() + LIST;
        ui.painter().vline(edge - 0.5, all.y_range(), Look::of(ui).rule());
        let list = Rect::from_min_max(all.min, pos2(edge, all.bottom())).shrink(gap::s());
        let mut side = ui.new_child(UiBuilder::new().id_salt("list").max_rect(list).layout(Layout::top_down(Align::Min)));
        let then = self.list(&mut side, cx, hand);
        let right = Rect::from_min_max(pos2(edge, all.top()), all.max);
        let mut side = ui.new_child(UiBuilder::new().id_salt("page").max_rect(right).layout(Layout::top_down(Align::Min)));
        let ui = &mut side;
        if let Some(answer) = self.sheet.answer(ui, cx, Some(json!(chosen))) {
            let of = answer.asked.get("targets").cloned().unwrap_or_default();
            ui.push_id(of.to_string(), |ui| {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Frame::new().inner_margin(AROUND).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.page(ui, cx, hand, &answer, &of);
                    });
                });
            });
        }
        // After the page: a field that is still open belongs to the masters it was opened for.
        if let Some(chosen) = then {
            (self.chosen, self.naming) = (chosen, Naming::default());
        }
    }

    /// Adds masters of another font; asks first when that font has more glyphs.
    fn add_others(&mut self, cx: &Cx<'_>, hand: &Hand, font: &model::Font, offer: Offer) {
        if offer.glyphs.is_empty() {
            add_master(cx, hand, &self.next, "font.master.addFromOtherFont", json!({"sources": offer.sources}));
        } else {
            self.before = Some(font.masters.iter().map(|master| master.id.clone()).collect());
            other_glyphs::ask(cx, &offer);
        }
    }

    /// The masters; gives the new choice.
    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) -> Option<Vec<String>> {
        let (doc, font) = (cx.doc()?, cx.font()?);
        let items: Vec<Item<'_>> = font.masters.iter().map(|master| Item { name: &master.name, off: false }).collect();
        let at: Vec<usize> = font.masters.iter().enumerate().filter(|(_, master)| self.chosen.contains(&master.id)).map(|(at, _)| at).collect();
        let thumb = |ui: &Ui, at: usize, place: Rect| {
            let Some(master) = font.masters.get(at) else { return };
            small_letter(ui, cx, doc, master, icon_of(font, master), place);
        };
        let mut add: Option<(&'static str, Value)> = None;
        let did = side_list::show(ui, "masters", &items, &at, Some(&thumb), |ui| {
            menu_button(ui, "plus", "Add", true, |ui| {
                if menu_row(ui, "Duplicate", !self.chosen.is_empty()) {
                    add = Some(("font.master.duplicate", json!({"masters": self.chosen})));
                }
                if menu_row(ui, "New", true) {
                    add = Some(("font.master.add", json!({})));
                }
                if font.instances.iter().any(is_static) {
                    submenu(ui, "From Export", |ui| {
                        for (at, instance) in font.instances.iter().enumerate().filter(|(_, instance)| is_static(instance)) {
                            ui.push_id(at, |ui| {
                                if menu_row(ui, unsorted(&instance.name), true) {
                                    add = Some(("font.instance.toMaster", json!({"instance": at})));
                                }
                            });
                        }
                    });
                } else {
                    menu_row(ui, "From Export", false);
                }
                menu_line(ui);
                if menu_row(ui, "From Other Font…", true) {
                    other_masters(cx, hand, &self.others);
                }
            });
            if icon_button(ui, "minus", "Delete with its drawings and kerning", self.chosen.len() < font.masters.len()) {
                hand.run_and_tell(cx, "font.master.remove", json!({"masters": self.chosen}));
            }
        });
        if !self.others.borrow().is_empty() && !self.other.is_open() {
            self.other_masters = self.others.take();
            self.other.open(ui);
        }
        if self.other.is_open() {
            let what = t(
                "It comes with its name, numbers, drawings, heights and kerning. If that font has more glyphs, you can choose which of them come along.",
            );
            let choices: Vec<Choice> = self.other_masters.iter().map(|(choice, _)| Choice { what: what.to_owned(), ..choice.clone() }).collect();
            if let Some(key) = self.other.show(ui, "From Other Font", &choices)
                && let Some((_, offer)) = self.other_masters.iter().find(|(choice, _)| choice.key == key)
            {
                self.add_others(cx, hand, font, offer.clone());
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
        ui.spacing_mut().item_spacing.y = gap::s();
        self.head(ui, cx, hand, answer, of, &masters);
        ui.add_space(gap::xs());
        let mut taken = None;
        if ui.available_width() < ONE_COLUMN {
            numbers(ui, cx, hand, answer, of, &masters);
            taken = map(ui, cx, first, &self.chosen);
        } else {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| numbers(ui, cx, hand, answer, of, &masters));
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| taken = map(ui, cx, first, &self.chosen));
            });
        }
        twins(ui, cx, hand, &masters);
        master_parts::metrics(self, ui, cx, hand, answer, of, first);
        if square_part::shown(font, first) {
            square_part::square(ui, cx, hand, of, first);
        }
        master_parts::stems(self, ui, cx, hand, answer, of, first);
        master_parts::spacing(self, ui, cx, hand, answer, of, first);
        master_parts::parameters(&mut self.sheet, ui, cx, hand, answer, first);
        let stated = Row::all(answer, "numbers");
        if !stated.is_empty() {
            part(ui, "Number Values", |_| {});
            for number in &stated {
                crate::masters::cells(ui, |ui| {
                    let (place, _) = ui.allocate_exact_size(vec2(LABEL, size::control()), Sense::hover());
                    words(ui, place, own(number.text("name")), Look::of(ui).text);
                    if let Some(value) = Num::now(own(number.text("name")), number.now("value")).show(ui, FIELD) {
                        hand.run(cx, "font.master.setNumber", json!({"masters": of, "number": number.number("index"), "value": value}));
                    }
                });
            }
        }
        self.sheet.finder(ui, cx, hand, &answer.asked, &[]);
        if let Some(id) = taken {
            (self.chosen, self.naming) = (vec![id], Naming::default());
        }
    }

    /// The icon, and the name in the letters of the master; a click or Return makes the name a field.
    fn head(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, masters: &[&Master]) {
        let (Some(doc), Some(font), Some(first)) = (cx.doc(), cx.font(), masters.first()) else { return };
        let Some(field) = Row::find(answer, "general", "name") else { return };
        let icon = icon_of(font, first);
        let same = masters.iter().all(|master| icon_of(font, master) == icon);
        let text = main_text(field).unwrap_or_default();
        let look = Look::of(ui);
        let mut open = false;
        self.sheet.markable_as(ui, &[Mark::of(field)], "Name", None, |sheet, ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap::m();
                let (place, response) = ui.allocate_exact_size(vec2(ICON_BOX, size::row(HEAD)), Sense::click());
                let what = if same { format!("Icon: {icon}") } else { "Icon: Multiple Values".to_owned() };
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &what));
                framed(ui, place, &response);
                if !same {
                    words(ui, place.shrink(gap::s()), "—", look.quiet);
                } else {
                    small_letter(ui, cx, doc, first, icon, place.shrink(gap::s()));
                }
                open = response.on_hover_text("Choose the glyph of the icon").clicked();

                let width = ui.available_width().max(1.0);
                let (place, _) = ui.allocate_exact_size(vec2(width, size::row(HEAD)), Sense::hover());
                if self.naming.is_open() {
                    let mut inside = ui.new_child(UiBuilder::new().max_rect(place.shrink2(vec2(0.0, (size::row(HEAD) - size::control()) / 2.0))));
                    sheet.name_line(&mut inside, cx, hand, answer, field, width, 1, None, Some("Name"));
                    self.naming.after(ui, place, &text);
                } else {
                    let response = ui.interact(place, ui.scope_id().with("name"), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Name: {text}")));
                    framed(ui, place, &response);
                    let inside = place.shrink2(vec2(gap::m(), 0.0));
                    let word = Word::set(&doc.font, &first.id, &text);
                    if field.is("mixed") {
                        words(ui, inside, SEVERAL, look.quiet);
                    } else if word.width > 0.0 && page::letter_for(cx, doc, &first.id, "n").is_some() {
                        let scale = (LARGE / f32::from(font.units_per_em.max(1))).min(inside.width() / word.width as f32);
                        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(inside));
                        word.paint(&painter, cx, doc, &first.id, pos2(inside.left(), inside.center().y + LARGE * 0.3), scale, look.text);
                    } else if text.is_empty() {
                        words(ui, inside, "Name", look.quiet);
                    } else {
                        words(ui, inside, unsorted(&text), look.text);
                    }
                    if response.on_hover_cursor(egui::CursorIcon::Text).on_hover_text("Name").clicked() {
                        self.naming.open();
                        sheet.focus("name");
                    }
                }
            });
        });
        tell(ui, field.sentences());
        if open {
            self.icon.open(ui);
        }
        if self.icon.is_open() {
            let choices: Vec<Choice> = font
                .glyphs
                .iter()
                .map(|glyph| Choice { key: glyph.name.clone(), name: glyph.name.clone(), also: String::new(), what: String::new() })
                .collect();
            if let Some(glyph) = self.icon.show(ui, "Icon", &choices) {
                hand.run(cx, "font.master.set", json!({"masters": of, "icon": glyph}));
            }
        }
    }
}

/// The letter of a master's icon; in a font without drawings a pale n of the app.
fn small_letter(ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &Master, icon: &str, place: Rect) {
    let look = Look::of(ui);
    match page::letter_for(cx, doc, &master.id, icon) {
        Some(letter) => cx.letters.paint_in(ui.painter(), doc, letter, &master.id, place, look.text),
        None => {
            ui.painter().text(place.center(), Align2::CENTER_CENTER, "n", FontId::proportional(place.height() * 0.7), look.pale);
        }
    }
}

/// The ground and the edge of a large field.
fn framed(ui: &Ui, place: Rect, response: &egui::Response) {
    let look = Look::of(ui);
    ui.painter().rect_filled(place, size::RADIUS, look.paper);
    let edge = if response.has_focus() { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.edge) };
    ui.painter().rect_stroke(place, size::RADIUS, edge, StrokeKind::Inside);
}

/// Two numbers for each axis, yours and what users see, and the italic angle.
fn numbers(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, masters: &[&Master]) {
    let Some(font) = cx.font() else { return };
    let rows = Row::all(answer, "axes");
    if !font.axes.is_empty() {
        field_row(ui, "", size::SMALL, |ui| {
            for name in ["Internal", "External"] {
                let (place, _) = ui.allocate_exact_size(vec2(FIELD, size::SMALL), Sense::hover());
                words(ui, place, name, Look::of(ui).quiet);
            }
        });
    }
    for (at, axis) in rows.into_iter().enumerate() {
        let Some(tag) = font.axes.get(at).map(|axis| axis.tag.as_str()) else { continue };
        ui.push_id(tag, |ui| {
            field_row(ui, axis.text("name"), size::control(), |ui| {
                if let Some(value) = Num::now("Internal", axis.now("value")).show(ui, FIELD) {
                    hand.run(cx, "font.master.setAxisLocation", json!({"masters": of, "location": {tag: value}}));
                }
                let seen = |master: &&Master| {
                    if axes::uses_axis_locations(font) { axes::master_user_value(font, at, master) } else { follows(font, at, master) }
                };
                let now = Now::of(masters.iter().map(|master| Some(rounded(seen(master)))));
                let field = Num::now("External", now).follows(!axes::uses_axis_locations(font));
                if let Some(number) = field.entered(ui, FIELD) {
                    set_seen(cx, hand, of, at, number);
                }
            });
        });
    }
    let angle = Row::all(answer, "metrics").into_iter().find(|line| line.is("angle"));
    field_row(ui, "Italic Angle", size::control(), |ui| {
        let now = angle.map_or(Now::One(Some(0.0)), |line| line.now("position"));
        if let Some(degrees) = Num::now("Italic Angle", now).show(ui, FIELD) {
            set_angle(cx, hand, of, angle.and_then(|line| line.number("index")), degrees);
        }
    });
}

/// Says when two masters have the same number on every axis. Where one of them leans more than the other, an axis
/// for the italic is offered, or the number on the one there is.
fn twins(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, masters: &[&Master]) {
    let Some(font) = cx.font() else { return };
    let lean = |master: &Master| italic_angle(font, master, None).unwrap_or(0.0);
    let place = |master: &Master| (0..font.axes.len()).map(|at| master.location.design(&font.axes, at)).collect::<Vec<f64>>();
    let twin = |master: &Master| {
        let mine = place(master);
        font.masters.iter().find(|other| other.id != master.id && place(other) == mine)
    };
    let Some((master, other)) = masters.iter().find_map(|master| Some((*master, twin(master)?))) else { return };
    let (upright, italic) = if lean(master).abs() > lean(other).abs() { (other, master) } else { (master, other) };
    if lean(upright) == lean(italic) {
        if !font.axes.is_empty() {
            warn(ui, &format!("{} and {} have the same number on every axis. Give one of them another.", master.name, other.name));
        }
        return;
    }
    let axis = font.axes.iter().find(|axis| axis.tag == ITALIC);
    let (what, name) = match axis {
        Some(axis) => (format!("{} and {} have the same number on the axis {}.", upright.name, italic.name, axis.name), "Set Italic to 1"),
        None => (format!("The font needs an axis Italic to tell {} and {} apart.", upright.name, italic.name), "Add Italic Axis"),
    };
    warn(ui, &what);
    let mut go = false;
    row(ui, "", |ui| go = button(ui, name));
    if !go {
        return;
    }
    // The new axis is 0 for every master and export; each master that leans gets 1.
    let leaning: Vec<&str> = match axis {
        Some(_) => vec![&italic.id],
        None => font.masters.iter().filter(|master| lean(master) != 0.0).map(|master| &*master.id).collect(),
    };
    let set = ("font.master.setAxisLocation", json!({"masters": leaning, "location": {ITALIC: 1}}));
    let add = axis.is_none().then(|| ("font.axes.add", json!({"name": "Italic", "tag": ITALIC, "value": 0})));
    let steps: Vec<(&str, Value)> = add.into_iter().chain([set]).collect();
    hand.work(cx, move |session| batch(session, name, steps));
}

/// The masters where they stand on the first two axes, at the place of `shown` on the others; gives the clicked one.
fn map(ui: &mut Ui, cx: &Cx<'_>, shown: &Master, chosen: &[String]) -> Option<String> {
    let (doc, font) = (cx.doc()?, cx.font()?);
    if font.axes.is_empty() || font.masters.len() < 2 {
        return None;
    }
    let at = |master: &Master, axis: usize| master.location.design(&font.axes, axis);
    let here: Vec<&Master> = font.masters.iter().filter(|master| (2..font.axes.len()).all(|axis| at(master, axis) == at(shown, axis))).collect();
    let values = |axis: usize| {
        let mut values: Vec<f64> = here.iter().map(|master| at(master, axis)).filter(|value| value.is_finite()).collect();
        values.sort_by(f64::total_cmp);
        values.dedup();
        values
    };
    let across = values(0);
    let mut up = if font.axes.len() > 1 { values(1) } else { Vec::new() };
    up.reverse();
    let mut cells: Vec<MapCell<'_>> = Vec::new();
    let mut ids: Vec<&Master> = Vec::new();
    for master in here.iter().copied() {
        let Some(column) = across.iter().position(|&value| value == at(master, 0)) else { continue };
        let row = if up.is_empty() { Some(0) } else { up.iter().position(|&value| value == at(master, 1)) };
        let Some(row) = row else { continue };
        let is_chosen = chosen.contains(&master.id);
        // Two masters at one place share a cell, which the chosen one has.
        if let Some(there) = cells.iter().position(|cell| (cell.column, cell.row) == (column, row)) {
            if is_chosen && let (Some(cell), Some(id)) = (cells.get_mut(there), ids.get_mut(there)) {
                (cell.name, cell.chosen, *id) = (&master.name, true, master);
            }
            continue;
        }
        cells.push(MapCell { column, row, name: &master.name, chosen: is_chosen });
        ids.push(master);
    }
    let letter = |ui: &Ui, cell: usize, place: Rect, chosen: bool| {
        let Some(master) = ids.get(cell) else { return };
        let look = Look::of(ui);
        if let Some(letter) = page::letter_for(cx, doc, &master.id, icon_of(font, master)) {
            cx.letters.paint_in(ui.painter(), doc, letter, &master.id, place, if chosen { look.ink } else { look.quiet });
        }
    };
    let widest = ui.available_width() - gap::m();
    let taken = master_map(ui, widest, across.len(), up.len().max(1), &cells, &letter)?;
    ids.get(taken).map(|master| master.id.clone())
}

fn is_static(instance: &model::Instance) -> bool {
    instance.kind.as_deref() != Some("variable")
}

/// The glyph that stands for a master: the one its icon names, else its n.
pub fn icon_of<'a>(font: &model::Font, master: &'a Master) -> &'a str {
    master.icon.as_deref().filter(|icon| font.glyph(icon).is_some()).unwrap_or("n")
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

/// Runs a command that adds masters, and chooses what it added.
/// Asks for the masters of the other open fonts.
fn other_masters(cx: &Cx<'_>, hand: &Hand, others: &Others) {
    let (others, own) = (Rc::clone(others), cx.doc().map(|doc| doc.id));
    hand.work(cx, move |session| {
        let mut found = Vec::new();
        for (at, doc) in session.documents().iter().enumerate().filter(|(_, doc)| Some(doc.id) != own) {
            let title = doc.shown_name();
            let own = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
            for master in doc.font.masters.iter() {
                let choice = Choice {
                    key: format!("{at} {}", master.id),
                    name: format!("{title}  {}", doc.font.master_name(master)),
                    also: String::new(),
                    what: String::new(),
                };
                found.push((choice, Offer::new(doc, std::slice::from_ref(&master.id), own)));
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

pub fn cells(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::s();
        add(ui);
    });
}

/// A section whose **+** is a menu.
pub fn plus_menu(ui: &mut Ui, heading: &str, count: usize, tip: &str, mut rows: impl FnMut(&mut Ui), add: impl FnMut(&mut Ui)) {
    let _ = Heading::new(unsorted(heading)).count(count).controls(&mut |ui| menu_button(ui, "plus", unsorted(tip), true, &mut rows)).show(ui, add);
}

/// A section of `count` things with a **+**; `true` when it was pressed.
pub fn list_plus(ui: &mut Ui, heading: &str, count: usize, tip: &'static str, add: impl FnMut(&mut Ui)) -> bool {
    Heading::new(unsorted(heading)).count(count).buttons(&[("plus", tip, true)]).show(ui, add).is_some()
}
