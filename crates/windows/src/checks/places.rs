//! The right of the window Checks: where a kind of problem is. A picture of each place in a drawing with a ring around it, the
//! two sides of a kerning pair, a row for each value of a style, and a row of words for everything else.

use egui::{
    Align, Align2, Color32, FontId, Key, Painter, Rect, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use glyphcraft_kit::controls::{Face, button, font_as, fresh, icon_button, words, words_as_in, words_in};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::menu::{context_menu, menu_line, menu_row, submenu};
use glyphcraft_kit::{Cx, Label, Look, Way, count, fill, gap, icons, ours, own, size, t, way};
use glyphcraft_widgets::blocks::stop;
use kurbo::Shape as _;
use std::collections::BTreeSet;
use std::rc::Rc;

use super::found::{HINT, Kind, Shows, Spot, Unit, side_name};
use super::left::{ring, sign};
use super::values::{self, Values};
use super::{Deed, How, Marks};

/// What stays free at both sides, and the height of the head.
pub const SIDE: f32 = 18.0;
const HEAD: f32 = 50.0;
/// The distance between two pictures.
const GAP: f32 = 10.0;
/// The height of a picture with its words and its least width; the same for a pair.
const CARD: [f32; 2] = [158.0, 116.0];
const PAIR: [f32; 2] = [180.0, 190.0];
/// The height of the drawing in it, and what stays free around the letter.
const DRAWN: f32 = 118.0;
const PAIR_DRAWN: f32 = 136.0;
const FREE: f32 = 12.0;
/// The height of a row of words, and the room of the master or the style at its start, and its part of a narrow row.
const WORDS: f32 = 36.0;
const NAME: f32 = 140.0;
const NAME_PART: f32 = 0.35;
/// How strong the drawing of what is ignored is. Its words are in the quiet color, which stays readable.
pub const PALE: f32 = 0.6;
const MISSING: egui::Vec2 = vec2(62.0, 92.0);
const LETTER: f32 = 74.0;
/// The size of a letter that isn't drawn yet.
const BLANK: f32 = 56.0;

/// Nothing is wrong.
pub fn nothing(ui: &Ui, rect: Rect) {
    let look = Look::of(ui);
    let middle = rect.center();
    icons::paint(ui.painter(), middle - vec2(0.0, 16.0), "check", 44.0, look.good);
    let words = Rect::from_center_size(middle + vec2(0.0, 24.0), vec2(rect.width(), size::control()));
    words_in(ui, words, "No Problems", FontId::proportional(size::TITLE), look.text, Align2::CENTER_CENTER);
}

/// Pictures of one size side by side.
struct Grid {
    /// The units, by their places.
    units: Vec<usize>,
    columns: usize,
    wide: f32,
    high: f32,
    /// How far under the start of the list it begins.
    top: f32,
}

impl Grid {
    fn new(units: Vec<usize>, [high, least]: [f32; 2], room: f32, top: f32) -> Grid {
        let columns = (((room + GAP) / (least + GAP)) as usize).max(2);
        let wide = (room - (columns - 1) as f32 * GAP) / columns as f32;
        Grid { units, columns, wide: wide.max(1.0), high, top }
    }

    fn height(&self) -> f32 {
        self.units.len().div_ceil(self.columns) as f32 * (self.high + GAP)
    }

    fn place(&self, at: usize) -> Rect {
        let (column, row) = (at.checked_rem(self.columns).unwrap_or(0), at.checked_div(self.columns).unwrap_or(0));
        let corner = pos2(column as f32 * (self.wide + GAP), self.top + row as f32 * (self.high + GAP));
        Rect::from_min_size(corner, vec2(self.wide, self.high))
    }

    /// Which of them stand between two heights.
    fn seen(&self, low: f32, high: f32) -> std::ops::Range<usize> {
        let rows = seen(self.top, self.high + GAP, usize::MAX / self.columns.max(1), low, high);
        let end = rows.end.saturating_mul(self.columns).min(self.units.len());
        rows.start.saturating_mul(self.columns).min(end)..end
    }
}

/// The rows, each `high`, that stand between two heights in a list that begins at `top`.
fn seen(top: f32, high: f32, count: usize, from: f32, to: f32) -> std::ops::Range<usize> {
    let end = (((to - top) / high).ceil().max(0.0) as usize).min(count);
    (((from - top) / high).floor().max(0.0) as usize).min(end)..end
}

/// What each card needs.
struct Card<'a, 'c> {
    cx: &'a Cx<'c>,
    font: &'a Font,
    kind: &'a Kind,
    look: Look,
}

/// Shows the units `shown` of `kind`; `at` is the one that was opened last.
#[expect(clippy::too_many_arguments, reason = "the place, the kind and what is kept of it")]
pub fn show(
    ui: &mut Ui,
    cx: &Cx<'_>,
    rect: Rect,
    kind: &Kind,
    shown: &[usize],
    at: Option<usize>,
    marks: &Marks,
    follows: bool,
    values: &mut Values,
    deeds: &mut Vec<Deed>,
) {
    let Some(doc) = cx.doc() else { return };
    let look = Look::of(ui);
    head(ui, rect.with_max_y(rect.top() + size::row(HEAD)), kind, shown, deeds);

    let of =
        |is: fn(&Shows) -> bool| shown.iter().copied().filter(|at| kind.units.get(*at).is_some_and(|unit| is(&unit.shows))).collect::<Vec<usize>>();
    let room = (rect.width() - 2.0 * SIDE).max(1.0);
    let cards = Grid::new(of(|shows| matches!(shows, Shows::Glyph(_))), CARD, room, gap::xs());
    let pairs = Grid::new(of(|shows| matches!(shows, Shows::Pair { .. })), PAIR, room, cards.top + cards.height());
    let styles = values::rows(kind, shown);
    let styles_top = pairs.top + pairs.height();
    let told = of(|shows| matches!(shows, Shows::Words { .. }));
    let told_top = styles_top + styles.len() as f32 * size::row(values::ROW);
    let total = told_top + told.len() as f32 * WORDS + GAP;
    // What a range of chosen units goes through.
    let order: Rc<Vec<usize>> = Rc::new(cards.units.iter().chain(&pairs.units).chain(&told).copied().collect());
    let chosen = Chosen { kind, marks, shown };

    let area = rect.with_min_y(rect.top() + size::row(HEAD));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(area).id_salt(("places", &kind.check)));
    // The arrows go through the pictures, or the pairs where there are none, and the letter in the main window follows.
    let hand = if cards.units.is_empty() { &pairs } else { &cards };
    let keys = (!hand.units.is_empty()).then(|| stop(&ui, ui.scope_id().with("keys"), area));
    let now = at.and_then(|at| hand.units.iter().position(|unit| *unit == at));
    let mut to = None;
    if keys.as_ref().is_some_and(|keys| keys.has) && fresh(&ui) {
        let last = hand.units.len().saturating_sub(1);
        let [right, left, down, up, home, end] = ui.input(|input| {
            [Key::ArrowRight, Key::ArrowLeft, Key::ArrowDown, Key::ArrowUp, Key::Home, Key::End].map(|key| input.num_presses(way::key(key)))
        });
        if right + left + down + up + home + end > 0 {
            let next = match now {
                None => 0,
                Some(_) if home > 0 => 0,
                Some(_) if end > 0 => last,
                // Up in the first row and down in the last one stay in their column.
                Some(now) => {
                    let below = now.saturating_add(down.saturating_mul(hand.columns));
                    let next = if below > last && down > 0 { now } else { below };
                    let above = next.checked_sub(up.saturating_mul(hand.columns)).unwrap_or(next);
                    above.saturating_add(right).min(last).saturating_sub(left)
                }
            };
            to = Some(next).filter(|next| Some(*next) != now);
        }
        if ui.input(|input| input.key_pressed(Key::Enter))
            && let Some(unit) = at
        {
            deeds.push(Deed::Open(unit));
        }
    }
    let ringed = keys.as_ref().is_some_and(|keys| keys.ring);
    let mut took = false;
    ScrollArea::vertical().auto_shrink(false).max_height(area.height()).show_viewport(&mut ui, |ui, view| {
        ui.set_height(total);
        let (start, way) = (ui.max_rect().min + vec2(SIDE, 0.0), Way::of(ui.max_rect()));
        let (from, until) = (view.min.y, view.max.y);
        if let Some(to) = to {
            ui.scroll_to_rect(way.rect(hand.place(to).translate(start.to_vec2())).expand(GAP), None);
        }
        let card = Card { cx, font: &doc.font, kind, look };
        for (grid, pair) in [(&cards, false), (&pairs, true)] {
            for place in grid.seen(from, until) {
                let Some((index, unit)) = grid.units.get(place).and_then(|at| Some((*at, kind.units.get(*at)?))) else { continue };
                let rect = way.rect(grid.place(place).translate(start.to_vec2()));
                let response = ui.interact(rect, ui.scope_id().with(("unit", index)), Sense::click());
                let name = card.name(unit);
                let marked = marks.units.contains(&index);
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, marked, &name));
                ui.painter().rect_filled(rect, 7.0, if marked { look.chosen } else { look.paper });
                if at == Some(index) && marked {
                    let stroke = Stroke::new(2.0, if ringed { look.hold } else { look.between });
                    ui.painter().rect_stroke(rect, 7.0, stroke, StrokeKind::Outside);
                } else if response.has_focus() {
                    ring(ui, rect);
                }
                if pair {
                    card.pair(ui, rect, unit);
                } else {
                    card.glyph(ui, rect, unit);
                }
                let mut clicked = response.clicked();
                if let Some(glyph) = unit.glyph().filter(|_| unit.ignored.is_none() && response.contains_pointer()) {
                    let eye = Rect::from_min_size(pos2(rect.right() - 27.0, rect.top() + 3.0), vec2(size::control(), size::control()));
                    let eye = Way::of(rect).rect(eye);
                    let over = ui.interact(eye, ui.scope_id().with(("eye", index)), Sense::click());
                    over.widget_info(|| WidgetInfo::labeled(Role::Button, true, fill!("Ignore {glyph}", glyph).shown()));
                    let ink = if over.hovered() { look.text } else { look.quiet };
                    icons::paint(ui.painter(), eye.center(), "eye-off", size::ICON, ink);
                    if over.on_hover_text(t("Ignore…")).clicked() {
                        clicked = false;
                        deeds.push(ignore(kind, vec![glyph.to_owned()]));
                    }
                }
                chosen.menu(ui, &response, &name, index, &order, deeds);
                if clicked {
                    (to, took) = (None, true);
                    deeds.push(click(ui, &response, index, &order));
                }
                response.on_hover_ui(|ui| tip(ui, unit));
            }
        }
        let row_at = |top: f32, high: f32, at: usize| way.rect(Rect::from_min_size(start + vec2(0.0, top + at as f32 * high), vec2(room, high)));
        for at in seen(styles_top, size::row(values::ROW), styles.len(), from, until) {
            let Some(row) = styles.get(at) else { continue };
            let pale = row.unit.and_then(|at| kind.units.get(at)).is_some_and(|unit| unit.ignored.is_some());
            values.row(ui, cx, row_at(styles_top, size::row(values::ROW), at), kind, row, pale, deeds);
        }
        for at in seen(told_top, WORDS, told.len(), from, until) {
            let Some((index, unit)) = told.get(at).and_then(|at| Some((*at, kind.units.get(*at)?))) else { continue };
            card.words(ui, row_at(told_top, WORDS, at), index, unit, &chosen, &order, deeds);
        }
    });
    if took && let Some(keys) = keys.filter(|keys| !keys.has) {
        keys.take(&ui, false);
    }
    if let Some(unit) = to.and_then(|to| hand.units.get(to)).copied() {
        let range = ui.input(|input| input.modifiers.shift);
        deeds.push(Deed::Mark { unit, how: if range { How::Range } else { How::Alone }, order });
        if follows && !range {
            deeds.push(Deed::Open(unit));
        }
    }
}

