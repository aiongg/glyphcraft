//! 4.3.1 Notes: texts, arrows, circles, plus and minus signs beside a letter, one set for each master. They show with every
//! tool. A text is typed where it stands: a click with the Note tool begins one, a double click opens one that is there.

use egui::{FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, vec2};
use glyphcraft_geom::Point;
use glyphcraft_kit::controls::{field_escape, fresh};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Annotation, LayerSide, MAX_ANNOTATIONS};
use glyphcraft_kit::{Cx, Look, gap, json, plain, size};
use glyphcraft_tools::annotate::{Kind, MARK_RADIUS, arrow_tail, diameter, handle, text_box};
use glyphcraft_tools::{Selection, View, side_view};

use crate::hand::Held;
use crate::open::Open;
use crate::{NOTES, Page, has_keys, sided};

const LINE: f32 = 1.5;
const HEAD: f32 = 9.0;
/// Around the words of a text.
const AROUND: f32 = gap::XS;
/// The most characters of a text; the font takes a few more.
const MOST: usize = 16_000;

/// A text that is being typed.
#[derive(Clone, Debug)]
pub(crate) struct Writing {
    pub glyph: String,
    pub layer: String,
    pub side: LayerSide,
    pub index: usize,
    pub text: String,
    /// The text before.
    pub was: String,
    /// The click that opened the field added the note: its text belongs to the same step of Undo. The state of the font
    /// right after it, the note's place and its width.
    pub added: Option<Added>,
    /// The field has not had the keys yet.
    pub begins: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Added {
    pub revision: u64,
    pub place: [f64; 2],
    pub width: f64,
}

impl Writing {
    /// Opens the field for a text that is there, or was `added` just now.
    pub fn of(session: &Session, glyph: &str, (layer, side): (&str, LayerSide), index: usize, added: bool) -> Option<Writing> {
        let drawing = side_view(session.font().ok()?.glyph(glyph)?.layers.iter().find(|own| own.id == layer)?, side);
        let note = drawing.info.annotations.get(index)?;
        if Kind::of(note) != Kind::Text {
            return None;
        }
        let text = note.text.clone().unwrap_or_default();
        let revision = session.active()?.revision;
        Some(Writing {
            glyph: glyph.to_owned(),
            layer: layer.to_owned(),
            side,
            index,
            was: text.clone(),
            text,
            added: added.then_some(Added { revision, place: [note.x, note.y], width: note.width }),
            begins: true,
        })
    }

