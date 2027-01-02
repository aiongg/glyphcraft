//! The styles of a family one under the other, each written in itself, with a box to tick and what there is to say about it at
//! the end of its row.

use std::sync::Arc;

use egui::{Align, Align2, Color32, FontId, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, check_box, fresh, words_as_in, words_in};
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::tongue::{Label, own};
use glyphcraft_kit::{Look, Way, gap, size, way};

use super::{Paper, Sample, edge};

const ROW: f32 = 33.0;
/// The em of the names, and of the letters under them.
const NAME: f32 = 19.0;
const LETTER: f32 = 34.0;
/// How high the row of letters is.
const LETTERS: f32 = 56.0;
/// How many rows are seen at once; more end in a cut one.
const SEEN: usize = 8;
const CUT: f32 = 0.4;
/// The room of one entry at the end of a row, and the distance between two.
const END: f32 = 84.0;

pub struct StyleRow<'a> {
    pub name: Label<'a>,
    /// The name set in the style; without it the name is in the letters of the window.
    pub word: Option<&'a Sample>,
    /// Whether it is ticked; `None` for a row without a box.
    pub on: Option<bool>,
    /// What stands at the end: a short name, and a value at the other side of its room. Both show as they are.
    pub ends: Vec<[String; 2]>,
}

pub struct StyleRows<'a> {
    name: &'a str,
    rows: &'a [StyleRow<'a>],
    letters: &'a [Sample],
    seen: usize,
    inked: bool,
}

impl<'a> StyleRows<'a> {
    /// `name` is for its ids.
    pub fn new(name: &'a str, rows: &'a [StyleRow<'a>]) -> StyleRows<'a> {
        StyleRows { name, rows, letters: &[], seen: SEEN, inked: false }
    }

    /// Letters under the rows, from the left to the right edge.
    pub fn letters(self, letters: &'a [Sample]) -> StyleRows<'a> {
        StyleRows { letters, ..self }
    }

    /// Rows that aren't ticked stay in ink, where the box alone says it.
    pub fn inked(self) -> StyleRows<'a> {
        StyleRows { inked: true, ..self }
    }

    /// How many rows are seen at once.
    pub fn seen(self, seen: usize) -> StyleRows<'a> {
        StyleRows { seen, ..self }
    }

    /// Gives the place of the row whose box was clicked, or its name.
    pub fn show(self, ui: &mut Ui) -> Option<usize> {
        let look = Look::of(ui);
        let count = self.rows.len();
        let shown = if count > self.seen { self.seen as f32 + CUT } else { count as f32 };
        let high = (shown * size::row(ROW)).ceil() + 2.0;
        let under = if self.letters.is_empty() { 0.0 } else { LETTERS };
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), high + under), Sense::hover());
        ui.painter().rect_filled(whole, size::RADIUS, look.paper);
        let mut clicked = None;
        let place = whole.with_max_y(whole.top() + high);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(place).id_salt(self.name));
        inner.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let total = count as f32 * size::row(ROW);
        Paper { name: self.name, height: high, total, step: Some(size::row(ROW)), bare: true, ..Paper::default() }.show(
            &mut inner,
            |ui, all, seen| {
                let first = (seen.min / size::row(ROW)).floor().max(0.0) as usize;
                let last = ((seen.max / size::row(ROW)).ceil().max(0.0) as usize).min(count);
                for at in first..last {
                    let Some(one) = self.rows.get(at) else { continue };
                    let rect = Rect::from_min_size(pos2(all.left(), all.top() + at as f32 * size::row(ROW)), vec2(all.width(), size::row(ROW)));
                    if row(ui, at, rect, one, self.inked) {
                        clicked = Some(at);
                    }
                    if at + 1 < count {
                        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
                    }
                }
            },
        );
        if under > 0.0 {
            let place = whole.with_min_y(place.bottom());
            ui.painter().hline(place.x_range().shrink(1.0), place.top(), look.rule());
            letters(ui, place.shrink2(vec2(gap::m(), 0.0)), self.letters, look.text);
        }
        edge(ui, whole, false);
        clicked
    }
}