/// A click chooses as it does in the Glyphs view; a double click opens.
fn click(ui: &Ui, response: &egui::Response, unit: usize, order: &Rc<Vec<usize>>) -> Deed {
    if response.double_clicked() {
        return Deed::Open(unit);
    }
    let how = ui.input(|input| {
        if input.modifiers.shift {
            How::Range
        } else if input.modifiers.command {
            How::Toggle
        } else {
            How::Alone
        }
    });
    Deed::Mark { unit, how, order: Rc::clone(order) }
}

fn ignore(kind: &Kind, glyphs: Vec<String>) -> Deed {
    Deed::Ignore(kind.check.clone(), kind.label.clone(), glyphs)
}

/// The kind in hand, what is chosen of it and what is shown.
struct Chosen<'a> {
    kind: &'a Kind,
    marks: &'a Marks,
    shown: &'a [usize],
}

impl Chosen<'_> {
    /// The menu of a unit counts for all that are chosen; on one that isn't, it chooses that one. `name` is as it shows.
    fn menu(&self, ui: &mut Ui, response: &egui::Response, name: &str, index: usize, order: &Rc<Vec<usize>>, deeds: &mut Vec<Deed>) {
        let marked = self.marks.units.contains(&index);
        if response.secondary_clicked() && !marked {
            deeds.push(Deed::Mark { unit: index, how: How::Alone, order: Rc::clone(order) });
        }
        context_menu(ui, response, own(name), |ui| self.rows(ui, if marked { None } else { Some(index) }, deeds));
    }

    fn rows(&self, ui: &mut Ui, alone: Option<usize>, deeds: &mut Vec<Deed>) {
        let kind = self.kind;
        let taken: Vec<&Unit> = match alone {
            Some(index) => kind.units.get(index).into_iter().collect(),
            None => self.marks.units.iter().filter_map(|at| kind.units.get(*at)).collect(),
        };
        let (ignored, open): (Vec<&Unit>, Vec<&Unit>) = taken.into_iter().partition(|unit| unit.ignored.is_some());
        let glyphs = names(open.iter().copied());
        // A repair of some glyphs needs each of them to be a problem of a glyph; else it is for the whole kind.
        let in_glyphs = !glyphs.is_empty() && open.iter().all(|unit| unit.glyph().is_some());
        if kind.repairable && !open.is_empty() {
            let words: Label<'_> = match glyphs.len() {
                n if in_glyphs && n > 1 => count!(n, "Repair {n} Glyph…", "Repair {n} Glyphs…"),
                _ => "Repair…".into(),
            };
            if menu_row(ui, words, true) {
                deeds.push(if in_glyphs { Deed::RepairIn(kind.check.clone(), glyphs.clone()) } else { Deed::Repair(kind.check.clone()) });
            }
        }
        let all = names(self.shown.iter().filter_map(|at| kind.units.get(*at)));
        if menu_row(ui, "Select All Glyphs with This Problem", !all.is_empty()) {
            deeds.push(Deed::Select(all));
        }
        menu_line(ui);
        if !open.is_empty() {
            submenu(ui, "Ignore", |ui| {
                let words: Label<'_> = match glyphs.len() {
                    0 | 1 => "For This Glyph…".into(),
                    n => count!(n, "For {n} Glyph…", "For These {n} Glyphs…"),
                };
                if menu_row(ui, words, !glyphs.is_empty()) {
                    deeds.push(ignore(kind, glyphs.clone()));
                }
                if menu_row(ui, "For the Font…", true) {
                    deeds.push(ignore(kind, Vec::new()));
                }
            });
        }
        if !ignored.is_empty() {
            let mut entries: Vec<Option<String>> = ignored.iter().filter_map(|unit| unit.ignored.as_ref()).map(|why| why.glyph.clone()).collect();
            entries.sort();
            entries.dedup();
            if menu_row(ui, "Stop Ignoring", true) {
                deeds.push(Deed::StopIgnoring(kind.check.clone(), entries));
            }
        }
    }
}

