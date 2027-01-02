//! Every pair of glyphs a row covers, opened under it. A click on one gives it a strip with a switch for each side, the
//! whole group or this letter only, its value, and the arrow that takes a value of its own back.

use egui::{Align2, FontId, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{fresh, icon_button, rename_field, words_in};
use glyphcraft_kit::{Cx, Look, Way, fill, gap, json, own, size, t};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Lock, Position, Side, facing, locks};
use glyphcraft_widgets::blocks::grouped;
use glyphcraft_widgets::fields::trimmed;

use super::{Letters, number, picture};

/// The size of a cell with a pair, and how high the grid is at most.
const CELL: [f32; 2] = [35.0, 33.0];
const GRID: f32 = 172.0;
/// The strip of the pair picked, and the bar with the count.
const STRIP: f32 = 40.0;
const BAR: f32 = 32.0;

/// The glyphs the two sides of the open row stand for.
pub struct Covered<'a> {
    lefts: Vec<&'a str>,
    rights: Vec<&'a str>,
}

impl<'a> Covered<'a> {
    pub fn of(index: &'a KernIndex, direction: Direction, sides: (&'a str, &'a str)) -> Covered<'a> {
        let side = |text: &'a str, position| match text.strip_prefix('@') {
            Some(group) => {
                let mut members: Vec<&str> = index.members(facing(direction, position), group).collect();
                // The letter the group is named after stands first.
                if let Some(named) = members.iter().position(|member| *member == group)
                    && let Some(before) = members.get_mut(..=named)
                {
                    before.rotate_right(1);
                }
                members
            }
            None => vec![text],
        };
        Covered { lefts: side(sides.0, Position::First), rights: side(sides.1, Position::Second) }
    }

    pub fn count(&self) -> usize {
        self.lefts.len().saturating_mul(self.rights.len())
    }

    /// The pair at a place: every right one for the first left one, then for the next.
    fn at(&self, at: usize) -> Option<(&'a str, &'a str)> {
        let across = self.rights.len().max(1);
        Some((self.lefts.get(at / across)?, self.rights.get(at % across)?))
    }
}

/// What the row is of, for [`Spread::show`].
pub struct Row<'a> {
    pub sides: (&'a str, &'a str),
    pub master: &'a str,
    pub direction: Direction,
    /// The master follows another's kerning, and nothing can be changed.
    pub follows: bool,
}

#[derive(Default)]
pub struct Spread {
    picked: Option<(String, String)>,
    typed: Option<String>,
}

/// What a person wants from the whole block.
pub enum Said {
    AllInALine,
}

fn columns(width: f32) -> usize {
    (((width - 2.0 * gap::m()) / CELL[0]) as usize).max(1)
}

impl Spread {
    /// Closes the pair picked.
    pub fn forget(&mut self) {
        (self.picked, self.typed) = (None, None);
    }

    fn grid_height(&self, covered: &Covered<'_>, width: f32) -> f32 {
        let rows = covered.count().div_ceil(columns(width));
        let most = if self.picked.is_some() { GRID - size::row(STRIP) } else { GRID };
        (rows as f32 * CELL[1] + gap::s()).min(most)
    }

    pub fn height(&self, covered: &Covered<'_>, width: f32) -> f32 {
        self.grid_height(covered, width) + size::row(BAR) + if self.picked.is_some() { size::row(STRIP) } else { 0.0 }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, index: &KernIndex, covered: &Covered<'_>, row: &Row<'_>) -> Option<Said> {
        let width = ui.available_width();
        let grid = self.grid_height(covered, width);
        let (rect, _) = ui.allocate_exact_size(vec2(width, self.height(covered, width)), Sense::hover());
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.frame);
        let mut said = None;
        let area = rect.with_max_y(rect.top() + grid);
        ui.scope_builder(UiBuilder::new().max_rect(area.shrink2(vec2(gap::m(), 0.0))), |ui| self.grid(ui, cx, index, covered, row, area));
        let mut below = area.bottom();
        if let Some((left, right)) = self.picked.clone() {
            let strip = Rect::from_min_size(pos2(rect.left(), below), vec2(width, size::row(STRIP)));
            self.strip(ui, cx, index, row, strip, (&left, &right));
            below = strip.bottom();
        }
        let bar = Rect::from_min_size(pos2(rect.left(), below), vec2(width, size::row(BAR))).shrink2(vec2(gap::m(), 0.0));
        ui.painter().hline(rect.x_range(), below, Stroke::new(1.0, look.line));
        words_in(ui, bar, own(grouped(covered.count() as u64)), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
        let button = Way::of(bar).rect(bar.with_min_x(bar.right() - size::control()));
        ui.scope_builder(UiBuilder::new().max_rect(button.shrink2(vec2(0.0, (size::row(BAR) - size::control()) / 2.0))), |ui| {
            if icon_button(ui, "line-add", "Show All Glyphs", true) && fresh(ui) {
                said = Some(Said::AllInALine);
            }
        });
        said
    }

