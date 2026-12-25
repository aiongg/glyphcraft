//! The letter around what is open in it: pale, in color where it has colors. A component that is open is left out of it. A serif, a cap,
//! a segment or a brush stays: it is a piece of the outline, without which a bare corner would lie under it. Under one that shows
//! alone there is no letter, only a cross at its origin and a hint of the stem it stands on. And coming near to what was opened.

use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Affine, BezPath, Point, Rect as Area};
use egui::{Painter, Pos2, Stroke, Vec2, vec2};
use glyphcraft_engine::cmd::stroke::shown_layer_outline;
use glyphcraft_engine::color::AssetStore;
use glyphcraft_engine::components::placed::{At, stands_alone};
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::{Font, Glyph, Node, Path, Shape};
use glyphcraft_tools::placeholder_box;
use glyphcraft_window::part::{Host, Part, walk};

use super::bar;
use crate::app::models::canvas::{PartSign, part_sign};
use crate::canvas::color::{ColorArt, paint as color_paint, swatch};
use crate::canvas::paint::components::write_sign;
use crate::places::PlaceCx;
use crate::places::edit::color::UNDER;
use crate::places::edit::outline::AIM;
use crate::places::edit::{Canvas, NEAR};
use crate::places::shared::ink::Ink;
use crate::places::shared::store::Drawn;
use crate::places::tokens::{Look, gap, size};

/// What is opened comes so near that its longer side has at least this many points on the screen.
const CLOSE: f64 = 150.0;
/// How far the cross at the origin of what shows alone reaches each way, in points.
const CROSS: f32 = 9.0;
/// How long each side of the stem is that is hinted at, in points.
const STEM: f32 = 48.0;
const FOOT_LINE: f32 = 1.5;
/// The most parts of one letter that a sign stands for.
const MAX_SIGNS: usize = 16;

/// The character of a part that has nothing to draw, and its box in the units of the letter.
type Sign = (PartSign, [Point; 4]);

/// What an [`Around`] was found for.
#[derive(PartialEq)]
struct Key {
    /// The font, the palette and the files ([`crate::places::edit::color::paint::Art::turn`]).
    turn: u64,
    root: Arc<str>,
    master: String,
    part: Part,
    /// The text shows its letters without colors.
    black: bool,
}

/// The letter, and each glyph on the way to what is open, without the component in it that is open. From one that shows alone on,
/// only what is in that.
pub(super) struct Around {
    key: Key,
    /// Those without colors, in one outline in the units of the letter.
    plain: Rc<Drawn>,
    /// Those with colors, and their units to those of the letter.
    colors: Vec<(Affine, Arc<ColorArt>)>,
    signs: Vec<Sign>,
    foot: Option<Foot>,
}

/// What stands for the letter under an original that shows alone, in the units of the letter.
#[derive(Clone)]
struct Foot {
    origin: Point,
    /// The two sides of the stem: where each begins, and where it goes on the screen.
    stem: Vec<(Point, Vec2)>,
}

impl Foot {
    /// For the copy that is open in `host`. The stem of a corner goes on upright from its first node and level from its last one, away
    /// from the origin; where nothing is drawn yet, from the origin itself. That of a cap goes up from both.
    fn of(font: &Font, host: &Host<'_>) -> Option<Foot> {
        let own = stands_alone(font, host.layer, host.at)?;
        let by = own.by(host.by);
        let kind = match host.at {
            At::Shape(_) => None,
            At::Hint(hint) => host.layer.info.hints.get(hint).and_then(used_glyph).map(|(kind, _)| kind),
        };
        let drawn = font.glyph(&own.glyph).and_then(|glyph| glyph.layer(&host.layer.master));
        let path = drawn.and_then(|layer| layer.shapes.iter().find_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None }));
        let (first, last) = (path.and_then(|path| path.nodes.first()).map(Node::point), path.and_then(|path| path.nodes.last()).map(Node::point));
        let up = vec2(0.0, -1.0);
        let stem = match kind {
            Some("corner") => {
                let (first, last) = (first.unwrap_or(own.origin), last.unwrap_or(own.origin));
                let (over, beside) =
                    (if first.y < own.origin.y { -up } else { up }, if last.x < own.origin.x { vec2(-1.0, 0.0) } else { vec2(1.0, 0.0) });
                vec![(first, over), (last, beside)]
            }
            Some("cap") => first.into_iter().chain(last).map(|end| (end, up)).collect(),
            _ => Vec::new(),
        };
        Some(Foot { origin: by * own.origin, stem: stem.into_iter().map(|(at, to)| (by * at, to)).collect() })
    }

    /// With the origin of the letter at `at`, `scale` points to a unit.
    fn paint(&self, painter: &Painter, look: &Look, (at, scale): (Pos2, f32)) {
        let on_screen = |p: Point| at + vec2(p.x as f32, -p.y as f32) * scale;
        for (from, to) in &self.stem {
            let from = on_screen(*from);
            painter.line_segment([from, from + *to * STEM], Stroke::new(FOOT_LINE, look.pale));
        }
        let origin = on_screen(self.origin);
        for arm in [vec2(CROSS, 0.0), vec2(0.0, CROSS)] {
            painter.line_segment([origin - arm, origin + arm], Stroke::new(FOOT_LINE, look.quiet));
        }
    }
}

