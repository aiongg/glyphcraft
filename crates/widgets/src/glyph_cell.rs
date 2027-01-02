//! The cell of one glyph: its drawing, its name and the signs of 10.2.7. The Glyphs view and the panel Glyphs draw it.

use std::borrow::Cow;
use std::collections::HashMap;

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, pos2, vec2};
use glyphcraft_geom::{Affine, Point};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::model::{ColorLabel, Font, Glyph, Shape as Drawn};
use glyphcraft_kit::engine::{DocState, same_but_cuts, same_but_last_change};
use glyphcraft_kit::faces::stand_in;
use glyphcraft_kit::tongue::{own, t, told};
use glyphcraft_kit::{Cx, Look, Ui, Value, Way, fill, icons, json, labels, size};

use crate::{Asked, color_letters};

/// The height of one line of words under the drawing.
pub const LINE: f32 = 16.0;
/// The most characters of a note that are said under the pointer.
const NOTE: usize = 300;
/// What the ring of [`review_ring`] means.
pub const TO_REVIEW: &str = "To review";
/// The side of a sign, as large as the icon of a button.
const SIGN: f32 = 16.0;
/// How deep components are followed to find those without a drawing, and how many of these a cell shows.
const DEEP: usize = 8;
const PARTS: usize = 32;

/// What a cell says about its glyph besides the drawing. [`Signs::of`] reads what the font itself tells; the rest
/// comes from the query `glyphs.cellMarks`, by [`Signs::with`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signs {
    /// The label of the glyph, and that of this master.
    pub color: Option<ColorLabel>,
    pub layer_color: Option<ColorLabel>,
    /// The masters don't match.
    pub mismatch: bool,
    /// Why they don't.
    pub unlike: Option<String>,
    pub not_exported: bool,
    pub locked: bool,
    /// Changed since the last save.
    pub changed: bool,
    pub note: bool,
    /// Marked To Review.
    pub to_review: bool,
    /// The glyph has a code: the code or its character where the settings ask for it, else empty, and a small dot shows it.
    pub code: Option<String>,
    /// Something is wrong; said when the pointer is over the sign.
    pub wrong: Option<Cow<'static, str>>,
}

/// Whether the glyph differs from the one last saved, or is new since then.
pub fn is_changed(doc: &DocState, glyph: &Glyph) -> bool {
    // A glyph that followed a change and its undo is as saved, but for the time of that change.
    let same = |saved: &Glyph| std::ptr::eq(saved, glyph) || same_but_last_change(saved, glyph) || same_but_cuts(saved, glyph);
    doc.saved_whole().glyphs.get(&glyph.name).is_none_or(|saved| !same(saved))
}

impl Signs {
    pub fn of(doc: &DocState, glyph: &Glyph, master: &str) -> Signs {
        Signs {
            color: glyph.info.color,
            layer_color: glyph.layer(master).and_then(|layer| layer.info.color),
            mismatch: false,
            unlike: None,
            not_exported: !glyph.export,
            locked: glyph.info.locked,
            changed: is_changed(doc, glyph),
            note: !glyph.info.note.trim().is_empty(),
            to_review: false,
            code: (!glyph.unicodes.is_empty()).then(String::new),
            wrong: missing_part(&doc.font, glyph).map(|name| Cow::Owned(fill!("The component {name} is missing", name).shown().to_owned())),
        }
    }

    /// Adds what a mark of [`Marks`] says.
    #[must_use]
    pub fn with(mut self, mark: Option<&Value>) -> Signs {
        let Some(mark) = mark else { return self };
        let says = |key: &str, word: &str| mark.get(key).and_then(Value::as_str) == Some(word);
        self.mismatch = says("compat", "differs");
        self.unlike = mark.get("reason").and_then(Value::as_str).map(told);
        self.to_review = says("review", "toReview");
        if let Some(text) = mark.get("unicode").and_then(|code| code.get("text")).and_then(Value::as_str) {
            self.code = Some(text.to_owned());
        }
        let mut badges = mark.get("badges").and_then(Value::as_array).into_iter().flatten();
        if self.wrong.is_none() && badges.any(|badge| badge.as_str() == Some("outOfSyncMetrics")) {
            self.wrong = Some(Cow::Borrowed(t("A sidebearing link is out of date")));
        }
        self
    }
}

/// A glyph that is a component of this one, in any drawing, and that the font lacks.
fn missing_part<'a>(font: &Font, glyph: &'a Glyph) -> Option<&'a str> {
    glyph.layers.iter().flat_map(|layer| &layer.shapes).find_map(|shape| match shape {
        Drawn::Component(part) if font.glyph(&part.glyph).is_none() => Some(&*part.glyph),
        _ => None,
    })
}

