//! Font units to screen points and back.
//!
//! Font coordinates grow upwards; the canvas's document space (`CanvasView`) grows downwards like the screen. The
//! document is the edited glyph's advance box from the ascender down to the descender, so document `(0, 0)` is font
//! `(0, top)`: the camera flips y about `top` and leaves pan, zoom and rotation to the view.
//!
//! A glyph can be open where a copy of it stands in another one ([`Placed`]). The view then is the other one's, and the
//! camera takes the edited glyph's units through the copy's place first ([`Camera::placed`]).

use craft::behavior::CanvasView;
use craft::behavior::kurbo::{Affine, Point};
use egui::Pos2;
use glyphcraft_engine::components::placed::{At, has_inverse};

/// Why a point is refused before the canvas has been drawn.
const NO_PLACE: &str = "the canvas has no size yet, so this point has no place on the screen; show a glyph in Edit and try again";

/// The most a place may turn or slant an axis, in units across per unit along, for the axis to count as straight.
const STRAIGHT: f64 = 1e-9;

/// A glyph that is edited where a copy of it stands inside the letter in the line.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The letter in the line.
    pub root: String,
    /// The way from it to the copy: a copy in its layer, then one in the layer of that one's original, and so on.
    pub path: Vec<At>,
    /// The original of the last copy, which is what the canvas edits.
    pub glyph: String,
    /// The original's units to the root's.
    pub by: Affine,
    /// The original's anchors that the place comes from: they show, but the tools don't take them.
    pub hangs: Vec<String>,
}

/// The font-to-screen transform of one canvas pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub view: CanvasView,
    /// The font y at the top of the document (the ascender of the edited glyph's master).
    pub top: f64,
    /// The edited glyph's units to those of the letter in the line, while it is open where a copy of it stands in that one.
    pub by: Option<Affine>,
}

impl Camera {
    pub fn new(view: CanvasView, top: f64) -> Camera {
        Camera { view, top: if top.is_finite() { top } else { 0.0 }, by: None }
    }

    /// This camera for a glyph that stands by `by` in the letter in the line; as it is without one, or with one that points
    /// can't be taken back through.
    pub fn placed(self, by: Option<Affine>) -> Camera {
        Camera { by: by.filter(|by| has_inverse(*by)), ..self }
    }

    /// The camera of the letter in the line: this one without the place.
    pub fn letter(&self) -> Camera {
        Camera { by: None, ..*self }
    }

