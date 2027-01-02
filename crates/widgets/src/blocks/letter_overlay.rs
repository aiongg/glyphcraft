//! Rows of letters that could share a group: a box to tick, the name, the letters laid over each other and then one by one.
//! The first list is for the left glyph of a pair, the second for the right one. The edge that meets the neighbor is blue.
//! Letters that are in the group already are gray and come first; the new ones are black. All of them are shown, on as many
//! lines as they need. Pointing at a letter shows it alone among the laid ones; a click leaves
//! a new one out. With the keys: ↑ ↓ take a row, Space ticks it, and typing one of its letters leaves that out.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Align2, Color32, Event, FontId, Id, Key, Mesh, Pos2, Rangef, Rect, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_geom::{Affine, Shape as _};
use glyphcraft_kit::controls::{Face, fresh, words_in};
use glyphcraft_kit::fill::nonzero;
use glyphcraft_kit::letters::flatten;
use glyphcraft_kit::tongue::{Label, own};
use glyphcraft_kit::{Look, Way, fill, gap, size};

use super::pick_list::{BOX, tick};
use super::side_mark::side_mark;
use super::{Drawn, Paper, edge, wide};
use crate::form::room_for;

/// The most letters laid over each other in one row: more add nothing that is seen.
pub(super) const LAID: usize = 24;
/// The most shapes kept.
const KEPT: usize = 3_000;
/// Up to here each letter of a list takes the width of its drawing; more stand in columns, so that no drawing is asked for
/// before it is seen.
pub(super) const FLOWING: usize = 2_000;

/// How wide a letter of `em` stands in a column.
pub(super) fn column(em: f32) -> f32 {
    em * 1.2 + gap::s()
}

/// The em for a letter in a column: `em`, or less where its drawing is wider than `wide`, or higher than an ordinary letter.
pub(super) fn em_in(ink: Option<glyphcraft_geom::Rect>, em: f32, wide: f32, upm: f32) -> f32 {
    let Some(ink) = ink else { return em };
    let (across, high) = (ink.width() as f32 / upm, (ink.y1.max(0.0) - ink.y0.min(0.0)) as f32 / upm);
    em.min((wide - 4.0) / across.max(0.01)).min(em * 1.2 / high.max(0.01))
}
/// The width of the blue edge and how far from the outermost point it goes on, as parts of the em.
const EDGE: f32 = 0.045;
const REACH: f32 = 0.3;
/// Where the letters stand in a row, from its top, when there is room for them there.
const FOOT: f32 = 0.72;
/// How far inside its room the outermost point of the laid letters is.
pub(super) const INSET: f32 = 18.0;

pub struct OverlayCard {
    pub name: String,
    /// The new letters.
    pub letters: Vec<String>,
    /// Those that are in the group already.
    pub there: Vec<String>,
    /// The letters are for the left glyph of a pair.
    pub left: bool,
    pub on: bool,
    /// Which of the new letters are left out, by their places.
    pub out: Vec<bool>,
}