/// The marks of the glyphs seen, asked from the engine.
#[derive(Default)]
pub struct Marks(Asked);

impl Marks {
    /// The marks of `names` in `master`, by name.
    pub fn of(&mut self, ui: &Ui, cx: &Cx<'_>, names: &[&str], master: &str) -> HashMap<String, Value> {
        let params = json!({ "glyphs": names, "master": master });
        let Some(answer) = self.0.get(ui, cx, "glyphs.cellMarks", &params) else { return HashMap::new() };
        // Comparing the masters is done a piece at a time.
        if answer.get("pending").and_then(Value::as_array).is_some_and(|pending| !pending.is_empty()) {
            self.0.forget();
        }
        let cells = answer.get("cells").and_then(Value::as_array);
        cells.into_iter().flatten().filter_map(|mark| Some((mark.get("glyph")?.as_str()?.to_owned(), mark.clone()))).collect()
    }
}

/// A pale sign for each component without a drawing, where it stands in the letter [`glyphcraft_kit::Letters::paint_in`]
/// fills `rect` with: its character, or a box when it has none.
fn paint_undrawn(painter: &Painter, cx: &Cx<'_>, doc: &DocState, (name, master): (&str, &str), rect: Rect, color: Color32) {
    let font = &doc.font;
    let Some(width) = font.glyph(name).and_then(|glyph| glyph.layer(master)).map(|layer| layer.width) else { return };
    let mut undrawn = Vec::new();
    find_undrawn(cx, doc, (name, master), Affine::IDENTITY, 0, &mut undrawn);
    if undrawn.is_empty() {
        return;
    }
    let upm = f64::from(font.units_per_em.max(1));
    let (scale, baseline) = glyphcraft_kit::letters::cell_place(doc, rect);
    let scale = f64::from(scale);
    let origin = pos2(rect.center().x - (width * scale / 2.0) as f32, baseline);
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    let on_screen = |at: Point| pos2(origin.x + (at.x * scale) as f32, origin.y - (at.y * scale) as f32);
    for (part, placed) in undrawn {
        let glyph = font.glyph(&part);
        // A part without a width, as an accent not drawn yet, stands about the point it is placed at.
        let wide = glyph.and_then(|glyph| glyph.layer(master)).map_or(0.0, |layer| layer.width);
        let base = on_screen(placed * Point::new(wide / 2.0, 0.0));
        if !(base.x.is_finite() && base.y.is_finite()) {
            continue;
        }
        let code = glyph.and_then(|glyph| glyph.unicodes.first());
        match code.and_then(|code| char::from_u32(*code)).filter(|c| !c.is_control() && !c.is_whitespace()) {
            Some(character) => {
                let size = (upm * scale) as f32;
                let galley = painter.layout_no_wrap(character.to_string(), FontId::proportional(size), color);
                let line = galley.rows.first().and_then(|row| row.glyphs.first().map(|g| row.pos.y + g.pos.y));
                let left = base.x - galley.mesh_bounds.center().x;
                painter.galley(pos2(left, base.y - line.unwrap_or(size * 0.8)), galley, color);
            }
            None => {
                let side = (upm * scale * 0.3) as f32;
                let part = Rect::from_min_size(pos2(base.x - side / 2.0, base.y - side), vec2(side, side));
                painter.rect_stroke(part, 1.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
            }
        }
    }
}

/// The components of a glyph, and of those, that draw nothing in `master`: each with the way it is placed.
fn find_undrawn(cx: &Cx<'_>, doc: &DocState, (name, master): (&str, &str), placed: Affine, deep: usize, found: &mut Vec<(String, Affine)>) {
    let Some(layer) = doc.font.glyph(name).and_then(|glyph| glyph.layer(master)) else { return };
    for shape in &layer.shapes {
        let Drawn::Component(part) = shape else { continue };
        if found.len() >= PARTS {
            return;
        }
        let here = placed * part.affine();
        if cx.letters.outline(doc, &part.glyph, master).is_none_or(|path| path.elements().is_empty()) {
            found.push((part.glyph.clone(), here));
        } else if deep < DEEP {
            find_undrawn(cx, doc, (&part.glyph, master), here, deep + 1, found);
        }
    }
}

/// One cell, to draw.
pub struct GlyphCell<'a> {
    pub glyph: &'a Glyph,
    pub chosen: bool,
    /// Draws the frame of the cell that the keys act on.
    pub current: bool,
    /// The line of the name; small cells have none.
    pub named: bool,
    /// Lines under the name, as they show.
    pub more: &'a [String],
    /// The name is left out while a field stands in its place.
    pub nameless: bool,
    pub signs: Signs,
    /// What a click with a key held does here: the last line under the pointer.
    pub how: Option<&'a str>,
}

