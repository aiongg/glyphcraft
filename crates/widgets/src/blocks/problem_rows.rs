//! What is wrong, one thing in each row: its sign, the glyph, its name and a few words, a button that settles it, and › where a
//! click leads to the place.

use egui::{Align, Align2, FontId, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, button, fresh, words, words_in};
use glyphcraft_kit::tongue::{own, told, told_as};
use glyphcraft_kit::{Look, Way, gap, icons, size, way};

use super::{Drawn, Paper, edge, glyph, wide};

pub const PROBLEM_ROW: f32 = 44.0;
/// How many rows are seen at once where nothing else is asked for; the rest scrolls.
const SEEN: usize = 4;
/// The room of the glyph.
const GLYPH: f32 = 26.0;
/// The most room of a button.
const BUTTON: f32 = 110.0;

#[derive(Clone, Debug, Default)]
pub struct ProblemRow {
    /// It stops what one wants to do: the sign is that of an error.
    pub bad: bool,
    /// It stands under another row, or in a list of one kind of problem, and has no sign.
    pub bare: bool,
    /// The glyph it is about; its picture stands before its name.
    pub glyph: Option<String>,
    /// What stands in the place of its picture while it has none.
    pub letter: String,
    /// What it is about when that is no glyph: a name out of the font.
    pub name: String,
    /// `name` is a text of the app in English instead, such as `12 glyphs`.
    pub named_by_app: bool,
    /// In English, as the next one.
    pub words: String,
    /// All of it, under the pointer.
    pub full: String,
    pub button: Option<&'static str>,
    /// A click leads to the place.
    pub leads: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemHit {
    Open(usize),
    Button(usize),
}

pub struct ProblemRows<'a>(&'a [ProblemRow], usize);

impl<'a> ProblemRows<'a> {
    pub fn new(rows: &'a [ProblemRow]) -> ProblemRows<'a> {
        ProblemRows(rows, SEEN)
    }

    /// At most `rows` are seen at once.
    pub fn seen(self, rows: usize) -> Self {
        ProblemRows(self.0, rows)
    }

    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) -> Option<ProblemHit> {
        let count = self.0.len();
        let height = count.min(self.1) as f32 * size::row(PROBLEM_ROW) + 2.0;
        let mut hit = None;
        Paper { name: "problems", height, total: count as f32 * size::row(PROBLEM_ROW), step: Some(size::row(PROBLEM_ROW)), ..Paper::default() }
            .show(ui, |ui, all, seen| {
                let first = (seen.min / size::row(PROBLEM_ROW)).floor().max(0.0) as usize;
                let last = ((seen.max / size::row(PROBLEM_ROW)).ceil().max(0.0) as usize).min(count);
                for at in first..last {
                    let Some(one) = self.0.get(at) else { continue };
                    let rect = Rect::from_min_size(
                        pos2(all.left(), all.top() + at as f32 * size::row(PROBLEM_ROW)),
                        vec2(all.width(), size::row(PROBLEM_ROW)),
                    );
                    hit = row(ui, at, rect, one, drawn).or(hit);
                    if at + 1 < count {
                        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Look::of(ui).rule());
                    }
                }
            });
        hit
    }
}

fn row(ui: &mut Ui, at: usize, rect: Rect, one: &ProblemRow, drawn: Option<Drawn<'_>>) -> Option<ProblemHit> {
    let (look, way) = (Look::of(ui), Way::of(rect));
    let mut hit = None;
    let about = match &one.glyph {
        Some(glyph) => own(glyph),
        None if one.named_by_app => told_as(&one.name),
        None => own(&one.name),
    };
    let said = told_as(&one.words);
    let response = ui.interact(rect, ui.scope_id().with(("problem", at)), if one.leads { Sense::click() } else { Sense::hover() });
    let role = if one.leads { Role::Button } else { Role::Label };
    response.widget_info(|| WidgetInfo::labeled(role, true, format!("{about} {said}").trim().to_owned()));
    if one.leads && response.hovered() {
        ui.painter().rect_filled(rect.shrink(1.0), size::RADIUS - 1.0, look.hover);
    }
    if response.has_focus() {
        edge(ui, rect.shrink(1.0), true);
    }
    let inner = rect.shrink2(vec2(gap::m(), 0.0));
    let (sign, ink) = if one.bad { ("error", look.bad) } else { ("warning", look.warn) };
    if !one.bare {
        icons::paint(ui.painter(), way.pos(pos2(inner.left() + size::ICON / 2.0, inner.center().y)), sign, size::ICON, ink);
    }
    let mut left = inner.left() + size::ICON + gap::m();
    if let Some(name) = &one.glyph {
        // A letter stands in its place with half an em around it.
        let place =
            Rect::from_center_size(pos2(left + GLYPH / 2.0, inner.center().y), vec2(GLYPH + 2.0 * gap::xs(), size::row(PROBLEM_ROW) - gap::xs()));
        glyph(ui, way.rect(place), drawn, name, &one.letter, look.ink);
        left += GLYPH + gap::m();
    }
    let mut right = inner.right();
    if one.leads {
        let sign = pos2(right - size::ICON / 2.0, inner.center().y);
        icons::paint(ui.painter(), way.pos(sign), "chevron-right", size::ICON, look.quiet);
        right -= size::ICON + gap::s();
    }
    if let Some(label) = one.button {
        let place = Rect::from_min_max(pos2(right - BUTTON, inner.top()), pos2(right, inner.bottom()));
        let mut cell = ui.new_child(UiBuilder::new().max_rect(way.rect(place)).id_salt(("button", at)).layout(way::from_end(Align::Center)));
        if button(&mut cell, label) && fresh(ui) {
            hit = Some(ProblemHit::Button(at));
        }
        right = way.rect(cell.min_rect()).left() - gap::m();
    }
    let room = Rect::from_min_max(pos2(left, inner.top()), pos2(right.max(left), inner.bottom()));
    let mut from = left;
    if !about.is_empty() {
        let long = wide(ui, &about, Face::Plain, size::WORDS).min(room.width() * 0.6);
        words(ui, way.rect(room.with_max_x(left + long + 1.0)), &about, look.text);
        from += long + gap::m();
    }
    words_in(ui, way.rect(room.with_min_x(from)), &said, FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
    let clicked = response.clicked();
    if !one.full.is_empty() && one.full != one.words {
        response.on_hover_text(told(&one.full));
    }
    if hit.is_none() && clicked && fresh(ui) {
        hit = Some(ProblemHit::Open(at));
    }
    hit
}
