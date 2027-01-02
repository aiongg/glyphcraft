//! The open letter: its ground, what lies behind it (`behind`), the pale fill, the outline and its parts (`parts`), nodes and
//! handles, and the box around what is selected.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

use egui::{Pos2, Rect, Shape, Stroke, Ui, Vec2, pos2};
use glyphcraft_components::undrawn::layer_or_stand_in;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::cmd::layer_display::canvas_outline;
use glyphcraft_kit::engine::model::{self, Glyph, Layer, LayerSide, Master};
use glyphcraft_kit::letters::{BezPath, fill, flatten};
use glyphcraft_kit::pointed::{self, Pointed};
use glyphcraft_kit::{Look, Tool};
use glyphcraft_tools::bbox::{drawn_box, knob_points, shown_box};
use glyphcraft_tools::handles::{gradient_knobs, selected_paths};
use glyphcraft_tools::{Scene, Selection, ShapeId, side_view};
use glyphcraft_widgets::pixels::{self, Grid, Of, Pixels, Want};
use glyphcraft_widgets::{Asked, color_paint};
use kurbo::Affine;

use crate::hand::Hand;
use crate::inside::{self, Way};
use crate::lean::Lean;
use crate::plan::Row;
use crate::{
    ANCHORS, CURVATURE, NODE_NUMBERS, PIXELS, Page, SELECTION_BOX, behind, curvature, editing, grips, hints, linked, marks, nodes, notes, parts,
    widths,
};

/// The width of the outline, of a small letter and of a large one.
const OUTLINE: (f32, f32) = (1.0, 1.3);
/// Half the side of a handle of the box.
const KNOB: f32 = 2.5;
/// How much a full pixel behind the letter covers.
const GRAY: f32 = 0.55;
/// How strongly the drawing of now shows under an outline that is tried.
const BEFORE: f32 = 0.35;
/// The radius of a gradient's handle, in a small letter and in a large one.
const STOP: (f32, f32) = (3.0, 5.0);

/// The open letter on the screen.
pub(crate) struct Open<'a> {
    pub page: &'a Page<'a>,
    pub doc: &'a DocState,
    pub row: &'a Row,
    pub glyph: &'a Arc<Glyph>,
    pub master: &'a Master,
    /// The layer that is worked on, an empty one where the letter has none in this master yet; for its background as `side_view`
    /// turns it.
    /// A hidden shape is an empty path in it, so that the others keep their numbers.
    pub layer: Cow<'a, Layer>,
    /// The layer has hidden shapes.
    pub hides: bool,
    pub side: LayerSide,
    /// Points for one unit of the font.
    pub scale: f64,
    pub origin: Pos2,
    /// From the letter in the line to the component, when one works on a component.
    pub way: Option<Way<'a>>,
    /// Only the handles of selected nodes show.
    pub small: bool,
    /// In a master with an italic angle.
    pub lean: Option<Lean>,
}