impl OverlayCard {
    fn is_out(&self, at: usize) -> bool {
        self.out.get(at) == Some(&true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlaid {
    Card(usize),
    /// A new letter of a row, by their places.
    Letter(usize, usize),
}

pub struct LetterOverlay<'a> {
    cards: &'a [OverlayCard],
    empty: Label<'a>,
}

/// The fill of a letter and the strip along its edge, both with the glyph's origin at zero.
struct Shape {
    fill: Mesh,
    strip: Mesh,
}

#[derive(Default)]
pub(super) struct Shapes {
    /// The font, its state, the master and the density of the screen the shapes are for.
    stamp: (u64, u64, String, u32),
    meshes: HashMap<(String, Edge, u32), Option<Arc<Shape>>>,
    /// What each glyph draws, in font units.
    inks: HashMap<String, Option<glyphcraft_geom::Rect>>,
}

impl Shapes {
    pub(super) fn fit(&mut self, drawn: Drawn<'_>, pixels: f32) {
        let stamp = (drawn.doc.id, drawn.doc.revision, drawn.master.to_owned(), pixels.to_bits());
        if self.stamp != stamp || self.meshes.len() > KEPT {
            self.meshes.clear();
            self.inks.clear();
            self.stamp = stamp;
        }
    }

    pub(super) fn ink(&mut self, drawn: Drawn<'_>, name: &str) -> Option<glyphcraft_geom::Rect> {
        if let Some(ink) = self.inks.get(name) {
            return *ink;
        }
        let path = drawn.letters.outline(drawn.doc, name, drawn.master).filter(|path| !path.elements().is_empty());
        let ink = path.map(|path| path.bounding_box()).filter(|ink| ink.x0.is_finite() && ink.x1.is_finite() && ink.y1.is_finite());
        self.inks.insert(name.to_owned(), ink);
        ink
    }

    fn shape(&mut self, drawn: Drawn<'_>, name: &str, edge: Edge, em: f32, pixels: f32) -> Option<Arc<Shape>> {
        let made = || shape(drawn, name, edge, em, pixels).map(Arc::new);
        self.meshes.entry((name.to_owned(), edge, em.to_bits())).or_insert_with(made).clone()
    }
}

/// The edge of a letter that meets the neighbor in a pair: at a side in a line, at the top or the bottom in a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    fn down(self) -> bool {
        matches!(self, Edge::Top | Edge::Bottom)
    }
}

#[derive(Clone, Default)]
pub(super) struct Kept(pub(super) Arc<Mutex<Shapes>>);

/// The shapes that the blocks without a scroll area of their own share.
pub(super) fn kept(ui: &Ui) -> Kept {
    ui.data_mut(|data| data.get_temp_mut_or_default::<Kept>(Id::unique("letters with an edge")).clone())
}

fn on_grid(painter: &egui::Painter, at: f32) -> f32 {
    let pixels = painter.ctx().pixels_per_point();
    (at * pixels).round() / pixels
}

fn shape(drawn: Drawn<'_>, name: &str, edge: Edge, em: f32, pixels: f32) -> Option<Shape> {
    let path = drawn.letters.outline(drawn.doc, name, drawn.master).filter(|path| !path.elements().is_empty())?;
    let scale = f64::from(em / f32::from(drawn.doc.font.units_per_em.max(1)));
    let contours = flatten(&path, Affine::new([scale, 0.0, 0.0, -scale, 0.0, 0.0]));
    let clip = Rect::from_center_size(Pos2::ZERO, vec2(8.0 * em, 8.0 * em));
    let fill = nonzero(&contours, clip, Color32::WHITE, pixels)?;
    let far = matches!(edge, Edge::Right | Edge::Bottom);
    let strip = if edge.down() {
        // A top or a bottom is a side of the drawing turned on its diagonal; the strip is turned back.
        let turned: Vec<Vec<Pos2>> = contours.iter().map(|contour| contour.iter().map(|p| pos2(p.y, p.x)).collect()).collect();
        let mut strip = strip(&nonzero(&turned, clip, Color32::WHITE, pixels)?, &turned, far, em, pixels);
        for vertex in &mut strip.vertices {
            vertex.pos = pos2(vertex.pos.y, vertex.pos.x);
        }
        strip
    } else {
        strip(&fill, &contours, far, em, pixels)
    };
    Some(Shape { fill, strip })
}