    /// Puts the text into the font. A note without a word goes.
    fn enter(self, session: &mut Session) -> Result<(), glyphcraft_kit::engine::EngineError> {
        let (glyph, layer, index) = (&self.glyph, &self.layer, self.index);
        let empty = self.text.trim().is_empty();
        let new = self.added.filter(|added| session.active().is_some_and(|doc| doc.revision == added.revision));
        if let Some(added) = new {
            session.execute("edit.undo", &json!({}))?;
            if !empty {
                let note = sided(
                    json!({ "glyph": glyph, "layer": layer, "type": "text", "position": added.place, "width": added.width, "text": self.text }),
                    self.side,
                );
                session.execute("annotation.add", &note)?;
            }
        } else if empty {
            session.execute("annotation.delete", &sided(json!({ "glyph": glyph, "layer": layer, "annotations": [index] }), self.side))?;
        } else if self.text != self.was {
            session
                .execute("annotation.update", &sided(json!({ "glyph": glyph, "layer": layer, "annotation": index, "text": self.text }), self.side))?;
        }
        Ok(())
    }
}

/// The view of the open letter, as the tools measure in it.
pub(crate) fn view(open: &Open<'_>) -> View {
    View::new(open.scale, Point::new(f64::from(open.origin.x), f64::from(open.origin.y)))
}

/// The box of a text on the screen.
fn box_of(open: &Open<'_>, note: &Annotation) -> Rect {
    let (from, to) = text_box(note, &view(open));
    Rect::from_two_pos(open.at(from.x, from.y), open.at(to.x, to.y))
}

fn usable(at: Pos2) -> bool {
    at.x.abs() < 1e6 && at.y.abs() < 1e6
}

fn font() -> FontId {
    FontId::proportional(size::WORDS)
}

/// The paper of a text: as pale as a note stuck on the page, the letter shows through it.
fn sheet(look: &Look) -> egui::Color32 {
    look.wider.gamma_multiply(0.4)
}

pub(crate) fn paint(ui: &Ui, open: &Open<'_>, selection: &Selection, writing: Option<&Writing>) {
    if !open.page.cx.is_on(NOTES) {
        return;
    }
    let (painter, look, view) = (ui.painter(), &open.page.look, view(open));
    let mark = MARK_RADIUS as f32;
    for (index, note) in open.layer.info.annotations.iter().enumerate().take(MAX_ANNOTATIONS) {
        let at = open.at(note.x, note.y);
        if !usable(at) {
            continue;
        }
        let chosen = selection.annotations.contains(&index);
        let line = Stroke::new(LINE, if chosen { look.hold } else { look.warn });
        match Kind::of(note) {
            Kind::Text if writing.is_some_and(|writing| writing.index == index && writing.layer == open.layer.id && writing.side == open.side) => {
                continue;
            }
            Kind::Text => {
                let own = box_of(open, note);
                let text = note.text.clone().unwrap_or_default();
                let words = painter.layout(text, font(), look.text, (own.width() - 2.0 * AROUND).max(1.0));
                let own = Rect::from_min_size(own.min, vec2(own.width(), own.height().max(words.size().y + 2.0 * AROUND)));
                if !usable(own.max) {
                    continue;
                }
                painter.rect(own, 2.0, sheet(look), Stroke::new(1.0, if chosen { look.hold } else { sheet(look) }), StrokeKind::Inside);
                painter.galley(own.min + vec2(AROUND, AROUND), words, look.text);
            }
            Kind::Arrow => {
                let tail = arrow_tail(note, &view);
                let tail = open.at(tail.x, tail.y);
                painter.line_segment([tail, at], line);
                let along = (tail - at).normalized();
                for turn in [0.5_f32, -0.5] {
                    painter.line_segment([at, at + egui::emath::Rot2::from_angle(turn) * along * HEAD], line);
                }
            }
            Kind::Circle => {
                let radius = (diameter(note) / 2.0 * open.scale) as f32;
                if radius < 1e5 {
                    painter.add(Shape::circle_stroke(at, radius, line));
                }
            }
            kind @ (Kind::Plus | Kind::Minus) => {
                painter.hline(at.x - mark..=at.x + mark, at.y, line);
                if kind == Kind::Plus {
                    painter.vline(at.x, at.y - mark..=at.y + mark, line);
                }
            }
            Kind::Other => _ = painter.circle_filled(at, 3.0, line.color),
        }
        // What a chosen note is dragged wider, larger or round by.
        if let Some(grip) = handle(note, &view).filter(|_| chosen).map(|grip| open.at(grip.x, grip.y)).filter(|grip| usable(*grip)) {
            painter.circle(grip, 4.0, look.paper, Stroke::new(1.5, look.hold));
        }
    }
}

/// The field over the text that is typed; `true` while it has the keys. Esc or a click elsewhere ends it.
pub(crate) fn write(ui: &mut Ui, page: &Page<'_>, held: &Held) -> bool {
    // craft draws a section once only to measure it, with everything disabled; a field drawn there gives up the focus.
    if !ui.is_enabled() {
        return held.borrow().writing.is_some();
    }
    let Some(mut writing) = held.borrow_mut().writing.take() else { return false };
    let escape = fresh(ui) && field_escape(ui);
    let open = Open::of(page).filter(|open| open.glyph.name == *writing.glyph && open.layer.id == writing.layer && open.side == writing.side);
    let place = open.as_ref().and_then(|open| Some((open, open.layer.info.annotations.get(writing.index)?)));
    let Some((open, note)) = place else {
        // Another letter is open, or the note went with an Undo.
        enter(page.cx, writing);
        return false;
    };
    let own = box_of(open, note);
    let look = &page.look;
    let width = (own.width() - 2.0 * AROUND).max(1.0);
    let field = egui::TextEdit::multiline(&mut writing.text)
        .id(egui::Id::unique("canvas.note"))
        .font(font())
        .text_color(look.text)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .char_limit(MOST)
        .desired_rows(1)
        .desired_width(width);
    let ground = ui.painter().add(Shape::Noop);
    let room = Rect::from_min_size(own.min + vec2(AROUND, AROUND), vec2(width, size::CONTROL));
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(room).id_salt("note"));
    inner.visuals_mut().selection.bg_fill = look.soft;
    let field = inner.add(field);
    let sheet_of = egui::epaint::RectShape::new(field.rect.expand(AROUND), 2.0, sheet(look), Stroke::new(1.0, look.hold), StrokeKind::Inside);
    ui.painter().set(ground, Shape::Rect(sheet_of));
    if !fresh(ui) {
        held.borrow_mut().writing = Some(writing);
        return true;
    }
    if writing.begins && !escape {
        // Until the field really has the keys: the click that began the note may still take them away.
        writing.begins = !has_keys(&field);
        if writing.begins {
            field.request_focus();
            ui.ctx().request_repaint();
        }
        held.borrow_mut().writing = Some(writing);
        return true;
    }
    let (pressed, down, at) = ui.input(|input| (input.pointer.any_pressed(), input.pointer.any_down(), input.pointer.interact_pos()));
    let elsewhere = pressed && at.is_none_or(|at| !field.rect.expand(AROUND).contains(at));
    if elsewhere || escape || field.lost_focus() {
        // The click that ends a note does nothing else, also one that is over within this frame.
        held.borrow_mut().deaf = pressed || down;
        field.surrender_focus();
        enter(page.cx, writing);
    } else {
        held.borrow_mut().writing = Some(writing);
    }
    true
}

/// Puts what was typed into the font.
pub(crate) fn enter(cx: &Cx<'_>, writing: Writing) {
    cx.work(move |session, _, _| writing.enter(session).err().map(|e| plain(&e)));
}