fn is_copy_of(shape: &Shape, base: &str) -> bool {
    matches!(shape, Shape::Component(component) if component.glyph == base)
}

/// `glyph` without the copy at `at`, out of every drawing of it: a color layer has one of its own, and a font made of layers shows
/// several masters at once. An empty path takes its place, since hints name the shapes by their numbers. An attachment stays.
fn without(host: &Host<'_>) -> Glyph {
    let mut glyph = host.glyph.clone();
    let At::Shape(shape) = host.at else { return glyph };
    let Some(Shape::Component(open)) = host.layer.shapes.get(shape) else { return glyph };
    for layer in &mut glyph.layers {
        let mut same = layer.shapes.iter().enumerate().filter(|(_, shape)| is_copy_of(shape, &open.glyph)).map(|(nth, _)| nth);
        let nth = if layer.shapes.get(shape).is_some_and(|shape| is_copy_of(shape, &open.glyph)) {
            Some(shape)
        } else {
            // In another order it is the only one there, or nobody knows which.
            same.next().filter(|_| same.next().is_none())
        };
        if let Some(there) = nth.and_then(|nth| layer.shapes.get_mut(nth)) {
            *there = Shape::Path(Path::new(false, Vec::new()));
        }
    }
    glyph
}

/// The parts of `changed` that have nothing to draw where `host` does, such as one without a drawing in this master, and
/// whose character stands in their place, as on the letter that is drawn.
fn signs(font: &Font, data: Option<&GlyphData>, host: &Host<'_>, changed: &Glyph) -> Vec<Sign> {
    let nth = host.glyph.layers.iter().position(|layer| std::ptr::eq(layer, host.layer));
    let shapes = nth.and_then(|nth| changed.layers.get(nth)).into_iter().flat_map(|layer| &layer.shapes);
    let parts = shapes.filter_map(|shape| if let Shape::Component(part) = shape { Some(part) } else { None });
    let master = &host.layer.master;
    parts
        .filter_map(|part| Some((part, part_sign(font, data, &part.glyph)?)))
        .filter(|(part, _)| font.component_outline(part, master).is_ok_and(|outline| outline.elements().is_empty()))
        .map(|(part, sign)| (sign, placeholder_box(font, part, master).map(|p| host.by * Point::new(p.x, p.y))))
        .take(MAX_SIGNS)
        .collect()
}

/// What `changed`, the glyph of `host` made by [`without`], draws where `host` does, in the units of the letter.
fn outline(font: &Font, host: &Host<'_>, changed: &Glyph) -> BezPath {
    let nth = host.glyph.layers.iter().position(|layer| std::ptr::eq(layer, host.layer));
    let drawn = nth.and_then(|nth| changed.layers.get(nth)).and_then(|layer| shown_layer_outline(font, changed, layer).ok());
    let mut drawn = drawn.unwrap_or_default();
    drawn.apply_affine(host.by);
    // A mirrored one keeps the direction of its contours: where it lies over another one both stay filled.
    if host.by.determinant() < 0.0 { drawn.reverse_subpaths() } else { drawn }
}

impl Canvas {
    /// Finds the letter around what is open in it, while the canvas draws that (`draws`). Else the letter shows whole. The colors
    /// of the pass are to be found before ([`Canvas::find_colors`]).
    pub(in crate::places::edit) fn find_around(&mut self, draws: bool, cx: &mut PlaceCx<'_>) {
        let before = self.part_view.around.take();
        if draws {
            self.part_view.around = self.around(before, cx);
        }
    }

    /// Whether what is open shows alone on the canvas now: no letter shows then, and none takes a click.
    pub(in crate::places::edit) fn shows_shape_alone(&self) -> bool {
        self.is_shape_alone() && self.part_view.around.is_some()
    }