/// The first line under the pointer: the name of a glyph and its codes.
pub(crate) fn name_and_codes(name: &str, codes: impl Iterator<Item = u32>) -> String {
    let codes: Vec<String> = codes.map(|code| format!("{code:04X}")).collect();
    if codes.is_empty() { name.to_owned() } else { format!("{name}  {}", codes.join(" ")) }
}

impl GlyphCell<'_> {
    /// The room above the drawing for the signs, so that none of them lies on the letter. A cell too small for a name
    /// has no signs that are icons.
    pub fn signs_height(named: bool) -> f32 {
        if named { SIGN - 2.0 } else { 0.0 }
    }

    /// How much of a cell its words take.
    pub fn words_height(named: bool, more: usize) -> f32 {
        LINE * (usize::from(named) + more) as f32
    }

    /// Where the name stands in a cell at `rect`.
    pub fn name_rect(rect: Rect, more: usize) -> Rect {
        let inner = rect.shrink(2.0);
        let top = inner.bottom() - Self::words_height(true, more);
        Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), top + LINE)).shrink2(vec2(2.0, 0.0))
    }

    pub fn show(&self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>, master: &str) -> Response {
        let look = Look::of(ui);
        let name = &self.glyph.name;
        let response = ui.interact(rect, ui.scope_id().with(name), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, self.chosen, name));
        let Some(doc) = cx.doc() else { return response };
        let inner = rect.shrink(2.0);
        if self.chosen {
            ui.painter().rect_filled(inner, size::RADIUS, look.soft);
        } else if response.hovered() {
            ui.painter().rect_filled(inner, size::RADIUS, look.hover);
        }
        if self.current {
            ui.painter().rect_stroke(inner, size::RADIUS, Stroke::new(1.0, look.hold), egui::StrokeKind::Inside);
        }
        let words = Self::words_height(self.named, self.more.len());
        let (drawing, below) = inner.split_top_bottom_at_y(inner.bottom() - words);
        if let Some(color) = self.signs.color {
            ui.painter().rect_filled(below.shrink2(vec2(2.0, 1.0)), 3.0, label_color(color).gamma_multiply(0.45));
        }
        let letter = drawing.with_min_y(drawing.top() + Self::signs_height(self.named));
        let empty = cx.letters.outline(doc, name, master).is_none_or(|path| path.elements().is_empty());
        let character = self.glyph.unicodes.first().and_then(|code| char::from_u32(*code)).filter(|c| !c.is_control() && !c.is_whitespace());
        if color_letters::colored_in(ui.painter(), doc, (name, master), letter.shrink(3.0), look.ink) {
        } else if empty
            && crate::part_picture::paint(ui.painter(), name, self.glyph.unicodes.first().copied(), letter.shrink(3.0), look.pale.gamma_multiply(0.6))
        {
            // A stroke or component nobody drew yet.
        } else if let Some(character) = character.filter(|_| empty) {
            stand_in(ui, letter, letter.height() * 0.6, character, look.pale, Some(&doc.font));
        } else {
            cx.letters.paint_in(ui.painter(), doc, name, master, letter.shrink(3.0), look.ink);
            paint_undrawn(ui.painter(), cx, doc, (name, master), letter.shrink(3.0), look.pale);
        }
        let small = FontId::proportional(size::SMALL);
        let name_color = if self.chosen { look.hold } else { look.quiet };
        let lines = self.named.then_some((name.as_str(), name_color)).into_iter().chain(self.more.iter().map(|more| (more.as_str(), look.quiet)));
        for (nth, (words, color)) in lines.enumerate() {
            let line = Rect::from_min_size(below.min + vec2(3.0, LINE * nth as f32), vec2(below.width() - 6.0, LINE));
            if !(self.nameless && self.named && nth == 0) {
                words_in(ui, line, own(words), small.clone(), color, Align2::CENTER_CENTER);
            }
        }
        let said = self.paint_signs(ui, drawing, &look);
        let pointer = ui.input(|input| input.pointer.hover_pos());
        let under = |place: &Rect| pointer.is_some_and(|at| place.contains(at));
        if !response.hovered() {
            return response;
        }
        let sign = said.into_iter().find(|(place, _)| under(place)).map(|(_, words)| words);
        let first = name_and_codes(name, self.glyph.unicodes.iter().copied());
        let lines: Vec<String> = [Some(first), sign, self.how.map(str::to_owned)].into_iter().flatten().collect();
        response.on_hover_text(lines.join("\n"))
    }

    /// Where each sign stands, and what it says under the pointer.
    fn paint_signs(&self, ui: &Ui, drawing: Rect, look: &Look) -> Vec<(Rect, String)> {
        let painter = ui.painter();
        // The signs turn, the letter and the line through it don't.
        let way = Way::of(drawing);
        let mut said: Vec<(Rect, String)> = Vec::new();
        let small = |at: Pos2| Rect::from_center_size(at, vec2(10.0, 12.0));
        let signs = &self.signs;
        if signs.not_exported {
            painter.line_segment([drawing.left_bottom() + vec2(4.0, -2.0), drawing.right_top() + vec2(-4.0, 4.0)], Stroke::new(1.0, look.quiet));
        }
        if signs.mismatch {
            let corner = drawing.right_top();
            let points = [corner + vec2(-11.0, 0.0), corner, corner + vec2(0.0, 11.0)].map(|at| way.pos(at)).to_vec();
            painter.add(Shape::convex_polygon(points, look.bad, Stroke::NONE));
            let why = self.signs.unlike.as_deref().unwrap_or(t("The masters don\u{2019}t match"));
            said.push((way.rect(Rect::from_min_max(corner + vec2(-12.0, 0.0), corner + vec2(0.0, 12.0))), why.to_owned()));
        }
        if self.named {
            let mut at = drawing.left_top() + vec2(SIGN * 0.5 + 1.0, SIGN * 0.5 + 1.0);
            let note = Some(self.glyph.info.note.trim()).filter(|_| signs.note).map(|note| {
                let cut: String = note.chars().take(NOTE).collect();
                if cut.len() < note.len() { format!("{cut}\u{2026}") } else { cut }
            });
            let rows = [
                (signs.locked.then(|| t("Locked").to_owned()), "lock", look.quiet),
                (note, "tool-note", look.quiet),
                (signs.wrong.as_ref().map(ToString::to_string), "warning", look.warn),
            ];
            for (words, icon, color) in rows {
                let Some(words) = words else { continue };
                icons::paint(painter, way.pos(at), icon, SIGN, color);
                said.push((Rect::from_center_size(way.pos(at), vec2(SIGN + 2.0, SIGN)), words));
                at.x += SIGN + 2.0;
            }
        }
        // A set that says something of its own under the cell has no room for the code.
        if let Some(code) = signs.code.as_deref().filter(|_| self.named && !self.nameless) {
            let at = drawing.left_bottom() + vec2(5.0, -6.0);
            if code.is_empty() {
                painter.circle_filled(way.pos(at), 1.5, look.quiet);
                said.push((small(way.pos(at)), t("Has a Unicode value").to_owned()));
            } else {
                painter.text(way.pos(at + vec2(-2.0, 2.0)), way.anchor(Align2::LEFT_CENTER), code, FontId::proportional(size::SMALL), look.quiet);
            }
        }
        let mut at = drawing.right_bottom() + vec2(-5.0, -6.0);
        if signs.changed {
            painter.circle_filled(way.pos(at), 3.0, look.hold);
            said.push((small(way.pos(at)), t("Changed since the last save").to_owned()));
            at.x -= 10.0;
        }
        if signs.to_review {
            review_ring(painter, way.pos(at), look);
            said.push((small(way.pos(at)), t(TO_REVIEW).to_owned()));
            at.x -= 10.0;
        }
        // The label of the layer's own color, after the other marks of this corner.
        if let Some(color) = signs.layer_color {
            labels::paint(painter, way.pos(at - vec2(1.0, 0.0)), label_color(color));
        }
        said
    }
}

