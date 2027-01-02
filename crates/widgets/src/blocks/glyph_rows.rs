//! Glyphs one under the other: the picture, the name, the code, and what becomes of each.

use egui::{Align2, FontId, Rangef, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, words, words_as_in, words_in};
use glyphcraft_kit::{Label, Look, Way, gap, icons, own, size, t, told};

use super::{Drawn, GlyphState, Paper, edge, glyph, rows, shows, warning_at, whole_rows, wide};
use crate::form::room_for;

/// How many rows a dialog opens with.
const SEEN: f32 = 7.0;
/// The parts a row has pictures of at most; the pointer finds out all their names.
const PARTS: usize = 6;

/// What there is to say about a glyph, kept in English.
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
    /// What it is and when the font uses it, in gray behind the name; as it shows, in the language of the window.
    pub about: String,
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
    seen: f32,
    empty: Label<'a>,
}

/// The row that was taken in a list to pick from.
#[derive(Clone, Copy, Debug)]
pub struct Picked {
    pub at: usize,
    /// By a double click: it is meant at once.
    pub twice: bool,
}

impl<'a> GlyphRows<'a> {
    pub fn new(glyphs: &'a [GlyphRow]) -> GlyphRows<'a> {
        GlyphRows { glyphs, also: &[], seen: SEEN, empty: own("") }
    }

    /// How many rows a dialog opens with.
    pub fn seen(self, rows: f32) -> GlyphRows<'a> {
        GlyphRows { seen: rows, ..self }
    }