    fn around(&mut self, before: Option<Around>, cx: &mut PlaceCx<'_>) -> Option<Around> {
        let part = self.mine.part().cloned()?;
        let (line, letter) = self.held()?;
        let (root, master, width) = (Arc::clone(&letter.name), line.view.weight()?.drawn.clone()?, letter.drawn.width);
        let black = self.texts().get(line.text).is_some_and(|text| text.black);
        let art = self.layers.color.art();
        let key = Key { turn: art.turn(), root, master, part, black };
        if let Some(before) = before.as_ref()
            && before.key == key
        {
            let (colors, signs, foot) = (before.colors.clone(), before.signs.clone(), before.foot.clone());
            return Some(Around { key, plain: Rc::clone(&before.plain), colors, signs, foot });
        }
        let font = Arc::clone(&cx.view.doc.font);
        let assets: Arc<dyn AssetStore> = cx.old_window().session.files_seen();
        let data = cx.old_window().session.glyph_data().ok();
        // Only this field is borrowed: the colors above are still in hand.
        let fits = &self.part_view.fits;
        let way = walk(&key.part, &font, &key.root, &key.master, &|glyph, layer| fits.of(&font, glyph, layer));
        if way.steps.len() != key.part.steps().len() {
            // Halfway through a drag, or emptied to be drawn again, a serif may fit nowhere: the letter stays as it was shown.
            let kept = cx.old_window().tools.changes() || self.keeps_place();
            return before.filter(|_| kept);
        }
        let (mut plain, mut colors, mut undrawn) = (BezPath::new(), Vec::new(), Vec::new());
        let hidden = way.alone.iter().rposition(|alone| *alone).map_or(0, |level| level + 1);
        let foot = way.hosts.last().filter(|_| way.alone.last() == Some(&true)).and_then(|host| Foot::of(&font, host));
        for host in way.hosts.iter().skip(hidden) {
            let changed = without(host);
            let room = MAX_SIGNS.saturating_sub(undrawn.len());
            undrawn.extend(signs(&font, data.as_deref(), host, &changed).into_iter().take(room));
            // Colors are those of the master. Another drawing, such as a version, has none.
            let colored = !black && host.layer.is_master_layer();
            match colored.then(|| art.changed(&changed, &host.layer.master, assets.as_ref())).flatten() {
                Some(found) => colors.push((host.by, found)),
                None => plain.extend(outline(&font, host, &changed)),
            }
            if matches!(host.at, At::Hint(_)) {
                // It shows the attachment, and with it all that is open further in.
                break;
            }
        }
        // While one draws in it the letter around stays as it is, and so does its mesh ([`Ink`]).
        let same = before.map(|before| before.plain).filter(|before| before.outline == plain && before.width == width);
        Some(Around { key, plain: same.unwrap_or_else(|| Rc::new(Drawn::new(plain, width))), colors, signs: undrawn, foot })
    }

    /// Paints the held letter around what is open in it, with its origin at `at`, `scale` points to a unit: pale, and in full while
    /// only the letters show. Under what shows alone the hint of its stem is all there is. `false` where nothing is open in it that the
    /// canvas draws.
    pub(in crate::places::edit) fn paint_around(&self, painter: &Painter, look: &Look, ink: &Ink, (at, scale): (Pos2, f32)) -> bool {
        let Some(around) = &self.part_view.around else { return false };
        let (color, tint) = if self.clean { (look.ink, 1.0) } else { (look.pale, UNDER) };
        ink.letter(painter, &around.plain, at, scale, color);
        let to_screen = Affine::new([f64::from(scale), 0.0, 0.0, -f64::from(scale), f64::from(at.x), f64::from(at.y)]);
        for (by, art) in &around.colors {
            color_paint::draw_tinted(painter, art, to_screen * *by, swatch::text(look.ink), swatch::faint(tint));
        }
        for (sign, corners) in around.signs.iter().filter(|_| !self.clean) {
            let corners = corners.map(|p| at + vec2(p.x as f32, -p.y as f32) * scale);
            painter.add(egui::Shape::closed_line(corners.to_vec(), Stroke::new(1.0, look.pale)));
            let (room, em) = (egui::Rect::from_points(&corners), sign.em as f32 * scale);
            write_sign(painter, sign, room, (em, look.pale), (size::CAPTION, look.quiet));
        }
        if let Some(foot) = around.foot.as_ref().filter(|_| !self.clean) {
            foot.paint(painter, look, (at, scale));
        }
        true
    }

    /// Where what is open lies on the canvas; `None` where it has nothing drawn, and between two drawings.
    pub(super) fn open_area(&self, cx: &PlaceCx<'_>) -> Option<Area> {
        let (line, letter) = self.held()?;
        let placed = self.placed(&cx.view.doc.font)?;
        let room = placed.by.transform_rect_bbox(cx.view.get(&placed.glyph).bounds?);
        let (x, y) = (|x: f64| line.left + (letter.x + x) * line.scale, |y: f64| line.base - (letter.y + y) * line.scale);
        let area = Area::new(x(room.x0), y(room.y1), x(room.x1), y(room.y0));
        Some(area).filter(|area| area.is_finite() && area.width().max(area.height()) > 0.0)
    }