/// The ring of a glyph that is to be reviewed.
pub fn review_ring(painter: &Painter, at: Pos2, look: &Look) {
    painter.circle_stroke(at, 3.0, Stroke::new(1.5, look.hold));
}

/// The color of a label: the file's twelve numbered colors, or a color of its own.
pub fn label_color(label: ColorLabel) -> Color32 {
    const NUMBERED: [[u8; 3]; 12] = [
        [0xe0, 0x4b, 0x4b],
        [0xf0, 0x92, 0x3c],
        [0xa5, 0x6f, 0x3c],
        [0xf2, 0xd3, 0x3c],
        [0x9a, 0xd4, 0x6a],
        [0x3f, 0x9a, 0x4f],
        [0x4c, 0xc4, 0xd8],
        [0x4a, 0x7f, 0xe0],
        [0x9b, 0x62, 0xd4],
        [0xe8, 0x7b, 0xb8],
        [0xc4, 0xc4, 0xc4],
        [0x7a, 0x7a, 0x7a],
    ];
    let [r, g, b] = match label {
        ColorLabel::Index(index) => NUMBERED.get(usize::from(index)).copied().unwrap_or([0x8a, 0x8a, 0x8a]),
        ColorLabel::Rgba([r, g, b, _]) => [r, g, b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8),
    };
    Color32::from_rgb(r, g, b)
}