impl<'a> Open<'a> {
    /// `None` while there is none, as with the Text tool.
    pub fn of(page: &'a Page<'a>) -> Option<Open<'a>> {
        let doc = page.cx.doc().filter(|_| !page.cx.types_line())?;
        let worked = page.worked()?;
        let (row, letter) = (worked.row, worked.letter);
        let glyph = doc.font.glyph(&worked.glyph)?;
        let (id, side) = page.drawing(letter);
        let layer = match layer_or_stand_in(&doc.font, behind::data(), glyph, &id)? {
            Cow::Borrowed(own) => side_view(own, side),
            Cow::Owned(own) => Cow::Owned(side_view(&own, side).into_owned()),
        };
        // While a path is open alone the other shapes are not there to work on; `paint` shows them pale.
        let mut hidden = Cow::Borrowed(&page.cx.desk.hidden);
        if let Some(alone) = page.cx.tab().and_then(|tab| tab.alone()) {
            hidden.to_mut().extend(&alone.others);
        }
        let hides = layer.shapes.iter().any(|shape| hidden.contains(&shape.id()));
        let master = doc.font.master(&letter.master).ok()?;
        Some(Open {
            page,
            doc,
            row,
            glyph,
            master,
            lean: Lean::of(&doc.font, master, Some(glyph)),
            layer: if hides { Cow::Owned(without(layer.into_owned(), &hidden)) } else { layer },
            hides,
            side,
            scale: row.scale * page.camera.scale,
            origin: page.origin(&worked),
            way: worked.way,
            small: page.little_room(row, letter),
        })
    }

    pub fn at(&self, x: f64, y: f64) -> Pos2 {
        pos2(self.origin.x + (x * self.scale) as f32, self.origin.y - (y * self.scale) as f32)
    }

    /// The outline of the side that is worked on, with its components.
    pub fn outline(&self) -> Option<Arc<BezPath>> {
        if self.hides {
            return Some(Arc::new(canvas_outline(&self.doc.font, &self.layer)));
        }
        let letters = self.page.cx.letters;
        match self.side {
            LayerSide::Foreground => letters.outline(self.doc, &self.glyph.name, &self.layer.id),
            LayerSide::Background => letters.background(self.doc, &self.glyph.name, &self.layer.id),
            // `layer` has the shapes of the mask.
            LayerSide::Mask | LayerSide::BackgroundMask => Some(Arc::new(canvas_outline(&self.doc.font, &self.layer))),
        }
    }

    /// The contours of a path on the screen, as lines.
    pub fn lines(&self, path: &BezPath, stroke: Stroke) -> impl Iterator<Item = Shape> + use<> {
        let placed = Affine::new([self.scale, 0.0, 0.0, -self.scale, f64::from(self.origin.x), f64::from(self.origin.y)]);
        flatten(path, placed).into_iter().map(move |contour| Shape::line(contour, stroke))
    }

    pub fn outline_width(&self) -> f32 {
        if self.small { OUTLINE.0 } else { OUTLINE.1 }
    }
}

/// The other shapes of the drawing around a path that is open alone, pale.
fn rest(painter: &egui::Painter, open: &Open<'_>, others: &HashSet<ShapeId>) {
    let Some(own) = open.glyph.layers.iter().find(|layer| layer.id == open.layer.id) else { return };
    let mut layer = side_view(own, open.side).into_owned();
    layer.shapes.iter_mut().filter(|shape| !others.contains(&shape.id()) || open.page.cx.desk.hidden.contains(&shape.id())).for_each(clear);
    let outline = canvas_outline(&open.doc.font, &layer);
    fill(painter, &outline, open.origin, open.scale as f32, open.page.look.ink.gamma_multiply(editing::REST));
}

/// The shape whose row the pointer is on in Layers, outlined where it stands.
fn mark(painter: &egui::Painter, open: &Open<'_>, pointed: &Pointed) {
    let Some(own) = open.glyph.layers.iter().find(|layer| layer.id == pointed.layer) else { return };
    let mut layer = side_view(own, pointed.side).into_owned();
    layer.shapes.iter_mut().enumerate().filter(|(at, _)| *at != pointed.shape).for_each(|(_, shape)| clear(shape));
    let outline = canvas_outline(&open.doc.font, &layer);
    painter.extend(open.lines(&outline, Stroke::new(3.0, open.page.look.hold)));
}

/// `layer` with an empty path in the place of each hidden shape.
pub(crate) fn without(mut layer: Layer, hidden: &HashSet<ShapeId>) -> Layer {
    layer.shapes.iter_mut().filter(|shape| hidden.contains(&shape.id())).for_each(clear);
    layer
}

/// Puts an empty path in the place of a shape: the others keep their numbers, by which corner components and brushes name them.
pub(crate) fn clear(shape: &mut model::Shape) {
    *shape = model::Shape::Path(model::Path::new(false, Vec::new()));
}

