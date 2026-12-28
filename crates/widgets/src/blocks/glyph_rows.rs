//! Glyphs one under the other: the picture, the name, the code, and what becomes of each.

use egui::{Align2, FontId, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, words, words_as_in, words_in};
use glyphcraft_kit::{Look, gap, icons, size};

use super::{Drawn, GlyphState, edge, glyph, rows, shows, wide};
use crate::form::room_for;

/// How many rows a dialog opens with.
const SEEN: f32 = 7.0;
/// The parts a row has pictures of at most; the pointer finds out all their names.
const PARTS: usize = 6;

/// What there is to say about a glyph.
#[derive(Clone, Debug)]
pub struct Remark {
    /// A few words, as the row has them.
    pub short: String,
    /// All of it, under the pointer.
    pub full: String,
    /// The glyph can't be: the row is red.
    pub refused: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GlyphRow {
    pub name: String,
    pub code: String,
    /// What stands in the place of its picture while it has none.
    pub character: Option<char>,
    pub state: Option<GlyphState>,
    /// The glyphs it is built from.
    pub parts: Vec<String>,
    pub remark: Option<Remark>,
}

pub struct GlyphRows<'a> {
    glyphs: &'a [GlyphRow],
    also: &'a [GlyphRow],
}

impl<'a> GlyphRows<'a> {
    pub fn new(glyphs: &'a [GlyphRow]) -> GlyphRows<'a> {
        GlyphRows { glyphs, also: &[] }
    }

    /// Other glyphs to choose instead, under a heading of their own. A click takes one.
    pub fn also(self, also: &'a [GlyphRow]) -> GlyphRows<'a> {
        GlyphRows { also, ..self }
    }

    /// The rows in all the room there is. Gives the place of the one taken among [`GlyphRows::also`].
    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) -> Option<usize> {
        let height = room_for(ui, SEEN * size::GLYPH_ROW + 2.0 * gap::XS);
        let first = self.glyphs.len();
        let count = first + if self.also.is_empty() { 0 } else { self.also.len() + 1 };
        let mut taken = None;
        rows(ui, "glyphs", height, gap::XS, size::GLYPH_ROW, count, |ui, at, rect| {
            let rect = rect.shrink2(vec2(gap::XS, 0.0));
            if let Some(glyph) = self.glyphs.get(at) {
                row(ui, at, rect, glyph, drawn);
                return;
            }
            let Some(other) = at.checked_sub(first + 1) else {
                let low = rect.shrink2(vec2(gap::S, 0.0));
                words_as_in(ui, low, "Also Found", Face::Bold, size::SMALL, Look::of(ui).quiet, Align2::LEFT_CENTER);
                return;
            };
            let Some(glyph) = self.also.get(other) else { return };
            let response = ui.interact(rect, ui.scope_id().with(("also", other)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &glyph.name));
            if response.hovered() {
                ui.painter().rect_filled(rect, size::RADIUS, Look::of(ui).hover);
            }
            row(ui, at, rect, glyph, drawn);
            if response.has_focus() {
                edge(ui, rect, true);
            }
            if response.clicked() {
                taken = Some(other);
            }
        });
        taken
    }
}

fn row(ui: &Ui, at: usize, rect: Rect, one: &GlyphRow, drawn: Option<Drawn<'_>>) {
    let look = Look::of(ui);
    let id = ui.scope_id().with(("glyph", at));
    let inner = rect.shrink2(vec2(gap::S, 0.0));
    let refused = one.remark.as_ref().is_some_and(|remark| remark.refused);
    let there = one.state == Some(GlyphState::There);
    let place = Rect::from_min_size(inner.min, vec2(size::GLYPH_ROW, inner.height()));
    let letter = one.character.map(String::from).unwrap_or_default();
    glyph(ui, place, drawn, &one.name, &letter, if there { look.pale } else { look.ink });

    let state = inner.with_min_x(inner.right() - size::STATE);
    let code = Rect::from_min_max(pos2(state.left() - size::CODE - gap::S, inner.top()), pos2(state.left() - gap::S, inner.bottom()));
    let from = if refused { inner.left() + gap::XS } else { place.right() + gap::S };
    let mut name = Rect::from_min_max(pos2(from, inner.top()), pos2(code.left() - gap::S, inner.bottom()));
    let mut end = state;
    if refused {
        // It has no code; the reason gets the room, and all of it where there is no name.
        end = state.with_min_x(if one.name.is_empty() {
            from
        } else {
            (from + wide(ui, &one.name, Face::Plain, size::WORDS) + gap::M).min(code.left())
        });
        name.max.x = end.left() - gap::S;
    }
    let ink = if refused {
        look.bad
    } else if there {
        look.quiet
    } else {
        look.text
    };
    words(ui, name, &one.name, ink);
    words(ui, code, &one.code, look.quiet);

    let mut left = end.left();
    if let Some(state) = one.state {
        icons::paint(ui.painter(), pos2(left + size::ICON / 2.0, inner.center().y), state.icon(), size::ICON, look.quiet);
        left += size::ICON + gap::S;
    }
    let after = end.with_min_x(left);
    if let Some(remark) = &one.remark {
        let ink = if remark.refused { look.bad } else { look.warn };
        words_in(ui, after, &remark.short, FontId::proportional(size::SMALL), ink, Align2::LEFT_CENTER);
    } else {
        parts(ui, after, &one.parts, drawn);
    }

    let response = ui.interact(name, id.with("name"), Sense::HOVER);
    let said = one.state.map_or("", GlyphState::name);
    let remark = one.remark.as_ref().map_or("", |remark| remark.full.as_str());
    response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, format!("{} {} {said} {remark}", one.name, one.code)));
    if wide(ui, &one.name, Face::Plain, size::WORDS) > name.width() {
        response.on_hover_text(&one.name);
    }
    let mut lines: Vec<String> = Vec::new();
    if one.parts.is_empty() {
        lines.extend(one.state.map(|state| state.name().to_owned()));
    } else {
        lines.push(format!("{said}: {}", one.parts.join(" + ")));
    }
    lines.extend(Some(remark).filter(|remark| !remark.is_empty()).map(str::to_owned));
    if !lines.is_empty() {
        ui.interact(end, id.with("state"), Sense::HOVER).on_hover_text(lines.join("\n"));
    }
}

/// The parts side by side; the name of one without a drawing.
fn parts(ui: &Ui, place: Rect, parts: &[String], drawn: Option<Drawn<'_>>) {
    let look = Look::of(ui);
    let mut left = place.left();
    for part in parts.iter().take(PARTS) {
        let drawing = drawn.filter(|drawn| drawn.has(part));
        let width = match drawing {
            Some(drawn) => drawn.letters.drawn_width(drawn.doc, part, drawn.master, size::LETTER),
            None => wide(ui, part, Face::Plain, size::SMALL),
        };
        if left + width > place.right() {
            if shows(ui, place, "…") && left + gap::S <= place.right() {
                words(ui, place.with_min_x(left), "…", look.quiet);
            }
            return;
        }
        let own = Rect::from_min_size(pos2(left, place.top()), vec2(width, place.height()));
        match drawing {
            Some(drawn) => drawn.letters.paint_middle(ui.painter(), drawn.doc, part, drawn.master, own, size::LETTER, look.quiet),
            None => words_in(ui, own.expand2(vec2(1.0, 0.0)), part, FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER),
        }
        left += width + gap::S;
    }
}