/// The glyphs these units are problems of, each once.
fn names<'a>(units: impl Iterator<Item = &'a Unit>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    units.filter_map(Unit::glyph).filter(|name| seen.insert(*name)).map(str::to_owned).collect()
}

/// What the check says of a unit, or why it is ignored and since when.
fn tip(ui: &mut Ui, unit: &Unit) {
    let words = match &unit.ignored {
        // The day is enough of the date.
        Some(why) => [why.reason.as_str(), why.date.split(' ').next().unwrap_or_default()]
            .into_iter()
            .filter(|one| !one.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        None => unit.said(),
    };
    ui.label(if words.is_empty() { t("Ignored").to_owned() } else { words });
}

fn head(ui: &mut Ui, rect: Rect, kind: &Kind, shown: &[usize], deeds: &mut Vec<Deed>) {
    let look = Look::of(ui);
    let inner = rect.shrink2(vec2(SIDE, 0.0));
    let unsolved = shown.iter().filter_map(|at| kind.units.get(*at)).filter(|unit| unit.ignored.is_none()).count();
    let open = unsolved > 0;
    let mut row = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("head").layout(way::from_end(Align::Center)));
    row.spacing_mut().item_spacing.x = gap::s();
    if icon_button(&mut row, "eye-off", "Ignore…", open) {
        deeds.push(ignore(kind, Vec::new()));
    }
    if kind.repairable && open && button(&mut row, "Repair…") {
        deeds.push(Deed::Repair(kind.check.clone()));
    }
    let (icon, ink) = sign(kind.severity, &look);
    let way = Way::of(inner);
    icons::paint(ui.painter(), way.pos(pos2(inner.left() + size::ICON / 2.0, inner.center().y)), icon, size::ICON, ink);
    let font = font_as(ui, Face::Bold, size::TITLE);
    // The number is the one at the left: what is ignored counts only where there is nothing else.
    let count = if open { unsolved } else { shown.len() }.to_string();
    let wide = |words: &str, font: FontId| ui.painter().layout_no_wrap(words.to_owned(), font, look.text).size().x.ceil();
    let counted = wide(&count, FontId::proportional(size::WORDS));
    let left = inner.left() + size::ICON + gap::m();
    let label = ours(&kind.label);
    let end = (left + wide(label.shown(), font) + 1.0).min(way.rect(row.min_rect()).left() - 2.0 * gap::m() - counted).max(left);
    words_as_in(ui, way.rect(inner.with_min_x(left).with_max_x(end)), label, Face::Bold, size::TITLE, look.text, Align2::LEFT_CENTER);
    words(ui, way.rect(inner.with_min_x(end + gap::m())), own(&count), look.quiet);
}