/// The pixels the letter gets in the chosen size, gray.
fn squares_behind(ui: &Ui, open: &Open<'_>, pixels: &mut Pixels, grid: Grid) {
    let glyph = open.glyph.name.to_string();
    let layer = (!open.layer.is_master_layer()).then(|| open.layer.id.clone());
    let want = Want { of: Of::Master(open.layer.master.clone(), layer), glyphs: [glyph.clone()].into() };
    let Some((sheet, texture)) = pixels.show(ui, open.page.cx, vec![want], vec![grid.size], grid) else { return };
    // While another size is worked out, the last one stays.
    let last = sheet.sizes.iter().find_map(|size| Some((*size, sheet.picture(0, *size, &glyph)?)));
    let Some((size, picture)) = last else { return };
    let pixel = f64::from(open.doc.font.units_per_em) / f64::from(size.max(1)) * open.scale;
    let mut mesh = egui::Mesh::with_texture(texture.id());
    pixels::put(&mut mesh, picture, open.origin, pixel as f32, open.page.look.ink.gamma_multiply(GRAY), false);
    ui.painter().add(mesh);
}

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, hand: &Hand, asked: &Asked, was: &linked::Before, (pixels, grid): (&mut Pixels, Grid)) {
    let cx = page.cx;
    let (Some(open), Some(tab)) = (Open::of(page), cx.tab()) else { return };
    let (painter, look) = (ui.painter(), &page.look);
    if let Some(way) = &open.way {
        inside::rest(painter, page, way, (open.origin, open.scale));
    }
    if let Some(alone) = tab.alone() {
        rest(painter, &open, &alone.others);
    }
    behind::paint(painter, &open, &tab.selection);
    if let Some(over) = traced_over(&open) {
        return traced(painter, &open, over);
    }
    if cx.is_on(PIXELS) && open.side == LayerSide::Foreground {
        squares_behind(ui, &open, pixels, grid);
    }
    linked::before(ui, &open, &tab.selection, was);
    let hinted = hints::marks(ui, &open, asked);
    if let Some(marks) = &hinted {
        hints::bands(painter, &open, marks, &tab.selection.hints);
    }
    let colored =
        open.side == LayerSide::Foreground && color_paint::paint(painter, cx, open.glyph, &open.layer, open.origin, open.scale as f32, look.ink);
    let tinted = open.side == LayerSide::Foreground && !colored && parts::tinted(&open);
    if open.side == LayerSide::Foreground && !colored {
        let (scale, pale) = (open.scale as f32, look.drawn.fill);
        if tinted {
            parts::fills(painter, &open, &tab.selection, pale);
        } else if !open.hides {
            cx.letters.paint(painter, open.doc, &open.glyph.name, &open.layer.id, open.origin, scale, pale);
        } else if let Some(path) = open.outline() {
            fill(painter, &path, open.origin, scale, pale);
        }
    }
    parts::outlines(painter, &open, &tab.selection, colored, tinted);
    if cx.is_on(CURVATURE) {
        curvature::paint(painter, &open);
    }
    let pointed = pointed::get(ui.ctx()).filter(|pointed| pointed.glyph == open.glyph.name.as_str());
    if let Some(pointed) = &pointed {
        mark(painter, &open, pointed);
    }
    for shape in &open.layer.shapes {
        if let model::Shape::Path(path) = shape
            && let Some(drawn) = nodes::drawn_way(path)
        {
            painter.extend(open.lines(&drawn, Stroke::new(1.0, look.between)));
        }
    }
    let at = |x: f64, y: f64| open.at(x, y);
    let size = (page.em(open.row), open.small);
    let (heights, bands) = behind::heights(&open);
    painter.extend(nodes::touching(&open.layer, (&heights, &bands), size.0, look, &at, painter.clip_rect()));
    let gripped = grips::Gripped::of(ui, &open, &tab.selection, &hand.overlays);
    let (marks, chosen) =
        nodes::shapes(&open.layer, (&gripped.selection, &gripped.shown), hand.focus.as_deref(), size, look, &at, painter.clip_rect());
    painter.extend(marks);
    let row = pointed.filter(|pointed| pointed.layer == open.layer.id && pointed.side == open.side).map(|pointed| pointed.shape);
    parts::names(ui, &open, &tab.selection, row);
    if cx.is_on(ANCHORS) && tab.alone().is_none() {
        parts::anchors(ui, &open, &tab.selection);
    }
    // What is selected stays in front of the anchors and their names.
    painter.extend(chosen);
    linked::rings(painter, &open, &tab.selection);
    if cx.is_on(NODE_NUMBERS) && !open.small {
        nodes::numbers(painter, &open.layer, look, &at);
    }
    if let Some(marks) = &hinted {
        hints::labels(ui, &open, marks, &tab.selection.hints);
    }
    if cx.tool() == Tool::Select {
        if cx.is_on(SELECTION_BOX) {
            painter.extend(selection_box(&open, tab));
        }
        gradients(painter, &open, &tab.selection);
        widths::paint(painter, &open, hand.width_point(tab));
    }
    notes::paint(ui, &open, &tab.selection, hand.writing.as_ref());
    marks::paint(ui, look, &gripped.overlays, &at);
}