/// The part of a fill close to the outermost crossing of each row of pixels, where that lies near the outermost of all.
fn strip(fill: &Mesh, contours: &[Vec<Pos2>], right: bool, em: f32, pixels: f32) -> Mesh {
    let pixel = 1.0 / pixels.max(0.1);
    let mut edges: HashMap<i32, f32> = HashMap::new();
    for contour in contours {
        for pair in contour.windows(2) {
            let &[a, b] = pair else { continue };
            let (low, high) = (a.y.min(b.y), a.y.max(b.y));
            let first = (low / pixel).floor().max(-8.0 * em / pixel) as i32;
            let last = (high / pixel).floor().min(8.0 * em / pixel) as i32;
            for row in first..=last {
                let y = (row as f32 + 0.5) * pixel;
                if y < low || y >= high {
                    continue;
                }
                let x = a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y);
                let edge = edges.entry(row).or_insert(x);
                *edge = if right { edge.max(x) } else { edge.min(x) };
            }
        }
    }
    let outermost = edges.values().copied().reduce(|a, b| if right { a.max(b) } else { a.min(b) }).unwrap_or_default();
    let (width, reach) = (EDGE * em, REACH * em);
    let mut out = Mesh::default();
    for quad in fill.vertices.chunks_exact(4) {
        let &[from, _, to, _] = quad else { continue };
        let rows = (from.pos.y / pixel).round() as i32..(to.pos.y / pixel).round() as i32;
        for row in rows {
            let Some(edge) = edges.get(&row).copied().filter(|edge| (outermost - edge).abs() <= reach) else { continue };
            let (one, other) = if right { (from.pos.x.max(edge - width), to.pos.x) } else { (from.pos.x, to.pos.x.min(edge + width)) };
            if other <= one {
                continue;
            }
            let Ok(base) = u32::try_from(out.vertices.len()) else { return out };
            let (top, bottom) = (row as f32 * pixel, (row as f32 + 1.0) * pixel);
            for (x, y) in [(one, top), (other, top), (other, bottom), (one, bottom)] {
                out.colored_vertex(pos2(x, y), from.color);
            }
            out.add_triangle(base, base + 1, base + 2);
            out.add_triangle(base, base + 2, base + 3);
        }
    }
    out
}

fn put(painter: &egui::Painter, mesh: &Mesh, by: Vec2, ink: Color32) {
    let mut mesh = mesh.clone();
    mesh.translate(by);
    for vertex in &mut mesh.vertices {
        vertex.color = ink.gamma_multiply(f32::from(vertex.color.a()) / 255.0);
    }
    painter.add(mesh);
}

/// One letter, its drawing in the middle of `middle`, on the line at `foot`, with `em` points for the em; `edge` is the
/// one that meets the neighbor. `false` while the glyph draws nothing.
#[expect(clippy::too_many_arguments, reason = "a letter, where it stands and its two colors")]
pub(super) fn letter_with_edge(
    painter: &egui::Painter,
    shapes: &mut Shapes,
    drawn: Drawn<'_>,
    name: &str,
    edge: Edge,
    em: f32,
    middle: f32,
    foot: f32,
    fill: Color32,
    strip: Color32,
) -> bool {
    let upm = f32::from(drawn.doc.font.units_per_em.max(1));
    let pixels = painter.ctx().pixels_per_point();
    let Some(ink) = shapes.ink(drawn, name) else { return false };
    let Some(shape) = shapes.shape(drawn, name, edge, em, pixels) else { return false };
    let centre = ((ink.x0 + ink.x1) / 2.0) as f32 * em / upm;
    let by = vec2(on_grid(painter, middle - centre), on_grid(painter, foot));
    put(painter, &shape.fill, by, fill);
    put(painter, &shape.strip, by, strip);
    true
}

/// Letters laid over each other with their edges at the same place.
pub(super) struct Over<'a> {
    pub names: &'a [&'a str],
    /// The one pointed at: it comes last, over the others.
    pub front: Option<&'a str>,
    pub edge: Edge,
    /// Where the outermost point of each is, or its middle where the edge is a top or a bottom, and the line they stand on.
    pub at: f32,
    pub foot: f32,
    pub em: f32,
    pub strength: f32,
    /// A letter by itself is drawn in full.
    pub solid_one: bool,
}