fn row(ui: &mut Ui, at: usize, rect: Rect, one: &StyleRow<'_>, inked: bool) -> bool {
    let (look, way) = (Look::of(ui), Way::of(rect));
    let inner = rect.shrink2(vec2(gap::m(), 0.0));
    let mut left = inner.left();
    let mut clicked = false;
    if let Some(on) = one.on {
        let place = Rect::from_min_size(inner.min, vec2(size::ICON + gap::xs(), inner.height()));
        let mut cell = ui.new_child(UiBuilder::new().max_rect(way.rect(place)).id_salt(("box", at)).layout(way::from_start(Align::Center)));
        clicked = check_box(&mut cell, &one.name, on).is_some() && fresh(ui);
        left = place.right() + gap::s() - 2.0;
    }
    let right = inner.right() - one.ends.len() as f32 * END - one.ends.len().saturating_sub(1) as f32 * gap::l();
    let name = way.rect(Rect::from_min_max(pos2(left, inner.top()), pos2((right - gap::s()).max(left), inner.bottom())));
    let ink = if one.on == Some(false) && !inked { look.pale } else { look.ink };
    match one.word.filter(|word| word.width > 0.0 && word.em > 0.0) {
        Some(word) => set(ui, name, word, NAME, ink),
        None => words_in(ui, name, &one.name, FontId::proportional(size::TITLE), ink, Align2::LEFT_CENTER),
    }
    let sense = if one.on.is_some() { Sense::CLICK } else { Sense::HOVER };
    let response = ui.interact(name, ui.scope_id().with(("style", at)), sense);
    let ends = one.ends.iter().map(|end| end.join(" ")).collect::<Vec<_>>().join(", ");
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{} {ends}", one.name)));
    clicked |= response.clicked();
    let mut from = right;
    for [what, value] in &one.ends {
        let place = way.rect(Rect::from_min_size(pos2(from, inner.top()), vec2(END, inner.height())));
        words_as_in(ui, place, own(what), Face::Plain, size::WORDS, look.quiet, Align2::LEFT_CENTER);
        words_as_in(ui, place, own(value), Face::Plain, size::WORDS, look.quiet, Align2::RIGHT_CENTER);
        from += END + gap::l();
    }
    clicked
}

/// A word at the start of `place`, smaller where it doesn't fit.
pub(super) fn set(ui: &Ui, place: Rect, word: &Sample, em: f32, ink: Color32) {
    let scale = (f64::from(em) / word.em).min(f64::from(place.width()) / word.width.max(1.0)) as f32;
    let foot = place.center().y + em * 0.3;
    let left = Way::of(place).rect(place.with_max_x(place.left() + word.width as f32 * scale)).left();
    for (x, path) in &word.letters {
        fill(ui.painter(), path, pos2(left + *x as f32 * scale, foot), scale, ink);
    }
}

/// `letters` over the whole width of `place`: the first at its left edge, the last at its right one.
fn letters(ui: &Ui, place: Rect, letters: &[Sample], ink: Color32) {
    let wide = |one: &Sample| if one.em > 0.0 { (one.width / one.em) as f32 * LETTER } else { 0.0 };
    let all: f32 = letters.iter().map(wide).sum();
    let between = ((place.width() - all) / letters.len().saturating_sub(1).max(1) as f32).max(0.0);
    let foot = place.center().y + LETTER * 0.24;
    let mut left = place.left();
    for one in letters.iter().filter(|one| one.em > 0.0) {
        let scale = LETTER / one.em as f32;
        for (x, path) in &one.letters {
            fill(ui.painter(), &Arc::clone(path), pos2(left + *x as f32 * scale, foot), scale, ink);
        }
        left += wide(one) + between;
    }
}