impl Card<'_, '_> {
    fn faint(&self, unit: &Unit, color: Color32) -> Color32 {
        if unit.ignored.is_some() { color.gamma_multiply(PALE) } else { color }
    }

    fn ink(&self, unit: &Unit, color: Color32) -> Color32 {
        if unit.ignored.is_some() { self.look.quiet } else { color }
    }

    fn master(&self, id: &str) -> String {
        self.font.masters.iter().find(|master| master.id == id).map_or_else(String::new, |master| self.font.master_name(master).to_owned())
    }

    /// The master a problem is in, or how many have it. All of them need no words.
    fn masters(&self, ids: &[String]) -> Label<'static> {
        match ids {
            [] => own(""),
            [one] => own(self.master(one)),
            all if all.len() >= self.font.masters.len() => own(""),
            some => count!(some.len(), "{n} master", "{n} masters"),
        }
    }

    /// What a unit is called, as it shows.
    fn name(&self, unit: &Unit) -> String {
        match &unit.shows {
            Shows::Glyph(spot) => format!("{} {}", spot.glyph, self.masters(&spot.masters)).trim_end().to_owned(),
            Shows::Pair { sides, .. } => sides.each_ref().map(|side| side_name(side)).join(" "),
            Shows::Style(value) => value.style.clone(),
            Shows::Words { words, .. } => words.shown(),
        }
    }

    /// The glyph name or the pair, and under it the master.
    fn named(&self, ui: &Ui, rect: Rect, unit: &Unit, name: &str, masters: &[String]) {
        let line = |top: f32| Rect::from_min_size(pos2(rect.left() + 6.0, top), vec2(rect.width() - 12.0, 16.0));
        words_in(ui, line(rect.top()), own(name), FontId::proportional(size::WORDS), self.ink(unit, self.look.text), Align2::CENTER_CENTER);
        let masters = self.masters(masters);
        words_in(ui, line(rect.top() + 16.0), masters, FontId::proportional(size::SMALL), self.look.quiet, Align2::CENTER_CENTER);
    }

    /// Draws a letter as large as fits `rect` with `free` around it, in the middle, and small letters as small as they are beside
    /// high ones. Gives where its origin is, and the points for one unit.
    fn letter(&self, painter: &Painter, rect: Rect, glyph: &str, layer: &str, free: f32, ink: Color32) -> Option<(egui::Pos2, f32)> {
        let doc = self.cx.doc()?;
        let em = f64::from(self.font.units_per_em.max(1));
        let bounds = self.cx.letters.outline(doc, glyph, layer).filter(|path| !path.elements().is_empty()).map(|path| path.bounding_box());
        let bounds = bounds.filter(|bounds| bounds.is_finite()).unwrap_or(kurbo::Rect::new(0.0, 0.0, em * 0.25, em * 0.35));
        let (low, high) = (bounds.y0.min(-0.21 * em), bounds.y1.max(0.725 * em));
        let fits = |room: f32, long: f64| f64::from((room - 2.0 * free).max(1.0)) / long.max(1.0);
        let scale = fits(rect.height(), high - low).min(fits(rect.width(), bounds.width())) as f32;
        let middle = vec2((bounds.x0 + bounds.x1) as f32, -(low + high) as f32) * scale / 2.0;
        let origin = rect.center() - middle;
        self.cx.letters.paint(painter, doc, glyph, layer, origin, scale, ink);
        Some((origin, scale))
    }

    /// The layer a letter is shown in: the one with the problem, else the first master.
    fn layer<'s>(&'s self, layer: Option<&'s String>, masters: &'s [String]) -> Option<&'s str> {
        layer.or(masters.first()).map(String::as_str).or_else(|| self.font.masters.iter().next().map(|master| master.id.as_str()))
    }

    fn glyph(&self, ui: &Ui, rect: Rect, unit: &Unit) {
        let Shows::Glyph(spot) = &unit.shows else { return };
        let Spot { glyph, masters, layer, point, metric, .. } = spot;
        let drawing = rect.with_max_y(rect.top() + DRAWN);
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        if let Some(layer) = self.layer(layer.as_ref(), masters)
            && let Some((origin, scale)) = self.letter(&painter, drawing, glyph, layer, FREE, self.faint(unit, self.look.track))
        {
            let y = |value: f64| origin.y - value as f32 * scale;
            if let Some(metric) = metric {
                painter.hline(drawing.shrink2(vec2(4.0, 0.0)).x_range(), y(*metric), Stroke::new(1.0, self.faint(unit, self.look.between)));
            }
            if let Some([px, py]) = point {
                let ink = if self.kind.severity == HINT { self.look.icon } else { sign(self.kind.severity, &self.look).1 };
                let (at, ink) = (pos2(origin.x + *px as f32 * scale, y(*py)), self.faint(unit, ink));
                painter.circle_filled(at, 2.3, ink);
                painter.circle_stroke(at, 9.0, Stroke::new(1.8, ink));
            }
        }
        if self.is_empty(glyph, layer.as_ref(), masters)
            && let Some(letter) = self.font.glyph(glyph).and_then(|glyph| glyph.unicodes.iter().find_map(|code| char::from_u32(*code)))
        {
            // What isn't drawn yet is a pale letter of the window.
            let place = drawing.shrink(FREE);
            words_in(ui, place, own(letter.to_string()), FontId::proportional(BLANK), self.faint(unit, self.look.pale), Align2::CENTER_CENTER);
        }
        self.named(ui, rect.with_min_y(drawing.bottom()), unit, glyph, masters);
    }

    /// Whether nothing is drawn in the layer a letter is shown in.
    fn is_empty(&self, glyph: &str, layer: Option<&String>, masters: &[String]) -> bool {
        let path = self.cx.doc().zip(self.layer(layer, masters)).and_then(|(doc, layer)| self.cx.letters.outline(doc, glyph, layer));
        path.is_none_or(|path| path.elements().is_empty())
    }

    fn pair(&self, ui: &Ui, rect: Rect, unit: &Unit) {
        let Shows::Pair { sides, letters, masters } = &unit.shows else { return };
        let drawing = rect.with_max_y(rect.top() + PAIR_DRAWN);
        let wide = |letter: &Option<String>| if letter.is_some() { LETTER } else { MISSING.x };
        let all: f32 = letters.iter().map(wide).sum::<f32>() + gap::xs();
        let mut left = rect.center().x - all / 2.0;
        for letter in letters {
            let place = Rect::from_min_size(pos2(left, drawing.top()), vec2(wide(letter), drawing.height()));
            left = place.right() + gap::xs();
            match letter {
                Some(glyph) => {
                    if let Some(layer) = self.layer(None, masters) {
                        self.letter(ui.painter(), place, glyph, layer, gap::xs(), self.faint(unit, self.look.icon));
                    }
                }
                None => {
                    let edge = Rect::from_center_size(place.center(), MISSING);
                    let round = [edge.left_top(), edge.right_top(), edge.right_bottom(), edge.left_bottom(), edge.left_top()];
                    let ink = self.faint(unit, self.look.bad);
                    ui.painter().extend(Shape::dashed_line(&round, Stroke::new(1.5, ink), 4.0, 3.0));
                }
            }
        }
        let name = sides.each_ref().map(|side| side_name(side)).join("   ");
        self.named(ui, rect.with_min_y(drawing.bottom()), unit, &name, masters);
    }

    /// A row with the master or the style and what the check says; a click leads to it in Font Info.
    #[expect(clippy::too_many_arguments, reason = "the row, what is chosen and where the click goes")]
    fn words(&self, ui: &mut Ui, rect: Rect, index: usize, unit: &Unit, chosen: &Chosen<'_>, order: &Rc<Vec<usize>>, deeds: &mut Vec<Deed>) {
        let Shows::Words { master, style, metrics, name: field, words: told } = &unit.shows else { return };
        let name = master.as_ref().map_or_else(|| style.clone(), |id| self.master(id));
        let (told, way) = (told.shown(), Way::of(rect));
        let response = ui.interact(rect, ui.scope_id().with(("told", index)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{name} {told}").trim_start()));
        let marked = chosen.marks.units.contains(&index);
        if marked || response.hovered() {
            ui.painter().rect_filled(rect.expand2(vec2(gap::s(), 0.0)), size::RADIUS, if marked { self.look.chosen } else { self.look.hover });
        }
        if response.has_focus() {
            ring(ui, rect.expand2(vec2(gap::s(), 0.0)));
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, self.look.rule());
        let mut from = rect.left();
        if !name.is_empty() {
            let wide = NAME.min(rect.width() * NAME_PART);
            words(ui, way.rect(rect.with_max_x(from + wide - gap::s())), own(&name), self.ink(unit, self.look.text));
            from += wide;
        }
        let ink = if name.is_empty() { self.look.text } else { self.look.quiet };
        words(ui, way.rect(rect.with_min_x(from)), own(told), self.ink(unit, ink));
        chosen.menu(ui, &response, &name, index, order, deeds);
        if response.clicked() && !response.double_clicked() {
            deeds.push(click(ui, &response, index, order));
        }
        if response.double_clicked() {
            deeds.push(match master {
                _ if field.is_some() => Deed::Name(field.unwrap_or_default()),
                _ if *metrics && (master.is_some() || style.is_empty()) => Deed::Metrics(master.clone()),
                Some(id) => Deed::Master(id.clone()),
                None if !style.is_empty() => Deed::Exports,
                None => Deed::FontInfo,
            });
        }
        response.on_hover_ui(|ui| tip(ui, unit));
    }
}