pub(super) fn laid_over(painter: &egui::Painter, shapes: &mut Shapes, drawn: Drawn<'_>, look: &Look, over: &Over<'_>) {
    let Over { names, front, edge, at, foot, em, strength, solid_one } = *over;
    let upm = f32::from(drawn.doc.font.units_per_em.max(1));
    let pixels = painter.ctx().pixels_per_point();
    let share = match names.len() {
        1 if solid_one => 1.0,
        count => (0.62 / (count.max(1) as f32).sqrt()).clamp(0.12, 0.36),
    };
    let front = front.filter(|front| names.contains(front));
    let mut put_over = |name: &str, fill: f32, strip: f32| {
        let Some(ink) = shapes.ink(drawn, name) else { return };
        let Some(shape) = shapes.shape(drawn, name, edge, em, pixels) else { return };
        let outermost = match edge {
            Edge::Left => ink.x0,
            Edge::Right => ink.x1,
            Edge::Top | Edge::Bottom => (ink.x0 + ink.x1) / 2.0,
        } as f32
            * em
            / upm;
        let by = vec2(on_grid(painter, at - outermost), on_grid(painter, foot));
        put(painter, &shape.fill, by, look.ink.gamma_multiply(fill * strength));
        put(painter, &shape.strip, by, look.hand.gamma_multiply(strip * strength));
    };
    let faint = if front.is_some() { 0.35 } else { 1.0 };
    for name in names.iter().filter(|name| Some(**name) != front) {
        put_over(name, share * faint, (share * 2.0).min(1.0) * faint);
    }
    if let Some(name) = front {
        put_over(name, 1.0, 1.0);
    }
}

/// A letter in the line of a row.
struct Chip {
    /// Its place among the new ones, or among those that are there.
    nth: usize,
    new: bool,
    x: f32,
    line: usize,
    wide: f32,
}

/// Where everything of a row is.
struct Laid {
    card: usize,
    /// The em of the laid letters and of those one by one.
    large: f32,
    small: f32,
    foot: f32,
    chips: Vec<Chip>,
    height: f32,
}

/// From one line of letters to the next.
const LINE: f32 = size::OVERLAY_ROW * 0.6;

/// `from` is where the letters one by one begin, `width` how much room they have. With `columns` only the laid letters are measured.
fn lay(at: usize, card: &OverlayCard, from: f32, width: f32, columns: bool, drawn: Option<Drawn<'_>>, shapes: &mut Shapes) -> Laid {
    let row = size::OVERLAY_ROW;
    let upm = drawn.map_or(1000.0, |drawn| f32::from(drawn.doc.font.units_per_em.max(1)));
    let (mut top, mut bottom, mut widest) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut widths = |names: &[String]| -> Vec<f32> {
        names
            .iter()
            .map(|name| {
                let Some(ink) = drawn.and_then(|drawn| shapes.ink(drawn, name)) else { return 0.0 };
                (top, bottom) = (top.max(ink.y1 as f32), bottom.min(ink.y0 as f32));
                widest = widest.max(ink.width() as f32);
                ink.width() as f32
            })
            .collect()
    };
    let measured = |names: &'_ [String]| if columns { names.len().min(LAID) } else { names.len() };
    let new = widths(card.letters.get(..measured(&card.letters)).unwrap_or_default());
    let there = widths(card.there.get(..measured(&card.there)).unwrap_or_default());
    // Tall and wide letters make the row's smaller: nothing is cut off.
    let mut large = size::OVERLAID;
    if top > bottom {
        large = large.min((row - gap::s()) * upm / (top - bottom));
    }
    if widest > 0.0 {
        large = large.min((size::OVERLAID_ROOM - INSET - gap::xs()) * upm / widest);
    }
    let small = large * size::OVERLAID_LETTER / size::OVERLAID;
    let foot = (row * FOOT).min(row - gap::xs() + bottom * large / upm).max(gap::xs() + top * large / upm);
    let own = |ink: Option<&f32>| match ink.filter(|_| !columns) {
        Some(ink) => (ink * small / upm + gap::s() + 2.0).max(size::control() * 0.75),
        None => column(small),
    };
    let mut chips = Vec::with_capacity(card.there.len() + card.letters.len());
    let (mut x, mut line) = (0.0, 0);
    for (new, count, inks) in [(false, card.there.len(), &there), (true, card.letters.len(), &new)] {
        for nth in 0..count {
            let wide = own(inks.get(nth));
            if x + wide > width && x > 0.0 {
                (x, line) = (0.0, line + 1);
            }
            chips.push(Chip { nth, new, x: from + x, line, wide });
            x += wide;
        }
    }
    Laid { card: at, large, small, foot, chips, height: row + line as f32 * LINE }
}