    /// What stands on the paper while there are no rows.
    pub fn empty(self, words: impl Into<Label<'a>>) -> GlyphRows<'a> {
        GlyphRows { empty: words.into(), ..self }
    }

    /// The room after the codes: none where no row has anything there, so that the codes end the rows.
    fn after_code(&self) -> f32 {
        let mut all = self.glyphs.iter().chain(self.also);
        if all.clone().any(|glyph| !glyph.parts.is_empty() || glyph.remark.is_some()) {
            size::STATE
        } else if all.any(|glyph| glyph.state.is_some()) {
            size::ICON
        } else {
            0.0
        }
    }

    fn height(&self, ui: &Ui) -> f32 {
        let room = room_for(ui, self.seen * size::glyph_row() + 2.0 * gap::xs());
        whole_rows(room, gap::xs(), size::glyph_row())
    }

    /// The rows as a list in which one is `chosen`: the keys that move it are those of the field above. With `moved` it is
    /// brought into view.
    pub fn pick(self, ui: &mut Ui, drawn: Option<Drawn<'_>>, chosen: usize, moved: bool) -> Option<Picked> {
        let height = self.height(ui);
        let after = self.after_code();
        let pad = gap::xs();
        // Without rows the paper is all there is, and its words stand in the middle.
        let total = if self.glyphs.is_empty() { height } else { self.glyphs.len() as f32 * size::glyph_row() + 2.0 * pad };
        let top = pad + chosen as f32 * size::glyph_row();
        let reveal = moved.then(|| Rangef::new(top - pad, top + size::glyph_row() + pad));
        let mut taken = None;
        Paper { name: "picked", height, total, step: None, reveal, ..Paper::default() }.show(ui, |ui, all, seen| {
            if self.glyphs.is_empty() {
                words_in(ui, all, &self.empty, FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::CENTER_CENTER);
                return;
            }
            let first = ((seen.min - pad) / size::glyph_row()).floor().max(0.0) as usize;
            let last = (((seen.max - pad) / size::glyph_row()).ceil().max(0.0) as usize).min(self.glyphs.len());
            for at in first..last {
                let Some(one) = self.glyphs.get(at) else { continue };
                let place = pos2(all.left() + gap::xs(), all.top() + pad + at as f32 * size::glyph_row());
                let rect = Rect::from_min_size(place, vec2(all.width() - 2.0 * gap::xs(), size::glyph_row()));
                let response = ui.interact(rect, ui.scope_id().with(("pick", at)), Sense::CLICK);
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, at == chosen, &one.name));
                if at == chosen {
                    ui.painter().rect_filled(rect, size::RADIUS, Look::of(ui).chosen);
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, size::RADIUS, Look::of(ui).hover);
                }
                row(ui, at, rect, one, drawn, after);
                if response.clicked() {
                    taken = Some(Picked { at, twice: response.double_clicked() });
                }
            }
        });
        taken
    }

    /// Other glyphs to choose instead, under a heading of their own. A click takes one.
    pub fn also(self, also: &'a [GlyphRow]) -> GlyphRows<'a> {
        GlyphRows { also, ..self }
    }

    /// The rows in all the room there is. Gives the place of the one taken among [`GlyphRows::also`].
    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) -> Option<usize> {
        let height = self.height(ui);
        let after = self.after_code();
        let first = self.glyphs.len();
        let count = first + if self.also.is_empty() { 0 } else { self.also.len() + 1 };
        let mut taken = None;
        rows(ui, "glyphs", height, gap::xs(), size::glyph_row(), count, |ui, at, rect| {
            let rect = rect.shrink2(vec2(gap::xs(), 0.0));
            if let Some(glyph) = self.glyphs.get(at) {
                row(ui, at, rect, glyph, drawn, after);
                return;
            }
            let Some(other) = at.checked_sub(first + 1) else {
                let low = rect.shrink2(vec2(gap::s(), 0.0));
                words_as_in(ui, low, "Also Found", Face::Bold, size::SMALL, Look::of(ui).quiet, Align2::LEFT_CENTER);
                return;
            };
            let Some(glyph) = self.also.get(other) else { return };
            let response = ui.interact(rect, ui.scope_id().with(("also", other)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &glyph.name));
            if response.hovered() {
                ui.painter().rect_filled(rect, size::RADIUS, Look::of(ui).hover);
            }
            row(ui, at, rect, glyph, drawn, after);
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

/// Counted from the left of `rect`.
fn row(ui: &Ui, at: usize, rect: Rect, one: &GlyphRow, drawn: Option<Drawn<'_>>, after_code: f32) {
    let look = Look::of(ui);
    let way = Way::of(rect);
    let id = ui.scope_id().with(("glyph", at));
    let about = one.about.as_str();
    let inner = rect.shrink2(vec2(gap::s(), 0.0));
    let refused = one.remark.as_ref().is_some_and(|remark| remark.refused);
    let there = one.state == Some(GlyphState::There);
    let place = Rect::from_min_size(inner.min, vec2(size::glyph_row(), inner.height()));
    let letter = one.character.map(String::from).unwrap_or_default();
    glyph(ui, way.rect(place), drawn, &one.name, &letter, if there { look.pale } else { look.ink });

    let state = inner.with_min_x(inner.right() - after_code);
    let code = Rect::from_min_max(pos2(state.left() - size::CODE - gap::s(), inner.top()), pos2(state.left() - gap::s(), inner.bottom()));
    let from = if refused { inner.left() + gap::xs() } else { place.right() + gap::s() };
    let mut name = Rect::from_min_max(pos2(from, inner.top()), pos2(code.left() - gap::s(), inner.bottom()));
    let mut end = state;
    if refused {
        // It has no code; the reason gets the room, and all of it where there is no name.
        end = state.with_min_x(if one.name.is_empty() {
            from
        } else {
            (from + wide(ui, &one.name, Face::Plain, size::WORDS) + gap::m()).min(code.left())
        });
        name.max.x = end.left() - gap::s();
    }
    let ink = if refused {
        look.bad
    } else if there {
        look.quiet
    } else {
        look.text
    };
    words(ui, way.rect(name), own(&one.name), ink);
    if !about.is_empty() {
        let behind = name.with_min_x(name.left() + wide(ui, &one.name, Face::Plain, size::WORDS) + gap::m());
        // Less room holds no word of it.
        if behind.width() > size::glyph_row() {
            words_in(ui, way.rect(behind), own(about), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
        }
    }
    words(ui, way.rect(code), own(&one.code), look.quiet);

    let mut left = end.left();
    if let Some(state) = one.state {
        icons::paint(ui.painter(), way.pos(pos2(left + size::ICON / 2.0, inner.center().y)), state.icon(), size::ICON, look.quiet);
        left += size::ICON + gap::s();
    }
    let after = end.with_min_x(left);
    match &one.remark {
        Some(remark) if remark.refused => {
            words_in(ui, way.rect(after), own(told(&remark.short)), FontId::proportional(size::SMALL), look.bad, Align2::LEFT_CENTER);
        }
        Some(remark) => {
            let sign = after.with_min_x(after.right() - size::ICON);
            parts(ui, after.with_max_x(sign.left() - gap::xs()), way, &one.parts, drawn);
            warning_at(ui, way.rect(sign), id.with("warning"), &told(&remark.full));
        }
        None => parts(ui, after, way, &one.parts, drawn),
    }

    let response = ui.interact(way.rect(name), id.with("name"), Sense::HOVER);
    let said = one.state.map_or("", |state| t(state.name()));
    let remark = one.remark.as_ref().map(|remark| told(&remark.full)).unwrap_or_default();
    response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, format!("{} {about} {} {said} {remark}", one.name, one.code)));
    if !about.is_empty() {
        response.on_hover_text(format!("{}\n{about}", one.name));
    } else if wide(ui, &one.name, Face::Plain, size::WORDS) > name.width() {
        response.on_hover_text(&one.name);
    }
    let mut lines: Vec<String> = Vec::new();
    if one.parts.is_empty() {
        lines.extend(one.state.map(|state| t(state.name()).to_owned()));
    } else {
        lines.push(format!("{said}: {}", one.parts.join(" + ")));
    }
    lines.extend(Some(remark).filter(|remark| !remark.is_empty()));
    if !lines.is_empty() {
        let over = if one.remark.as_ref().is_some_and(|remark| !remark.refused) { end.with_max_x(end.right() - size::ICON) } else { end };
        ui.interact(way.rect(over), id.with("state"), Sense::HOVER).on_hover_text(lines.join("\n"));
    }
}

/// The parts side by side; the name of one without a drawing. `place` is counted from the left, and `way` turns it.
fn parts(ui: &Ui, place: Rect, way: Way, parts: &[String], drawn: Option<Drawn<'_>>) {
    let look = Look::of(ui);
    let mut left = place.left();
    for part in parts.iter().take(PARTS) {
        let drawing = drawn.filter(|drawn| drawn.has(part));
        let width = match drawing {
            Some(drawn) => drawn.letters.drawn_width(drawn.doc, part, drawn.master, size::LETTER),
            None => wide(ui, part, Face::Plain, size::SMALL),
        };
        if left + width > place.right() {
            if shows(ui, place, "…") && left + gap::s() <= place.right() {
                words(ui, way.rect(place.with_min_x(left)), "…", look.quiet);
            }
            return;
        }
        let room = way.rect(Rect::from_min_size(pos2(left, place.top()), vec2(width, place.height())));
        match drawing {
            Some(drawn) => drawn.letters.paint_middle(ui.painter(), drawn.doc, part, drawn.master, room, size::LETTER, look.quiet),
            None => words_in(ui, room.expand2(vec2(1.0, 0.0)), own(part), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER),
        }
        left += width + gap::s();
    }
}
