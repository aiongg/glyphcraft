//! A letter as it is drawn, an arrow, and the parts it is built from instead, each in a box.

use egui::{FontId, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, words_in};
use glyphcraft_kit::{Look, Way, gap, icons, own, size};

use super::{Drawn, glyph, lines_seen, rows, wide};

/// The height of one letter with its parts.
const ROW: f32 = size::PART_BOX + 6.0;

#[derive(Clone, Debug, Default)]
pub struct Built {
    pub name: String,
    pub character: Option<char>,
    /// The glyphs it is built from; none as long as that is not known.
    pub parts: Vec<String>,
}

pub struct BuiltFrom<'a> {
    glyphs: &'a [Built],
}

impl<'a> BuiltFrom<'a> {
    pub fn new(glyphs: &'a [Built]) -> BuiltFrom<'a> {
        BuiltFrom { glyphs }
    }

    /// `before` has the letters as they are, `after` the parts. One letter stands alone; of several, three are seen on paper
    /// and the rest scrolls.
    pub fn show(self, ui: &mut Ui, before: Option<Drawn<'_>>, after: Option<Drawn<'_>>) {
        if let [one] = self.glyphs {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            row(ui, 0, rect, one, before, after, true);
            return;
        }
        let height = lines_seen(self.glyphs.len()) * ROW + 2.0 * gap::xs();
        rows(ui, "built from", height, gap::xs(), ROW, self.glyphs.len(), |ui, at, rect| {
            let Some(one) = self.glyphs.get(at) else { return };
            row(ui, at, rect.shrink2(vec2(gap::s(), 0.0)), one, before, after, false);
        });
    }
}

/// Counted from the left of `rect`.
fn row(ui: &Ui, at: usize, rect: Rect, one: &Built, before: Option<Drawn<'_>>, after: Option<Drawn<'_>>, alone: bool) {
    let look = Look::of(ui);
    let way = Way::of(rect);
    let id = ui.scope_id().with(("built", at));
    let width = |drawn: Option<Drawn<'_>>, name: &str| {
        drawn.map_or(0.0, |drawn| drawn.letters.drawn_width(drawn.doc, name, drawn.master, size::LETTER_ASKED))
    };
    // The arrows of several stand under each other.
    let least = if alone { size::ICON } else { size::LETTER_CELL };
    let whole = Rect::from_min_size(rect.min, vec2(width(before, &one.name).max(least), rect.height()));
    match before.filter(|before| before.has(&one.name)) {
        Some(drawn) => {
            drawn.letters.paint_middle(ui.painter(), drawn.doc, &one.name, drawn.master, way.rect(whole), size::LETTER_ASKED, look.ink);
        }
        None => {
            glyph(ui, way.rect(whole), before, &one.name, &one.character.map(String::from).unwrap_or_default(), look.ink);
        }
    }
    let said = if one.parts.is_empty() { one.name.clone() } else { format!("{}: {}", one.name, one.parts.join(" + ")) };
    let response = ui.interact(way.rect(whole), id, Sense::HOVER);
    response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &said));
    response.on_hover_text(&one.name);
    if one.parts.is_empty() {
        return;
    }
    let mut left = whole.right() + gap::l();
    icons::paint(ui.painter(), way.pos(pos2(left + size::ICON / 2.0, rect.center().y)), "becomes", size::ICON, look.quiet);
    left += size::ICON + gap::l();
    for (nth, part) in one.parts.iter().enumerate() {
        let drawing = after.filter(|after| after.has(part));
        let inner = if drawing.is_some() { width(drawing, part) } else { wide(ui, part, Face::Plain, size::SMALL) };
        let place = Rect::from_min_size(
            pos2(left, rect.center().y - size::PART_BOX / 2.0),
            vec2((inner + 2.0 * gap::s()).max(size::LETTER_CELL), size::PART_BOX),
        );
        if place.right() > rect.right() {
            words_in(
                ui,
                way.rect(rect.with_min_x(left.min(rect.right() - gap::l()))),
                "…",
                FontId::proportional(size::WORDS),
                look.quiet,
                egui::Align2::LEFT_CENTER,
            );
            ui.interact(way.rect(rect.with_min_x(left)), id.with(nth), Sense::HOVER).on_hover_text(&said);
            return;
        }
        left = place.right() + gap::s();
        let place = way.rect(place);
        ui.painter().rect_stroke(place, size::RADIUS, Stroke::new(1.0, look.quiet), StrokeKind::Inside);
        match drawing {
            Some(drawn) => drawn.letters.paint_middle(ui.painter(), drawn.doc, part, drawn.master, place, size::LETTER_ASKED, look.ink),
            None => words_in(ui, place.shrink(gap::xs()), own(part), FontId::proportional(size::SMALL), look.text, egui::Align2::CENTER_CENTER),
        }
        ui.interact(place, id.with(nth), Sense::HOVER).on_hover_text(part);
    }
}