/// The room of the names.
fn named(ui: &Ui, cards: &[OverlayCard]) -> f32 {
    let widest = cards.iter().map(|card| wide(ui, &format!("@{}", card.name), Face::Plain, size::WORDS)).fold(0.0, f32::max);
    widest.clamp(size::CODE, size::LABEL * 1.5)
}

impl<'a> LetterOverlay<'a> {
    pub fn new(cards: &'a [OverlayCard]) -> LetterOverlay<'a> {
        LetterOverlay { cards, empty: own("") }
    }

    /// What stands in the place of the rows while there are none.
    pub fn empty(self, words: impl Into<Label<'a>>) -> LetterOverlay<'a> {
        LetterOverlay { empty: words.into(), ..self }
    }

    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) -> Option<Overlaid> {
        if self.cards.is_empty() {
            if !self.empty.is_empty() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::OVERLAY_ROW), Sense::hover());
                words_in(ui, rect, self.empty, FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::CENTER_CENTER);
            }
            return None;
        }
        let stop_id = Paper { name: "cards", ..Paper::default() }.stop(ui);
        let shapes = ui.data_mut(|data| data.get_temp_mut_or_default::<Kept>(stop_id.with("shapes")).clone());
        let pixels = ui.ctx().pixels_per_point();
        let room = ui.available_width() - 2.0;
        let name = named(ui, self.cards);
        let laid_from = gap::m() + BOX + gap::m() + name + gap::s();
        let from = laid_from + size::OVERLAID_ROOM + gap::l();
        let width = (room - from - gap::m()).max(size::CODE);
        // The rows of the two lists, in the order they are seen, each with its top; a heading stands over each list.
        let mut rows: Vec<(f32, Laid)> = Vec::new();
        let mut lists: Vec<(bool, f32, f32)> = Vec::new();
        let mut total = 0.0;
        let columns = self.cards.iter().map(|card| card.there.len() + card.letters.len()).sum::<usize>() > FLOWING;
        if let Ok(mut shapes) = shapes.0.lock() {
            if let Some(drawn) = drawn {
                shapes.fit(drawn, pixels);
            }
            for left in [true, false] {
                let mut heading = None;
                for (at, card) in self.cards.iter().enumerate().filter(|(_, card)| card.left == left) {
                    if heading.is_none() {
                        total += if lists.is_empty() { 0.0 } else { gap::m() };
                        heading = Some(total);
                        total += size::control();
                    }
                    let laid = lay(at, card, from, width, columns, drawn, &mut shapes);
                    let height = laid.height;
                    rows.push((total, laid));
                    total += height;
                }
                if let Some(heading) = heading {
                    lists.push((left, heading, total));
                }
            }
        }
        let height = room_for(ui, total + 2.0);
        let mut paper = Paper { name: "cards", height, total, bare: true, ..Paper::default() };
        let id = paper.stop(ui);
        let kept = id.with("in hand");
        let has = ui.memory(|memory| memory.has_focus(id));
        let count = rows.len();
        let mut hand = ui.data(|data| data.get_temp::<usize>(kept)).unwrap_or(0).min(count.saturating_sub(1));
        let mut said = None;
        if has && fresh(ui) && count > 0 {
            let before = hand;
            let (space, typed) = ui.input(|input| {
                hand = hand.saturating_add(input.num_presses(Key::ArrowDown));
                hand = hand.saturating_sub(input.num_presses(Key::ArrowUp)).min(count - 1);
                let typed = input.events.iter().find_map(|event| match event {
                    Event::Text(text) if text != " " => text.chars().next(),
                    _ => None,
                });
                (input.key_pressed(Key::Space), typed)
            });
            if let Some((top, row)) = rows.get(hand) {
                if hand != before {
                    // The first row of a list comes with its heading.
                    let first = lists.iter().any(|(_, heading, _)| *heading + size::control() == *top);
                    paper.reveal = Some(Rangef::new(if first { top - size::control() } else { *top }, top + row.height));
                }
                said = space.then_some(Overlaid::Card(row.card));
                if let Some(((typed, card), drawn)) = typed.zip(self.cards.get(row.card)).zip(drawn) {
                    let is = |name: &String| {
                        let code = drawn.doc.font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied());
                        code.and_then(char::from_u32) == Some(typed)
                    };
                    said = card.letters.iter().position(is).map(|at| Overlaid::Letter(row.card, at)).or(said);
                }
            }
        }
        let keys = paper.show(ui, |ui, all, seen| {
            let look = Look::of(ui);
            for (left, heading, end) in &lists {
                if *end < seen.min || *heading > seen.max {
                    continue;
                }
                let mark = Rect::from_min_size(pos2(all.left() + gap::xs(), all.top() + heading), vec2(all.width(), size::control()));
                side_mark(ui, Way::of(all).rect(mark), !left);
                let list = Rect::from_min_max(pos2(all.left(), all.top() + heading + size::control()), pos2(all.right(), all.top() + end));
                ui.painter().rect_filled(list, size::RADIUS_MENU, look.paper);
                edge(ui, list, false);
            }
            for (nth, (top, row)) in rows.iter().enumerate() {
                if top + row.height < seen.min || *top > seen.max {
                    continue;
                }
                let Some(card) = self.cards.get(row.card) else { continue };
                let place = Rect::from_min_size(pos2(all.left(), all.top() + top), vec2(all.width(), row.height));
                if !lists.iter().any(|(_, heading, _)| *heading + size::control() == *top) {
                    ui.painter().hline(place.shrink2(vec2(1.0, 0.0)).x_range(), place.top(), Stroke::new(1.0, look.line));
                }
                let view = Row { place, id: id.with(row.card), card, laid: row, columns, name, laid_from };
                if let Some(turned) = view.draw(ui, has && nth == hand, drawn, &shapes) {
                    hand = nth;
                    said = Some(turned);
                }
            }
        });
        if said.is_some() && !has {
            keys.take(ui, false);
        }
        if fresh(ui) {
            ui.data_mut(|data| data.insert_temp(kept, hand));
        }
        if said.is_some() {
            ui.ctx().request_repaint();
        }
        said
    }
}