    /// Font units to document units.
    pub fn font_to_doc(&self) -> Affine {
        let flip = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, self.top]);
        self.by.map_or(flip, |by| flip * by)
    }

    /// Font units to screen points, for whole outlines.
    pub fn affine(&self) -> Affine {
        self.view.affine() * self.font_to_doc()
    }

    /// The screen point of the font point `p` (font units, y up).
    pub fn to_screen(&self, p: Point) -> Pos2 {
        self.view.to_screen(self.font_to_doc() * p)
    }

    /// The font point under the screen point `p`.
    pub fn to_font(&self, p: Pos2) -> Point {
        self.font_to_doc().inverse() * self.view.to_doc(p)
    }

    /// The place on the screen of the font point `p`, for what opens there. The error says why there is none.
    pub fn place(&self, p: Point) -> Result<Pos2, String> {
        Some(self.to_screen(p)).filter(|at| at.is_finite()).ok_or_else(|| NO_PLACE.to_string())
    }

    /// The font point under the place `p` on the screen, for what a request does there. The error says why there is none.
    pub fn under(&self, p: Pos2) -> Result<Point, String> {
        Some(self.to_font(p)).filter(|at| at.is_finite()).ok_or_else(|| NO_PLACE.to_string())
    }

    /// Screen points per font unit, on average where the place stretches the glyph.
    pub fn scale(&self) -> f64 {
        self.by.map_or(self.view.zoom, |by| self.view.zoom * by.determinant().abs().sqrt())
    }

    /// Screen points per font unit to the right and upwards, less than none along an axis that is mirrored. `None` for a glyph
    /// whose place turns or slants it.
    pub fn along(&self) -> Option<[f64; 2]> {
        let Some(by) = self.by else { return Some([self.view.zoom; 2]) };
        let [across, tilt, slant, up, ..] = by.as_coeffs();
        (tilt.abs() < STRAIGHT && slant.abs() < STRAIGHT).then_some([self.view.zoom * across, self.view.zoom * up])
    }

    /// Whether the glyph stands as it is drawn: moved, or scaled by the same both ways, at most.
    pub fn is_upright(&self) -> bool {
        self.along().is_some_and(|[across, up]| across > 0.0 && (across - up).abs() <= across * STRAIGHT)
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_engine::components::placed::PlacedCopy;
    use glyphcraft_model::{Font, Glyph};
    use glyphcraft_window::tabs::TabAct;

    use super::*;
    use crate::app::ViewState;
    use crate::canvas::tools::apply::tools_view;

    #[test]
    fn font_points_round_trip_with_y_up() {
        let view = CanvasView::new(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)), Point::new(300.0, 400.0), 0.5);
        let camera = Camera::new(view, 800.0);
        let base = camera.to_screen(Point::new(0.0, 0.0));
        let up = camera.to_screen(Point::new(0.0, 100.0));
        assert!(up.y < base.y, "a higher font point is higher on screen");
        assert!((base.y - up.y - 50.0).abs() < 1e-3);
        let back = camera.to_font(camera.to_screen(Point::new(120.0, -40.0)));
        assert!((back.x - 120.0).abs() < 1e-6 && (back.y + 40.0).abs() < 1e-6);
    }

    fn plain() -> Camera {
        Camera::new(CanvasView::new(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)), Point::new(300.0, 400.0), 0.5), 800.0)
    }

    #[test]
    fn a_placed_glyph_stands_where_its_copy_does_and_the_tools_see_the_same() {
        let plain = plain();
        let places = [
            Affine::IDENTITY,
            Affine::translate((120.0, 30.0)),
            Affine::new([-1.0, 0.0, 0.0, 1.0, 400.0, 0.0]),
            Affine::rotate(std::f64::consts::FRAC_PI_2),
            Affine::translate((40.0, 90.0)) * Affine::rotate(30f64.to_radians()),
            Affine::scale(0.5),
        ];
        for by in places {
            let camera = plain.placed(Some(by));
            let tools = tools_view(&camera);
            for p in [Point::ZERO, Point::new(120.0, -40.0), Point::new(-7.0, 700.0)] {
                let at = camera.to_screen(p);
                assert!((at - plain.to_screen(by * p)).length() < 1e-2, "{by:?} {p:?}");
                assert!((camera.affine() * p - Point::new(f64::from(at.x), f64::from(at.y))).hypot() < 1e-2, "{by:?} {p:?}");
                assert!((camera.to_font(at) - p).hypot() < 1e-2, "{by:?} {p:?}");
                let seen = tools.to_screen(p);
                assert!((seen - Point::new(f64::from(at.x), f64::from(at.y))).hypot() < 1e-2, "{by:?} {p:?}");
            }
            assert!((tools.scale() - camera.scale()).abs() < 1e-9, "{by:?}");
            assert_eq!(camera.letter(), plain);
        }
        assert_eq!(plain.placed(Some(Affine::scale(0.0))), plain, "without a way back there is no place");
    }

    #[test]
    fn a_ruler_and_what_stands_behind_ask_how_a_glyph_stands() {
        let camera = |by: Affine| plain().placed(Some(by));
        let turned = Affine::rotate(30f64.to_radians());
        let table = [
            ("moved", Affine::translate((120.0, 30.0)), Some([0.5, 0.5]), true),
            ("scaled", Affine::translate((120.0, 30.0)) * Affine::scale(0.4), Some([0.2, 0.2]), true),
            ("mirrored", Affine::new([-1.0, 0.0, 0.0, 1.0, 400.0, 0.0]), Some([-0.5, 0.5]), false),
            ("stretched", Affine::new([1.0, 0.0, 0.0, 2.0, 0.0, 0.0]), Some([0.5, 1.0]), false),
            ("turned", turned, None, false),
            ("slanted", Affine::new([1.0, 0.0, 0.3, 1.0, 0.0, 0.0]), None, false),
        ];
        for (name, by, along, upright) in table {
            assert_eq!((camera(by).along(), camera(by).is_upright()), (along, upright), "{name}");
        }
        assert_eq!((plain().along(), plain().is_upright()), (Some([0.5, 0.5]), true));
    }

    /// The canvas asks for a place and never for what kind of copy it is of: this one is of no component.
    #[test]
    fn any_copy_with_a_place_goes_through_the_camera_and_back() {
        let copy = PlacedCopy {
            glyph: "_corner.made.up".into(),
            by: Affine::translate((480.0, 20.0)) * Affine::rotate(-0.3) * Affine::scale_non_uniform(-0.8, 1.2),
            off: 0.4,
            hangs: vec!["origin".into()],
        };
        let mut font = Font::new("Placed");
        font.glyphs.push(Glyph::new(&*copy.glyph));
        let mut view = ViewState { canvas: plain().view, ..ViewState::of(&font, &[TabAct::Glyph(copy.glyph.to_string())]) };
        view.placed = Some(Placed { root: "n".into(), path: vec![At::Hint(3)], glyph: copy.glyph, by: copy.by, hangs: copy.hangs });
        let camera = Camera::new(view.canvas, 800.0).placed(view.place());
        let p = Point::new(35.0, 60.0);
        assert!((camera.to_screen(p) - plain().to_screen(copy.by * p)).length() < 1e-2);
        assert!((camera.to_font(camera.to_screen(p)) - p).hypot() < 1e-2);
        assert!((view.scale() - camera.scale()).abs() < 1e-9);
    }

    #[test]
    fn the_place_of_another_glyph_counts_for_nothing() {
        let by = Affine::translate((120.0, 30.0));
        let placed = Placed { root: "eacute".into(), path: vec![At::Shape(1)], glyph: "acutecomb".into(), by, hangs: Vec::new() };
        let mut font = Font::new("Placed");
        font.glyphs.push(Glyph::new("a"));
        font.glyphs.push(Glyph::new("eacute"));
        font.glyphs.push(Glyph::new("acutecomb"));
        let showing = |glyph: &str| ViewState { placed: Some(placed.clone()), ..ViewState::of(&font, &[TabAct::Glyph(glyph.into())]) };
        let view = showing("a");
        assert_eq!(view.place(), None, "the font's first glyph shows");
        assert_eq!(showing("eacute").place(), None);
        let view = showing("acutecomb");
        assert_eq!(view.place(), Some(by));
        assert_eq!(view.scale(), view.canvas.zoom);
    }
}