    /// Comes near to what was opened, around its middle, until its longer side is [`CLOSE`] and points and handles show; larger
    /// already, it only comes into view. Either way it goes under the bar with its name. Where nothing is drawn yet one comes near to
    /// the letter.
    pub(super) fn come_near(&mut self, cx: &PlaceCx<'_>) {
        let area = self.open_area(cx);
        let Some((area, points)) = area.zip(self.held().map(|(line, _)| self.points(line))) else {
            self.approach();
            return;
        };
        let near = CLOSE / (area.width().max(area.height()) * self.eye.zoom);
        let by = if points * near.max(1.0) < AIM { NEAR / points } else { near };
        if by.is_finite() && by > 1.0 {
            let middle = self.eye.to_screen(area.center());
            self.eye.grow(by, middle);
            // As a view of its own ([`Canvas::frame`]): the line does not come back into view by itself.
            self.zoomed = self.eye.zoom;
        }
        self.reveal(area);
        self.clear_of_bar(area);
    }

    /// Moves the view down until the bar covers nothing of `area`, but no further than its lower end stays in view. The glyph that
    /// shows alone goes along.
    fn clear_of_bar(&mut self, area: Area) {
        // Texts that were just opened get a view of their own.
        let (desk, on_screen) = (self.desk(), self.on_screen(area));
        if self.fresh.is_some() || !desk.is_positive() {
            return;
        }
        let over = desk.top() + bar::reach() + gap::S - on_screen.top();
        let left = desk.bottom() - self.covered - gap::S - on_screen.bottom();
        let by = f64::from(over.min(left)) / self.eye.zoom;
        if by.is_finite() && by > 0.0 {
            self.eye.at.y -= by;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use craft::behavior::kurbo::Shape as _;
    use glyphcraft_model::{Component, Layer};

    use super::*;
    use crate::places::testing::{font, masters};

    /// The copy goes out of every drawing, wherever it stands there; the other shapes keep their numbers, and what is left is drawn
    /// as it was.
    #[test]
    fn the_letter_without_the_copy_keeps_the_rest_in_its_place() {
        let session = font();
        let (font, master) = (session.font().unwrap(), masters(&session).remove(0));
        let part = |name: &str, x: f64| Shape::Component(Component::new(name, x, 0.0));
        let mut glyph = Glyph::clone(font.glyph("n").unwrap());
        let shapes = [vec![part("h", 900.0), part("o", 0.0)], vec![part("o", 0.0), part("n", 0.0), part("h", 900.0)], vec![part("h", 0.0); 2]];
        glyph.layers = shapes.into_iter().map(|shapes| Layer { shapes, ..Layer::new(master.as_str(), 500.0) }).collect();
        let host = Host { glyph: &glyph, layer: &glyph.layers[0], at: At::Shape(0), by: Affine::translate((10.0, 0.0)) };
        let changed = without(&host);
        let names = |layer: &Layer| -> Vec<Option<String>> {
            layer.shapes.iter().map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.clone()) } else { None }).collect()
        };
        let some = |name: &str| Some(name.to_string());
        assert_eq!(names(&changed.layers[0]), [None, some("o")]);
        assert_eq!(names(&changed.layers[1]), [some("o"), some("n"), None]);
        assert_eq!(names(&changed.layers[2]), [None, some("h")], "the one with the same number");
        assert_eq!(outline(font, &host, &changed).bounding_box(), Area::new(50.0, 0.0, 470.0, 500.0), "the o alone, moved");
    }

    #[test]
    fn a_part_with_nothing_to_draw_keeps_its_sign_in_the_letter() {
        let session = font();
        let (font, master) = (session.font().unwrap(), masters(&session).remove(0));
        let mut font = Font::clone(font);
        let mut base = Glyph::new("empty");
        base.unicodes = vec![0x65];
        font.glyphs.push(base);
        let mut glyph = Glyph::clone(font.glyph("n").unwrap());
        let shapes = vec![Shape::Component(Component::new("empty", 0.0, 0.0)), Shape::Component(Component::new("o", 0.0, 0.0))];
        glyph.layers = vec![Layer { shapes, ..Layer::new(master.as_str(), 500.0) }];
        let host = Host { glyph: &glyph, layer: &glyph.layers[0], at: At::Shape(1), by: Affine::IDENTITY };
        let found: Vec<char> = signs(&font, None, &host, &without(&host)).iter().map(|(sign, _)| sign.character).collect();
        assert_eq!(found, ['e']);
    }

    #[test]
    fn a_copy_on_a_node_stays_a_piece_of_the_outline() {
        let session = font();
        let glyph = session.font().unwrap().glyph("n").unwrap();
        let host = Host { glyph, layer: &glyph.layers[0], at: At::Hint(0), by: Affine::IDENTITY };
        assert_eq!(without(&host), **glyph);
    }
}