    fn grid(&mut self, ui: &mut Ui, cx: &Cx<'_>, index: &KernIndex, covered: &Covered<'_>, row: &Row<'_>, area: Rect) {
        let Some(doc) = cx.doc() else { return };
        let across = columns(area.width());
        let wide = (ui.available_width() / across as f32).max(1.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let lines = covered.count().div_ceil(across);
        ScrollArea::vertical().id_salt(("covered", row.sides)).auto_shrink(false).max_height(area.height()).min_scrolled_height(CELL[1]).show_rows(
            ui,
            CELL[1],
            lines,
            |ui, seen| {
                for line in seen {
                    let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), CELL[1]), Sense::hover());
                    let way = Way::of(place);
                    for column in 0..across {
                        let at = line.saturating_mul(across).saturating_add(column);
                        let Some((left, right)) = covered.at(at) else { break };
                        let cell = way.rect(Rect::from_min_size(pos2(place.left() + column as f32 * wide, place.top()), vec2(wide, CELL[1])));
                        let response = ui.interact(cell, ui.scope_id().with(("pair", at)), Sense::click());
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{left} {right}")));
                        let look = Look::of(ui);
                        let picked = self.picked.as_ref().is_some_and(|(a, b)| a == left && b == right);
                        if picked {
                            ui.painter().rect(cell, size::RADIUS, look.paper, Stroke::new(1.5, look.text), StrokeKind::Inside);
                        } else if response.hovered() {
                            ui.painter().rect_filled(cell, size::RADIUS, look.hover);
                        }
                        let applied = index.lookup(row.direction, row.master, left, right).ok().flatten();
                        let value = applied.as_ref().map_or(0.0, |applied| applied.value);
                        // A value of its own: another stored pair than the row's decides this one.
                        let own = applied.as_ref().is_some_and(|applied| {
                            Side::from_stored(applied.first).command() != row.sides.0 || Side::from_stored(applied.second).command() != row.sides.1
                        });
                        let ink = if own { look.bad } else { look.ink };
                        let letters = Letters { glyphs: [Some(left), Some(right)], value, direction: row.direction.name(), ink, middle: true };
                        picture(ui, cx, doc, row.master, cell.shrink(2.0), 22.0, &letters);
                        if response.clicked() && fresh(ui) {
                            self.picked = Some((left.to_owned(), right.to_owned()));
                            self.typed = None;
                        }
                    }
                }
            },
        );
    }

    fn strip(&mut self, ui: &mut Ui, cx: &Cx<'_>, index: &KernIndex, row: &Row<'_>, strip: Rect, (left, right): (&str, &str)) {
        let Some(doc) = cx.doc() else { return };
        let Ok(locks) = locks(index, row.direction, row.master, left, right) else { return };
        let applied = index.lookup(row.direction, row.master, left, right).ok().flatten();
        let value = applied.as_ref().map_or(0.0, |applied| applied.value);
        let has_own = locks.first == Lock::Open || locks.second == Lock::Open;
        let look = Look::of(ui);
        ui.painter().rect_filled(strip, 0.0, look.shade);
        let (inner, way) = (strip.shrink2(vec2(gap::s(), 8.0)), Way::of(strip));

        let shown = inner.with_max_x(inner.left() + 26.0);
        let ink = if has_own { look.bad } else { look.ink };
        let letters = Letters { glyphs: [Some(left), Some(right)], value, direction: row.direction.name(), ink, middle: false };
        picture(ui, cx, doc, row.master, way.rect(shown).expand2(vec2(0.0, 6.0)), 22.0, &letters);

        let arrow = inner.with_min_x(inner.right() - 24.0);
        let field = Rect::from_min_max(pos2(arrow.left() - gap::xs() - 46.0, inner.top()), pos2(arrow.left() - gap::xs(), inner.bottom()));
        let sides = [(left, "left", locks.first, Position::First), (right, "right", locks.second, Position::Second)];
        let group_of = |name: &str, lock: Lock, position| index.group(name, facing(row.direction, position)).filter(|_| lock != Lock::Ungrouped);
        let font = FontId::proportional(size::SMALL);
        let wide = |text: String| ui.painter().layout_no_wrap(text, font.clone(), look.text).size().x + 6.0;
        // The two sides share the room by what their words need.
        let needs = sides.map(|(name, _, lock, position)| match group_of(name, lock, position) {
            Some(group) => wide(format!("@{group}")) + wide(name.to_owned()),
            None => wide(name.to_owned()),
        });
        let room = (field.left() - shown.right() - 3.0 * gap::xs()).max(0.0);
        let share = (room / (needs[0] + needs[1]).max(1.0)).min(1.25);
        let params = json!({"left": left, "right": right, "master": row.master, "direction": row.direction.name()});
        // The left letter stands to the left of the right one in every language.
        let wide_both = (needs[0] + needs[1]) * share + gap::xs();
        let both = Rect::from_min_size(pos2(shown.right() + gap::xs(), inner.top()), vec2(wide_both, inner.height()));
        let mut from = way.rect(both).left();
        for ((name, side, lock, position), need) in sides.into_iter().zip(needs) {
            let place = Rect::from_min_size(pos2(from, inner.top()), vec2(need * share, inner.height()));
            from = place.right() + gap::xs();
            let Some(group) = group_of(name, lock, position) else {
                words_in(ui, place, own(name), font.clone(), look.text, Align2::CENTER_CENTER);
                continue;
            };
            ui.painter().rect_filled(place, size::RADIUS, look.hover);
            let first = wide(format!("@{group}"));
            let part = place.width() * first / (first + wide(name.to_owned())).max(1.0);
            let turn = Way::of(place);
            let choices = [(format!("@{group}"), Lock::Closed, look.hold), (name.to_owned(), Lock::Open, look.text)];
            for (at, (label, wanted, colour)) in choices.into_iter().enumerate() {
                let (start, end) = if at == 0 { (place.left(), place.left() + part) } else { (place.left() + part, place.right()) };
                let cell = turn.rect(Rect::from_x_y_ranges(start..=end, place.y_range()));
                let response = ui.interact(cell, ui.scope_id().with((side, at)), Sense::click());
                let tip = if at == 0 { fill!("For the whole group: {label}", label) } else { fill!("For this letter only: {label}", label) };
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip.shown()));
                if lock == wanted {
                    ui.painter().rect(cell.shrink(1.0), size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
                }
                words_in(ui, cell.shrink2(vec2(1.0, 0.0)), own(label), FontId::proportional(size::SMALL), colour, Align2::CENTER_CENTER);
                if response.on_hover_text(tip.shown()).clicked() && fresh(ui) && lock != wanted && !row.follows {
                    let command = if wanted == Lock::Open { "kerning.addException" } else { "kerning.removeException" };
                    let mut params = params.clone();
                    if let Some(params) = params.as_object_mut() {
                        params.insert("side".to_owned(), json!(side));
                    }
                    cx.run(command, params);
                }
            }
        }

        let (field, arrow) = (way.rect(field), way.rect(arrow));
        match &mut self.typed {
            Some(typed) => {
                if let Some(keep) = rename_field(ui, field, typed) {
                    let text = typed.trim().replace('−', "-");
                    self.typed = None;
                    // The value goes to the stored pair that decides this one.
                    if keep
                        && !text.is_empty()
                        && text != trimmed(value, 1)
                        && let Some(applied) = &applied
                    {
                        let pair = json!({"left": Side::from_stored(applied.first).command(), "right": Side::from_stored(applied.second).command()});
                        let mut params = json!({"pairs": [pair], "master": row.master, "direction": row.direction.name()});
                        if let Some(params) = params.as_object_mut() {
                            match text.parse::<f64>().ok().filter(|number| number.is_finite() && !text.starts_with('+')) {
                                Some(number) => params.insert("value".to_owned(), json!(number)),
                                None => params.insert("text".to_owned(), json!(text)),
                            };
                        }
                        cx.run("kerning.setPairs", params);
                    }
                }
            }
            None => {
                let response = ui.interact(field, ui.scope_id().with("value"), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Value of the Pair")));
                ui.painter().rect(field, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
                words_in(
                    ui,
                    field.shrink2(vec2(gap::s(), 0.0)),
                    own(number(value)),
                    FontId::proportional(size::WORDS),
                    look.text,
                    Align2::RIGHT_CENTER,
                );
                if response.clicked() && fresh(ui) && !row.follows {
                    self.typed = Some(trimmed(value, 1));
                }
            }
        }

        ui.scope_builder(UiBuilder::new().max_rect(arrow), |ui| {
            if icon_button(ui, "reset", "Take the Value Back", has_own && !row.follows) && fresh(ui) {
                let mut params = params.clone();
                if let Some(params) = params.as_object_mut() {
                    params.insert("side".to_owned(), json!("both"));
                }
                cx.run("kerning.removeException", params);
            }
        });
    }
}