/// The outline that Trace Image would give this drawing.
pub(crate) fn traced_over<'a>(open: &Open<'a>) -> Option<&'a Layer> {
    let over = open.page.cx.stand.traced.as_ref()?;
    let here = over.doc == open.doc.id && over.glyph == open.glyph.name.as_str() && over.layer.id == open.layer.id;
    (here && open.side == LayerSide::Foreground).then_some(&*over.layer)
}

/// The outline over the scan with its nodes, and the drawing of now pale.
fn traced(painter: &egui::Painter, open: &Open<'_>, over: &Layer) {
    let (page, look) = (open.page, &open.page.look);
    if let Some(now) = open.outline() {
        painter.extend(open.lines(&now, Stroke::new(open.outline_width(), look.drawn.outline.gamma_multiply(BEFORE))));
    }
    painter.extend(open.lines(&canvas_outline(&open.doc.font, over), Stroke::new(open.outline_width(), look.drawn.outline)));
    let (none, size) = (Selection::new(), (page.em(open.row), open.small));
    let (marks, _) = nodes::shapes(over, (&none, &none), None, size, look, &|x, y| open.at(x, y), painter.clip_rect());
    painter.extend(marks);
}

/// The handles of the gradients of the selected shapes, joined by lines; the Select tool drags them.
fn gradients(painter: &egui::Painter, open: &Open<'_>, selection: &Selection) {
    let look = &open.page.look;
    let seen = |at: Pos2| at.x.abs() < 1e6 && at.y.abs() < 1e6;
    let knobs = gradient_knobs(&open.layer, &selected_paths(selection), open.side);
    for knob in &knobs {
        let at = open.at(knob.at.x, knob.at.y);
        if let Some(other) = knob.line.map(|p| open.at(p.x, p.y)).filter(|&other| seen(at) && seen(other)) {
            painter.line_segment([at, other], Stroke::new(3.0, look.paper));
            painter.line_segment([at, other], Stroke::new(1.0, look.text));
        }
    }
    for knob in &knobs {
        let at = open.at(knob.at.x, knob.at.y);
        if seen(at) {
            painter.circle(at, if open.small { STOP.0 } else { STOP.1 }, look.paper, Stroke::new(1.5, look.hand));
        }
    }
}

/// A drawing as it was at one time: the document, the glyph, the layer, its side, and the revision of the font.
pub(crate) type Drawing = (u64, String, String, LayerSide, u64);

/// Leaves only that selected which the open drawing has: another master may have fewer nodes, shapes and anchors than the one
/// before. `seen` is the drawing the selection was last compared with.
pub(crate) fn keep_selected(page: &Page<'_>, seen: &mut Option<Drawing>) {
    let (Some(tab), Some(doc)) = (page.cx.tab().filter(|tab| !tab.selection.is_empty()), page.cx.doc()) else { return };
    let Some(worked) = page.worked() else { return };
    let (layer, side) = page.drawing(worked.letter);
    let now = (doc.id, worked.glyph, layer, side, doc.revision);
    if seen.as_ref() == Some(&now) {
        return;
    }
    let mut left = tab.selection.clone();
    match Scene::from_font_side(&doc.font, None, &now.1, Some(&now.2), side) {
        Some(scene) => left.retain_valid(&scene),
        None => left = Selection::default(),
    }
    if left != tab.selection {
        let before = tab.selection.clone();
        page.cx.change_tab(move |tab| {
            if tab.selection == before {
                tab.selection = left;
            }
        });
    }
    *seen = Some(now);
}