struct Row<'a> {
    place: Rect,
    id: Id,
    card: &'a OverlayCard,
    laid: &'a Laid,
    columns: bool,
    name: f32,
    laid_from: f32,
}

impl Row<'_> {
    /// One row; what a click in it turned.
    fn draw(&self, ui: &mut Ui, in_hand: bool, drawn: Option<Drawn<'_>>, shapes: &Kept) -> Option<Overlaid> {
        let Row { place, id, card, laid, columns, name, laid_from } = *self;
        let look = Look::of(ui);
        let mut said = None;
        let whole = ui.interact(place, id, Sense::CLICK);
        let all: Vec<&str> = card.there.iter().chain(&card.letters).map(String::as_str).collect();
        whole.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, card.on, format!("@{} {}", card.name, all.join(" "))));
        if in_hand {
            ui.painter().rect_stroke(place.shrink(2.0), size::RADIUS, Stroke::new(2.0, look.hold), StrokeKind::Inside);
        }
        let way = Way::of(place);
        let first = Rect::from_min_size(place.min, vec2(place.width(), size::OVERLAY_ROW));
        let box_at = pos2(first.left() + gap::m() + BOX / 2.0, first.center().y);
        tick(ui, Rect::from_center_size(way.pos(box_at), vec2(BOX, BOX)), card.on, false);
        let words = Rect::from_min_size(pos2(first.left() + gap::m() + BOX + gap::m(), first.top()), vec2(name, first.height()));
        words_in(ui, way.rect(words), own(format!("@{}", card.name)), FontId::proportional(size::WORDS), look.hold, Align2::LEFT_CENTER);

        let right = card.left;
        let edge = if right { Edge::Right } else { Edge::Left };
        let strength = if card.on { 1.0 } else { 0.35 };
        let mut pointed: Option<&str> = None;
        let painter = ui.painter().with_clip_rect(place.intersect(ui.clip_rect()));

        for chip in &laid.chips {
            let letter = if chip.new { card.letters.get(chip.nth) } else { card.there.get(chip.nth) };
            let Some(letter) = letter else { continue };
            let top = first.top() + chip.line as f32 * LINE;
            let room = Rect::from_min_size(pos2(place.left() + chip.x, top + gap::s()), vec2(chip.wide, size::OVERLAY_ROW - 2.0 * gap::s()));
            let room = way.rect(room);
            if !ui.is_rect_visible(room) {
                continue;
            }
            let sense = if chip.new { Sense::CLICK } else { Sense::HOVER };
            let response = ui.interact(room, id.with((chip.new, chip.nth)), sense);
            let out = chip.new && card.is_out(chip.nth);
            response.widget_info(|| {
                if chip.new {
                    WidgetInfo::selected(Role::CheckBox, true, !out, letter.clone())
                } else {
                    WidgetInfo::labeled(Role::Image, true, fill!("{letter}, in the group", letter).shown())
                }
            });
            if response.hovered() {
                pointed = Some(letter.as_str());
                painter.rect_filled(room, size::RADIUS, look.chosen);
            }
            if let (Some(drawn), Ok(mut shapes)) = (drawn, shapes.0.lock()) {
                let (fill, strip) = match (chip.new, out) {
                    (_, true) => (look.quiet.gamma_multiply(0.3), look.quiet.gamma_multiply(0.3)),
                    (true, false) => (look.ink, look.hand),
                    (false, false) => (look.quiet.gamma_multiply(0.55), look.side),
                };
                let (fill, strip) = (fill.gamma_multiply(strength), strip.gamma_multiply(strength));
                let upm = f32::from(drawn.doc.font.units_per_em.max(1));
                let em = if columns { em_in(shapes.ink(drawn, letter), laid.small, chip.wide, upm) } else { laid.small };
                letter_with_edge(&painter, &mut shapes, drawn, letter, edge, em, room.center().x, top + laid.foot, fill, strip);
            }
            if out {
                let cross = room.shrink2(vec2(2.0, gap::m()));
                painter.line_segment([cross.left_bottom(), cross.right_top()], Stroke::new(1.5, look.bad));
            }
            if chip.new && response.clicked() && fresh(ui) {
                said = Some(Overlaid::Letter(laid.card, chip.nth));
            }
            response.on_hover_text(letter.as_str());
        }
        if let (Some(drawn), Ok(mut shapes)) = (drawn, shapes.0.lock()) {
            let kept = card.letters.iter().enumerate().filter(|(nth, _)| !card.is_out(*nth)).map(|(_, name)| name);
            let kept: Vec<&str> = kept.chain(&card.there).take(LAID).map(String::as_str).collect();
            let room = Rect::from_min_size(pos2(place.left() + laid_from, first.top()), vec2(size::OVERLAID_ROOM, first.height()));
            let room = way.rect(room);
            let at = if right { room.right() - INSET } else { room.left() + INSET };
            let over = Over { names: &kept, front: pointed, edge, at, foot: first.top() + laid.foot, em: laid.large, strength, solid_one: false };
            laid_over(&painter, &mut shapes, drawn, &look, &over);
        }
        if said.is_none() && whole.clicked() && fresh(ui) {
            said = Some(Overlaid::Card(laid.card));
        }
        said
    }
}
