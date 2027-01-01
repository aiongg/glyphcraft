//! 5.2.3 A component that is opened in its letter: where it stands there, and the rest of the letter around it. One works in
//! the units of the component; where it is scaled or turned in the letter, the rest is shown as seen from it.

use std::borrow::Cow;

use egui::{Painter, Pos2};
use glyphcraft_kit::engine::model::{Font, Glyph, Layer, Path, Shape};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::state::{Drawing, Tab};
use glyphcraft_kit::{Cx, Front, TabId, Tool};
use glyphcraft_tools::side_view;
use kurbo::Affine;

use crate::hand::Held;
use crate::plan::{Letter, Row};
use crate::{Page, editing};

/// A letter around an open component: its glyph, the drawing, the number of the component in it, and from its units to those
/// of the letter in the line.
struct Around<'a> {
    glyph: &'a Glyph,
    layer: Cow<'a, Layer>,
    shape: usize,
    place: Affine,
}

/// The way from the letter in the line to the open component.
pub(crate) struct Way<'a> {
    around: Vec<Around<'a>>,
    /// From the units of the component to those of the letter in the line.
    place: Affine,
}

impl Way<'_> {
    pub fn place(&self) -> Affine {
        self.place
    }
}

/// What one works on: the open letter, or a component opened in it.
pub(crate) struct Worked<'a> {
    pub row: &'a Row,
    /// The letter in the line.
    pub letter: &'a Letter,
    pub glyph: String,
    pub way: Option<Way<'a>>,
}

/// `None` when nothing is open in the letter, or a step no longer leads to that component: Undo took it away, or another
/// shape stands in its place.
fn way<'a>(font: &'a Font, tab: &Tab, letter: &str, master: &str) -> Option<Way<'a>> {
    let mut name = letter;
    let (mut place, mut around) = (Affine::IDENTITY, Vec::new());
    for inside in tab.inside() {
        let glyph = font.glyph(name)?;
        let drawing = inside.around.clone().unwrap_or_default();
        let id = drawing.layer.as_deref().unwrap_or(master);
        let side = drawing.side();
        let layer = side_view(glyph.layers.iter().find(|layer| layer.id == id)?, side);
        let Some(Shape::Component(part)) = layer.shapes.get(inside.shape) else { return None };
        if part.glyph != inside.glyph {
            return None;
        }
        let own = part.affine();
        around.push(Around { glyph, layer, shape: inside.shape, place });
        place *= own;
        name = inside.glyph.as_str();
    }
    (!around.is_empty() && can_open(place)).then_some(Way { around, place })
}

/// Whether one can see the letter from inside a component that is placed like this: it is not squeezed flat.
pub(crate) fn can_open(place: Affine) -> bool {
    let size = place.determinant().abs();
    size.is_finite() && size > 1e-6
}

/// Leaves a mask that is gone, and a component whose place in the letter is. `mask` is the letter whose mask was open in the
/// last frame.
pub(crate) fn keep(page: &Page<'_>, held: &Held, mask: &mut Option<(TabId, String)>) {
    let cx = page.cx;
    let open = cx.tab().is_some_and(|tab| tab.drawing().is_some_and(|drawing| drawing.mask));
    let gone = open && mask_gone(cx);
    let here = cx.tab().and_then(|tab| Some((tab.id, tab.open_letter()?.to_owned())));
    let was = std::mem::replace(mask, here.clone().filter(|_| open && !gone));
    if gone || (!open && was.is_some() && was == here && cx.tab().is_some_and(|tab| !tab.left_mask())) {
        mask_lost(cx, held);
    }
    let open = cx.tab().is_some_and(|tab| !tab.inside().is_empty());
    if open && page.worked().is_some_and(|worked| worked.way.is_none()) {
        cx.change_tab(|tab| {
            tab.go_outside(0);
            tab.selection = glyphcraft_tools::Selection::new();
        });
    }
}

/// The mask one worked on is closed, and nobody left it. The next stroke would land in the letter unseen: the tool ends, nothing
/// is selected, and the press that is down counts for nothing.
fn mask_lost(cx: &Cx<'_>, held: &Held) {
    let (font, tab) = (cx.doc().map(|doc| doc.revision), cx.tab());
    log::warn!(
        "the mask of {:?} was closed: {:?}, side {:?}, layer {:?}, font {font:?}",
        cx.letter(),
        tab.and_then(|tab| tab.drawing()),
        cx.side(),
        cx.layer()
    );
    held.borrow_mut().let_go();
    cx.desk(|desk, stand| {
        if stand.tool.draws() {
            stand.tool = Tool::Select;
        }
        stand.wish = Some("edit.deselect-all");
        if let Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
        {
            if let Some(drawing) = tab.drawing().filter(|drawing| drawing.mask).cloned() {
                tab.open_drawing(Drawing { mask: false, ..drawing });
            }
            tab.selection = glyphcraft_tools::Selection::new();
        }
    });
    cx.say("The mask was closed".to_owned());
}

/// Whether the letter has no mask where one is worked on: it was deleted or undone, or another master is shown.
fn mask_gone(cx: &Cx<'_>) -> bool {
    let layer = || {
        let glyph = cx.font()?.glyph(cx.letter()?)?;
        glyph.layers.iter().find(|layer| Some(layer.id.as_str()) == cx.layer())
    };
    !cx.in_mask() || layer().is_none_or(|layer| layer.mask_on(cx.side()).is_none())
}

impl<'a> Page<'a> {
    pub fn worked(&self) -> Option<Worked<'a>> {
        let (doc, tab) = (self.cx.doc()?, self.cx.tab()?);
        let (row, letter) = self.plan.letter(tab.open_place()?)?;
        let mut way = way(&doc.font, tab, &letter.glyph, &letter.master);
        if let (Some(way), Some(place)) = (way.as_mut(), self.stays) {
            way.place = place;
        }
        let glyph = way.as_ref().and_then(|_| tab.open_letter()).unwrap_or(&letter.glyph).to_owned();
        Some(Worked { row, letter, glyph, way })
    }

    /// Where the origin of what one works on stands on the screen.
    pub fn origin(&self, worked: &Worked<'_>) -> Pos2 {
        let by = worked.way.as_ref().map_or(kurbo::Vec2::ZERO, |way| way.place.translation());
        let (row, letter) = (worked.row, worked.letter);
        let (x, y) = letter.origin();
        self.screen(x, y) + egui::vec2((by.x * row.scale * self.camera.scale) as f32, (-by.y * row.scale * self.camera.scale) as f32)
    }
}

/// The rest of the letter, pale around the component.
pub(crate) fn rest(painter: &Painter, page: &Page<'_>, way: &Way<'_>, (origin, scale): (Pos2, f64)) {
    let Some(font) = page.cx.font() else { return };
    let back = way.place.inverse();
    for around in &way.around {
        let mut layer = around.layer.clone().into_owned();
        // An empty path in its place: corners and caps name the shapes by their numbers.
        if let Some(own) = layer.shapes.get_mut(around.shape) {
            *own = Shape::Path(Path::new(false, Vec::new()));
        }
        let Ok(outline) = font.layer_outline_of(around.glyph, &layer) else { continue };
        let seen: BezPath = back * around.place * outline;
        fill(painter, &seen, origin, scale as f32, page.look.ink.gamma_multiply(editing::REST));
    }
}