/// Where the selection is on the screen, with room around it; a single node is seen from near.
pub(crate) fn selected_place(page: &Page<'_>) -> Option<Rect> {
    let (open, tab) = (Open::of(page)?, page.cx.tab()?);
    let scene = Scene::from_font_side(&open.doc.font, None, &open.glyph.name, Some(&open.layer.id), open.side)?;
    let units = f64::from(open.doc.font.units_per_em);
    let frame = match shown_box(&scene, &tab.selection) {
        Some(frame) => frame,
        None => {
            let (shape, node) = tab.selection.points.first().copied()?;
            let model::Shape::Path(path) = open.layer.shapes.get(shape)? else { return None };
            let node = path.nodes.get(node)?;
            kurbo::Rect::new(node.x, node.y, node.x, node.y).inflate(units / 20.0, units / 20.0)
        }
    };
    let room = units / 50.0 + frame.width().max(frame.height()) * 0.15;
    let frame = frame.inflate(room, room);
    Some(Rect::from_two_pos(open.at(frame.x0, frame.y0), open.at(frame.x1, frame.y1)))
}

/// The box around several selected things with its eight handles, where the Select tool finds them.
fn selection_box(open: &Open<'_>, tab: &glyphcraft_kit::state::Tab) -> Vec<Shape> {
    let drawing = (&*open.doc.font, &**open.glyph, &*open.layer, open.side);
    box_around(drawing, &tab.selection, open.scale, &|x, y| open.at(x, y), &open.page.look)
}

/// The same for a letter that stands in no tab.
pub(crate) fn box_around(
    (font, glyph, layer, side): (&model::Font, &Glyph, &Layer, LayerSide),
    selection: &Selection,
    scale: f64,
    at: &dyn Fn(f64, f64) -> Pos2,
    look: &Look,
) -> Vec<Shape> {
    if selection.len() < 2 && selection.shapes.is_empty() {
        return Vec::new();
    }
    let units = 1.0 / scale;
    let scene = Scene::from_font_side(font, None, &glyph.name, Some(&layer.id), side);
    let Some(frame) = scene.and_then(|scene| shown_box(&scene, selection)).filter(|_| units.is_finite()) else { return Vec::new() };
    let drawn = drawn_box(frame, units);
    let corners = Rect::from_two_pos(at(drawn.x0, drawn.y0), at(drawn.x1, drawn.y1));
    let component = |shape: &usize| matches!(layer.shapes.get(*shape), Some(model::Shape::Component(_)));
    // A component is moved as a whole, which its dashed box says. A box far larger than the window would have too many dashes.
    let dashed = selection.len() == selection.shapes.len() && selection.shapes.iter().all(component) && corners.width() + corners.height() < 20_000.0;
    let mut out = if dashed {
        let around = [corners.left_top(), corners.right_top(), corners.right_bottom(), corners.left_bottom(), corners.left_top()];
        Shape::dashed_line(&around, Stroke::new(1.0, look.between), 3.0, 3.0)
    } else {
        vec![Shape::rect_stroke(corners, 0.0, Stroke::new(1.0, look.dot), egui::StrokeKind::Middle)]
    };
    if !glyph.info.locked {
        out.extend(knob_points(frame, units).into_iter().map(|(_, knob)| {
            let square = Rect::from_center_size(at(knob.x, knob.y), Vec2::splat(2.0 * KNOB));
            Shape::Rect(egui::epaint::RectShape::new(square, 0.0, look.paper, Stroke::new(1.0, look.between), egui::StrokeKind::Middle))
        }));
    }
    out
}
